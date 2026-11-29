//! The native public replay host shared by the Hub and the RESUME ports.
use super::{
    PortResult,
    api::{FileRef, GChange, GCommit, HistoricalCut, ReaderId, Wait},
    config::BoundInput,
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

pub(crate) fn native_inputs(input: &BoundInput, root: &Path) -> PortResult<PublicInputs> {
    let root = root.canonicalize()?;
    let refs = &input.profile.materials;
    let read = |reference| reference_bytes(&root, reference);
    let public: PublicMaterial = serde_json::from_slice(&read(&refs.public_config)?)?;
    let inputs = PublicInputs {
        config: public.config,
        genesis: public.genesis,
        registry: RegistryRecord::decode(&read(&refs.registry)?)?,
        dep: DepFixture::decode(&read(&refs.dep)?)?,
        l1: L1Fixture::decode(&read(&refs.l1_headers)?)?,
    };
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
    pub fn open(input: &BoundInput, input_root: &Path, attempt: &Path) -> PortResult<Self> {
        fs::create_dir(attempt)?;
        let attempt = attempt.canonicalize()?;
        let inputs = native_inputs(input, input_root)?;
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
        let bytes = serde_json::to_vec(value)?;
        let sha256 = poc_types::hex(&Sha256::digest(&bytes));
        let path = format!("gfr-evidence/{sha256}.json");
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
