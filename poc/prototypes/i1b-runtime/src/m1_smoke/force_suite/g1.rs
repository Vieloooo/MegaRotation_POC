//! Force suite inputs and faults owned by the existing controlled Hub.

use super::delivery_source::RowAcceptance;
use super::events::Governance;
use super::{
    config::{ClockAndLinks, RunInput, ordering_resources, verified_long_schedule},
    evidence::Evidence,
    probe,
    types::{
        EndCondition, FaultBatch, FaultOperation, FileRef, Freeze, L1Lane, ProbeReply,
        ProbeRequest, ReaderStream, Service, StopCondition, TraceOutcome,
    },
};
use crate::{
    Id,
    m1_smoke::{M1Result, check, checked, l1::SuiteL1, problem, worker::durable_file},
};
use commonware_cryptography::Signer;
use poc_types::domain::{ExecutionAnchor, Hash32, Pid, RegionId, RegistryRecord, ReplayKind};
use poc_viewer_gfr::{
    ChainView, PublicReplayState, ReplayEffect, ReplayRecord, Tail, encode_position,
};
use serde::{Deserialize, Serialize};
use sim_espresso::LogCapacity;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FaultInput {
    pub batch: FaultBatch,
    pub source_data_lines: Vec<u64>,
}

#[derive(Clone, Serialize)]
struct ReaderFault {
    reader: String,
    stream: ReaderStream,
    object_key: String,
    available: bool,
}

#[derive(Clone, Serialize)]
pub(crate) struct Faults {
    reachability: [u8; 3],
    participation: [u8; 3],
    production: [bool; 3],
    publication: [bool; 3],
    readers: Vec<ReaderFault>,
    services: [bool; 7],
    lost_reply: [bool; 2],
}

impl Default for Faults {
    fn default() -> Self {
        Self {
            reachability: [31; 3],
            participation: [31; 3],
            production: [true; 3],
            publication: [true; 3],
            readers: Vec::new(),
            services: [true; 7],
            lost_reply: [false; 2],
        }
    }
}

impl Faults {
    pub fn reachable(&self, pid: Pid) -> bool {
        self.reachability[usize::from(pid.region().get())] & (1 << pid.member().get()) != 0
    }

    pub fn participates(&self, pid: Pid) -> bool {
        self.participation[usize::from(pid.region().get())] & (1 << pid.member().get()) != 0
    }

    pub fn produce(&self, region: RegionId) -> bool {
        self.production[usize::from(region.get())]
    }

    pub fn publish(&self, region: RegionId) -> bool {
        self.publication[usize::from(region.get())] && self.service(Service::Publisher)
    }

    pub fn service(&self, service: Service) -> bool {
        self.services[service_index(service)]
    }

    pub fn reader(&self, reader: &str, stream: ReaderStream, key: &str) -> bool {
        self.readers
            .iter()
            .find(|row| row.reader == reader && row.stream == stream && row.object_key == key)
            .is_none_or(|row| row.available)
    }

    pub fn take_lost_reply(&mut self, lane: L1Lane) -> bool {
        std::mem::take(&mut self.lost_reply[lane_index(lane)])
    }

    fn apply(&mut self, batch: &FaultBatch) {
        for operation in &batch.operations {
            match operation {
                FaultOperation::Reachability { region, mask } => {
                    self.reachability[usize::from(region.get())] = *mask
                }
                FaultOperation::Participation { region, mask } => {
                    self.participation[usize::from(region.get())] = *mask
                }
                FaultOperation::Production { region, enabled } => {
                    self.production[usize::from(region.get())] = *enabled
                }
                FaultOperation::Publication { region, enabled } => {
                    self.publication[usize::from(region.get())] = *enabled
                }
                FaultOperation::ReaderMaterial {
                    reader,
                    stream,
                    object_key,
                    available,
                } => {
                    if let Some(row) = self.readers.iter_mut().find(|row| {
                        row.reader == *reader
                            && row.stream == *stream
                            && row.object_key == *object_key
                    }) {
                        row.available = *available;
                    } else {
                        self.readers.push(ReaderFault {
                            reader: reader.clone(),
                            stream: *stream,
                            object_key: object_key.clone(),
                            available: *available,
                        });
                    }
                }
                FaultOperation::Service { service, available } => {
                    self.services[service_index(*service)] = *available
                }
                FaultOperation::LoseBroadcastReply { lane } => {
                    self.lost_reply[lane_index(*lane)] = true
                }
            }
        }
    }
}

pub(crate) struct Runtime {
    pub run_id: Id,
    pub profile_hash: Id,
    pub clocks: ClockAndLinks,
    pub fault_input: Vec<FaultInput>,
    pub faults: Faults,
    pub l1: SuiteL1,
    pub governance: Governance,
    pub included: BTreeMap<u64, serde_json::Value>,
    pub end: RunEnd,
    pub max_events: u64,
    pub evidence: Evidence,
    pub delivery_inputs: DeliveryInputs,
    pub slow_public: SlowPublic,
    probes: BTreeMap<(u64, RegionId), ProbeRound>,
    probe_responders: Vec<ProbeResponder>,
    fault_steps: BTreeMap<u64, (FaultBatch, u64)>,
}

pub(crate) const SLOW_PUBLIC_READER: &str = "slow-gfr-control";

