use super::{FRAME_LIMIT, decode, encode};
use crate::{
    m1_smoke::{
        force_suite::types::{FileRef, L1Enqueue, L1Lane},
        l1::{self, SuiteL1, WORKER_VISIBILITY_LAG_US},
        m4,
        profile::{
            AnchorStep, Install, PublicInputs, ReadyMaterial, Reference, SECOND, SEED,
            g4_test_support::final_for,
        },
        resume_suite::{
            config::BoundInput,
            runtime::{NativeManifest, native_inputs},
        },
        worker::{Launch, SuiteRun},
    },
    native_config::Resolved,
    native_wire::{Grant, Input, input},
    native_wire_support,
};
use commonware_codec::Encode;
use l1_adapter::Action;
use poc_authorization::{ActivePolicy, HistoricalPlan, PlanOutcome, RegionalPolicy};
use poc_core::{
    execution::apply_with_byte_limit,
    fixture::DepProvider,
    merge::merge,
    metadata::{MetadataProvider, RegionalMetadata},
};
use poc_derivation::{
    Derivation, DerivationCause, DerivationConfig, GatewaySource, Outcome, ResumeCut,
};
use poc_types::domain::*;
use prost::Message;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const ARCHIVE_HOT: &str = "runtime/worker-0/install-24fd139388ca226aff94e010882209b431e7f522cc4dc0e3bbcd880f69433b0d.json";
const ARCHIVE_COLD: &str = "runtime/worker-10/install.json";
const ARCHIVE_CUT: &str =
    "rs03/cuts/c0c3d7bf23d27e6cf227d7f8762e3cfcfcf79c5499c5322ffe7fc08ac845939d.json";
const ARCHIVE_JOURNAL: &str = "runtime/worker-0/root-step";
const MANIFEST_SHA256: &str = "070a9e33c579737c74b9e3412e275de64a06a7e55f233fa1926f1a1547e5afbb";
const DEP_LAST: u64 = 2048;
const L1_LAST: u64 = 1024;
const REGIONAL_LAST: u64 = 2044;
const CUTOFF_LONG_TEST: u64 = 2090 * SECOND;
const D_READER: &str = "d-a";
type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

fn expect_ready<T: std::fmt::Debug>(status: InputStatus<T>) -> T {
    match status {
        InputStatus::Ready(value) => value,
        other => panic!("expected native input Ready, got {other:?}"),
    }
}

fn pinned_bytes(root: &Path, path: &str, expected: &str) -> TestResult<Vec<u8>> {
    let raw = fs::read(root.join(path))?;
    assert_eq!(poc_types::hex(&Sha256::digest(&raw)), expected, "{path}");
    Ok(raw)
}

fn original_hot_prefix(journal: &[u8], install: &[u8]) -> Vec<u8> {
    let mut stream = Cursor::new(journal);
    loop {
        let mut header = [0; 16];
        stream
            .read_exact(&mut header)
            .expect("archived hot dispatch was not found");
        let size = u64::from_be_bytes(header[..8].try_into().unwrap());
        assert_eq!(size, !u64::from_be_bytes(header[8..].try_into().unwrap()));
        if size < 128 * 1024 {
            stream
                .seek(SeekFrom::Current((size + 32).try_into().unwrap()))
                .unwrap();
            continue;
        }
        let mut raw = vec![0; size.try_into().unwrap()];
        stream.read_exact(&mut raw).unwrap();
        stream.seek(SeekFrom::Current(32)).unwrap();
        let record: Value = serde_json::from_slice(&raw).unwrap();
        let frame: Vec<u8> =
            serde_json::from_value(record["m1_dispatch"]["frame"].clone()).unwrap();
        if frame.first() == Some(&1)
            && let Some(prefix) = frame.strip_suffix(install)
        {
            verify_prefix(prefix, &serde_json::from_slice(install).unwrap());
            return prefix.to_vec();
        }
    }
}

fn verify_prefix(bytes: &[u8], install: &Install) {
    assert_eq!(bytes[0], 1);
    assert_eq!(&bytes[1..33], install.descriptor.cid.as_bytes());
    assert_eq!(
        u32::from_be_bytes(bytes[33..37].try_into().unwrap()) as usize,
        bytes.len() - 37
    );
    let grant = Grant::decode(&bytes[37..]).unwrap();
    assert_eq!(grant.tick_us, install.prepared_at_us);
    assert_eq!(grant.grant_hash, native_wire_support::grant_hash(&grant));
    assert!(matches!(
        grant.input.unwrap().kind,
        Some(input::Kind::DriveReady(_))
    ));
}

