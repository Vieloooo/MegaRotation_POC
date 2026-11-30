//! The native public replay host shared by the Hub and the RESUME ports.
use super::{
    PortResult,
    api::{FileRef, GChange, GCommit, HistoricalCut, ReaderId, Wait},
    config::{BoundInput, Materials},
};
use crate::m1_smoke::{
    check, checked,
    force_suite::config::reference_bytes,
    problem,
    profile::PublicInputs,
    public::{DeliveryPublicReader, Public},
    worker::durable_file,
};
use batch_services::accepted_view::FinalizedBlock;
use poc_publication_bridge::RecordDelivery;
use poc_types::domain::{
    CanonicalObject, DepFixture, ExecutionAnchor, L1Fixture, PublicConfig, RegistryRecord,
    ReplayIndex,
};
use poc_viewer_gfr::{
    ChainEntry, GlobalSource, InputRef, PublicReplayState, ReplayEffect, ReplayStatus, Tail,
    encode_position,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sim_espresso::{FinalizedBlock as OrderingBlock, LogCapacity};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const BATCHER_L1_READER: &str = "batcher";

/// The actual L1 driver's configured reader names.
pub const fn l1_reader_name(reader: ReaderId) -> &'static str {
    match reader {
        ReaderId::GfrA => "public-a",
        ReaderId::GfrB => "public-b",
        ReaderId::DA => "d-a",
        ReaderId::DB => "d-b",
        ReaderId::Signer0 => "signer-0",
        ReaderId::Signer1 => "signer-1",
        ReaderId::Signer2 => "signer-2",
        ReaderId::Certifier => "certifier",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicMaterial {
    config: PublicConfig,
    genesis: ExecutionAnchor,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkloadMaterial {
    rule: String,
    seed: u64,
    payer: u8,
    payee: u8,
    initial_balance: u64,
}

pub(crate) struct NativeManifest {
    genesis: FileRef,
    public_config_projection: Option<FileRef>,
    runtime_tools: BTreeMap<String, PathBuf>,
    resume_backlog_delay_us: Option<u64>,
}

#[derive(Deserialize)]
struct ManifestDocument {
    genesis: Option<FileRef>,
    public_config_projection: Option<FileRef>,
    run_id: Option<String>,
    #[serde(alias = "materials")]
    inputs: Option<Materials>,
    files: Option<ManifestFiles>,
    #[serde(default)]
    runtime_tools: BTreeMap<String, PathBuf>,
    resume_backlog_delay_us: Option<u64>,
}

#[derive(Deserialize)]
struct InvocationScenario {
    case_id: String,
    scenario: FileRef,
}

#[derive(Deserialize)]
struct ManifestFiles {
    genesis: Option<FileRef>,
    public_config_projection: Option<FileRef>,
}

impl NativeManifest {
    pub fn load(
        root: &Path,
        path: &Path,
        input: &BoundInput,
        invocation: bool,
    ) -> PortResult<Self> {
        let root = root.canonicalize()?;
        let path = path.canonicalize()?;
        check(
            path.is_file() && path.starts_with(&root),
            "RESUME material manifest is outside input root",
        )?;
        let bytes = fs::read(&path)?;
        let manifest: ManifestDocument = serde_json::from_slice(&bytes)?;
        check(
            manifest
                .run_id
                .as_ref()
                .is_none_or(|id| *id == input.scenario.run_id)
                && manifest
                    .inputs
                    .as_ref()
                    .is_none_or(|refs| *refs == input.profile.materials)
                && (!invocation
                    || (manifest.run_id.is_some()
                        && manifest.inputs.is_some()
                        && manifest.genesis.is_some())),
            "RESUME invocation does not bind the loaded scenario and material refs",
        )?;
        if manifest.resume_backlog_delay_us.is_some() {
            let binding: InvocationScenario = serde_json::from_slice(&bytes)?;
            check(
                manifest.run_id.as_deref() == Some(input.scenario.run_id.as_str())
                    && binding.case_id == input.scenario.case_id
                    && binding.scenario.sha256 == input.scenario_sha256,
                "RESUME backlog timing does not bind the loaded scenario",
            )?;
            reference_bytes(&root, &binding.scenario)?;
            if invocation {
                let invocation_ref = super::runtime_capture::bound_runtime_invocation(&root)?;
                check(
                    root.join(&invocation_ref.path) == path
                        && reference_bytes(&root, &invocation_ref)? == bytes,
                    "RESUME backlog timing does not bind the runtime invocation",
                )?;
            }
        }
        let files = manifest.files.unwrap_or(ManifestFiles {
            genesis: None,
            public_config_projection: None,
        });
        Ok(Self {
            genesis: material_binding(manifest.genesis, files.genesis)?
                .ok_or_else(|| problem("missing bound RESUME genesis FileRef"))?,
            public_config_projection: material_binding(
                manifest.public_config_projection,
                files.public_config_projection,
            )?,
            runtime_tools: manifest.runtime_tools,
            resume_backlog_delay_us: manifest.resume_backlog_delay_us,
        })
    }
}

fn material_binding(
    direct: Option<FileRef>,
    archived: Option<FileRef>,
) -> PortResult<Option<FileRef>> {
    check(
        direct
            .as_ref()
            .zip(archived.as_ref())
            .is_none_or(|(a, b)| a == b),
        "contradictory RESUME native material references",
    )?;
    Ok(direct.or(archived))
}

pub(crate) fn native_inputs(
    input: &BoundInput,
    root: &Path,
    manifest: &NativeManifest,
) -> PortResult<PublicInputs> {
    let root = root.canonicalize()?;
    let refs = &input.profile.materials;
    let read = |reference| reference_bytes(&root, reference);
    let config_bytes = read(&refs.public_config)?;
    let genesis_bytes = read(&manifest.genesis)?;
    let config = PublicConfig::decode(&config_bytes)?;
    let genesis = ExecutionAnchor::decode(&genesis_bytes)?;
    check(
        config.encode_checked()? == config_bytes && genesis.encode_checked()? == genesis_bytes,
        "RESUME native config or genesis is not canonical",
    )?;
    check(
        genesis.anchor == config.genesis
            && genesis.native_hash == config.genesis_native_hash
            && genesis.state.root()? == config.genesis_state_root,
        "RESUME genesis descriptor, native hash or state root differs from canonical config",
    )?;
    if let Some(reference) = &manifest.public_config_projection {
        let projection: PublicMaterial = serde_json::from_slice(&read(reference)?)?;
        check(
            projection.config == config && projection.genesis == genesis,
            "RESUME public configuration projection differs from canonical config or genesis",
        )?;
    }
    let inputs = PublicInputs {
        config,
        genesis,
        registry: RegistryRecord::decode(&read(&refs.registry)?)?,
        dep: DepFixture::decode(&read(&refs.dep)?)?,
        l1: L1Fixture::decode(&read(&refs.l1_headers)?)?,
    };
    let workload: WorkloadMaterial = serde_json::from_slice(&read(&refs.workload)?)?;
    check(
        workload.rule == "p0-transfer-1-plus-seed-plus-height-mod-3-v1"
            && (workload.payer, workload.payee) == (1, 2)
            && workload.seed == input.scenario.seeds.workload
            && workload.seed == super::super::profile::SEED
            && inputs
                .genesis
                .state
                .accounts
                .get(&workload.payer)
                .is_some_and(|account| {
                    account.nonce == 0 && account.balance == workload.initial_balance
                }),
        "RESUME workload differs from canonical genesis or the native transfer rule",
    )?;
    check(
        input.profile.config_ref == poc_types::hex(inputs.config.reference()?.as_bytes())
            && inputs.config.chain_id == 31337
            && inputs.genesis.anchor.block.height == 0
            && inputs.genesis.anchor.block.origin == 3
            && inputs.genesis.anchor.timestamp_us == 10_000_000
            && inputs.config.l1_genesis_timestamp_us == 0
            && inputs.config.l1_block_us == 2_000_000
            && inputs.config.l2_slot_us == 1_000_000
            && inputs.config.t_dep_us == 5_000_000
            && inputs.config.t_drift_us == 15_000_000,
        "native RESUME public material differs from the bound P0 profile",
    )?;
    check(
        inputs.dep.first_height == 1
            && inputs.dep.rows.len() as u64 >= input.profile.limits.dep_through_height
            && inputs
                .l1
                .rows
                .last()
                .is_some_and(|r| r.header.height >= input.profile.limits.l1_through_block),
        "native RESUME material does not cover the declared DEP or L1 frontier",
    )?;
    // The existing worker wire owns these physical keys. A materially
    // different registry would make the individual worker identities invalid.
    check(
        inputs.registry == PublicInputs::fixture()?.registry,
        "native RESUME worker registry mismatch",
    )?;
    inputs.setup()?;
    Ok(inputs)
}

pub(in crate::m1_smoke) fn native_material_receipt(
    input: &BoundInput,
    root: &Path,
    manifest_path: &Path,
    output: &Path,
) -> PortResult<()> {
    let manifest = NativeManifest::load(root, manifest_path, input, false)?;
    let public = native_inputs(input, root, &manifest)?;
    let hex = |hash: &poc_types::domain::Hash32| poc_types::hex(hash.as_bytes());
    let mut receipt = json!({
        "schema_version": super::api::VERSION,
        "result": "NATIVE_INPUT_BOUND",
        "run_id": input.scenario.run_id,
        "scenario_sha256": input.scenario_sha256,
        "sequence_window_blocks": input.profile.sequence_window_blocks,
        "config_ref": poc_types::hex(public.config.reference()?.as_bytes()),
        "public_config": input.profile.materials.public_config,
        "genesis": manifest.genesis,
        "public_config_projection": manifest.public_config_projection,
        "genesis_native_hash": hex(&public.genesis.native_hash),
        "genesis_state_root": hex(&public.genesis.state.root()?),
    });
    if let Some(delay) = manifest.resume_backlog_delay_us {
        receipt["resume_backlog_delay_us"] = json!(delay);
    }
    durable_file(output, &serde_json::to_vec_pretty(&receipt)?)?;
    Ok(())
}

pub struct ReplayProgress {
    pub commit: Option<GCommit>,
    pub wait: Option<Wait>,
}

/// Real GFR with independently delivered L1 and Espresso inputs. Methods
/// accept individual Hub deliveries and do not read any other reader's feed.
pub struct PublicReplay {
    pub(crate) authority: Public,
    followers: BTreeMap<ReaderId, DeliveryPublicReader>,
    pending_cuts: BTreeMap<(ReaderId, super::api::L1Position), HistoricalCut>,
    cut_refs: BTreeMap<(ReaderId, super::api::L1Position), FileRef>,
    artifacts: Artifacts,
}

impl PublicReplay {
    pub fn open(
        input: &BoundInput,
        input_root: &Path,
        manifest_path: &Path,
        attempt: &Path,
    ) -> PortResult<Self> {
        let manifest = NativeManifest::load(input_root, manifest_path, input, true)?;
        let inputs = native_inputs(input, input_root, &manifest)?;
        fs::create_dir(attempt)?;
        let attempt = attempt.canonicalize()?;
        let run_id = batch_services::crypto::decode_fixed(
            &format!("0x{}", input.scenario.run_id),
            "RESUME run id",
        )?;
        let capacity = if input.profile.sequence_window_blocks == 64 {
            LogCapacity::LONG
        } else {
            LogCapacity::STANDARD
        };
        let raw = attempt.join("runtime");
        fs::create_dir(&raw)?;
        let authority = Public::new_resume(
            &raw,
            inputs,
            run_id,
            input.profile.session_end_grace_us,
            input.profile.expire_us,
            capacity,
        )?;
        let followers = [
            ReaderId::GfrB,
            ReaderId::Signer0,
            ReaderId::Signer1,
            ReaderId::Signer2,
            ReaderId::Certifier,
        ]
        .into_iter()
        .map(|reader| {
            Ok((
                reader,
                DeliveryPublicReader::for_resume(
                    l1_reader_name(reader),
                    &authority.replay,
                    capacity,
                )?,
            ))
        })
        .collect::<PortResult<_>>()?;
        Ok(Self {
            authority,
            followers,
            pending_cuts: BTreeMap::new(),
            cut_refs: BTreeMap::new(),
            artifacts: Artifacts::new(attempt, input.profile.limits.max_evidence_bytes)?,
        })
    }

    pub fn deliver_l1(&mut self, reader: ReaderId, block: &FinalizedBlock) -> PortResult<()> {
        check(
            block.reader() == l1_reader_name(reader),
            "RESUME L1 block belongs to another reader",
        )?;
        match reader {
            ReaderId::GfrA => {
                self.authority.deliver_anvil(block.verified_block())?;
            }
            _ => self
                .followers
                .get_mut(&reader)
                .ok_or_else(|| problem("reader has no public GFR"))?
                .receive_l1(block, &self.authority.inputs)?,
        }
        let ready = self
            .pending_cuts
            .keys()
            .copied()
            .filter(|(owner, position)| *owner == reader && position.block <= block.height())
            .collect::<Vec<_>>();
        for key in ready {
            let cut = self
                .pending_cuts
                .remove(&key)
                .expect("collected pending cut");
            check(
                self.deliver_cut(cut)?,
                "covered RESUME cut remained pending",
            )?;
        }
        Ok(())
    }

    /// Persist the exact bytes for a named subprocess delivery. The caller
    /// passes the block sealed by the Hub's sole gateway, never a latest-head
    /// query or a result from another reader.
    pub fn archive_l1_delivery(
        &mut self,
        gateway_reader: &str,
        block: &FinalizedBlock,
        command_ids: [u64; 2],
    ) -> PortResult<FileRef> {
        check(
            block.reader() == gateway_reader && command_ids[0] < command_ids[1],
            "RESUME L1 subprocess delivery is not bound to its named gateway read",
        )?;
        self.artifacts.save(&json!({
            "gateway_reader": block.reader(), "height": block.height(),
            "deliver_command": command_ids[0], "read_command": command_ids[1],
            "verified_block": block.verified_block(),
        }))
    }

    pub fn deliver_ordering(
        &mut self,
        reader: ReaderId,
        block: OrderingBlock,
        tick_us: u64,
    ) -> PortResult<()> {
        match reader {
            ReaderId::GfrA => self.authority.deliver_resume_ordering(block, tick_us),
            _ => self
                .followers
                .get_mut(&reader)
                .ok_or_else(|| problem("reader has no public GFR"))?
                .receive_espresso(block, tick_us),
        }
    }

    /// The artifact must be present in this attempt and bound to the cut ref.
    /// When L1 visibility lags the cut, keep it pending without changing G.
    pub fn deliver_cut(&mut self, cut: HistoricalCut) -> PortResult<bool> {
        let key = (cut.reader, cut.pair.resume_recorded);
        if let Some(previous) = self.pending_cuts.get(&key) {
            check(
                previous.cut_ref == cut.cut_ref
                    && previous.pair == cut.pair
                    && previous.basis == cut.basis
                    && previous.cut == cut.cut,
                "conflicting pending RESUME cut",
            )?;
        }
        if let Some(previous) = self.cut_refs.get(&key) {
            check(
                *previous == cut.cut_ref,
                "conflicting durable RESUME cut reference",
            )?;
        }
        let bytes = reference_bytes(&self.artifacts.root, &cut.cut_ref)?;
        let receipt: Value = serde_json::from_slice(&reference_bytes(
            &self.artifacts.root,
            &cut.pair.receipt_ref,
        )?)?;
        let attached = if cut.reader == ReaderId::GfrA {
            self.authority.attach_resume_cut(&cut, bytes, &receipt)?
        } else {
            self.followers
                .get_mut(&cut.reader)
                .ok_or_else(|| problem("cut recipient has no public GFR"))?
                .attach_resume_cut(cut.reader, &cut, bytes, &receipt, &self.authority.inputs)?
        };
        if attached {
            self.cut_refs.insert(key, cut.cut_ref);
            self.pending_cuts.remove(&key);
        } else {
            self.pending_cuts.insert(key, cut);
        }
        Ok(attached)
    }

    /// Steps one durable public position at a time. The Hub may schedule
    /// another step after releasing this commit to its consumers.
    pub fn advance(&mut self, reader: ReaderId) -> PortResult<ReplayProgress> {
        let (commit, status) = if reader == ReaderId::GfrA {
            let (commit, status) = self.advance_authority()?;
            (commit.map(|(commit, _, _)| commit), status)
        } else {
            let follower = self
                .followers
                .get_mut(&reader)
                .ok_or_else(|| problem("reader has no public GFR"))?;
            let (status, next) = follower.plan_resume_position(&self.authority)?;
            let commit = if let Some(next) = next {
                let state = next.public_state();
                let delivery = RecordDelivery::from_replay(&next, follower.state().records.len())?;
                let commit = self.artifacts.commit(
                    reader,
                    follower.state(),
                    state,
                    &delivery,
                    &self.cut_refs,
                )?;
                follower.commit_resume_position(next);
                Some(commit)
            } else {
                None
            };
            (commit, status)
        };
        let wait = match status {
            ReplayStatus::Wait {
                next_position,
                missing,
            } => Some(Wait {
                reader,
                l1_position: next_position.as_ref().and_then(|p| match p.index {
                    ReplayIndex::L1(position) => Some(position),
                    _ => None,
                }),
                next_gfr_position: next_position,
                missing: missing.iter().map(|reason| format!("{reason:?}")).collect(),
            }),
            _ => None,
        };
        Ok(ReplayProgress { commit, wait })
    }

    /// Manager observes exactly the same position as the downstream G commit.
    pub(crate) fn advance_authority(
        &mut self,
    ) -> PortResult<(Option<(GCommit, u64, RecordDelivery)>, ReplayStatus)> {
        let (status, next) = self.authority.plan_resume_position()?;
        let Some(next) = next else {
            return Ok((None, status));
        };
        let previous = self.authority.replay.public_state();
        let sequence = previous.records.len();
        let delivery = RecordDelivery::from_replay(&next, sequence)?;
        let commit = self.artifacts.commit(
            ReaderId::GfrA,
            previous,
            next.public_state(),
            &delivery,
            &self.cut_refs,
        )?;
        self.authority.commit_resume_position(next, &delivery)?;
        Ok((Some((commit, sequence as u64, delivery)), status))
    }
}

struct Artifacts {
    root: PathBuf,
    bytes: u64,
    limit: u64,
}

impl Artifacts {
    fn new(root: PathBuf, limit: u64) -> PortResult<Self> {
        fs::create_dir(root.join("gfr-evidence"))?;
        Ok(Self {
            root,
            bytes: 0,
            limit,
        })
    }

    fn save(&mut self, value: &Value) -> PortResult<FileRef> {
        self.save_bytes(&serde_json::to_vec(value)?, "json")
    }

    fn save_bytes(&mut self, bytes: &[u8], extension: &str) -> PortResult<FileRef> {
        let sha256 = poc_types::hex(&Sha256::digest(bytes));
        let path = format!("gfr-evidence/{sha256}.{extension}");
        let file = self.root.join(&path);
        if file.exists() {
            check(fs::read(file)? == bytes, "RESUME evidence hash conflict")?;
        } else {
            let total = self
                .bytes
                .checked_add(bytes.len() as u64)
                .ok_or_else(|| problem("RESUME evidence byte overflow"))?;
            check(total <= self.limit, "RESUME evidence byte limit")?;
            durable_file(&file, &bytes)?;
            self.bytes = total;
        }
        Ok(FileRef { path, sha256 })
    }

    fn commit(
        &mut self,
        reader: ReaderId,
        before: &PublicReplayState,
        after: &PublicReplayState,
        delivery: &RecordDelivery,
        cuts: &BTreeMap<(ReaderId, super::api::L1Position), FileRef>,
    ) -> PortResult<GCommit> {
        let record = delivery.record();
        let cid = match &after.tail {
            Tail::Next(descriptor) => Some(descriptor.cid),
            _ => None,
        };
        let change = if let Some((position, digest)) =
            record.effects.iter().find_map(|effect| match effect {
                ReplayEffect::Reset {
                    resume_position,
                    cut_digest,
                    ..
                } => Some((*resume_position, *cut_digest)),
                _ => None,
            }) {
            check(
                after
                    .resumes
                    .get(&position)
                    .is_some_and(|cut| cut.digest == digest),
                "committed RESUME has no matching cut",
            )?;
            let cut_ref = cuts
                .get(&(reader, position))
                .ok_or_else(|| problem("no durable cut for committed G"))?
                .clone();
            GChange::Replace {
                resume_position: position,
                old_prefix_ref: self.prefix(before)?,
                new_prefix_ref: self.prefix(after)?,
                cut_ref,
            }
        } else if after.entries.len() > before.entries.len() {
            check(
                after.entries.starts_with(&before.entries),
                "ordinary G append changed the selected prefix",
            )?;
            let rows = &after.entries[before.entries.len()..];
            let first_height = rows[0].block.state.metadata.height;
            let last_height = rows
                .last()
                .expect("nonempty append")
                .block
                .state
                .metadata
                .height;
            GChange::Append {
                first_height,
                last_height,
                rows_ref: self.save(&json!({
                    "rows": rows.iter().map(row).collect::<PortResult<Vec<_>>>()?,
                }))?,
            }
        } else {
            check(
                after.entries.len() == before.entries.len(),
                "ordinary G position truncated the prefix",
            )?;
            GChange::Lifecycle
        };
        let position = poc_types::hex(&checked(encode_position(&record.position))?);
        let input = match &record.input_ref {
            InputRef::L1(control) => json!({
                "kind": "l1", "position": control.position, "control_kind": control.kind,
                "control_seq": control.control_seq, "source_bytes": control.source_bytes,
            }),
            InputRef::Expire(height) => json!({"kind": "expire", "height": height}),
            InputRef::SessionEnd(session) => json!({"kind": "session_end", "session": session}),
            InputRef::Espresso(q) => json!({"kind": "espresso", "q": q}),
        };
        let effects = record.effects.iter().map(|effect| match effect {
            ReplayEffect::Append { first, last, source } => json!({
                "kind": "append", "first_height": first, "last_height": last, "source": chain_source(source),
            }),
            ReplayEffect::Reset { resume_position, target_height, cut_digest } => json!({
                "kind": "reset", "resume_position": resume_position,
                "target_height": target_height, "cut_digest": cut_digest,
            }),
            ReplayEffect::Duty { before, after } => json!({
                "kind": "duty", "before": duty(before), "after": duty(after),
            }),
        }).collect::<Vec<_>>();
        let replay_ref = self.save(&json!({
            "reader": reader, "position": position, "branch_before": before.branch, "branch_after": after.branch,
            "cid": cid, "record_id": delivery.id(), "event_ids": delivery.event_ids(),
            "input": input, "effects": effects, "events": record.events,
        }))?;
        Ok(GCommit {
            reader,
            previous: before.pc.clone(),
            position: record.position.clone(),
            before_branch: before.branch,
            after_branch: after.branch,
            cid,
            change,
            replay_ref,
        })
    }

    fn prefix(&mut self, state: &PublicReplayState) -> PortResult<FileRef> {
        self.save(&json!({
            "branch": state.branch,
            "genesis": state.genesis,
            "rows": state.entries.iter().map(row).collect::<PortResult<Vec<_>>>()?,
        }))
    }
}

fn row(entry: &ChainEntry) -> PortResult<Value> {
    Ok(json!({
        "position": poc_types::hex(&checked(encode_position(&entry.position))?),
        "source": chain_source(&entry.source), "physical_digest": entry.block.physical_digest,
        "virtual_block": entry.block.virtual_block, "native_block": entry.block.native_block,
        "native_hash": entry.block.native_hash, "state": entry.block.state,
    }))
}

fn chain_source(source: &GlobalSource) -> Value {
    match source {
        GlobalSource::Regional(key) => json!({"kind": "regional", "key": key}),
        GlobalSource::Derived {
            resume_position,
            height,
        } => json!({"kind": "derived", "position": resume_position, "height": height}),
    }
}

fn duty(tail: &Tail) -> Value {
    match tail {
        Tail::Next(descriptor) => json!({"kind": "next", "descriptor": descriptor}),
        Tail::Pending(boundary) => json!({"kind": "pending", "boundary": boundary}),
        Tail::Halt { boundary, anchor } => {
            json!({"kind": "halt", "boundary": boundary, "anchor": anchor})
        }
    }
}

/// The accepted upstream port and the one L1 driver owned by the native Hub.
/// RS03/04 attach above the same deliveries once their interfaces are accepted.
pub(in crate::m1_smoke) struct UpstreamRun {
    pub input: BoundInput,
    pub package: PathBuf,
    pub manifest: NativeManifest,
    pub inputs: PublicInputs,
    delivery_probe: bool,
    formal: bool,
}

impl UpstreamRun {
    pub fn load(
        input: BoundInput,
        root: &Path,
        probe: bool,
        delivery_probe: bool,
    ) -> PortResult<Self> {
        let invocation = std::env::var_os("RESUME_SUITE_INVOCATION")
            .ok_or_else(|| problem("missing RESUME_SUITE_INVOCATION"))?;
        let package = root.canonicalize()?;
        let manifest = NativeManifest::load(&package, Path::new(&invocation), &input, true)?;
        let inputs = native_inputs(&input, &package, &manifest)?;
        let formal = !probe && !delivery_probe;
        Ok(Self { input, package, manifest, inputs, delivery_probe: delivery_probe || formal, formal })
    }

    pub fn start(self, root: &Path) -> PortResult<(Public, UpstreamRuntime)> {
        use super::config::{FaultOperation, ServiceRole, Trigger};
        use crate::m1_smoke::force_suite::config::{ClockAndLinks, decode_sha};
        let clock: ClockAndLinks = serde_json::from_slice(&reference_bytes(
            &self.package,
            &self.input.profile.materials.clock_and_links,
        )?)?;
        let cutoff = if self.formal { self.input.scenario.end.hard_end_us } else { self
            .input
            .scenario
            .fault_batches
            .iter()
            .try_fold(0, |last, batch| {
                check(
                    batch.operations.iter().all(|op| {
                        matches!(
                            op,
                            FaultOperation::Espresso { .. }
                                | FaultOperation::Service {
                                    role: ServiceRole::Publisher,
                                    ..
                                }
                        ) || self.delivery_probe
                            && matches!(
                                op,
                                FaultOperation::Service {
                                    role: ServiceRole::Batcher
                                        | ServiceRole::Certifier
                                        | ServiceRole::DaWrite,
                                    ..
                                }
                            )
                    }),
                    "fault operation is outside this RESUME probe's connected service lanes",
                )?;
                let last_tick = match batch.trigger {
                    Trigger::Tick { tick_us } => tick_us,
                    Trigger::PublisherBeforeSubmit {
                        deadline_tick_us, ..
                    } => deadline_tick_us,
                };
                Ok::<_, Box<dyn std::error::Error>>(last.max(last_tick))
            })?
            .checked_add(1_000_000)
            .ok_or_else(|| problem("upstream probe endpoint overflow"))? };
        check(
            cutoff > 10_000_000 && cutoff <= self.input.scenario.end.hard_end_us,
            "upstream probe endpoint outside scenario",
        )?;
        let run_id = decode_sha(&self.input.scenario.run_id)?;
        let capacity = if self.input.profile.sequence_window_blocks == 64 {
            LogCapacity::LONG
        } else {
            LogCapacity::STANDARD
        };
        let public = Public::new_resume(
            root,
            self.inputs,
            run_id,
            self.input.profile.session_end_grace_us,
            self.input.profile.expire_us,
            capacity,
        )?;
        let attempt = root
            .parent()
            .ok_or_else(|| problem("missing RESUME attempt root"))?;
        let mut upstream_config = public.resume_upstream_config(
            self.input.scenario.run_id.clone(),
            clock.publisher_link_us,
        );
        if let Some(delay) = self.manifest.resume_backlog_delay_us {
            upstream_config.resume_backlog_delay_us = delay;
        }
        let upstream = super::upstream::Upstream::create(attempt, upstream_config)?;
        let mut l1 = crate::m1_smoke::l1::SuiteL1::start_resume(
            root,
            &public.inputs,
            &self.manifest.runtime_tools,
        )?;
        let delivery = self
            .delivery_probe
            .then(|| {
                BatchRelay::open(
                    attempt,
                    &public,
                    &mut l1,
                    self.input.profile.sequence_window_blocks,
                )
            })
            .transpose()?;
        Ok((
            public,
            UpstreamRuntime {
                upstream,
                l1,
                delivery,
                batcher_driver: self
                    .manifest
                    .runtime_tools
                    .get("RESUME_SUITE_BATCHER_DRIVER")
                    .cloned(),
                delivery_probe: self.delivery_probe,
                formal: self.formal,
                genesis_ref: self.manifest.genesis,
                committee_artifact: self.manifest.runtime_tools.get("RESUME_SUITE_AUTHORITY_ARTIFACT").cloned(),
                publisher_l1: crate::m1_smoke::l1::Reader::resume_suite(),
                evidence: Artifacts::new(
                    attempt.to_owned(),
                    self.input.profile.limits.max_evidence_bytes,
                )?,
                facts: BTreeMap::new(),
                enqueued_through: BTreeMap::new(),
                cutoff,
                input: self.input,
                clock,
                run_id,
                stopped: false,
            },
        ))
    }
}

pub(in crate::m1_smoke) struct UpstreamRuntime {
    upstream: super::upstream::Upstream,
    pub l1: crate::m1_smoke::l1::SuiteL1,
    pub publisher_l1: crate::m1_smoke::l1::Reader,
    pub delivery: Option<BatchRelay>,
    pub batcher_driver: Option<PathBuf>,
    pub delivery_probe: bool,
    pub formal: bool,
    pub genesis_ref: FileRef,
    pub committee_artifact: Option<PathBuf>,
    evidence: Artifacts,
    pub facts: BTreeMap<u64, u64>,
    pub enqueued_through: BTreeMap<super::api::Cid, u64>,
    pub cutoff: u64,
    pub input: BoundInput,
    pub clock: crate::m1_smoke::force_suite::config::ClockAndLinks,
    pub run_id: crate::Id,
    pub stopped: bool,
}

impl UpstreamRuntime {
    pub fn bytes(&mut self, bytes: &[u8]) -> PortResult<FileRef> {
        self.evidence.save_bytes(bytes, "bin")
    }

    pub fn step(
        &mut self,
        authority: &Public,
        delivery: super::api::Delivery,
        input: super::api::UpstreamInput,
    ) -> PortResult<Vec<super::api::UpstreamOutput>> {
        Ok(self.step_routed(authority, delivery, input, None)?.outputs)
    }

    pub fn step_with_ordering_gate(
        &mut self,
        authority: &Public,
        delivery: super::api::Delivery,
        input: super::api::UpstreamInput,
        mut gate: impl FnMut(super::upstream::OrderingCandidate) -> PortResult<super::upstream::OrderingDecision>,
    ) -> PortResult<super::upstream::OrderingStep> {
        self.step_routed(authority, delivery, input, Some(&mut gate))
    }

    fn step_routed(
        &mut self,
        authority: &Public,
        delivery: super::api::Delivery,
        input: super::api::UpstreamInput,
        gate: Option<&mut dyn FnMut(super::upstream::OrderingCandidate) -> PortResult<super::upstream::OrderingDecision>>,
    ) -> PortResult<super::upstream::OrderingStep> {
        use super::api::{UpstreamInput, UpstreamPort};
        let refs = match &input {
            UpstreamInput::Regional(result) => vec![
                result.final_ref.clone(),
                result.body_ref.clone(),
                result.ancestry_ref.clone(),
                result.ack_ref.clone(),
            ],
            _ => Vec::new(),
        };
        let bytes = RegionalBytes {
            root: &self.evidence.root,
            refs,
        };
        authority.resume_bridge(&self.publisher_l1, |inputs, stops| {
            let mut port = self.upstream.port(&bytes, inputs, stops);
            if let Some(gate) = gate {
                port.step_with_ordering_gate(delivery, input, gate)
            } else {
                Ok(super::upstream::OrderingStep { outputs:port.step(delivery,input)?,finalized:Vec::new() })
            }
        })
    }
}

struct RegionalBytes<'a> {
    root: &'a Path,
    refs: Vec<FileRef>,
}

impl super::api::DeliveredBytes for RegionalBytes<'_> {
    fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
        check(
            self.refs.contains(reference),
            "material was not delivered to the Publisher",
        )?;
        reference_bytes(self.root, reference)
    }
}