pub(crate) struct SlowPublic {
    pub reader: crate::m1_smoke::public::DeliveryPublicReader,
    pub advertised_l1: Option<u64>,
    pub delivered_l1: Option<u64>,
    unmatched: [BTreeMap<String, PositionObservation>; 2],
}

struct PositionObservation {
    tick_us: u64,
    raw_ref: FileRef,
    projection: serde_json::Value,
}

impl SlowPublic {
    fn new(genesis: &poc_viewer_gfr::ReplayState, capacity: LogCapacity) -> M1Result<Self> {
        Ok(Self {
            reader: crate::m1_smoke::public::DeliveryPublicReader::with_capacity(
                SLOW_PUBLIC_READER,
                genesis,
                capacity,
            )?,
            advertised_l1: None,
            delivered_l1: None,
            unmatched: std::array::from_fn(|_| BTreeMap::new()),
        })
    }

    /// Compare independent committed views at a full force ReplayPosition.
    /// No observation here is an input to either reader's replay.
    pub fn record_commit(
        &mut self,
        evidence: &mut Evidence,
        slow: bool,
        tick_us: u64,
        state: &PublicReplayState,
    ) -> M1Result<()> {
        let record = state
            .records
            .last()
            .ok_or_else(|| problem("missing independent GFR commit"))?;
        check(
            state.pc.as_ref() == Some(&record.position),
            "independent GFR snapshot is not at its record",
        )?;
        let is_force = record.position.kind == ReplayKind::Force;
        if !slow && !is_force {
            return Ok(());
        }
        let reader = if slow {
            SLOW_PUBLIC_READER
        } else {
            DELIVERY_READERS[0]
        };
        let gpos = poc_types::hex(&encode_position(&record.position)?);
        let projection = replay_projection(state, record, is_force)?;
        let event = evidence.record(
            tick_us,
            reader,
            "hub",
            "IndependentGfrCommitted",
            &serde_json::json!({
            "reader":reader,"gpos":gpos,"projection":projection}),
            TraceOutcome::Committed,
        )?;
        if !is_force {
            return Ok(());
        }

        let side = if slow { 1 } else { 0 };
        let observed = PositionObservation {
            tick_us,
            raw_ref: event.raw_ref,
            projection,
        };
        let Some(peer) = self.unmatched[1 - side].remove(&gpos) else {
            check(
                self.unmatched[side].insert(gpos, observed).is_none(),
                "independent Force position was applied twice",
            )?;
            return Ok(());
        };
        let (healthy, delayed) = if slow {
            (peer, observed)
        } else {
            (observed, peer)
        };
        let equal = healthy.projection == delayed.projection;
        evidence.record(tick_us,"gfr-observer","hub","SamePositionGfrComparison",&serde_json::json!({
            "position":record.position,"gpos":gpos,"equal":equal,
            "healthy":{"reader":DELIVERY_READERS[0],"committed_us":healthy.tick_us,"raw_ref":healthy.raw_ref},
            "slow":{"reader":SLOW_PUBLIC_READER,"committed_us":delayed.tick_us,"raw_ref":delayed.raw_ref},
        }), if equal {TraceOutcome::Committed} else {TraceOutcome::Reject})?;
        Ok(())
    }
}

fn replay_projection(
    state: &PublicReplayState,
    record: &ReplayRecord,
    include_prefix: bool,
) -> M1Result<serde_json::Value> {
    let tail = match &state.tail {
        Tail::Next(descriptor) => serde_json::json!({"next":descriptor}),
        Tail::Pending(boundary) => serde_json::json!({"pending":boundary}),
        Tail::Halt { boundary, anchor } => serde_json::json!({"halt":boundary,"anchor":anchor}),
    };
    let head = state.entries.last().map_or_else(
        || {
            serde_json::json!({"height":state.genesis.anchor.block.height,
        "native_hash":state.genesis.native_hash,"post_root":state.config.genesis_state_root})
        },
        |row| {
            serde_json::json!({"height":row.block.virtual_block.metadata.height,
            "native_hash":row.block.native_hash,"post_root":row.block.native_block.post_state_root})
        },
    );
    let mut result = serde_json::json!({"pc":record.position,"tail":tail,"branch":state.branch,"l1_floor":state.l1_floor,
        "head":head,"events":record.events});
    if include_prefix {
        let policies=state.policies.iter().map(|(branch,active)|serde_json::json!({"branch":branch,
            "mask_and_order":active.policy.mask_and_order(),"signed_floor":active.policy.signed_floor,
            "force":active.force,"control_seq":active.control_seq,"floor":active.floor})).collect::<Vec<_>>();
        let plan_bases=state.plan_bases.iter().map(|(cid,basis)|serde_json::json!({"cid":cid,"basis":poc_types::hex(&basis.encode())})).collect::<Vec<_>>();
        let rows=state.entries.iter().map(|row|serde_json::json!({"height":row.block.virtual_block.metadata.height,
            "position":row.position,"native_hash":row.block.native_hash,"post_root":row.block.native_block.post_state_root,
            "parent":row.block.native_block.parent,"physical_digest":row.block.physical_digest})).collect::<Vec<_>>();
        result["history"] = serde_json::json!({"policies":policies,"plan_bases":plan_bases});
        result["g_prefix"] = serde_json::json!({"genesis":state.genesis,"rows":rows});
    }
    Ok(result)
}

