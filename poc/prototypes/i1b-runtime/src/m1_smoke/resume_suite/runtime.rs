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
        let manifest: ManifestDocument = serde_json::from_slice(&fs::read(path)?)?;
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
    let receipt = json!({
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
        check(
            probe || delivery_probe,
            "RESUME full pipeline awaits unified governance-to-Hub registration",
        )?;
        Ok(Self {
            input,
            package,
            manifest,
            inputs,
            delivery_probe,
        })
    }

    pub fn start(self, root: &Path) -> PortResult<(Public, UpstreamRuntime)> {
        use super::config::{FaultOperation, ServiceRole, Trigger};
        use crate::m1_smoke::force_suite::config::{ClockAndLinks, decode_sha};
        let clock: ClockAndLinks = serde_json::from_slice(&reference_bytes(
            &self.package,
            &self.input.profile.materials.clock_and_links,
        )?)?;
        let cutoff = self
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
            .ok_or_else(|| problem("upstream probe endpoint overflow"))?;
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
        let upstream = super::upstream::Upstream::create(
            attempt,
            public.resume_upstream_config(
                self.input.scenario.run_id.clone(),
                clock.publisher_link_us,
            ),
        )?;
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
            self.upstream
                .port(&bytes, inputs, stops)
                .step(delivery, input)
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
    api::{
        Delivery, DeliveryInput, DerivationInput, DownstreamOutput, DownstreamPort, L1Enqueue,
        L1Lane, TxIntent,
    },
    downstream::{
        ArtifactStore, BatchingConfig, Downstream, DownstreamConfig, GReplay, GRow, RowAcceptance,
    },
};
use batch_services::{accepted_view::ReadError, transaction::LegacyTerms};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

pub(in crate::m1_smoke) const DELIVERY_READERS: [ReaderId; 6] = [
    ReaderId::DA,
    ReaderId::DB,
    ReaderId::Signer0,
    ReaderId::Signer1,
    ReaderId::Signer2,
    ReaderId::Certifier,
];

/// Each consumer gets only references issued in its owned event lane.
struct ScopedArtifacts {
    root: PathBuf,
    released: RefCell<BTreeSet<(String, String)>>,
}

impl ScopedArtifacts {
    fn create(root: &Path) -> Rc<Self> {
        Rc::new(Self {
            root: root.to_owned(),
            released: RefCell::new(BTreeSet::new()),
        })
    }
    fn release(&self, reference: &FileRef) {
        self.released
            .borrow_mut()
            .insert((reference.path.clone(), reference.sha256.clone()));
    }
}

impl super::api::DeliveredBytes for ScopedArtifacts {
    fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
        check(
            self.released
                .borrow()
                .contains(&(reference.path.clone(), reference.sha256.clone())),
            "material was not delivered to this downstream lane",
        )?;
        reference_bytes(&self.root, reference)
    }
}

pub(in crate::m1_smoke) struct BatchRelay {
    service: Downstream,
    artifacts: ArtifactStore,
    service_scope: Rc<ScopedArtifacts>,
    reader_scopes: BTreeMap<ReaderId, Rc<ScopedArtifacts>>,
    g_rows: BTreeMap<ReaderId, Vec<GRow>>,
    source_bound: BTreeMap<super::api::ResultKey, (FileRef, FileRef)>,
    pending_transmission: Option<super::api::Hash32>,
    pub certifier_gfr: DeliveryPublicReader,
    pub da: Vec<(ReaderId, super::api::Hash32, FileRef)>,
}