fn hot_prefix(launch: &Launch) -> Vec<u8> {
    let install = &launch.install;
    let mut config =
        Resolved::normal(&launch.inputs.plans().unwrap(), &install.descriptor).unwrap();
    launch.suite_run.as_ref().unwrap().bind(&mut config);
    let id = 9_999_999;
    let mut grant = Grant {
        binding: Some(config.binding(0)),
        logical_step_id: id,
        event_id: id,
        tick_us: install.prepared_at_us,
        causal_wave: 1,
        tie_rank: native_wire_support::tie_hash(SEED, id).to_vec(),
        input: Some(Input {
            kind: Some(input::Kind::DriveReady(Default::default())),
        }),
        grant_hash: Vec::new(),
    };
    grant.grant_hash = native_wire_support::grant_hash(&grant).to_vec();
    let wire = grant.encode_to_vec();
    let mut prefix = vec![1];
    prefix.extend_from_slice(install.descriptor.cid.as_bytes());
    prefix.extend_from_slice(&(wire.len() as u32).to_be_bytes());
    prefix.extend_from_slice(&wire);
    verify_prefix(&prefix, install);
    prefix
}

fn native_check(inputs: &PublicInputs, install: &Install, suite: bool) {
    Resolved::normal(&inputs.plans().unwrap(), &install.descriptor).unwrap();
    let pid = Pid::new(install.descriptor.plan.region.get() * 5).unwrap();
    let prepared =
        ReadyMaterial::prepare_with_history(inputs.clone(), install, pid, suite).unwrap();
    assert_eq!(prepared.descriptor, install.descriptor);
    assert_eq!(prepared.execution, install.execution);
}

fn measure(
    out: &Path,
    name: &str,
    old: &[u8],
    prefix: &[u8],
    cold_inputs: Option<(&PublicInputs, bool)>,
) {
    if let Some((inputs, suite)) = cold_inputs {
        let old: Install = serde_json::from_slice(old).unwrap();
        native_check(inputs, &old, suite);
        verify_prefix(prefix, &old);
    } else {
        let old: Launch = serde_json::from_slice(old).unwrap();
        native_check(&old.inputs, &old.install, old.suite_run.is_some());
        assert!(prefix.is_empty());
    }
    let encoded = encode(old, prefix.len()).unwrap();
    assert_eq!(encode(old, prefix.len()).unwrap(), encoded);
    if old.len() + prefix.len() <= FRAME_LIMIT {
        assert_eq!(encoded.as_ref(), old);
    }
    let decoded = decode(&encoded, prefix.len()).unwrap();
    assert_eq!(decoded.as_ref(), old);
    let install = if let Some((inputs, suite)) = cold_inputs {
        let install: Install = serde_json::from_slice(&decoded).unwrap();
        native_check(inputs, &install, suite);
        verify_prefix(prefix, &install);
        install
    } else {
        let launch: Launch = serde_json::from_slice(&decoded).unwrap();
        native_check(&launch.inputs, &launch.install, launch.suite_run.is_some());
        launch.install
    };
    let bytes = prefix.len() + encoded.len();
    assert!(bytes <= FRAME_LIMIT);
    let mut packet = Vec::with_capacity(4 + bytes);
    packet.extend_from_slice(&(bytes as u32).to_be_bytes());
    packet.extend_from_slice(prefix);
    packet.extend_from_slice(&encoded);
    fs::write(out.join(format!("{name}.legacy.json")), old).unwrap();
    fs::write(out.join(format!("{name}.ipc")), &packet).unwrap();
    let cut: ResumeCut = serde_json::from_slice(install.resume_cut.as_ref().unwrap()).unwrap();
    let summary = json!({
        "name": name,
        "cut_height": cut.target_height,
        "cut_rows": cut.derived_prefix.len(),
        "d_fallback_rows": cut.derived_prefix.iter().filter(|item| matches!(item.cause, DerivationCause::Fallback { .. })).count(),
        "d_kept_ordinary": cut.derived_prefix.iter().map(|item| item.native_block.kept.len()).sum::<usize>(),
        "anchor_height": install.execution.anchor.block.height,
        "lineage_steps": install.history.len(),
        "lineage_physical": install.history.iter().map(|step| step.chain.len()).sum::<usize>(),
        "lineage_expanded": install.execution.anchor.block.height - cut.target_height,
        "legacy_json_bytes": old.len(),
        "prefix_bytes": prefix.len(),
        "frame_payload_bytes": bytes,
        "ipc_bytes": packet.len(),
        "legacy_sha256": poc_types::hex(&Sha256::digest(old)),
        "ipc_sha256": poc_types::hex(&Sha256::digest(&packet)),
        "native_exact_anchor": true,
    });
    println!("{summary}");
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .unwrap();
}