use super::{
    api::{Delivery, DownstreamOutput, L1Enqueue, L1EnqueueReceipt, L1Lane},
    downstream::{ArtifactStore, BatchingConfig, DownstreamConfig,
        live::{BatchFeedback, BatchService, BatcherProcess, LiveDelivery, RegionalProvenance}},
};
use batch_services::transaction::LegacyTerms;

pub(in crate::m1_smoke) const DELIVERY_READERS: [ReaderId; 6] = [
    ReaderId::DA, ReaderId::DB, ReaderId::Signer0, ReaderId::Signer1, ReaderId::Signer2, ReaderId::Certifier,
];

pub(in crate::m1_smoke) struct BatchRelay {
    pub live: LiveDelivery,
    pub certifier_gfr: DeliveryPublicReader,
    pub artifacts: ArtifactStore,
    source_bound: BTreeMap<super::api::ResultKey, RegionalProvenance>,
    pending_tx: Option<(super::api::Hash32, u64)>,
}

impl BatchRelay {
    pub fn open(root: &Path, public: &Public, l1: &mut crate::m1_smoke::l1::SuiteL1, n: u64) -> PortResult<Self> {
        let genesis = l1.deliver("d-a", 0)?;
        let hash = batch_services::crypto::decode_fixed(genesis.raw_block()["hash"].as_str()
            .ok_or_else(|| problem("missing Anvil genesis hash"))?, "Anvil genesis hash")?;
        let artifacts = ArtifactStore::new(root.to_owned());
        let readers = DELIVERY_READERS.into_iter().map(|role| (role, l1_reader_name(role).to_owned())).collect();
        let mut keys = l1.delivery_keys()?;
        keys.service.source_fixture = BatchingConfig::SOURCE.to_owned();
        let live = LiveDelivery::configure(DownstreamConfig {
            artifacts: artifacts.clone(), driver: l1.config.clone(),
            l1_genesis: super::api::Hash32::new(hash), config: public.inputs.config.clone(),
            genesis: public.inputs.genesis.clone(), dep: public.inputs.dep.clone(),
            sequence_window_blocks: n, readers,
            batching: Some(BatchingConfig {
                service: keys.service, batcher_reader: BATCHER_L1_READER.into(),
                certifier_reader: l1_reader_name(ReaderId::Certifier).into(), batcher_g: ReaderId::GfrA,
                certifier_g: ReaderId::Certifier, submitter_key: keys.submitter, certifier_key: keys.certifier,
                da_key: keys.da, initial_terms: Self::terms(1),
            }),
        })?;
        let certifier_gfr = DeliveryPublicReader::for_resume(l1_reader_name(ReaderId::Certifier),
            &public.replay, public.ordering_capacity())?;
        Ok(Self { live, artifacts, certifier_gfr, source_bound: BTreeMap::new(), pending_tx: None })
    }