impl BatchRelay {
    pub fn open(
        root: &Path,
        public: &Public,
        l1: &mut crate::m1_smoke::l1::SuiteL1,
        n: u64,
    ) -> PortResult<Self> {
        let genesis = l1.deliver("d-a", 0)?;
        let genesis_hash = batch_services::crypto::decode_fixed(
            genesis.raw_block()["hash"]
                .as_str()
                .ok_or_else(|| problem("missing Anvil genesis hash"))?,
            "Anvil genesis hash",
        )?;
        let artifacts = ArtifactStore::new(root.to_owned());
        let names = DELIVERY_READERS
            .into_iter()
            .map(|role| (role, l1_reader_name(role).to_owned()))
            .collect();
        let mut keys = l1.delivery_keys()?;
        keys.service.source_fixture = BatchingConfig::SOURCE.to_owned();
        let mut service = Downstream::open(DownstreamConfig {
            artifacts: artifacts.clone(),
            driver: l1.config.clone(),
            l1_genesis: super::api::Hash32::new(genesis_hash),
            config: public.inputs.config.clone(),
            genesis: public.inputs.genesis.clone(),
            dep: public.inputs.dep.clone(),
            sequence_window_blocks: n,
            readers: names,
            batching: Some(BatchingConfig {
                service: keys.service,
                batcher_reader: BATCHER_L1_READER.to_owned(),
                certifier_reader: l1_reader_name(ReaderId::Certifier).to_owned(),
                batcher_g: ReaderId::GfrA,
                certifier_g: ReaderId::Certifier,
                submitter_key: keys.submitter,
                certifier_key: keys.certifier,
                da_key: keys.da,
                initial_terms: Self::terms(1),
            }),
        })?;
        let service_scope = ScopedArtifacts::create(root);
        service.bind_service_bytes(service_scope.clone());
        let reader_scopes = DELIVERY_READERS
            .into_iter()
            .map(|role| {
                let scope = ScopedArtifacts::create(root);
                service.bind_reader_bytes(role, scope.clone())?;
                Ok((role, scope))
            })
            .collect::<PortResult<_>>()?;
        let certifier_gfr = DeliveryPublicReader::for_resume(
            l1_reader_name(ReaderId::Certifier),
            &public.replay,
            public.ordering_capacity(),
        )?;
        Ok(Self {
            service,
            artifacts,
            service_scope,
            reader_scopes,
            g_rows: BTreeMap::new(),
            source_bound: BTreeMap::new(),
            pending_transmission: None,
            certifier_gfr,
            da: Vec::new(),
        })
    }

    fn terms(nonce: u64) -> LegacyTerms {
        LegacyTerms {
            nonce,
            gas_price: 1_000_000_000,
            gas_limit: 2_000_000,
        }
    }

    pub fn enable_batcher(&mut self, at: Delivery, path: PathBuf) -> PortResult<FileRef> {
        self.service.enable_batcher_process(at, path, [1; 32])
    }

    pub fn note_result(&mut self, key: super::api::ResultKey, ancestry_ref: FileRef) {
        self.source_bound
            .entry(key)
            .or_insert_with(|| (ancestry_ref.clone(), ancestry_ref));
    }

    pub fn note_publication(
        &mut self,
        key: super::api::ResultKey,
        source_ref: FileRef,
    ) -> PortResult<()> {
        self.source_bound
            .get_mut(&key)
            .ok_or_else(|| problem("public completeness missing the native ancestry ref"))?
            .0 = source_ref;
        Ok(())
    }