// Headers and cuts come from one contiguous named d-a delivery stream.
struct NamedHistory {
    headers: Vec<L1Header>,
    cuts: Vec<ResumeCut>,
}

impl FinalizedL1Reader for NamedHistory {
    fn header(&self, height: u64) -> InputStatus<L1Header> {
        self.headers
            .get(height as usize)
            .map_or(InputStatus::Wait(InputMissing::L1Header(height)), |row| {
                InputStatus::Ready(row.clone())
            })
    }

    fn require_control_coverage(&self, through: u64) -> InputStatus<()> {
        if matches!(self.header(through), InputStatus::Ready(_)) {
            InputStatus::Ready(())
        } else {
            InputStatus::Wait(InputMissing::ControlCoverage(through))
        }
    }

    fn finalized_tip(&self) -> Option<L1BlockRef> {
        self.headers.last().map(L1Header::reference)
    }
}

fn pinned_l1_tools(manifest: &Value) -> TestResult<BTreeMap<String, PathBuf>> {
    let mut tools = BTreeMap::new();
    for key in [
        "RESUME_SUITE_PYTHON",
        "RESUME_SUITE_L1_PORT",
        "RESUME_SUITE_ANVIL",
        "RESUME_SUITE_AUTHORITY_ARTIFACT",
    ] {
        let path = PathBuf::from(std::env::var(key)?);
        let expected = manifest["runtime_tool_bindings"][key]["sha256"]
            .as_str()
            .unwrap();
        assert_eq!(
            poc_types::hex(&Sha256::digest(fs::read(&path)?)),
            expected,
            "{key}"
        );
        tools.insert(key.to_owned(), path);
    }
    Ok(tools)
}