    fn terms(nonce: u64) -> LegacyTerms {
        LegacyTerms { nonce, gas_price: 1_000_000_000, gas_limit: 2_000_000 }
    }

    pub fn enable_batcher(&mut self, at: Delivery, program: PathBuf) -> PortResult<FileRef> {
        self.live.start_batcher(at, BatcherProcess { program, submitter_key: [1; 32] })
    }

    pub fn note_result(&mut self, key: super::api::ResultKey, ancestry_ref: FileRef) {
        self.source_bound.entry(key).or_insert_with(|| RegionalProvenance {
            key, source_ref: ancestry_ref.clone(), physical_ancestry_ref: ancestry_ref,
        });
    }

    pub fn note_publication(&mut self, key: super::api::ResultKey, source_ref: FileRef) -> PortResult<()> {
        self.source_bound.get_mut(&key).ok_or_else(|| problem("complete result has no retained native source"))?
            .source_ref = source_ref;
        Ok(())
    }

    pub fn commit(&mut self, at: Delivery, reader: ReaderId, before: &PublicReplayState, after: &PublicReplayState,
        delivery: &RecordDelivery, coverage: super::api::L1Position,
    ) -> PortResult<super::downstream::live::GStep> {
        let regional = delivery.record().effects.iter().filter_map(|effect| match effect {
            ReplayEffect::Append { source: GlobalSource::Regional(key), .. } => Some(key),
            _ => None,
        }).map(|key| self.source_bound.get(key).cloned().ok_or_else(|| problem("native append has no retained source")))
            .collect::<PortResult<Vec<_>>>()?;
        self.live.committed_record(at, reader, before, after, delivery, coverage, &regional)
    }