    pub fn l1_read(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        block: FinalizedBlock,
        block_ref: FileRef,
    ) -> PortResult<Vec<DownstreamOutput>> {
        let scope = self
            .reader_scopes
            .get(&reader)
            .ok_or_else(|| problem("unknown derivation reader"))?
            .clone();
        scope.release(&block_ref);
        let commitments = block
            .accepted()
            .iter()
            .map(|row| row.commitment())
            .collect::<Vec<_>>();
        let mut output = self.service.derive(
            at,
            reader,
            DerivationInput::FinalizedL1 { block, block_ref },
        )?;
        for commitment in commitments {
            match self.service.retrieve_da(at, commitment) {
                Ok(verified) => {
                    let reference = self.artifacts.record(
                        "hub-da-receipt",
                        &json!({"commitment": verified.commitment()}),
                    )?;
                    let dir = self.artifacts.root().join("gfr-evidence");
                    let content = verified.payload();
                    let hash = poc_types::hex(&Sha256::digest(content));
                    let body_ref = FileRef {
                        path: format!("gfr-evidence/{hash}.bin"),
                        sha256: hash.clone(),
                    };
                    let file = dir.join(format!("{hash}.bin"));
                    if file.exists() {
                        check(fs::read(&file)? == content, "DA artifact content conflict")?;
                    } else {
                        durable_file(&file, content)?;
                    }
                    scope.release(&body_ref);
                    // The Hub schedules this payload as its own delivery, with a separate id.
                    output.push(DownstreamOutput::Evidence(reference));
                    // The caller separately dispatches pending DA objects on the reader lane.
                    self.da.push((reader, commitment, body_ref));
                }
                Err(err)
                    if err
                        .downcast_ref::<ReadError>()
                        .is_some_and(|err| matches!(err, ReadError::Wait(_))) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(output)
    }

    pub fn deliver_da(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        commitment: super::api::Hash32,
        body_ref: FileRef,
    ) -> PortResult<Vec<DownstreamOutput>> {
        self.service.derive(
            at,
            reader,
            DerivationInput::DaBody {
                commitment,
                body_ref,
            },
        )
    }

    pub fn fault(
        &mut self,
        at: Delivery,
        input: DeliveryInput,
    ) -> PortResult<Vec<DownstreamOutput>> {
        self.service.delivery(at, input)
    }

    pub fn service_l1(
        &mut self,
        at: Delivery,
        block: FinalizedBlock,
        reference: FileRef,
    ) -> PortResult<Vec<DownstreamOutput>> {
        self.service_scope.release(&reference);
        self.service.delivery(
            at,
            DeliveryInput::FinalizedL1 {
                block,
                block_ref: reference,
            },
        )
    }

    pub fn update_cursor(
        &mut self,
        l1: &mut crate::m1_smoke::l1::SuiteL1,
        reader: &str,
        height: u64,
    ) -> PortResult<()> {
        match l1.cursor(reader, height)? {
            Ok(cursor) => self.service.observe_current_cursor(cursor),
            Err(ReadError::Wait(_)) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn commit(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        prior: &PublicReplayState,
        current: &PublicReplayState,
        delivery: &RecordDelivery,
        coverage: super::api::L1Position,
    ) -> PortResult<Vec<DownstreamOutput>> {
        let old = self.g_rows.entry(reader).or_default();
        let record = delivery.record();
        let common = prior
            .entries
            .iter()
            .zip(&current.entries)
            .take_while(|(old, new)| old.block.native_hash == new.block.native_hash)
            .count();
        check(
            old.len() == prior.entries.len(),
            "downstream G projection lost its previous committed prefix",
        )?;
        let raw_replay_ref = self.artifacts.record(
            "hub-gfr-record",
            &json!({
                "position": record.position, "record_id": delivery.id(), "events":record.events,
                "event_ids":delivery.event_ids(),
            }),
        )?;
        let replay_ref = self.artifacts.record(
            "hub-gfr-coverage",
            &GReplay {
                raw_replay_ref: raw_replay_ref.clone(),
                control_coverage: coverage,
            },
        )?;
        self.service_scope.release(&raw_replay_ref);
        self.service_scope.release(&replay_ref);
        let cut_ref = match &record.input_ref {
            InputRef::L1(control) if control.kind == poc_types::domain::ReplayKind::Resume => {
                let supports = match reader {
                    ReaderId::GfrA => ReaderId::DA,
                    ReaderId::GfrB => ReaderId::DB,
                    ReaderId::Certifier => ReaderId::Certifier,
                    _ => return Err(problem("no committed G lane for this reader")),
                };
                Some((
                    control.position,
                    self.service
                        .historical_cut(supports, control.position)
                        .ok_or_else(|| {
                            problem("missing independently derived cut for this reader")
                        })?
                        .cut_ref
                        .clone(),
                ))
            }
            _ => None,
        };
        let tail = current.entries[common..]
            .iter()
            .map(|entry| {
                let (source_ref, physical_ancestry_ref) = match &entry.source {
                    GlobalSource::Regional(key) => {
                        self.source_bound.get(key).cloned().ok_or_else(|| {
                            problem("G commit does not reference a retained regional proof")
                        })?
                    }
                    GlobalSource::Derived { .. } => {
                        let (_, cut_ref) = cut_ref
                            .as_ref()
                            .ok_or_else(|| problem("derived G requires its cut ref"))?;
                        (cut_ref.clone(), cut_ref.clone())
                    }
                };
                self.service_scope.release(&source_ref);
                self.service_scope.release(&physical_ancestry_ref);
                Ok(GRow::new(
                    entry,
                    RowAcceptance {
                        height: entry.block.state.metadata.height,
                        accept_seq: at.event_id,
                        accepted_us: at.delivered_tick_us,
                        source_ref,
                        physical_ancestry_ref,
                    },
                ))
            })
            .collect::<PortResult<Vec<_>>>()?;
        let change = if let Some((resume_position, cut_ref)) = cut_ref {
            let old_prefix_ref = self.artifacts.record("hub-old-g", old)?;
            let mut new = old[..common].to_vec();
            new.extend_from_slice(&tail);
            let new_prefix_ref = self.artifacts.record("hub-new-g", &new)?;
            for reference in [&old_prefix_ref, &new_prefix_ref, &cut_ref] {
                self.service_scope.release(reference);
            }
            *old = new;
            GChange::Replace {
                resume_position,
                old_prefix_ref,
                new_prefix_ref,
                cut_ref,
            }
        } else if let Some(start) = tail.first() {
            check(
                common == old.len(),
                "ordinary G append changed a committed row",
            )?;
            let rows_ref = self.artifacts.record("hub-g-append", &tail)?;
            self.service_scope.release(&rows_ref);
            let first_height = start.state.metadata.height;
            let last_height = tail.last().expect("nonempty G").state.metadata.height;
            old.extend(tail);
            GChange::Append {
                first_height,
                last_height,
                rows_ref,
            }
        } else {
            GChange::Lifecycle
        };
        let cid = match &current.tail {
            Tail::Next(d) => Some(d.cid),
            _ => None,
        };
        self.service.delivery(
            at,
            DeliveryInput::GCommitted(GCommit {
                reader,
                previous: prior.pc.clone(),
                position: record.position.clone(),
                before_branch: prior.branch,
                after_branch: current.branch,
                cid,
                change,
                replay_ref,
            }),
        )
    }

    pub fn poll(
        &mut self,
        at: Delivery,
        l1: &crate::m1_smoke::l1::SuiteL1,
    ) -> PortResult<Vec<DownstreamOutput>> {
        if self.pending_transmission.is_none() {
            if !l1.lane_available(L1Lane::Batch) {
                return Ok(Vec::new());
            }
            self.service
                .set_transaction_terms(Self::terms(l1.next_nonce))?;
        }
        let output = self.service.delivery(at, DeliveryInput::Poll)?;
        for item in &output {
            if let DownstreamOutput::Evidence(reference) = item
                && reference.path.starts_with("rs03/batch-terminal/")
            {
                let row: Value =
                    serde_json::from_slice(&reference_bytes(self.artifacts.root(), reference)?)?;
                let hash: Option<super::api::Hash32> =
                    serde_json::from_value(row["tx_hash"].clone())?;
                check(
                    hash == self.pending_transmission,
                    "batch terminal evidence differs from the released transaction",
                )?;
                self.pending_transmission = None;
            }
        }
        Ok(output)
    }

    pub fn transmit(
        &mut self,
        at: Delivery,
        l1: &mut crate::m1_smoke::l1::SuiteL1,
        intent: TxIntent,
    ) -> PortResult<Vec<DownstreamOutput>> {
        check(
            intent.lane == L1Lane::Batch
                && self
                    .pending_transmission
                    .is_none_or(|hash| hash == intent.tx_hash),
            "batch relay cannot replace its active L1 transaction",
        )?;
        let ack = self.artifacts.record(
            "hub-batch-ack",
            &json!({
                "delivery":at,"tx_hash":intent.tx_hash,"raw_ref":intent.raw_tx_ref,
                "request_or_job_ref":intent.request_or_job_ref,"nonce":intent.nonce,
            }),
        )?;
        reference_bytes(self.artifacts.root(), &ack)?;
        let action = L1Enqueue {
            lane: intent.lane,
            action_id: intent.action_id,
            raw_tx_ref: intent.raw_tx_ref,
            tx_hash: intent.tx_hash,
            nonce: intent.nonce,
            request_or_job_ref: intent.request_or_job_ref,
            release_seq: at.event_id,
        };
        let receipt = l1.enqueue(self.artifacts.root(), at.delivered_tick_us, action, false)?;
        self.pending_transmission = Some(receipt.tx_hash);
        self.service
            .delivery(at, DeliveryInput::EnqueueReceipt(receipt))
    }
}