fn named_history(
    inputs: &PublicInputs,
    tools: &BTreeMap<String, PathBuf>,
    out: &Path,
    cases: &[(u64, u64)],
    through: u64,
) -> TestResult<NamedHistory> {
    fs::create_dir(out)?;
    let mut driver = SuiteL1::start_resume(out, inputs, tools)?;
    let setup = inputs.setup()?;
    let cfg = DerivationConfig::new(inputs.config.clone(), 64).unwrap();
    let genesis = driver.deliver(D_READER, 0)?;
    let l1_genesis = Hash32::new(batch_services::crypto::decode_fixed(
        genesis.raw_block()["hash"].as_str().unwrap(),
        "native capacity fixture L1 genesis",
    )?);
    let mut d_source =
        GatewaySource::new(&cfg, &driver.config, D_READER.to_owned(), l1_genesis).unwrap();
    d_source.receive_block(&genesis).unwrap();
    for slot in 1..=through {
        let now = slot * 2 * SECOND;
        if let Some(index) = cases.iter().position(|(including, _)| *including == slot) {
            // This directed fixture exercises the existing Authority and D route.
            // For the fast arm, the request intentionally skips the policy solver.
            let queued_at = now - 100_000;
            l1::ready(&driver.apply(Action::Tick {
                reference_us: queued_at,
            })?)?;
            let seq = index as u64 + 1;
            let target = cases[index].1;
            let request = json!({"request_id":target,"control_seq":seq,"enabled_mask":7,
                "order":[0,1,2],"signed_floor":slot,"target_height":target,"signed_origin":slot});
            let nonce = driver.next_nonce;
            let envelope = {
                let mut signer = driver.signing.borrow_mut();
                let signatures = (0..2)
                    .map(|index| {
                        signer.step(json!({"op":"sign","signer":index,
                    "request":request}))
                    })
                    .collect::<TestResult<Vec<_>>>()?;
                let prepared = signer.step(json!({"op":"prepare","request":request,
                    "signatures":signatures,"nonce":nonce}))?;
                assert_eq!(prepared["request"], request);
                prepared
            };
            let raw = batch_services::crypto::decode_hex(
                envelope["raw"].as_str().unwrap(),
                4096,
                "capacity fixture authority transaction",
            )?;
            let release = |label: &str, bytes: &[u8]| -> TestResult<FileRef> {
                let name = format!("h{target}-{label}");
                fs::write(out.join(&name), bytes)?;
                Ok(FileRef {
                    path: name,
                    sha256: poc_types::hex(&Sha256::digest(bytes)),
                })
            };
            let raw_tx_ref = release("authority.bin", &raw)?;
            let request_or_job_ref = release("request.json", &serde_json::to_vec(&request)?)?;
            release("signed-envelope.json", &serde_json::to_vec(&envelope)?)?;
            let tx_hash = batch_services::frame::commitment(&raw);
            assert_eq!(
                envelope["hash"],
                batch_services::crypto::hex(tx_hash.as_bytes())
            );
            driver.enqueue(
                out,
                queued_at,
                L1Enqueue {
                    lane: L1Lane::Governance,
                    action_id: target.to_string(),
                    raw_tx_ref,
                    tx_hash,
                    nonce,
                    request_or_job_ref,
                    release_seq: seq,
                },
                false,
            )?;
        }
        l1::ready(&driver.apply(Action::Tick { reference_us: now })?)?;
        let deployment = slot == driver.config.genesis_origin;
        if deployment {
            driver.deploy(slot)?;
        }
        let mine = driver.apply(Action::Mine { slot })?;
        let block = &l1::ready(&mine)?["included_block"];
        if deployment {
            driver.verify_deployment(block)?;
        }
        driver.note_mined_caller(slot, block)?;
        l1::ready(&driver.apply(Action::Tick {
            reference_us: now + l1::FINALITY_US,
        })?)?;
        l1::ready(&driver.apply(Action::Finalize {
            through_height: slot,
        })?)?;
        d_source
            .receive_block(&driver.deliver(D_READER, slot)?)
            .unwrap();
    }
    let view = d_source.inputs();
    let replay = || {
        let Outcome::Ready(mut d) = Derivation::init(
            cfg.clone(),
            inputs.genesis.clone(),
            setup.dep().clone(),
            &view,
        ) else {
            panic!("named native D did not initialize")
        };
        let advance = d.advance(&view);
        assert!(
            matches!(advance.status, Outcome::Wait(_)),
            "{:?}",
            advance.status
        );
        advance.new_cuts
    };
    let cuts = replay();
    assert_eq!(cuts, replay());
    assert_eq!(cuts.len(), cases.len());
    let headers = (0..=through)
        .map(|slot| expect_ready(view.header(slot)))
        .collect::<Vec<_>>();
    for (cut, &(slot, target)) in cuts.iter().zip(cases) {
        assert_eq!(cut.resume_position.block, slot);
        assert_eq!(cut.target_height, target);
        assert_eq!(cut.derived_prefix.len(), target as usize);
        assert_eq!(cut.evidence.derivation.sequence_window_blocks, 64);
        assert_eq!(cut.target_anchor.anchor.block.origin, slot);
        assert_eq!(
            cut.evidence.including_block,
            headers[slot as usize].reference()
        );
        fs::write(
            out.join(format!("h{target}-cut.json")),
            serde_json::to_vec(cut)?,
        )?;
    }
    driver.finish()?;
    Ok(NamedHistory { headers, cuts })
}