    pub fn cursor(&mut self, at: Delivery, l1: &mut crate::m1_smoke::l1::SuiteL1,
        role: BatchService, height: u64,
    ) -> PortResult<Vec<DownstreamOutput>> {
        let name = match role { BatchService::Batcher => BATCHER_L1_READER,
            BatchService::Certifier => l1_reader_name(ReaderId::Certifier) };
        self.live.cursor(at, role, l1.cursor(name, height)?)
    }

    pub fn poll(&mut self, at: Delivery, l1: &mut crate::m1_smoke::l1::SuiteL1) -> PortResult<Vec<DownstreamOutput>> {
        let terms = l1.lane_available(L1Lane::Batch).then(|| Self::terms(l1.next_nonce));
        let mut outcome = self.live.poll(at, terms)?;
        l1.batch_reservation(outcome.reserved_terms)?;
        for item in &outcome.outputs {
            if let DownstreamOutput::Evidence(reference) = item && reference.path.starts_with("rs03/batch-terminal/") {
                let row: Value = serde_json::from_slice(&reference_bytes(self.artifacts.root(), reference)?)?;
                let hash: Option<super::api::Hash32> = serde_json::from_value(row["tx_hash"].clone())?;
                check(hash == self.pending_tx.map(|(hash, _)| hash), "batch terminal differs from released transaction")?;
                self.pending_tx = None;
            }
        }
        if let Some(tx) = outcome.intent.take() { outcome.outputs.push(DownstreamOutput::Batch(tx)); }
        Ok(outcome.outputs)
    }