pub(crate) struct RunEnd {
    pub condition: EndCondition,
    pub tick_freeze_observed: bool,
    pub stopped: Option<Stop>,
    frozen: Option<FrozenBlocks>,
    derived: [BTreeMap<u64, ObservedD>; 2],
}

#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub tick_us: u64,
    pub reason: &'static str,
}

struct FrozenBlocks {
    tick_us: u64,
    first: u64,
    blocks: Vec<BlockDigest>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(crate) struct BlockDigest {
    pub native_hash: Hash32,
    pub post_root: Hash32,
}

impl BlockDigest {
    pub fn anchor(anchor: &ExecutionAnchor) -> M1Result<Self> {
        Ok(Self {
            native_hash: anchor.native_hash,
            post_root: anchor.state.root()?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ObservedD {
    pub block: BlockDigest,
    pub parent: Option<BlockDigest>,
    pub tick_us: u64,
    pub raw_ref: FileRef,
}

#[derive(Serialize)]
struct ReaderCoverage<'a> {
    reader: &'static str,
    last_observed_height: Option<u64>,
    matched_through: Option<u64>,
    matched_at_us: Option<u64>,
    last_matched_ref: Option<&'a FileRef>,
    missing_height: Option<u64>,
    conflicting_height: Option<u64>,
}

impl RunEnd {
    fn new(condition: EndCondition) -> Self {
        Self {
            condition,
            tick_freeze_observed: false,
            stopped: None,
            frozen: None,
            derived: std::array::from_fn(|_| BTreeMap::new()),
        }
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.is_some()
    }

    pub fn first_covering(&self, height: u64) -> Option<u64> {
        match self.condition.freeze {
            Freeze::FirstGCovering { height: target } if !self.is_frozen() && height >= target => {
                Some(target)
            }
            _ => None,
        }
    }

    pub fn tick_freeze_due(&self, next_tick: Option<u64>) -> Option<u64> {
        match self.condition.freeze {
            Freeze::AtTick { tick_us }
                if !self.tick_freeze_observed && tick_drained(tick_us, next_tick) =>
            {
                Some(tick_us)
            }
            _ => None,
        }
    }

    pub fn freeze(&mut self, tick_us: u64, chain: ChainView<'_>) -> M1Result<()> {
        check(!self.is_frozen(), "Force prefix already frozen")?;
        let mut blocks = Vec::with_capacity(chain.entries.len() + 1);
        blocks.push(BlockDigest::anchor(chain.genesis)?);
        blocks.extend(chain.entries.iter().map(|entry| BlockDigest {
            native_hash: entry.block.native_hash,
            post_root: entry.block.native_block.post_state_root,
        }));
        self.frozen = Some(FrozenBlocks {
            tick_us,
            first: chain.genesis.anchor.block.height,
            blocks,
        });
        Ok(())
    }

    pub fn has_d(&self, side: usize, height: u64) -> bool {
        self.derived[side].contains_key(&height)
    }

    pub fn observe_d(&mut self, side: usize, height: u64, row: ObservedD) -> M1Result<()> {
        use std::collections::btree_map::Entry;
        match self.derived[side].entry(height) {
            Entry::Vacant(entry) => {
                entry.insert(row);
            }
            Entry::Occupied(entry) => check(
                entry.get() == &row,
                "conflicting Force D execution evidence",
            )?,
        }
        Ok(())
    }

    fn coverage(&self, side: usize) -> ReaderCoverage<'_> {
        let rows = &self.derived[side];
        let mut coverage = ReaderCoverage {
            reader: DELIVERY_READERS[side + 2],
            last_observed_height: rows.last_key_value().map(|(height, _)| *height),
            matched_through: None,
            matched_at_us: None,
            last_matched_ref: None,
            missing_height: None,
            conflicting_height: None,
        };
        if let Some(prefix) = &self.frozen {
            for (offset, expected) in prefix.blocks.iter().enumerate() {
                let height = prefix.first + offset as u64;
                let Some(row) = rows.get(&height) else {
                    coverage.missing_height = Some(height);
                    break;
                };
                if row.block != *expected
                    || (offset > 0 && row.parent != Some(prefix.blocks[offset - 1]))
                {
                    coverage.conflicting_height = Some(height);
                    break;
                }
                coverage.matched_through = Some(height);
                coverage.matched_at_us = Some(
                    coverage
                        .matched_at_us
                        .map_or(row.tick_us, |old| old.max(row.tick_us)),
                );
                coverage.last_matched_ref = Some(&row.raw_ref);
            }
        }
        coverage
    }

    fn both_covered_at(&self) -> Option<u64> {
        let prefix = self.frozen.as_ref()?;
        let final_height = prefix.first + prefix.blocks.len() as u64 - 1;
        [0, 1].into_iter().try_fold(0, |latest, side| {
            let coverage = self.coverage(side);
            (coverage.matched_through == Some(final_height))
                .then(|| latest.max(coverage.matched_at_us.expect("matched row has a time")))
        })
    }

    pub fn stop_at_boundary(&self, now_us: u64, next_tick: Option<u64>) -> Option<Stop> {
        if self.condition.stop == StopCondition::BothDCoverFrozenPrefix
            && let Some(prefix) = &self.frozen
        {
            let cut = now_us.max(prefix.tick_us);
            if cut <= self.condition.hard_end_us
                && tick_drained(cut, next_tick)
                && self.both_covered_at().is_some()
            {
                return Some(Stop {
                    tick_us: cut,
                    reason: "END_CONDITION",
                });
            }
        }
        let hard_end = self.condition.hard_end_us;
        if !tick_drained(hard_end, next_tick) {
            return None;
        }
        let required = !matches!(self.condition.freeze, Freeze::None {});
        let reason = if required && self.both_covered_at().is_none() {
            "WAIT_AT_END"
        } else {
            "END_CONDITION"
        };
        Some(Stop {
            tick_us: hard_end,
            reason,
        })
    }

    pub fn diagnostics(&self) -> serde_json::Value {
        let freeze_required = !matches!(self.condition.freeze, Freeze::None {});
        let coverage = [self.coverage(0), self.coverage(1)];
        let completed_at = self.both_covered_at();
        let mut unmet = Vec::new();
        if freeze_required && !self.is_frozen() {
            unmet.push("frozen_prefix");
        }
        if freeze_required && completed_at.is_none() {
            for row in &coverage {
                if row.missing_height.is_some()
                    || row.conflicting_height.is_some()
                    || !self.is_frozen()
                {
                    unmet.push(row.reader);
                }
            }
        }
        serde_json::json!({"end":self.condition,"freeze_tick_us":self.frozen.as_ref().map(|prefix|prefix.tick_us),
            "stop_tick_us":self.stopped.map(|stop|stop.tick_us),"stop_reason":self.stopped.map(|stop|stop.reason),
            "readers":coverage,"both_d_covered_at_us":completed_at,"unmet":unmet})
    }
}

pub(crate) fn tick_drained(tick_us: u64, next_tick: Option<u64>) -> bool {
    next_tick.is_none_or(|next| next > tick_us)
}

pub(crate) fn commit_height(mut height: u64, record: &ReplayRecord) -> M1Result<u64> {
    for effect in &record.effects {
        match effect {
            ReplayEffect::Append { first, last, .. } => {
                check(
                    height.checked_add(1) == Some(*first) && first <= last,
                    "noncontinuous authoritative G append",
                )?;
                height = *last;
            }
            ReplayEffect::Reset { .. } => return Err(problem("unexpected G reset in Force suite")),
            ReplayEffect::Duty { .. } => {}
        }
    }
    Ok(height)
}

pub(crate) const DELIVERY_READERS: [&str; 4] = ["batcher", "certifier", "d-a", "d-b"];

pub(crate) struct DeliveryInputs {
    pub sources: [crate::m1_smoke::public::DeliveryPublicReader; 2],
    pub leaf: Option<super::g1_delivery::G1Delivery>,
    pub visible_l1: [Option<u64>; 4],
    pub cursors: [Option<batch_services::accepted_view::CurrentCursor>; 2],
    pub batcher_prefix: Vec<batch_services::accepted_view::FinalizedBlock>,
    pub accepts: BTreeMap<u64, RowAcceptance>,
    pub pending_g: [std::collections::VecDeque<crate::m1_smoke::public::DeliveryPublicCommit>; 2],
    pub next_event_id: u64,
    pub next_service_seq: u64,
    pub pending_da: BTreeMap<(usize, poc_types::domain::L1Position), Hash32>,
    pub batch_in_flight: Option<Hash32>,
    pub inbox_height: u64,
}

impl DeliveryInputs {
    fn new(root: &Path, replay: &poc_viewer_gfr::ReplayState, capacity: LogCapacity) -> M1Result<Self> {
        fs::create_dir(root.join("g-accepted"))?;
        fs::create_dir(root.join("g-commits"))?;
        fs::create_dir(root.join("delivery-grants"))?;
        fs::create_dir(root.join("inbox-accepted"))?;
        Ok(Self {
            sources: [
                crate::m1_smoke::public::DeliveryPublicReader::with_capacity(DELIVERY_READERS[0], replay, capacity)?,
                crate::m1_smoke::public::DeliveryPublicReader::with_capacity(DELIVERY_READERS[1], replay, capacity)?,
            ],
            leaf: None,
            visible_l1: [None; 4],
            cursors: [None, None],
            batcher_prefix: Vec::new(),
            accepts: BTreeMap::new(),
            pending_g: std::array::from_fn(|_| std::collections::VecDeque::new()),
            next_event_id: 1,
            next_service_seq: 1,
            pending_da: BTreeMap::new(),
            batch_in_flight: None,
            inbox_height: 0,
        })
    }

    pub fn start_leaf(
        &mut self,
        root: &Path,
        inputs: &crate::m1_smoke::profile::PublicInputs,
        driver: &SuiteL1,
        genesis: &batch_services::accepted_view::FinalizedBlock,
    ) -> M1Result<()> {
        if self.leaf.is_some() {
            return Ok(());
        }
        check(
            genesis.height() == 0,
            "Force delivery needs the real sealed genesis block",
        )?;
        let hash = genesis.verified_block()["hash"]
            .as_str()
            .ok_or_else(|| problem("missing actual L1 genesis hash"))?;
        let hash = Hash32::new(batch_services::crypto::decode_fixed(
            hash,
            "actual L1 genesis hash",
        )?);
        let keys = driver.delivery_keys()?;
        let archive = root
            .parent()
            .ok_or_else(|| problem("Force attempt root missing"))?;
        let setup = inputs.setup()?;
        self.leaf = Some(super::g1_delivery::G1Delivery::open(
            archive,
            inputs.config.clone(),
            inputs.genesis.clone(),
            inputs.dep.clone(),
            setup.dep().clone(),
            keys.service,
            &driver.config,
            hash,
            keys.submitter,
            keys.certifier,
            keys.da,
        )?);
        Ok(())
    }

    pub fn service_grant(
        &mut self,
        root: &Path,
        tick: u64,
        kind: &str,
        input: &serde_json::Value,
    ) -> M1Result<u64> {
        let seq = self.next_service_seq;
        self.next_service_seq = seq
            .checked_add(1)
            .ok_or_else(|| problem("Force delivery service sequence exhausted"))?;
        let grant = serde_json::json!({"service_seq":seq,"tick_us":tick,"kind":kind,"input":input});
        durable_file(
            &root
                .join("delivery-grants")
                .join(format!("{seq:08}-grant.json")),
            &serde_json::to_vec(&grant)?,
        )?;
        Ok(seq)
    }
}

#[derive(Default, Serialize)]
struct ProbeRound {
    requests: Vec<ProbeRequest>,
    replies: Vec<ProbeReply>,
    unavailable: bool,
}

struct ProbeResponder {
    pid: Pid,
    key: commonware_cryptography::ed25519::PrivateKey,
    next_sequence: u64,
    last_round: Option<u64>,
    directory: std::path::PathBuf,
}

#[derive(Clone, Serialize)]
pub(crate) struct ProbeAck {
    pub pid: Pid,
    round: u64,
    region: RegionId,
    produced_us: u64,
    challenge_bytes: Vec<u8>,
    signature: Vec<u8>,
    grant: super::types::FileRef,
    sequence: u64,
}

impl ProbeResponder {
    fn receive(
        &mut self,
        attempt: super::types::DeliveredEvent,
        request: ProbeRequest,
    ) -> M1Result<ProbeAck> {
        let tick = attempt.delivered_us;
        check(
            request.pid == self.pid
                && request.region == self.pid.region()
                && request.start_us <= tick
                && tick <= request.close_us
                && self.last_round.is_none_or(|round| round < request.round),
            "probe challenge scope or round mismatch",
        )?;
        let ack = ProbeAck {
            pid: self.pid,
            round: request.round,
            region: request.region,
            produced_us: tick,
            signature: probe::sign(&self.key, &request),
            challenge_bytes: request.challenge_bytes,
            grant: attempt.raw_ref,
            sequence: self.next_sequence,
        };
        durable_file(
            &self.directory.join(format!("{:08}-ack.json", ack.sequence)),
            &serde_json::to_vec(&ack)?,
        )?;
        self.next_sequence += 1;
        self.last_round = Some(ack.round);
        Ok(ack)
    }
}

impl Runtime {
    pub fn new(
        root: &Path,
        input: &RunInput,
        package: &Path,
        public: &crate::m1_smoke::public::Public,
    ) -> M1Result<Self> {
        let capacity = public.ordering_capacity();
        check(capacity == input.ordering_capacity(), "Force ordering capacity binding changed")?;
        let fault_input = batches(input, package)?;
        fs::create_dir(root.join("fault-receipts"))?;
        fs::create_dir(root.join("probe-rounds"))?;
        fs::create_dir(root.join("probe-identities"))?;
        let mut probe_responders = Vec::new();
        for i in 0..15 {
            let pid = Pid::new(i)?;
            let directory = root.join(format!("probe-identities/pid-{i}"));
            fs::create_dir(&directory)?;
            probe_responders.push(ProbeResponder {
                pid,
                key: commonware_cryptography::ed25519::PrivateKey::from_seed(
                    303_000 + u64::from(i),
                ),
                next_sequence: 1,
                last_round: None,
                directory,
            });
        }
        let l1 = SuiteL1::start(root, &input.inputs, input.clocks.l1_finality_us)?;
        let governance = Governance::open(
            root,
            public,
            &l1,
            input.run_id,
            input.profile_hash,
            input.scenario.grace_us,
            input.policy.clone(),
        )?;
        let mut evidence = Evidence::new(root, input)?;
        if capacity == LogCapacity::LONG {
            evidence.record(
                0, "resource-profile", "hub", "EspressoLogCapacity",
                &ordering_resources(capacity), TraceOutcome::Committed,
            )?;
        }
        Ok(Self {
            run_id: input.run_id,
            profile_hash: input.profile_hash,
            clocks: input.clocks.clone(),
            fault_input,
            faults: Faults::default(),
            l1,
            governance,
            included: BTreeMap::new(),
            end: RunEnd::new(input.scenario.end),
            max_events: input.scenario.profile.limits.max_events,
            evidence,
            delivery_inputs: DeliveryInputs::new(root, &public.replay, capacity)?,
            slow_public: SlowPublic::new(&public.replay, capacity)?,
            probes: BTreeMap::new(),
            probe_responders,
            fault_steps: BTreeMap::new(),
        })
    }

    pub fn probe_round(&mut self, number: u64) -> M1Result<Vec<ProbeRequest>> {
        let mut requests = Vec::new();
        for raw in 0..15 {
            let pid = Pid::new(raw)?;
            let request = probe::challenge(
                Hash32::new(self.run_id),
                Hash32::new(self.profile_hash),
                pid,
                number,
                0,
            )
            .ok_or_else(|| problem("Force probe interval overflow"))?;
            let collector = self.probes.entry((number, pid.region())).or_default();
            collector.unavailable |= !self.faults.service(Service::Probe);
            collector.requests.push(request.clone());
            requests.push(request);
        }
        Ok(requests)
    }

    pub fn answer_probe(&mut self, request: ProbeRequest, tick: u64) -> M1Result<Option<ProbeAck>> {
        let recipient = format!("probe-pid-{}", request.pid.get());
        let service = self.faults.service(Service::Probe);
        let available = service && self.faults.reachable(request.pid);
        if !service {
            self.probes
                .get_mut(&(request.round, request.region))
                .ok_or_else(|| problem("probe challenge outside round"))?
                .unavailable = true;
        }
        let attempt = self.evidence.record_at(
            request.start_us,
            tick,
            "probe-dispatch",
            &recipient,
            "ProbeChallenge",
            &serde_json::to_value(&request)?,
            if available {
                TraceOutcome::Committed
            } else {
                TraceOutcome::Wait
            },
        )?;
        if !available {
            return Ok(None);
        }
        self.probe_responders[usize::from(request.pid.get())]
            .receive(attempt, request)
            .map(Some)
    }

    pub fn receive_probe(&mut self, ack: ProbeAck, tick: u64) -> M1Result<()> {
        let recipient = format!("probe-pid-{}", ack.pid.get());
        let service = self.faults.service(Service::Probe);
        if !service {
            self.probes
                .get_mut(&(ack.round, ack.region))
                .ok_or_else(|| problem("probe Ack outside round"))?
                .unavailable = true;
        }
        if !service || !self.faults.reachable(ack.pid) {
            self.evidence.record_at(
                ack.produced_us,
                tick,
                &recipient,
                "probe-round",
                "ProbeReplyAck",
                &serde_json::to_value(&ack)?,
                TraceOutcome::Wait,
            )?;
            return Ok(());
        }
        let reply = ProbeReply {
            challenge_bytes: ack.challenge_bytes.clone(),
            pid: ack.pid,
            signature: ack.signature.clone(),
            received_us: tick,
        };
        self.evidence.record_at(
            ack.produced_us,
            tick,
            &recipient,
            "probe-round",
            "ProbeReplyAck",
            &serde_json::json!({"ack":ack,"reply":reply}),
            TraceOutcome::Committed,
        )?;
        self.probes
            .get_mut(&(ack.round, ack.region))
            .ok_or_else(|| problem("probe reply outside issued round"))?
            .replies
            .push(reply);
        Ok(())
    }

    pub fn close_probe(
        &mut self,
        root: &Path,
        registry: &RegistryRecord,
        number: u64,
        region: RegionId,
        tick: u64,
    ) -> M1Result<(Option<u32>, serde_json::Value)> {
        let report = self
            .probes
            .remove(&(number, region))
            .ok_or_else(|| problem("Force probe round missing"))?;
        let (round, outcomes) = checked(probe::verify_round(
            Hash32::new(self.run_id),
            Hash32::new(self.profile_hash),
            0,
            region,
            number,
            registry,
            &report.requests,
            &report.replies,
        ))?;
        let value = serde_json::json!({"region":region,"round":number,"requests":report.requests,"replies":report.replies});
        if report.unavailable || !self.faults.service(Service::Probe) {
            durable_file(
                &root
                    .join("probe-rounds")
                    .join(format!("{number:06}-r{}-unavailable.json", region.get())),
                &serde_json::to_vec(&value)?,
            )?;
            self.evidence.record(
                tick,
                "probe-round",
                "hub",
                "ProbeRoundUnavailable",
                &value,
                TraceOutcome::Wait,
            )?;
            return Ok((None, value));
        }
        durable_file(
            &root
                .join("probe-rounds")
                .join(format!("{number:06}-r{}.json", region.get())),
            &serde_json::to_vec(&value)?,
        )?;
        self.evidence.record(
            tick,
            "probe-round",
            "hub",
            "ProbeRoundClosed",
            &serde_json::json!({"report":value,"outcomes":outcomes}),
            TraceOutcome::Committed,
        )?;
        Ok((Some(round.count()), value))
    }

    pub fn commit_fault(&mut self, root: &Path, input: FaultInput, tick_us: u64) -> M1Result<u64> {
        let batch = input.batch;
        if let Some((previous, seq)) = self.fault_steps.get(&batch.batch_id) {
            check(previous == &batch, "conflicting Force fault replay")?;
            return Ok(*seq);
        }
        check(
            batch.tick_us == tick_us,
            "Force fault delivered at a different tick",
        )?;
        let mut changed = self.faults.clone();
        changed.apply(&batch);
        let sequence = self.fault_steps.len() as u64 + 1;
        let receipt = serde_json::json!({"run_id":poc_types::hex(&self.run_id), "seq":sequence,
            "batch":batch,"source_data_lines":input.source_data_lines,"before":self.faults,"after":changed});
        durable_file(
            &root
                .join("fault-receipts")
                .join(format!("{sequence:08}.json")),
            &serde_json::to_vec(&receipt)?,
        )?;
        self.faults = changed;
        self.fault_steps.insert(batch.batch_id, (batch, sequence));
        Ok(sequence)
    }
}

fn batches(input: &RunInput, package: &Path) -> M1Result<Vec<FaultInput>> {
    let mut result = input
        .scenario
        .fault_batches
        .iter()
        .cloned()
        .map(|batch| FaultInput {
            batch,
            source_data_lines: Vec::new(),
        })
        .collect::<Vec<_>>();
    if let Some(schedule) = verified_long_schedule(&input.scenario, &package.canonicalize()?)? {
        let mut groups = BTreeMap::new();
        for (line, raw) in schedule.lines().skip(1).enumerate() {
            #[derive(Deserialize)]
            struct Row {
                tick_us: u64,
                region: RegionId,
                online_mask: u8,
            }
            let Row {
                tick_us,
                region,
                online_mask,
            } = serde_json::from_str(raw)?;
            let source = line as u64 + 1;
            let item = groups.entry(tick_us).or_insert_with(|| FaultInput {
                batch: FaultBatch {
                    batch_id: source,
                    tick_us,
                    operations: Vec::new(),
                },
                source_data_lines: Vec::new(),
            });
            item.source_data_lines.push(source);
            item.batch.operations.extend([
                FaultOperation::Reachability {
                    region,
                    mask: online_mask,
                },
                FaultOperation::Participation {
                    region,
                    mask: online_mask,
                },
            ]);
        }
        result.extend(groups.into_values());
    }
    result.sort_by_key(|entry| entry.batch.tick_us);
    let mut ids = BTreeSet::new();
    let mut ticks = BTreeSet::new();
    for entry in &result {
        let batch = &entry.batch;
        check(
            ids.insert(batch.batch_id)
                && ticks.insert(batch.tick_us)
                && batch.tick_us <= input.scenario.end.hard_end_us
                && !batch.operations.is_empty(),
            "invalid or duplicate Force fault batch",
        )?;
        let mut targets = BTreeSet::new();
        for operation in &batch.operations {
            let key = match operation {
                FaultOperation::Reachability { region, mask }
                | FaultOperation::Participation { region, mask } => {
                    check(*mask < 32, "invalid regional fault mask")?;
                    format!("{:?}:{}", std::mem::discriminant(operation), region.get())
                }
                FaultOperation::Production { region, .. }
                | FaultOperation::Publication { region, .. } => {
                    format!("{:?}:{}", std::mem::discriminant(operation), region.get())
                }
                FaultOperation::ReaderMaterial {
                    reader,
                    stream,
                    object_key,
                    ..
                } => format!("reader:{reader}:{stream:?}:{object_key}"),
                FaultOperation::Service { service, .. } => format!("service:{service:?}"),
                FaultOperation::LoseBroadcastReply { lane } => format!("reply:{lane:?}"),
            };
            check(targets.insert(key), "duplicate target in Force fault batch")?;
        }
    }
    Ok(result)
}

fn service_index(service: Service) -> usize {
    match service {
        Service::Probe => 0,
        Service::Publisher => 1,
        Service::Ordering => 2,
        Service::Batcher => 3,
        Service::Certifier => 4,
        Service::Da => 5,
        Service::L1Reader => 6,
    }
}

fn lane_index(lane: L1Lane) -> usize {
    match lane {
        L1Lane::Governance => 0,
        L1Lane::Batch => 1,
    }
}

#[cfg(test)]
mod g2_tests {
    use super::*;
    use crate::m1_smoke::profile::PublicInputs;
    use poc_core::merge::MergedBlock;
    use poc_types::domain::{
        Cid, NativeBlock, ReplayIndex, ReplayKind, ReplayPosition, ResultKey, VirtualBlock,
    };
    use poc_viewer_gfr::{ChainEntry, GlobalSource, InputRef};

    fn record(q: u64, first: u64, last: u64) -> ReplayRecord {
        ReplayRecord {
            position: ReplayPosition {
                key_us: q,
                kind: ReplayKind::Espresso,
                index: ReplayIndex::Espresso(q),
            },
            input_ref: InputRef::Espresso(q),
            events: Vec::new(),
            effects: vec![ReplayEffect::Append {
                first,
                last,
                source: GlobalSource::Regional(ResultKey {
                    cid: Cid::new(hash(4)),
                    block_hash: hash(5),
                }),
            }],
        }
    }

    fn hash(value: u8) -> Hash32 {
        Hash32::new([value; 32])
    }

    fn blocks(genesis: &ExecutionAnchor, record: &ReplayRecord) -> Vec<ChainEntry> {
        let mut parent = genesis.native_hash;
        (1..=2u64)
            .map(|height| {
                let mut state = genesis.state.clone();
                state.metadata.height = height;
                let native_hash = hash(height as u8);
                let native_block = NativeBlock {
                    parent,
                    metadata: state.metadata.clone(),
                    dep: vec![],
                    kept: vec![],
                    post_state_root: state.root().unwrap(),
                };
                parent = native_hash;
                let virtual_block = VirtualBlock {
                    metadata: state.metadata.clone(),
                    dep: vec![],
                    pre_state_root: genesis.state.root().unwrap(),
                    transactions: vec![],
                };
                ChainEntry {
                    block: MergedBlock {
                        virtual_block,
                        physical_digest: None,
                        state,
                        native_block,
                        native_hash,
                    },
                    source: GlobalSource::Derived {
                        resume_position: poc_types::domain::L1Position {
                            block: 0,
                            tx: 0,
                            log: 0,
                        },
                        height,
                    },
                    position: record.position.clone(),
                }
            })
            .collect()
    }

    #[test]
    fn g2_first_covering_commit_is_whole_and_immutable() {
        let mut end = RunEnd::new(EndCondition {
            freeze: Freeze::FirstGCovering { height: 1 },
            stop: StopCondition::BothDCoverFrozenPrefix,
            hard_end_us: 20,
        });
        let first = record(1, 1, 2);
        let second = record(2, 3, 3);
        let height = commit_height(0, &first).unwrap();
        assert_eq!(height, 2);
        assert!(end.first_covering(0).is_none());
        assert_eq!(end.first_covering(height), Some(1));
        let genesis = PublicInputs::fixture().unwrap().genesis;
        let entries = blocks(&genesis, &first);
        end.freeze(
            5,
            ChainView {
                genesis: &genesis,
                entries: &entries,
                pc: Some(&first.position),
            },
        )
        .unwrap();
        assert!(
            end.first_covering(commit_height(height, &second).unwrap())
                .is_none()
        );
        assert!(
            end.freeze(
                5,
                ChainView {
                    genesis: &genesis,
                    entries: &[],
                    pc: Some(&second.position)
                }
            )
            .is_err()
        );
        assert_eq!(end.frozen.as_ref().unwrap().blocks.len(), 3);
    }

    #[test]
    fn g2_requires_continuous_matching_d_from_each_reader() {
        let mut end = RunEnd::new(EndCondition {
            freeze: Freeze::FirstGCovering { height: 1 },
            stop: StopCondition::BothDCoverFrozenPrefix,
            hard_end_us: 20,
        });
        let first = record(1, 1, 2);
        let genesis = PublicInputs::fixture().unwrap().genesis;
        let entries = blocks(&genesis, &first);
        end.freeze(
            5,
            ChainView {
                genesis: &genesis,
                entries: &entries,
                pc: Some(&first.position),
            },
        )
        .unwrap();
        let expected = end.frozen.as_ref().unwrap().blocks.clone();
        let row = |height: usize, tick_us: u64| ObservedD {
            block: expected[height],
            parent: height.checked_sub(1).map(|prev| expected[prev]),
            tick_us,
            raw_ref: FileRef {
                path: format!("d-{height}.json"),
                sha256: "a".repeat(64),
            },
        };
        for height in 0..3 {
            end.observe_d(0, height as u64, row(height, 6 + height as u64))
                .unwrap();
        }
        end.observe_d(1, 0, row(0, 6)).unwrap();
        end.observe_d(1, 2, row(2, 12)).unwrap();
        assert_eq!(end.coverage(1).missing_height, Some(1));
        assert!(end.stop_at_boundary(12, Some(13)).is_none());
        assert_eq!(
            end.stop_at_boundary(20, Some(21)).unwrap().reason,
            "WAIT_AT_END"
        );
        let mut conflicting = row(1, 11);
        conflicting.block.post_root = hash(99);
        end.observe_d(1, 1, conflicting).unwrap();
        assert_eq!(end.coverage(1).conflicting_height, Some(1));
        assert!(end.stop_at_boundary(12, Some(13)).is_none());
        end.derived[1].remove(&1);
        end.observe_d(1, 1, row(1, 11)).unwrap();
        assert!(end.stop_at_boundary(12, Some(12)).is_none());
        assert_eq!(end.stop_at_boundary(12, Some(13)).unwrap().tick_us, 12);
    }

    #[test]
    fn g2_tick_freeze_waits_for_later_wave_and_hard_end_still_drains() {
        let mut end = RunEnd::new(EndCondition {
            freeze: Freeze::AtTick { tick_us: 10 },
            stop: StopCondition::AtHardEnd,
            hard_end_us: 20,
        });
        assert!(end.tick_freeze_due(Some(10)).is_none());
        assert_eq!(end.tick_freeze_due(Some(11)), Some(10));
        let genesis = PublicInputs::fixture().unwrap().genesis;
        end.tick_freeze_observed = true;
        end.freeze(
            10,
            ChainView {
                genesis: &genesis,
                entries: &[],
                pc: Some(&record(1, 1, 1).position),
            },
        )
        .unwrap();
        for side in 0..2 {
            end.observe_d(
                side,
                0,
                ObservedD {
                    block: BlockDigest::anchor(&genesis).unwrap(),
                    parent: None,
                    tick_us: 11,
                    raw_ref: FileRef {
                        path: "genesis.json".into(),
                        sha256: "a".repeat(64),
                    },
                },
            )
            .unwrap();
        }
        assert!(end.stop_at_boundary(11, Some(12)).is_none());
        assert!(end.stop_at_boundary(20, Some(20)).is_none());
        assert_eq!(
            end.stop_at_boundary(20, None).unwrap().reason,
            "END_CONDITION"
        );
        let k4 = RunEnd::new(EndCondition {
            freeze: Freeze::None {},
            stop: StopCondition::AtHardEnd,
            hard_end_us: 46,
        });
        assert_eq!(k4.stop_at_boundary(45, None).unwrap().tick_us, 46);
        assert!(!k4.is_frozen());
    }
}