fn fixed_install(
    inputs: &PublicInputs,
    source: &NamedHistory,
    cut: &ResumeCut,
    through: u64,
) -> Install {
    let setup = inputs.setup().unwrap();
    let plans = inputs.plans().unwrap();
    let provider = RegionalMetadata::new(&inputs.config, source).unwrap();
    let cut_bytes = serde_json::to_vec(cut).unwrap();
    let projection = m4::project_cut(&cut_bytes).unwrap();
    assert_eq!(projection.target, cut.target_anchor);
    assert_eq!(projection.blocks.len(), cut.target_height as usize);
    let active = ActivePolicy {
        policy: RegionalPolicy {
            signed_floor: cut.resume_position.block,
            ..RegionalPolicy::GENESIS
        },
        force: cut.resume_position,
        control_seq: cut.evidence.sequence,
        floor: cut.target_anchor.anchor.block.origin,
    };

    let mut current = cut.target_anchor.clone();
    let mut reference = current.anchor.clone();
    let mut source_region = None;
    let mut action = BoundaryCause::Resume;
    let mut history = Vec::new();
    let mut first = cut.target_height + 1;
    loop {
        let basis_height = reference.block.origin.max(active.floor);
        let block_hash = expect_ready(source.header(basis_height)).hash;
        let basis = HistoricalPlan {
            active,
            height: basis_height,
            block_hash,
        };
        let input = PlanInput {
            cause: action,
            session: SessionId {
                beta: cut.evidence.sequence,
                r: history.len() as u64,
            },
            source_region,
            window: Window {
                h_min: first,
                h_max: first + 9,
            },
            reference_block: reference.block.clone(),
        };
        let PlanOutcome::Ready(plan) =
            plans.resolve_historical(&input, &Reference(&reference), &basis)
        else {
            panic!("invalid fixture historical plan {input:?}")
        };
        let descriptor = plans.descriptor(&plan, &current.anchor).unwrap();
        if first > through {
            let earliest = cut.resume_position.block * 2 * SECOND + 10 * SECOND + 2_000;
            let prepared_at_us = earliest.max(current.anchor.timestamp_us + 2_000);
            return Install {
                descriptor,
                execution: current,
                history,
                prepared_at_us,
                projected_l1_lag_us: Some(WORKER_VISIBILITY_LAG_US),
                plan_basis: Some(basis.encode()),
                resume_cut: Some(cut_bytes),
                resume_cut_digest: Some(projection.digest),
            };
        }

        let end = input.window.h_max.min(through);
        let mut state = current.state.clone();
        let mut parent = current.anchor.block.block_id;
        let mut chain = Vec::new();
        for height in first..=end {
            let metadata = expect_ready(provider.at(&current.anchor, height));
            let dep = expect_ready(setup.dep().at(&metadata));
            // The first step leaves one height for Merge's deposit-only padding.
            // All other supported heights have an ordinary transaction and physical body.
            let material = !(history.is_empty() && height == first && height < end);
            let ordinary = if material {
                let sender = &state.accounts[&1];
                vec![
                    Transfer {
                        from: 1,
                        to: 2,
                        nonce: sender.nonce,
                        amount: 1 + (SEED + height) % 3,
                    }
                    .encode_raw(),
                ]
            } else {
                Vec::new()
            };
            if material {
                let body = PhysicalBlock {
                    parent,
                    metadata: metadata.clone(),
                    pre_state_root: state.root().unwrap(),
                    transactions: ordinary.clone(),
                };
                parent = body.digest().unwrap();
                chain.push(body);
            }
            state = apply_with_byte_limit(
                &state,
                &metadata,
                &dep,
                &ordinary,
                inputs.config.byte_limit as usize,
            )
            .unwrap()
            .state;
        }
        let result = expect_ready(merge(
            &current,
            &chain,
            &input.window,
            &provider,
            setup.dep(),
            &inputs.config,
        ));
        let last = result.blocks.last().unwrap();
        assert_eq!(last.virtual_block.metadata.height, end);
        assert_eq!(last.state, state);
        let config = Resolved::normal(&plans, &descriptor).unwrap();
        let final_proof = final_for(&config, chain.last().unwrap(), chain.len() as u64)
            .encode()
            .to_vec();
        if history.is_empty() {
            assert!(result.blocks.first().unwrap().physical_digest.is_none());
            assert!(last.physical_digest.is_some());
        }
        reference = current.anchor;
        source_region = Some(descriptor.plan.region);
        current = ExecutionAnchor {
            anchor: Anchor {
                block: BlockRef {
                    height: end,
                    origin: last.state.metadata.origin,
                    block_id: parent,
                },
                timestamp_us: last.state.metadata.timestamp_us,
            },
            state,
            native_hash: last.native_hash,
        };
        history.push(AnchorStep {
            descriptor,
            chain,
            final_proof,
            plan_basis: Some(basis.encode()),
        });
        first += 10;
        action = BoundaryCause::Handoff;
    }
}

fn read_native_materials(input: &Path) -> (PublicInputs, SuiteRun) {
    let bound = BoundInput::load(&input.join("cases/resume-long-v2.json"), input).unwrap();
    let manifest =
        NativeManifest::load(input, &input.join("manifest.json"), &bound, false).unwrap();
    let inputs = native_inputs(&bound, input, &manifest).unwrap();
    assert_eq!(inputs.dep.rows.len(), DEP_LAST as usize);
    assert_eq!(inputs.l1.rows.last().unwrap().header.height, L1_LAST);
    let profile = fs::read(input.join("profiles/n64-long.json")).unwrap();
    let run: Value =
        serde_json::from_slice(&fs::read(input.join("cases/resume-long-v2.json")).unwrap())
            .unwrap();
    let run_id: [u8; 32] = batch_services::crypto::decode_fixed(
        &format!("0x{}", run["run_id"].as_str().unwrap()),
        "N64 run",
    )
    .unwrap();
    (
        inputs,
        SuiteRun {
            run_id,
            profile_hash: Sha256::digest(&profile).into(),
            cutoff_us: CUTOFF_LONG_TEST,
        },
    )
}