    pub fn transmit(&mut self, at: Delivery, l1: &mut crate::m1_smoke::l1::SuiteL1, action: &L1Enqueue, hide_reply: bool)
        -> PortResult<(L1EnqueueReceipt, Vec<DownstreamOutput>)> {
        check(action.lane == L1Lane::Batch && self.pending_tx.is_none_or(|(hash, nonce)|
            hash == action.tx_hash && nonce == action.nonce), "cannot replace an active batch transaction")?;
        let ack = self.artifacts.record("hub-batch-ack", &json!({"delivery":at,"tx_hash":action.tx_hash,
            "raw_ref":action.raw_tx_ref,"request_or_job_ref":action.request_or_job_ref,"nonce":action.nonce}))?;
        reference_bytes(self.artifacts.root(), &ack)?;
        let receipt = l1.enqueue(self.artifacts.root(), at.delivered_tick_us, action.clone(), hide_reply)?;
        self.pending_tx = Some((receipt.tx_hash, action.nonce));
        let outputs = self.live.feedback(at, BatchFeedback::Enqueue(receipt.clone()))?;
        Ok((receipt, outputs))
    }
}

#[cfg(test)]
mod backlog_timing_tests {
    use super::*;

    #[test]
    fn resume_backlog_timing_requires_the_bound_scenario() {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/resume-suite");
        let scenario = corpus.join("cases/E2-B-first.json");
        let input = BoundInput::load(&scenario, &corpus).unwrap();
        let root = std::env::temp_dir().join(format!("rs01-backlog-binding-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        fs::copy(scenario, root.join("scenario.json")).unwrap();
        let path = root.join("invocation.json");
        let mut doc = json!({
            "genesis":{"path":"genesis.bin","sha256":"0".repeat(64)},
            "case_id":input.scenario.case_id,
            "run_id":input.scenario.run_id,
            "scenario":{"path":"scenario.json","sha256":input.scenario_sha256},
        });
        let write = |doc: &Value| fs::write(&path, serde_json::to_vec(doc).unwrap()).unwrap();
        write(&doc);
        assert_eq!(NativeManifest::load(&root, &path, &input, false).unwrap().resume_backlog_delay_us, None);
        doc["resume_backlog_delay_us"] = json!(152_000);
        write(&doc);
        assert_eq!(NativeManifest::load(&root, &path, &input, false).unwrap().resume_backlog_delay_us, Some(152_000));
        doc["case_id"] = json!("E2");
        write(&doc);
        assert!(NativeManifest::load(&root, &path, &input, false).is_err());
        doc["case_id"] = json!(input.scenario.case_id);
        doc["scenario"]["sha256"] = json!("0".repeat(64));
        write(&doc);
        assert!(NativeManifest::load(&root, &path, &input, false).is_err());
        doc["scenario"]["sha256"] = json!(input.scenario_sha256);
        doc["resume_backlog_delay_us"] = json!(-1);
        write(&doc);
        assert!(NativeManifest::load(&root, &path, &input, false).is_err());
    }
}