#[test]
#[ignore = "requires the sealed h68 originals and pinned N64 input package"]
fn n64_install_real_inputs() -> TestResult<()> {
    let env_path =
        |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("missing {name}")));
    let archive = env_path("RS02_N64_E2");
    let fixed = env_path("RS02_N64_INPUT");
    let out = env_path("RS02_N64_OUT");
    fs::create_dir_all(&out)?;
    let manifest: Value =
        serde_json::from_slice(&pinned_bytes(&archive, "manifest.json", MANIFEST_SHA256)?)?;
    let cold = pinned_bytes(
        &archive,
        ARCHIVE_COLD,
        "24d92a4a537060641aa130f9784ce68d4489776a35a9f61c142603e75f9bf143",
    )?;
    let hot = pinned_bytes(
        &archive,
        ARCHIVE_HOT,
        "1d6a717682cd2910243ea39e822e0730bb3f53e141558b3d8928a7a7969f300d",
    )?;
    let cut = pinned_bytes(
        &archive,
        ARCHIVE_CUT,
        "c0c3d7bf23d27e6cf227d7f8762e3cfcfcf79c5499c5322ffe7fc08ac845939d",
    )?;
    let journal = pinned_bytes(
        &archive,
        ARCHIVE_JOURNAL,
        "1f19b2d8df5389f4049bab2c6c08ea5a6a2b10aad91104fe74b5b88080ac948f",
    )?;
    let cold_launch: Launch = serde_json::from_slice(&cold).unwrap();
    let hot_install: Install = serde_json::from_slice(&hot).unwrap();
    assert_eq!(
        cold_launch.install.resume_cut.as_deref(),
        Some(cut.as_slice())
    );
    assert_eq!(hot_install.resume_cut.as_deref(), Some(cut.as_slice()));
    let hot_archive_prefix = original_hot_prefix(&journal, &hot);
    measure(&out, "h68-archive-cold", &cold, &[], None);
    measure(
        &out,
        "h68-archive-hot",
        &hot,
        &hot_archive_prefix,
        Some((&cold_launch.inputs, true)),
    );

    let (inputs, run) = read_native_materials(&fixed);
    let tools = pinned_l1_tools(&manifest)?;
    let measure_pair = |label: &str, source: &NamedHistory, cut: &ResumeCut, through| {
        let install = fixed_install(&inputs, source, cut, through);
        assert_eq!(install.execution.anchor.block.height, through);
        let launch = Launch {
            install,
            inputs: inputs.clone(),
            suite_run: Some(run.clone()),
        };
        let hot = serde_json::to_vec(&launch.install).unwrap();
        let cold = serde_json::to_vec(&launch).unwrap();
        measure(
            &out,
            &format!("{label}-hot"),
            &hot,
            &hot_prefix(&launch),
            Some((&inputs, true)),
        );
        measure(&out, &format!("{label}-cold"), &cold, &[], None);
    };
    match std::env::var("RS02_N64_L1_BOUNDARY").as_deref() {
        Ok("early") => {
            let source = named_history(
                &inputs,
                &tools,
                &out.join("directed-l1-early"),
                &[(4, 1588), (5, DEP_LAST)],
                5,
            )?;
            measure_pair("h1588-early-transport", &source, &source.cuts[0], 1588);
            measure_pair("h2048-early-transport", &source, &source.cuts[1], DEP_LAST);
        }
        Ok("aligned") | Err(_) => {
            // The h68 lineage must not cross an activation in the late arm.
            let early = named_history(
                &inputs,
                &tools,
                &out.join("directed-l1-h68"),
                &[(33, 68)],
                L1_LAST,
            )?;
            measure_pair("h68-max-lineage", &early, &early.cuts[0], REGIONAL_LAST);

            let late = named_history(
                &inputs,
                &tools,
                &out.join("directed-l1-late"),
                &[(793, 1588), (1023, DEP_LAST)],
                L1_LAST,
            )?;
            measure_pair("h1588-native-cut", &late, &late.cuts[0], 1588);
            measure_pair("h1588-max-lineage", &late, &late.cuts[0], REGIONAL_LAST);
            measure_pair("h2048-native-cut", &late, &late.cuts[1], DEP_LAST);
        }
        Ok(mode) => panic!("unknown RS02_N64_L1_BOUNDARY {mode}"),
    }
    Ok(())
}
