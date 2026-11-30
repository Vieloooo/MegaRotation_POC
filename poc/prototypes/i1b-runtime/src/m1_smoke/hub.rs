#![deny(unused_must_use)]

use commonware_cryptography::Signer;
use poc_publication_bridge::{BridgeResult, RecordDelivery};
use poc_session_manager::{
    ActionId, ActionIntent, ActionKind, ActionReceipt, ActionStatus, CommitRef, Manager,
    ManagerBinding, ManagerInput, Phase, PlanOutcome, PreparedRef, ReceiptOutcome, Selection,
    VerifiedGenesis, VerifiedReplayInput,
};
use poc_types::domain::*;
use poc_viewer_gfr::{
    ChainEntry, GlobalSource, InputRef, ProofVerdict, PublicReplayState, ReplayEffect,
    lifecycle_projection,
};
use prost::Message;
use serde_json::{Value, json};
use sim_espresso::{FinalizedBlock, TickUs};
use super::m5;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout, Command},
};

use super::{
    M1Result, check, checked, governance::{self as gov, Scenario}, l1, problem,
    profile::*,
    public::{EspressoCapacityExceeded, Public, Submitted, initial_descriptor},
    worker::{IDLE_RETIRE, Launch, SuiteRun, FORCE_ACK, FORCE_DISPATCH_PREFIX, FORCE_INSTALL, FORCE_STEP,
        LONG_INSTALL_FRAME, N64_WORKER_MODE, durable_file},
    force_suite::{config::RunInput, delivery_source::RowAcceptance, evidence, events as fsgov, g1,
        g1_delivery::{BatchSourceSide, DReaderSide},
        types::{DeliveryEvent, DeliveryStage, FaultOperation, Freeze, L1EnqueueReceipt, L1EnqueueStatus, L1Lane, ProbeRequest, ReaderStream, Service, TraceOutcome}},
};
use super::resume_suite::{boundary, install_codec, reader_recovery};
use crate::{
    Id, Profile, hash_parts,
    native_application::Block,
    native_config::Resolved,
    native_network,
    native_wire::{self as p, effect, input},
    native_wire_support as wire,
};

const PUBLIC_LINK_US: u64 = 5_000;
const FINALIZE_US: u64 = 1_000;
const WATCHDOG: Duration = Duration::from_secs(20);
const MAX_EVENTS: u64 = 100_000;
const ROUTE_BOUND: usize = 64;

#[derive(Default)]
struct Regional {
    proofs: BTreeMap<Id, p::ProofObserved>,
    bodies: BTreeMap<u64, PhysicalBlock>,
}

impl Regional {
    fn finalized_chain(
        &self,
        selected: &Descriptor,
        minimum: u64,
    ) -> M1Result<Option<(Vec<PhysicalBlock>, &p::ProofObserved)>> {
        let window = &selected.plan.window;
        if minimum > window.h_max {
            return Ok(None);
        }
        let bodies_by_digest = self
            .bodies
            .values()
            .map(|body| Ok((body.digest()?, body)))
            .collect::<M1Result<BTreeMap<_, _>>>()?;
        let anchor = selected.anchor.block.block_id;
        'tip: for (&height, body) in self.bodies.range(minimum..=window.h_max) {
            let Some(proof) = self.proofs.get(body.digest()?.as_bytes()) else {
                continue;
            };
            let mut cursor = body;
            let mut chain = Vec::new();
            check(
                body.metadata.height == height,
                "inconsistent regional height index",
            )?;
            loop {
                check(
                    (window.h_min..=window.h_max).contains(&cursor.metadata.height),
                    "regional body outside selected window",
                )?;
                chain.push(cursor.clone());
                if cursor.parent == anchor {
                    break;
                }
                let Some(parent) = bodies_by_digest.get(&cursor.parent) else {
                    continue 'tip;
                };
                check(
                    parent.metadata.height < cursor.metadata.height,
                    "regional ancestry must strictly increase in height",
                )?;
                cursor = parent;
            }
            chain.reverse();
            return Ok(Some((chain, proof)));
        }
        Ok(None)
    }
}

fn covering_result_path(
    root: &Path,
    entries: &[ChainEntry],
    source: ResultKey,
) -> M1Result<PathBuf> {
    let tip = entries
        .iter()
        .find(|entry| {
            entry.block.physical_digest == Some(source.block_hash)
                && entry.source == GlobalSource::Regional(source)
        })
        .ok_or_else(|| problem("G acceptance has no covering result tip"))?;
    let height = tip.block.virtual_block.metadata.height;
    Ok(root.join("results").join(format!("{height:02}.bin")))
}

fn accepted_physical_parent(
    root: &Path,
    state: &PublicReplayState,
    row: &ChainEntry,
    finalized: Option<&BridgeResult>,
) -> M1Result<Hash32> {
    let (GlobalSource::Regional(source), Some(identity)) = (&row.source, row.block.physical_digest)
    else {
        return Err(problem("G physical row has no covering result"));
    };
    let result = match finalized {
        Some(result) if result.key() == *source => result.clone(),
        _ => checked(BridgeResult::decode_store(&fs::read(
            covering_result_path(root, &state.entries, *source)?,
        )?))?,
    };
    check(
        result.key() == *source,
        "stored covering result does not match G",
    )?;
    let evidence = state
        .publications
        .results
        .get(source)
        .ok_or_else(|| problem("G covering result has no indexed publication"))?;
    let q = evidence
        .q_avail
        .ok_or_else(|| problem("G covering result has no q_avail"))?;
    let retained = result.result();
    check(
        evidence.merge_verified
            && evidence.proofs.values().any(|proof| {
                proof.verdict == ProofVerdict::Valid
                    && proof.descriptor.as_ref() == &retained.descriptor
                    && proof.proof.as_ref() == retained.final_proof.as_slice()
                    && proof.locations.iter().any(|location| location.q <= q)
            }),
        "G covering result does not retain its verified endpoint proof",
    )?;
    check(
        retained.chain.len() == evidence.physical_chain.len(),
        "G covering result has a different physical path",
    )?;
    // GFR already verified this ordered digest path from its endpoint
    // through the physical parents back to the descriptor anchor.
    let metadata = &row.block.virtual_block.metadata;
    let mut parent = None;
    for (body, digest) in retained.chain.iter().zip(&evidence.physical_chain) {
        check(
            body.digest()? == *digest,
            "G covering result has a different physical path",
        )?;
        if *digest == identity && &body.metadata == metadata {
            parent = Some(body.parent);
        }
    }
    parent.ok_or_else(|| problem("G physical block is absent from its covering result"))
}

struct Worker {
    pid: Pid,
    os_pid: u32,
    child: Child,
    tx: Option<ChildStdin>,
    rx: ChildStdout,
    manager: Manager,
    config: Option<Arc<Resolved>>,
    next_config: Option<Arc<Resolved>>,
    launched: bool,
    pending_prepare: Option<(ActionIntent, Install)>,
    join_not_before: BTreeMap<Cid, u64>,
    local_ready: bool,
    last_manager_time_us: u64,
    route_clock: Option<RouteClock>,
    sample_seq: u64,
    request_seq: u64,
    steps: u64,
    terminal: bool,
    offline: bool,
    last_work: Option<p::Work>,
    regional: Regional,
    local_stop_ack: Option<p::Ack>,
}

fn join_dispatchable(bounds: &BTreeMap<Cid, u64>, action: &ActionKind, tick: u64) -> bool {
    let cid = match action {
        ActionKind::Create { descriptor, .. } => Some(descriptor.cid),
        ActionKind::Prepare { cid, .. } | ActionKind::Enter { cid, .. } => Some(*cid),
        _ => None,
    };
    cid.and_then(|cid| bounds.get(&cid)).is_none_or(|not_before| tick >= *not_before)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Key {
    tick: u64,
    wave: u64,
    tie: Id,
    id: u64,
}

type Route = (u32, u32, i32);

#[derive(Clone, Copy)]
struct RouteClock {
    tick: u64,
    local: i64,
    lease_end: u64,
}

impl RouteClock {
    fn from_snapshot(tick: u64, snapshot: &Value) -> Option<Self> {
        Some(Self {
            tick,
            local: snapshot["local_time_us"].as_i64()?,
            lease_end: snapshot["lease_end_tick_us"].as_u64()?,
        })
    }

    fn before_stop(self, tick: u64, stop: i64) -> bool {
        tick < self.lease_end
            && tick
                .checked_sub(self.tick)
                .and_then(|delta| i64::try_from(delta).ok())
                .and_then(|delta| self.local.checked_add(delta))
                .is_some_and(|local| local < stop)
    }
}

struct RoutedInput {
    envelope: p::Envelope,
    source_step: u64,
    source_event: u64,
    source_head: Hash32,
    held_at: Option<Key>,
}

impl RoutedInput {
    fn from_sender_ack(envelope: p::Envelope, ack: &p::Ack) -> M1Result<Self> {
        Ok(Self {
            envelope,
            source_step: ack.logical_step_id,
            source_event: ack.event_id,
            source_head: root_hash(ack)?,
            held_at: None,
        })
    }

    fn detail(&self, source: u32) -> Value {
        json!({
            "src":source, "cid":self.envelope.cid, "channel":self.envelope.channel,
            "message_id":self.envelope.message_id, "attempt":self.envelope.attempt,
            "source_logical_step_id":self.source_step, "source_event_id":self.source_event,
            "source_ack":self.source_head,
            "held_at":self.held_at.map(|at| json!({"tick_us":at.tick,"wave":at.wave,"event_id":at.id})),
        })
    }

    fn into_deliver(self) -> input::Kind {
        input::Kind::Deliver(self.envelope)
    }
}

type RouteQueue = Vec<(Route, RoutedInput)>;
type HeldRoutes = BTreeMap<u32, RouteQueue>;

fn take_ready_routes(
    routes: &mut HeldRoutes,
    node: u32,
    manager: &Manager,
    prepared: &PreparedRef,
) -> Option<(Vec<Event>, RouteQueue)> {
    let view = manager.view();
    let installed = view.program(prepared.cid)?;
    if view.binding().worker != prepared.worker
        || u32::from(prepared.worker.get()) != node
        || !matches!(installed.phase, Phase::Ready | Phase::Entering)
        || installed.prepared.as_ref() != Some(prepared)
        || view.scheduled(&installed.descriptor.plan.session) != Some(prepared.cid)
    {
        return None;
    }
    let frames = routes.remove(&node)?;
    let mut deliveries = Vec::new();
    let mut other = Vec::new();
    for (route, frame) in frames {
        if frame.envelope.cid == prepared.cid.as_bytes() {
            deliveries.push(Event::Deliver(route, frame));
        } else {
            other.push((route, frame));
        }
    }
    Some((deliveries, other))
}

fn assigned_route(manager: &Manager, cid: Cid, local_us: u64) -> bool {
    let state = manager.view();
    state.program(cid).is_some_and(|program| {
        program.selection == Selection::Selected
            && matches!(
                program.phase,
                Phase::Assigned
                    | Phase::Preparing
                    | Phase::Ready
                    | Phase::Entering
                    | Phase::Running
            )
            && state.selected(&program.descriptor.plan.session) == Some(&program.descriptor)
            && local_us < program.stop_us
    })
}

fn holdable_proposal(cfg: &Resolved, envelope: &p::Envelope) -> M1Result<bool> {
    match p::Channel::try_from(envelope.channel)? {
        p::Channel::Vote => {
            Ok(crate::native_replica::normal_leader_proposal(cfg, envelope)?.is_some())
        }
        p::Channel::Body => {
            let Ok(body) = p::BodyPacket::decode(envelope.payload_bytes.as_slice()) else {
                return Ok(false);
            };
            let (Some(p::body_packet::Kind::Push(body)), Some(p::envelope::Provenance::Body(meta))) =
                (body.kind, &envelope.provenance)
            else {
                return Ok(false);
            };
            Ok(body.cid == cfg.cid
                && meta.request_id == 0
                && Block::read(cfg, &body.block_bytes)
                    .is_ok_and(|body| meta.content_id == body.digest))
        }
        _ => Ok(false),
    }
}

fn hold_original(
    queue: &mut Vec<(Route, RoutedInput)>,
    route: Route,
    mut frame: RoutedInput,
    at: Key,
) -> M1Result<bool> {
    if let Some((prior_route, prior)) = queue
        .iter()
        .find(|(_, prior)| prior.envelope.message_id == frame.envelope.message_id)
    {
        check(
            *prior_route == route
                && prior.envelope.payload_bytes == frame.envelope.payload_bytes
                && prior.envelope.cid == frame.envelope.cid,
            "contradictory held native message",
        )?;
        return Ok(false);
    }
    frame.held_at = Some(at);
    queue.push((route, frame));
    Ok(true)
}

#[derive(Clone, Copy)]
struct RoutePeer<'a> {
    config: Option<&'a Resolved>,
    launched: bool,
    terminal: bool,
    clock: Option<RouteClock>,
}

impl<'a> From<&'a Worker> for RoutePeer<'a> {
    fn from(worker: &'a Worker) -> Self {
        RoutePeer {
            config: worker.config.as_deref(),
            launched: worker.launched,
            terminal: worker.terminal,
            clock: worker.route_clock,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum RouteDecision {
    Deliver,
    Hold,
    Drop(&'static str),
}

fn route_decision(
    route: Route,
    frame: &RoutedInput,
    src: RoutePeer<'_>,
    dst: RoutePeer<'_>,
    tick: u64,
    linked: bool,
    assigned: bool,
) -> M1Result<RouteDecision> {
    let (source, dest, _) = route;
    let envelope = &frame.envelope;
    if !linked {
        return Ok(RouteDecision::Drop("participation_fault"));
    }
    let Some(source_config) = src.config.filter(|cfg| {
        cfg.cid.as_slice() == envelope.cid.as_slice()
            && native_network::validate_envelope(cfg, envelope).is_ok()
            && cfg.public_pid(envelope.src_member_id) == source
            && cfg.public_pid(envelope.dst_member_id) == dest
    }) else {
        return Ok(RouteDecision::Drop("source_instance_mismatch"));
    };
    let destination_config = dst
        .config
        .filter(|cfg| cfg.cid.as_slice() == envelope.cid.as_slice());
    if destination_config.is_some_and(|cfg| {
        native_network::validate_envelope(cfg, envelope).is_err()
            || cfg.public_pid(envelope.dst_member_id) != dest
    }) {
        return Ok(RouteDecision::Drop("destination_config_mismatch"));
    }
    let Some(dest_config) = destination_config.filter(|_| dst.launched && !dst.terminal) else {
        if frame.held_at.is_none()
            && assigned
            && !src.terminal
            && !(dst.terminal && destination_config.is_some())
            && holdable_proposal(source_config, envelope)?
        {
            return Ok(RouteDecision::Hold);
        }
        return Ok(RouteDecision::Drop("destination_not_installed_or_terminal"));
    };
    if frame.held_at.is_some() {
        if !assigned || src.terminal {
            return Ok(RouteDecision::Drop("held_assignment_retired"));
        }
        if !src
            .clock
            .is_some_and(|clock| clock.before_stop(tick, source_config.base.stop))
            || !dst
                .clock
                .is_some_and(|clock| clock.before_stop(tick, dest_config.base.stop))
        {
            return Ok(RouteDecision::Drop("held_clock_or_stop"));
        }
    }
    Ok(RouteDecision::Deliver)
}

#[derive(Default)]
struct RouteAttempts {
    last: u32,
    held: bool,
}

use super::resume_suite::{
    api::{Delivery as ResumeDelivery, DeliveryInput as ResumeDeliveryInput, DownstreamOutput, EventRecord, FaultReceipt, FaultStatus, FileRef as ResumeFileRef, GChange, GCommit, GovernanceOutput, L1Enqueue, L1Stage, L1Transaction, PublisherStage, ReaderId as ResumeReader, RegionalResult as ResumeRegional, UpstreamInput, UpstreamOutput},
    capture::Termination as CaptureTermination,
    config::{FaultBatch as ResumeFaultBatch, FaultOperation as ResumeFaultOperation, ReaderStream as ResumeReaderStream, ServiceRole as ResumeService, Trigger as ResumeTrigger},
    downstream::live::{BatchFeedback, BatchService, BatcherBoundary, BatcherBoundaryPhase, BatcherBoundaryTarget, DaFetch, DaRequest},
    live_governance::{DriverReceipt, LiveConfig, LiveGovernance, SignerInput},
    runtime::{BATCHER_L1_READER, DELIVERY_READERS, UpstreamRun, UpstreamRuntime, l1_reader_name},
    runtime_capture::RuntimeCapture,
};

enum Event {
    ResumeUpstream(UpstreamInput),
    ResumeFault(ResumeFaultBatch, Option<super::resume_suite::api::FileRef>),
    ResumeFaultEffects(Vec<DownstreamOutput>, bool, bool),
    ResumeReleaseSigner(ResumeReader),
    ResumeDirectedOrdering(boundary::OrderingChange),
    ResumeDirectedReconcile,
    ResumeX02Batcher(X02BatcherStep),
    ResumeOrder(FinalizedBlock, ResumeFileRef),
    ResumeMine(u64),
    ResumeFinalize(u64),
    ResumeL1(FinalizedL1Source),
    ResumeSecondaryL1(FinalizedL1Source),
    ResumeFreeze,
    ResumeReleaseReader(u64),
    ResumeReleaseDep(T14Delivery),
    ResumeReleaseDa(DirectedDa),
    ResumeDrainFinality(u64),
    ResumeReopenGfrB,
    ResumeRedeliverGfrBCut,
    ResumeReopenDB,
    ResumeContinueDB,
    ResumeRedeliverDB,
    ResumeBatcherL1(FinalizedL1Source),
    ResumeDerivationL1(ResumeReader, FinalizedL1Source),
    ResumeDa(DaRequest),
    ResumeReaderOrdering(ResumeReader, FinalizedBlock, ResumeFileRef),
    ResumeSignerInput(ResumeReader, u64, SignerInput),
    ResumeSignerClock(u64),
    ResumeProbeRound(u64),
    ResumeProbeReply(super::force_suite::types::ProbeRequest),
    ResumeProbeClose(u64, RegionId),
    ResumeGovPoll,
    ResumeHistoricalCut(PendingHistoricalCut),
    ResumeCapability(ResumeReader,u64,Arc<super::resume_suite::downstream::live::capability::CapabilitySample>),
    ResumeAnchorWork(ResumeReader, RegionId, u64, Pid, super::resume_suite::live_governance::anchor_path::Request),
    ResumeAnchorCommit(ResumeReader, RegionId, u64,
        super::resume_suite::live_governance::anchor_path::Request,
        super::resume_suite::live_governance::anchor_path::Work, ResumeFileRef),
    ResumeBatchPoll,
    ResumeDrainBatchWork,
    ResumeCertifierOrder(FinalizedBlock),
    Actions(u32),
    ApplyRecords(u32, Arc<[(u64, RecordDelivery)]>),
    Grant(u32, p::input::Kind),
    Clock(u32, u64),
    Timer(u32, p::Timer),
    Deliver(Route, RoutedInput),
    Publish(u32, ActionId, BridgeResult),
    Finalize(Submitted),
    CutoffRetire(u32),
    L1(l1::Event),
    SuiteFault(g1::FaultInput),
    SuiteMine(u64),
    SuiteFinalize(u64),
    SuiteDeliverL1(u64),
    SuiteSlowL1(Option<u64>),
    SuiteSlowOrdering(Arc<FinalizedBlock>),
    SuiteProbeRound(u64),
    SuiteProbeReply(ProbeRequest),
    SuiteProbeReceive(g1::ProbeAck),
    SuiteProbeClose(u64, RegionId),
    SuiteSignerClock(u8),
    SuiteSignerL1(u8, u64),
    SuiteSignerOrdering(u8, Arc<FinalizedBlock>),
    SuiteSignerProbe(u8, u64, RegionId, u64, Option<Arc<Value>>),
    SuiteSignerSign(u8, u64),
    SuitePrepareTx(u64),
    SuiteGovernancePoll,
    SuiteDeliveryL1(usize, u64),
    SuiteDeliveryOrdering(usize, Arc<FinalizedBlock>),
    SuiteDeliveryCapture(usize),
    SuiteTryDa(usize),
    SuiteBatchPrepare,
    SuiteSignerDerived(u8, DeliveryEvent),
    CloseProbe(u32, p::Work),
    OfflineRegion,
    Heartbeat,
    FinalizeHeartbeat(u64),
    GovernancePoll,
    GovernanceClock(u64),
    GovernanceEvaluate,
    GovernanceL1(usize, Arc<Value>),
    GovernanceEspresso(usize, Arc<FinalizedBlock>),
    GovernanceSign(usize, gov::Request),
    GovernanceSubmit(gov::Request),
    GovernanceResolve,
    ContrastCutoff,
    M4Batch(u64),
    M4Resume,
    M5Stall,
    M5Recover,
    M5CoverageProbe,
    M5Release,

}

const RESUME_SIGNERS: [ResumeReader; 3] = [ResumeReader::Signer0, ResumeReader::Signer1, ResumeReader::Signer2];

fn cut_recipient(reader: ResumeReader) -> ResumeReader {
    match reader {
        ResumeReader::DA => ResumeReader::GfrA,
        ResumeReader::DB => ResumeReader::GfrB,
        other => other,
    }
}

fn resume_capture_reader(reader: ResumeReader) -> &'static str {
    match reader {
        ResumeReader::GfrA => "gfr_a",
        ResumeReader::GfrB => "gfr_b",
        ResumeReader::DA => "d_a",
        ResumeReader::DB => "d_b",
        ResumeReader::Signer0 => "signer0",
        ResumeReader::Signer1 => "signer1",
        ResumeReader::Signer2 => "signer2",
        ResumeReader::Certifier => "certifier",
    }
}

struct SignerReplay {
    public: super::public::DeliveryPublicReader,
    latest_record: Option<ResumeFileRef>,
    wait: Option<super::resume_suite::api::Wait>,
}

struct AnchorServiceBytes<'a> {
    root: &'a Path,
    files: Vec<&'a ResumeFileRef>,
}

impl super::resume_suite::api::DeliveredBytes for AnchorServiceBytes<'_> {
    fn read(&self, reference: &ResumeFileRef) -> M1Result<Vec<u8>> {
        check(self.files.iter().any(|allowed| *allowed == reference), "reference was not delivered to this regional service")?;
        super::force_suite::config::reference_bytes(self.root,reference)
    }
}

struct CapabilityAttempt {
    finalized: u64,
    included: u64,
    nonce: u64,
    revision: u64,
    retry_at: Option<u64>,
}

struct ReleasedGovernanceTx {
    action: L1Enqueue,
    release_ref: ResumeFileRef,
    command_id: u64,
    status: L1EnqueueStatus,
    last_reconcile_tick: Option<u64>,
    finalized_control: Option<L1Position>,
    batch_range: Option<SignedBatchRange>,
}

#[derive(Clone, serde::Serialize)]
struct SignedBatchRange {
    first: u64,
    last: u64,
    gpos: String,
    commitment: Hash32,
    first_native_hash: Hash32,
}

impl SignedBatchRange {
    fn read(root: &Path, raw_tx: &ResumeFileRef, job_ref: &ResumeFileRef, hash: Hash32, nonce: u64)
        -> M1Result<Self> {
        let read = |reference| super::force_suite::config::reference_bytes(root, reference);
        let bytes = read(raw_tx)?;
        let job: Value = serde_json::from_slice(&read(job_ref)?)?;
        let archived = &job["job"];
        let raw = &archived["raw"];
        let cert = &archived["certified"];
        let gpos = job["gpos"].as_str().ok_or_else(|| problem("missing signed batch G position"))?;
        let first = job["first"].as_u64().ok_or_else(|| problem("missing signed batch first height"))?;
        let last = job["last"].as_u64().ok_or_else(|| problem("missing signed batch last height"))?;
        let commitment: Hash32 = serde_json::from_value(job["commitment"].clone())?;
        let first_native_hash = serde_json::from_value(archived["audit"][0]["native_hash"].clone())?;
        check(raw["nonce"] == nonce && raw["hash"] == json!(hash)
            && serde_json::from_value::<Vec<u8>>(raw["raw"].clone())? == bytes
            && batch_services::frame::commitment(&bytes) == hash
            && cert["first_height"] == first && cert["last_height"] == last
            && cert["gpos"] == format!("0x{gpos}") && archived["audit"][0]["height"] == first
            && cert["commitment"] == batch_services::crypto::hex(commitment.as_bytes())
            && first <= last, "batch differs from the original signed job")?;
        Ok(Self { first, last, gpos: gpos.to_owned(), commitment, first_native_hash })
    }
}

struct LostL1Reply {
    lane: L1Lane,
    batch_id: u64,
    armed_tick_us: u64,
}

struct LiveX05 {
    case_id: String,
    gfr_b_inputs: Vec<reader_recovery::ReleasedInput>,
    gfr_b_cuts: BTreeMap<L1Position, (super::resume_suite::api::HistoricalCut, ResumeDelivery)>,
    held: Vec<HeldGfrB>,
    gfr_b_restart: Option<GfrBRestart>,
    d_b: LiveDX05,
}

#[derive(Default)]
struct LiveDX05 {
    inputs: Vec<reader_recovery::ReleasedInput>,
    target: Option<DBRecoveryTarget>,
    restart: Option<DBRestart>,
    held: Vec<(ResumeDelivery, HeldDB)>,
}

struct DBRecoveryTarget {
    pair: super::resume_suite::api::ResumePair,
    position: ReplayPosition,
    original: DBOriginal,
}

enum DBOriginal {
    L1(NamedDBBlock),
    Da { request: DaRequest, body: ResumeFileRef, reference: ResumeFileRef, delivery: ResumeDelivery },
}

impl DBOriginal {
    fn ledger_entry(&self) -> reader_recovery::ReleasedInput {
        let (kind, delivery, reference) = match self {
            Self::L1(block) => (reader_recovery::InputKind::L1, block.delivery, &block.reference),
            Self::Da { reference, delivery, .. } => (reader_recovery::InputKind::Da, *delivery, reference),
        };
        reader_recovery::ReleasedInput { reader: ResumeReader::DB, kind, delivery, raw_ref: reference.clone() }
    }
}

#[derive(Clone)]
struct NamedDBBlock {
    block: batch_services::accepted_view::FinalizedBlock,
    commands: [u64; 2],
    delivery: ResumeDelivery,
    reference: ResumeFileRef,
}

struct DBRestart {
    request: boundary::RestartRequest,
    stop_ref: ResumeFileRef,
    reopened_ref: Option<ResumeFileRef>,
    resumed: bool,
    continued: bool,
}

enum HeldDB {
    L1(u64),
    Da(DaRequest),
}

#[derive(Clone, Copy)]
struct FinalizedL1Source {
    slot: u64,
    tick_us: u64,
    command_id: Option<u64>,
}

impl FinalizedL1Source {
    const GENESIS: Self = Self { slot: 0, tick_us: 0, command_id: None };
}

enum HeldGfrB {
    L1(FinalizedL1Source),
    Ordering(FinalizedBlock, ResumeFileRef),
    Cut(PendingHistoricalCut),
}

struct GfrBRestart {
    request: boundary::RestartRequest,
    stop_ref: ResumeFileRef,
    genesis: poc_viewer_gfr::InitInput,
    cut: super::resume_suite::api::HistoricalCut,
    original_cut_at: ResumeDelivery,
    reopened: Option<(reader_recovery::StoppedGfr, ResumeFileRef)>,
}

impl LiveX05 {
    fn for_case(input: &super::resume_suite::config::BoundInput) -> Option<Self> {
        let case_id = &input.scenario.case_id;
        if !matches!(case_id.as_str(), "B1-x05-before-cut" | "B1-x05-after-apply" | "B1-x05-after-first-batch") {
            return None;
        }
        Some(Self { case_id: case_id.clone(), gfr_b_inputs: Vec::new(),
            gfr_b_cuts: BTreeMap::new(), held: Vec::new(), gfr_b_restart: None, d_b: LiveDX05::default() })
    }

    fn record_gfr_b(&mut self, kind: reader_recovery::InputKind, delivery: ResumeDelivery, raw_ref: ResumeFileRef) {
        if self.case_id == "B1-x05-after-apply" {
            self.gfr_b_inputs.push(reader_recovery::ReleasedInput {
                reader: ResumeReader::GfrB, kind, delivery, raw_ref,
            });
        }
    }

    fn record_d_b(&mut self, kind: reader_recovery::InputKind, delivery: ResumeDelivery, raw_ref: ResumeFileRef) {
        if self.case_id != "B1-x05-after-apply" {
            self.d_b.inputs.push(reader_recovery::ReleasedInput {
                reader: ResumeReader::DB, kind, delivery, raw_ref,
            });
        }
    }
}

struct LiveBoundary {
    selector: boundary::Boundary,
    receipt_stream: File,
    controls: BTreeMap<L1Position, BoundaryControl>,
    held_tx: Option<BoundaryTx>,
    batch_sources: Option<BoundaryBatchSources>,
    gfr_b_stream: Option<GfrBStream>,
    finalized_l1: BTreeMap<u64, (Hash32, ResumeFileRef, u64)>,
    held_reader_inputs: BTreeMap<u64, Vec<(ResumeDelivery, HeldGfrB)>>,
    recorded_reader_hold: bool,
    material_phase: Option<boundary::MaterialPhase>,
    gate_da: bool,
    gate_ordering: bool,
    reconcile_ordering: bool,
    reconcile_intent: Option<super::resume_suite::api::TxIntent>,
    x02: Option<LiveX02>,
    old_batch_drain: Option<OldBatchDrain>,
}

struct OldBatchDrain {
    arm: ResumeFileRef,
    commitment: Option<Hash32>,
    signer_samples: BTreeMap<ResumeReader, (u64, Arc<super::resume_suite::downstream::live::capability::CapabilitySample>)>,
}

struct LiveX02 {
    target: BatcherBoundaryTarget,
    hit: Option<ResumeFileRef>,
    continued: bool,
}

enum X02BatcherStep { Exit, Reopen, Continue }

struct T14Delivery {
    object: boundary::ReaderObject,
    reference: ResumeFileRef,
    origin: ResumeDelivery,
}

struct DirectedDa {
    request: DaRequest,
    body: ResumeFileRef,
    origin: ResumeDelivery,
}

struct BoundaryControl {
    pair: super::resume_suite::api::ResumePair,
    activation_us: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GfrBStream {
    L1,
    Watermark,
    Cut,
}

#[derive(Default)]
struct BoundaryBatchSources {
    positions: BTreeMap<String, (u64, u64)>,
    rows: BTreeMap<(u64, u64), (Hash32, Hash32)>,
}

impl BoundaryBatchSources {
    fn record_g(&mut self, prior: &PublicReplayState, state: &PublicReplayState, commit: &GCommit) -> M1Result<()> {
        let tag = poc_types::hex(&checked(poc_viewer_gfr::encode_position(&commit.position))?);
        let height = state.entries.last().map_or(state.genesis.anchor.block.height, |row| row.block.state.metadata.height);
        check(self.positions.insert(tag, (commit.after_branch, height)).is_none(), "duplicate batch source position")?;
        let begin = if prior.branch == state.branch { prior.entries.len() } else { 0 };
        for (index, entry) in state.entries.iter().enumerate().skip(begin) {
            let parent = index.checked_sub(1).map_or(state.genesis.native_hash, |i| state.entries[i].block.native_hash);
            self.rows.insert((state.branch, entry.block.state.metadata.height), (entry.block.native_hash, parent));
        }
        Ok(())
    }

    fn classify(&self, root: &Path, intent: &super::resume_suite::api::TxIntent) -> M1Result<boundary::TxClass> {
        let range = SignedBatchRange::read(
            root, &intent.raw_tx_ref, &intent.request_or_job_ref, intent.tx_hash, intent.nonce)?;
        self.classify_range(range)
    }

    fn classify_range(&self, range: SignedBatchRange) -> M1Result<boundary::TxClass> {
        let SignedBatchRange { first, last, gpos, first_native_hash, .. } = range;
        let &(branch, coverage) = self.positions.get(&gpos).ok_or_else(|| problem("signed batch has no committed G position"))?;
        let &(native_hash, parent_native_hash) = self.rows.get(&(branch, first))
            .ok_or_else(|| problem("signed batch has no committed first row"))?;
        check(last <= coverage && first_native_hash == native_hash,
            "signed batch has a different first row or G prefix")?;
        Ok(boundary::TxClass::Batch(boundary::BatchRange { branch, first, last, parent_native_hash }))
    }
}

fn require_original_cut_attachment(attached: bool) -> M1Result<()> {
    check(attached, "reopened GFR B did not accept its exact original cut")
}

fn finalized_control_position(raw: &Value, block: u64, tx: u64) -> M1Result<L1Position> {
    let quantity = |field: &str| raw[field].as_u64().ok_or_else(|| problem("missing actual control coordinate"));
    let control = L1Position { block: quantity("block")?, tx: quantity("tx")?, log: quantity("log")? };
    check(control.block == block && control.tx == tx,
        "finalized control position differs from its receipt")?;
    Ok(control)
}

struct BoundaryTx {
    origin: ResumeDelivery,
    release_block: u64,
    class: boundary::TxClass,
    intent: super::resume_suite::api::TxIntent,
}

impl BoundaryTx {
    fn matches(&self, intent: &super::resume_suite::api::TxIntent) -> bool {
        self.intent.lane == intent.lane && self.intent.action_id == intent.action_id
            && self.intent.tx_hash == intent.tx_hash && self.intent.nonce == intent.nonce
            && self.intent.raw_tx_ref == intent.raw_tx_ref
            && self.intent.request_or_job_ref == intent.request_or_job_ref
    }
}

impl LiveBoundary {
    fn open(attempt: &Path, root: &Path, input: &super::resume_suite::config::BoundInput)
        -> M1Result<Option<Self>> {
        let invocation = super::resume_suite::runtime_capture::bound_runtime_invocation(attempt)?;
        let bytes = super::force_suite::config::reference_bytes(attempt, &invocation)?;
        let envelope: Value = serde_json::from_slice(&bytes)?;
        if envelope["boundary_plan_ref"].is_null() { return Ok(None); }
        let selector = boundary::Boundary::load(attempt, &invocation, input)?;
        let receipt_stream = File::options().write(true).create_new(true)
            .open(root.join("boundary-receipts.jsonl"))?;
        let batch_sources = matches!(input.scenario.case_id.as_str(),
            "B1-recovery-b60" | "B1-recovery-b61" | "B1-recovery-b62").then(BoundaryBatchSources::default);
        let gfr_b_stream = match input.scenario.case_id.as_str() {
            "B1-l1-reader-delay" => Some(GfrBStream::L1),
            "B1-espresso-reader-delay" => Some(GfrBStream::Watermark),
            "B1-cut-reader-delay" => Some(GfrBStream::Cut),
            _ => None,
        };
        let material_phase = match input.scenario.case_id.as_str() {
            "B1-t14-fill-wait" => Some(boundary::MaterialPhase::Fill),
            "B1-t14-first-child-wait" => Some(boundary::MaterialPhase::FirstChild),
            _ => None,
        };
        Ok(Some(Self { selector, receipt_stream, controls: BTreeMap::new(), held_tx: None, batch_sources,
            gfr_b_stream, finalized_l1: BTreeMap::new(), held_reader_inputs: BTreeMap::new(),
            recorded_reader_hold: false, material_phase, gate_da:input.scenario.case_id == "DA-reader-wait",
            gate_ordering:matches!(input.scenario.case_id.as_str(), "E3b" | "E3b-reconcile"),
            reconcile_ordering:input.scenario.case_id == "E3b-reconcile", reconcile_intent:None,x02:None,old_batch_drain:None }))
    }

    fn write_receipts(&mut self, receipts: &[boundary::Receipt]) -> M1Result<()> {
        for receipt in receipts {
            serde_json::to_writer(&mut self.receipt_stream, receipt)?;
            self.receipt_stream.write_all(b"\n")?;
        }
        if !receipts.is_empty() {
            self.receipt_stream.sync_data()?;
        }
        Ok(())
    }

    fn observe(&mut self, at: ResumeDelivery, input: boundary::Observation<'_>) -> M1Result<boundary::Decision> {
        let decision = self.selector.observe(at, input)?;
        self.write_receipts(&decision.receipts)?;
        Ok(decision)
    }
}

struct LiveResume<'a> {
    governance: LiveGovernance<'a>,
    readers: BTreeMap<ResumeReader, SignerReplay>,
    probes: BTreeMap<(u64, RegionId), super::force_suite::governance::ProbeReport>,
    polls: BTreeSet<u64>,
    anchor_members: BTreeMap<RegionId, (u64, Pid)>,
    anchor_requests: BTreeMap<(ResumeReader, RegionId), (u64, u64, Hash32, u64)>,
    releases: BTreeMap<Hash32, ReleasedGovernanceTx>,
    active_control: Option<Hash32>,
    lost_replies: Vec<LostL1Reply>,
    batch_releases: BTreeMap<Hash32, ReleasedGovernanceTx>,
    applied_resume: Option<AppliedResume>,
    completed_recovery: Option<RecoveryEndpoint>,
    capability_sample: Option<CapabilityAttempt>,
    capability_revision: u64,
    pending_cuts: Vec<PendingHistoricalCut>,
    cut_witnesses: BTreeMap<(ResumeReader, L1Position), CutWitness>,
    boundary: Option<LiveBoundary>,
    x05: Option<LiveX05>,
    authority_capture_seq: Option<u64>,
    authority_record_ref: Option<ResumeFileRef>,
    frozen: Option<FrozenResumePrefix>,
}

struct AppliedResume {
    position: L1Position,
    branch: u64,
    target_height: u64,
}

struct RecoveryEndpoint {
    tick_us: u64,
    branch: u64,
    height: u64,
    reference: ResumeFileRef,
}

#[derive(Clone, Copy)]
enum ResumeStop {
    RecoveryEndpoint,
    HardLimit,
    EventLimit,
}

#[derive(Debug)]
struct ResumeEventLimit;

impl std::fmt::Display for ResumeEventLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RESUME event limit reached before the recovery endpoint was sealed")
    }
}

impl std::error::Error for ResumeEventLimit {}

struct FrozenResumePrefix {
    reference: ResumeFileRef,
    hashes: Vec<(u64, Hash32)>,
}

struct ResumeL1Gates {
    mining: bool,
    finality: bool,
    mine_offered: u64,
    finality_offered: u64,
    included_ticks: BTreeMap<u64, u64>,
    next_finality_tick: u64,
    retry_tick: Option<u64>,
}

struct ResumeFaultGates {
    reachability: [u8; 3],
    participation: [u8; 3],
    signer_running: [bool; 3],
    worker_anchors: BTreeSet<(Pid, u64)>,
    publisher_paths: BTreeSet<(ResumeReader, RegionId)>,
    signer_inputs: BTreeMap<ResumeReader, Vec<(ResumeDelivery, HeldSignerInput)>>,
}

enum HeldSignerInput {
    Governance(SignerInput),
    Ordering(FinalizedBlock, ResumeFileRef),
    L1(u64),
    Cut(PendingHistoricalCut),
    Capability(Arc<super::resume_suite::downstream::live::capability::CapabilitySample>),
}

impl Default for ResumeFaultGates {
    fn default() -> Self {
        Self {
            reachability: [31; 3], participation: [31; 3], signer_running: [true; 3],
            worker_anchors: BTreeSet::new(), publisher_paths: BTreeSet::new(),
            signer_inputs: BTreeMap::new(),
        }
    }
}

impl Default for ResumeL1Gates {
    fn default() -> Self {
        Self { mining: true, finality: true, mine_offered: 0, finality_offered: 0,
            included_ticks: BTreeMap::new(), next_finality_tick: 0, retry_tick: None }
    }
}

struct PendingHistoricalCut {
    cut: super::resume_suite::api::HistoricalCut,
    produced: ResumeDelivery,
    delivered: Option<ResumeDelivery>,
}

#[derive(Clone, serde::Serialize)]
struct CutWitness {
    source_reader: ResumeReader,
    cut_ref: ResumeFileRef,
    receipt_ref: ResumeFileRef,
    produced: ResumeDelivery,
    delivered: ResumeDelivery,
    verified: ResumeDelivery,
}

struct Hub<'a> {
    root: PathBuf,
    trace: File,
    frames: File,
    public: Public,
    workers: Vec<Worker>,
    source: Hash32,
    now: Key,
    next_id: u64,
    next_step: u64,
    trace_seq: u64,
    events: BTreeMap<Key, Event>,
    timers: BTreeMap<(u32, u64), p::Timer>,
    routes: BTreeMap<Route, (u64, usize)>,
    held_routes: HeldRoutes,
    attempts: BTreeMap<Vec<u8>, RouteAttempts>,
    scheduled_work: BTreeSet<(u32, Vec<u8>)>,
    history: Vec<AnchorStep>,
    publication_pending: bool,
    force: bool,
    wall_pause_ms: u64,
    l1: Option<l1::Port>,
    reader_b: l1::Reader,
    scenario: Option<Scenario>,
    governors: Vec<gov::Signer>,
    advertised_l1: Option<u64>,
    governance_intent: Option<gov::Request>,
    governance_signatures: BTreeMap<usize, Value>,
    pending_control: bool,
    submitted_control: Option<String>,
    governance_applied: bool,
    contrast_complete: bool,
    resume: bool,
    resume_probe: bool,
    derived_head: Option<ExecutionAnchor>,
    conflict_seen: bool,
    included_cursor: u64,
    m5: Option<m5::Mode>,
    m5_held: Option<(u32, ActionId, BridgeResult)>,
    m5_eligibility: Option<(u64, gov::Request)>,
    m5_solution: Option<m5::Solution>,
    suite: Option<g1::Runtime>,
    upstream: Option<UpstreamRuntime>,
    live: Option<LiveResume<'a>>,
    capture: Option<RuntimeCapture>,
    upstream_polls: BTreeSet<u64>,
    resume_l1_gates: ResumeL1Gates,
    resume_stop: Option<ResumeStop>,
    resume_fault_attempts: BTreeSet<u64>,
    resume_fault_destinations: BTreeSet<(u64, String)>,
    resume_fault_gates: ResumeFaultGates,

}

pub(crate) async fn run(root: PathBuf, force: bool, wall_pause_ms: u64, scenario: Option<Scenario>, resume:bool, m5: Option<m5::Mode>) -> M1Result<()> {
    run_mode(root, force, wall_pause_ms, scenario, resume, m5, None, false, None).await
}

pub(crate) async fn run_suite(root: PathBuf, input: RunInput, package: PathBuf) -> M1Result<()> {
    run_mode(root, true, 0, None, false, None, Some((input, package)), false, None).await
}

pub(crate) async fn run_resume_probe(root: PathBuf) -> M1Result<()> {
    run_mode(root, true, 0, None, true, None, None, true, None).await
}

pub(crate) async fn run_resume_upstream(root: PathBuf, input: UpstreamRun) -> M1Result<()> {
    run_mode(root, true, 0, None, false, None, None, false, Some(input)).await
}

async fn run_mode(root: PathBuf, force: bool, wall_pause_ms: u64, scenario: Option<Scenario>, resume:bool, m5: Option<m5::Mode>,
    args: Option<(RunInput, PathBuf)>, resume_probe: bool, upstream: Option<UpstreamRun>) -> M1Result<()> {
    fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let (public, suite, upstream) = if let Some(run) = upstream {
        let (public, runtime) = run.start(&root)?;
        (public, None, Some(runtime))
    } else if let Some((input, package)) = args {
        let public=Public::new_suite(&root, &input)?;
        let suite=g1::Runtime::new(&root,&input,&package,&public)?;
        (public,Some(suite),None)
    } else {
        (Public::new_mode(&root, force, scenario.is_some(),resume,m5.is_some())?, None, None)
    };
    let governors = if m5.is_some() {
        (0..3).map(|id|gov::Signer::resumable(id, &public.replay)).collect::<M1Result<_>>()?
    } else if scenario.is_some() {
        (0..3).map(|id| gov::Signer::new(id, &public.replay)).collect::<M1Result<_>>()?
    } else {
        Vec::new()
    };
    let source = Hash32::new(hash_parts(b"PoC/M1/GFR/source/v1", &[SOURCE, public.public_l1().source_id()]));
    let l1 = if force && suite.is_none() && upstream.is_none() {
        Some(l1::Port::start(&root, Hash32::new(*public.inputs.config.reference()?.as_bytes()))?)
    } else {
        None
    };
    let governance_inputs = upstream.as_ref().filter(|run| run.formal).map(|_| public.inputs.clone());
    let mut capture = None;
    let live = if let (Some(inputs), Some(run)) = (&governance_inputs, &upstream) {
        let attempt = root.parent().ok_or_else(|| problem("attempt directory missing"))?;
        let governs = LiveGovernance::open(attempt, LiveConfig {
            public: &inputs.config, registry: &inputs.registry, run_id: Hash32::new(run.run_id),
            probe_origin_us: 0, sequence_window_blocks: run.input.profile.sequence_window_blocks,
            expiry_us: run.input.profile.expire_us, grace_us: run.input.profile.session_end_grace_us,
            espresso_source: SOURCE.to_vec(), capacity: public.ordering_capacity(),
            policy_history_ref: run.input.profile.materials.policy_history.clone(),
        }, &run.l1)?;
        let readers = [ResumeReader::GfrB, ResumeReader::Signer0, ResumeReader::Signer1, ResumeReader::Signer2]
            .into_iter().map(|reader| Ok((reader, SignerReplay {
                public: super::public::DeliveryPublicReader::for_resume(l1_reader_name(reader), &public.replay, public.ordering_capacity())?,
                latest_record: None, wait: None,
            }))).collect::<M1Result<_>>()?;
        capture = Some(RuntimeCapture::open(attempt, &run.input.scenario.run_id, &run.input.profile, &run.genesis_ref)?);
        let boundary = LiveBoundary::open(attempt, &root, &run.input)?;
        let x05 = LiveX05::for_case(&run.input);
        check(x05.is_none() || boundary.is_some(), "X05 invocation lacks a bound restart plan")?;
        Some(LiveResume { governance: governs, readers, probes: BTreeMap::new(),
            polls: BTreeSet::new(), anchor_members: BTreeMap::new(), anchor_requests: BTreeMap::new(), releases: BTreeMap::new(), active_control: None, lost_replies: Vec::new(), batch_releases: BTreeMap::new(), applied_resume: None, completed_recovery: None, capability_sample: None, capability_revision: 0, pending_cuts: Vec::new(), cut_witnesses: BTreeMap::new(), boundary, x05,
            authority_capture_seq: None, authority_record_ref: None, frozen: None })
    } else { None };
    let mut hub = Hub {
        trace: File::options()
            .write(true)
            .create_new(true)
            .open(root.join("trace.jsonl"))?,
        frames: File::options()
            .write(true)
            .create_new(true)
            .open(root.join("frames.bin"))?,
        root,
        public,
        source,
        workers: Vec::new(),
        now: Key {
            tick: 0,
            wave: 0,
            tie: [0; 32],
            id: 0,
        },
        next_id: 0,
        next_step: 0,
        trace_seq: 0,
        events: BTreeMap::new(),
        timers: BTreeMap::new(),
        routes: BTreeMap::new(),
        held_routes: BTreeMap::new(),
        attempts: BTreeMap::new(),
        scheduled_work: BTreeSet::new(),
        history: Vec::new(),
        publication_pending: false,
        force, wall_pause_ms, l1,
        reader_b: if resume {l1::Reader::resumable()} else if scenario.is_some() { l1::Reader::regional() } else { l1::Reader::default() },
        scenario,
        governors,
        advertised_l1: None,
        governance_intent: None,
        governance_signatures: BTreeMap::new(),
        pending_control: false,
        submitted_control: None,
        governance_applied: false,
        contrast_complete: false,
        resume, resume_probe, derived_head:None, conflict_seen:false, included_cursor:0,
        m5, m5_held:None, m5_eligibility:None, m5_solution:None,
        suite, upstream, live, capture, upstream_polls: BTreeSet::new(), resume_l1_gates: ResumeL1Gates::default(),
        resume_stop: None, resume_fault_attempts: BTreeSet::new(), resume_fault_destinations: BTreeSet::new(),
        resume_fault_gates: ResumeFaultGates::default(),
    };
    let execution = hub.run_inner().await;
    let exits = hub.reap(execution.is_ok()).await;
    let execution = match execution {
        Err(error) if error.is::<ResumeEventLimit>() => {
            hub.resume_stop = Some(ResumeStop::EventLimit);
            Ok(())
        }
        result => result,
    };
    let l1 = hub.l1.take().map_or(Ok(()), l1::Port::finish);
    let result = execution.and(exits).and(l1).and_then(|()| hub.complete());
    if let Err(error) = &result {
        hub.log("RunFailed", None, json!({"reason": error.to_string()}))?;
    }
    hub.trace.sync_all()?;
    hub.frames.sync_all()?;
    if let Some(suite) = hub.suite.take() {
        let g1::Runtime {l1, governance, evidence, end, ..}=suite;
        drop(governance);
        let finished = l1.finish();
        let stopped = if result.is_ok() && finished.is_ok() { end.stopped.map_or("REJECT", |stop|stop.reason) }
            else if result.as_ref().err().is_some_and(|error| error.is::<EspressoCapacityExceeded>()
                || (hub.public.ordering_capacity() == sim_espresso::LogCapacity::LONG && long_capacity_error(error.as_ref()))
                || error.to_string().contains("scheduler bound")) { "RESOURCE_LIMIT" }
            else { "REJECT" };
        let sealed = evidence.seal(stopped);
        return result.and(finished).and(sealed);
    }
    if hub.upstream.is_some() {
        let sealed = hub.seal_resume_capture(result.is_ok());
        drop(hub.live.take());
        let finished = hub.upstream.take().expect("RESUME runtime").l1.finish();
        return result.and(sealed).and(finished);
    }
    result
}

impl Hub<'_> {
    fn log(&mut self, kind: &str, node: Option<u32>, detail: Value) -> M1Result<()> {
        self.trace_seq += 1;
        serde_json::to_writer(
            &mut self.trace,
            &json!({
                "seq": self.trace_seq, "event_id": self.now.id, "tick_us": self.now.tick,
                "kind": kind, "pid": node, "detail": detail,
            }),
        )?;
        self.trace.write_all(b"\n")?;
        if let Some(suite) = &mut self.suite && !matches!(kind,"WorkerSpawn" | "WorkerExit") {
            let recipient = node.map_or_else(|| "hub".to_owned(), |id| format!("worker-{id}"));
            let outcome = if kind.ends_with("Withheld") || kind == "WorkWithheld" { TraceOutcome::Wait }
                else if kind == "RunFailed" { TraceOutcome::Reject } else { TraceOutcome::Committed };
            suite.evidence.record(self.now.tick, "hub", &recipient, kind,
                &json!({"hub_seq":self.trace_seq,"causal_event_id":self.now.id,"pid":node,"detail":detail}), outcome)?;
        }
        Ok(())
    }

    fn schedule(&mut self, tick: u64, event: Event) -> M1Result<()> {
        let max = self.upstream.as_ref().map_or_else(
            || self.suite.as_ref().map_or(MAX_EVENTS, |suite| suite.max_events),
            |run| run.input.profile.limits.max_events,
        );
        check(tick >= self.now.tick, "M1 scheduler time regression")?;
        self.check_event_capacity(max)?;
        self.next_id += 1;
        let key = Key {
            tick,
            wave: if tick == self.now.tick {
                self.now.wave + 1
            } else if !matches!(&event, Event::ResumeFault(..)) && self.upstream.as_ref().is_some_and(|run|
                run.input.scenario.fault_batches.iter().any(|batch| matches!(batch.trigger, ResumeTrigger::Tick { tick_us } if tick_us == tick))) {
                1
            } else if !matches!(&event, Event::SuiteFault(_)) && self.suite.as_ref().is_some_and(|suite|
                suite.fault_input.iter().any(|input| input.batch.tick_us == tick)) {
                1
            } else {
                0
            },
            tie: if matches!(&event, Event::SuiteFault(_) | Event::ResumeFault(..)) { [0; 32] } else { wire::tie_hash(SEED, self.next_id) },
            id: self.next_id,
        };
        self.events.insert(key, event);
        Ok(())
    }

    fn resume_requires_next_regular(&self) -> bool {
        self.upstream.as_ref().is_some_and(|run| run.formal && run.input.scenario.end.stop
            == super::resume_suite::config::StopCondition::BothDVerifyNextRegular)
    }

    fn check_event_capacity(&self, limit: u64) -> M1Result<()> {
        if self.next_id >= limit && self.resume_requires_next_regular() {
            return Err(Box::new(ResumeEventLimit));
        }
        check(self.next_id < limit, "M1 scheduler bound")
    }

    fn resume_signer_running(&self, reader: ResumeReader) -> bool {
        RESUME_SIGNERS.iter().position(|member| *member == reader)
            .is_none_or(|id| self.resume_fault_gates.signer_running[id])
    }

    fn resume_region_member_allowed(mask: [u8; 3], pid: Pid) -> bool {
        mask[usize::from(pid.region().get())] & (1 << pid.member().get()) != 0
    }

    fn resume_worker_participates(&self, node: u32) -> bool {
        Self::resume_region_member_allowed(self.resume_fault_gates.participation, self.workers[node as usize].pid)
    }

    async fn spawn(&mut self) -> M1Result<()> {
        let binary = std::env::current_exe()?;
        let descriptor = initial_descriptor(&self.public.replay)?.clone();
        let public_config = self.public.inputs.config.clone();
        let genesis_bytes = descriptor.encode_checked()?;
        durable_file(&self.root.join("genesis-descriptor.bin"), &genesis_bytes)?;
        let mut profile = json!({
                "schema": "M1-HEALTHY-SMOKE-1", "seed": SEED, "start_us": START_US,
                "cutoff_us": CUT_US, "announcement_us": parameters().announcement_us,
                "grace_us": GRACE_US, "expiry_us": EXPIRY_US, "clock_rpc_one_way_us": CLOCK_TRANSIT_US,
                "clock_refresh_us": REFRESH_US, "clock_lease_us": LEASE_US,
                "epsilon_us_by_member": [-1000,-500,0,500,1000],
                "link_delay_us": LINK_US, "work_us": WORK_US, "local_enter_spacing_us": STARTUP_SKEW_US,
                "publisher_link_us": PUBLIC_LINK_US, "espresso_finalize_delay_us": FINALIZE_US,
            });
        if self.force {
            profile["schema"] = json!("M2-HEALTHY-FORCE-1");
            profile["force"] = json!({
                "submit_us": l1::SUBMIT_US, "act_us": l1::ACT_US, "force_init_us": 3 * SECOND,
                "l1_slot_us": l1::L1_SLOT_US, "l1_finality_us": l1::FINALITY_US,
                "worker_l1_projection": "reg-a-height-timestamp-v1",
                "worker_l1_visibility_lag_us": l1::WORKER_VISIBILITY_LAG_US,
                "l1_source": std::str::from_utf8(l1::SOURCE)?,
                "target_beta": 0, "stop_height": self.stop_height(),
                "t_replay_us": 100_000, "t_state_us": 500_000, "t_produce_us": 500_000,
                "t_pack_us": 50_000, "t_pub_us": 200_000, "t_e_us": SECOND, "delta_ts_us": SECOND,
            });
        }
        if let Some(scenario) = self.scenario {
            profile["schema"] = json!("M3-AUTO-FORCE-1");
            profile["expiry_us"] = json!(30 * SECOND);
            profile["cutoff_us"] = json!(60 * SECOND);
            profile["auto_force"] = json!({
                "scenario":scenario.name(), "outage_us":gov::OUTAGE, "heartbeat_us":gov::HEARTBEAT,
                "poll_us":gov::POLL, "stall_us":2 * SECOND, "committee":3, "threshold":gov::THRESHOLD,
                "reader_delays_us":[0,10000,20000], "sign_us":gov::SIGN_US,
                "broadcast_us":gov::BROADCAST_US,
            });
            profile.as_object_mut().expect("profile object").remove("force");
        }
        if self.resume {
            profile["schema"]=json!(if self.resume_probe { "RS01-NATIVE-RESUME-PROBE-1" } else { "M4-D-RESUME-1" });
            profile["expiry_us"]=json!(30*SECOND);
            profile["cutoff_us"]=json!(60*SECOND);
            profile["resume"]=json!({"sequence_window_blocks":4,"submit_us":17*SECOND,
                "target_height":20,"origin":9,"threshold":2,"heartbeat_us":gov::HEARTBEAT});
            if self.resume_probe { profile["resume"]["stop_height"] = json!(self.stop_height()); }
            profile.as_object_mut().expect("profile").remove("force");
        }
        if let Some(mode)=self.m5 {
            profile["schema"]=json!("M5-AUTO-RESUME-1");
            profile["expiry_us"]=json!(m5::EXPIRY_US);
            profile["clock_rpc_one_way_us"]=json!(mode.transit());
            profile["resume"]=json!({"sequence_window_blocks":4,"heartbeat_us":gov::HEARTBEAT});
            profile["auto_resume"]=json!({"scenario":mode.name(),"stall_us":mode.stall(),
                "recover_us":mode.recovery(),"clock_rpc_one_way_us":mode.transit(),
                "poll_us":gov::POLL,"sign_us":gov::SIGN_US,"broadcast_us":gov::BROADCAST_US,
                "governance_readers":m5::SIGNER_READERS,"reader_delays_us":[0,10_000,20_000],
                "threshold":2,"t_prep_us":m5::PREP_US,"t_ready_us":m5::READY_US,
                "epsilon_us":m5::EPSILON_US});
        }
        if let Some(suite)=&self.suite {
            profile = json!({"schema":"force-native-runtime-v1","run_id":poc_types::hex(&suite.run_id),
                "profile_hash":poc_types::hex(&suite.profile_hash),"profile_ref":"inputs/profile.json",
                "native_config_ref":public_config.reference()?,"native_config_hash_rule":"PoC/M1/runtime/v1(configRef)",
                "native_codec":"rotation.native.v1","trace_identity":"collector event ids; Grant/Ack original event_id in native_frame",
                "clock_and_links":suite.clocks,"hard_end_us":suite.end.condition.hard_end_us,"end":suite.end.condition,"seed":SEED});
        }
        durable_file(&self.root.join("profile.json"), &serde_json::to_vec_pretty(&profile)?)?;
        for number in 0..15u8 {
            let pid = Pid::new(number)?;
            let node = u32::from(number);
            let dir = self.root.join(format!("worker-{node}"));
            fs::create_dir(&dir)?;
            fs::create_dir(dir.join("manager"))?;
            let manager = Manager::with_capacity(
                ManagerBinding {
                    manager_id: Hash32::new(hash_parts(
                        b"PoC/M1/manager/v1",
                        &[public_config.reference()?.as_bytes(), &[number]],
                    )),
                    worker: pid,
                    public_config: public_config.reference()?,
                    gfr_source: self.source,
                    preparation_version: 1,
                },
                public_config.clone(),
                VerifiedGenesis {
                    descriptor: descriptor.clone(),
                    source_ref: Hash32::new(hash_parts(
                        b"PoC/M1/manager-genesis/v1",
                        &[&genesis_bytes],
                    )),
                },
                self.public.ordering_capacity(),
            )?;
            let mut child = Command::new(&binary);
            let long = self.long_install();
            child
                .arg(if self.n64_install_codec() { N64_WORKER_MODE } else if long { "--force-suite-long-worker" }
                    else if self.multi_cid() { "--force-suite-worker" } else if self.scenario.is_some() || self.m5.is_some()
                    { "--auto-force-worker" } else { "--worker" })
                .arg(node.to_string())
                .arg(&dir);
            if long {
                child.arg(serde_json::to_string(&self.suite_binding().expect("bound long suite"))?);
            }
            child.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(File::create(dir.join("stderr.log"))?)
                .kill_on_drop(true);
            let mut child = child.spawn()?;
            let os_pid = child.id().ok_or_else(|| problem("missing spawned PID"))?;
            let tx = child
                .stdin
                .take()
                .ok_or_else(|| problem("missing worker input pipe"))?;
            let rx = child
                .stdout
                .take()
                .ok_or_else(|| problem("missing worker output pipe"))?;
            let proc_stat = fs::read_to_string(format!("/proc/{os_pid}/stat"))?;
            self.workers.push(Worker {
                pid,
                os_pid,
                child,
                tx: Some(tx),
                rx,
                manager,
                config: None,
                next_config: None,
                launched: false,
                pending_prepare: None,
                join_not_before: BTreeMap::new(),
                local_ready: false,
                last_manager_time_us: 0,
                route_clock: None,
                sample_seq: 0,
                request_seq: 0,
                steps: 0,
                terminal: false,
                offline: false,
                last_work: None,
                regional: Regional::default(),
                local_stop_ack:None,
            });
            self.log(
                "WorkerSpawn",
                Some(node),
                json!({
                    "os_pid": os_pid, "region": pid.region(), "member": pid.member(),
                    "identity_key": self.public.finality.0.registry().entry(pid).identity_key,
                    "signer_index": self.public.finality.0.registry().signer_index(pid),
                    "proc_stat": proc_stat.trim(), "wall_time_ns": wall_time_ns(),
                }),
            )?;
            if node < 5 {
                self.schedule(
                    START_US + u64::from(node) * STARTUP_SKEW_US,
                    Event::Actions(node),
                )?;
            }
        }
        Ok(())
    }

    async fn reap(&mut self, healthy: bool) -> M1Result<()> {
        let mut successful = true;
        for node in 0..self.workers.len() {
            let early_status = self.workers[node].child.try_wait()?;
            if healthy && (self.scenario.is_some() || self.m5.is_some() || self.multi_cid()) && early_status.is_none()
                && !self.workers[node].offline && !self.workers[node].launched
            {
                self.send(node as u32, IDLE_RETIRE).await?;
                self.log("IdleRetire", Some(node as u32), json!({"assigned":false}))?;
            }
            let worker = &mut self.workers[node];
            worker.tx.take();
            if !healthy && early_status.is_none() {
                let _ = worker.child.start_kill();
            }
            let status = tokio::time::timeout(WATCHDOG, worker.child.wait()).await??;
            let expected = healthy && if worker.offline { !status.success() } else { status.success() && early_status.is_none() };
            successful &= expected;
            let os_pid = worker.os_pid;
            self.log("WorkerExit", Some(node as u32), json!({
                "os_pid": os_pid, "exit": status.code(), "expected": expected,
                "wall_time_ns": wall_time_ns(),
            }))?;
        }
        check(successful || !healthy, "unplanned M1 worker exit")
    }
}

#[derive(Debug)]
struct LongInstallCapacity { actual: usize }

impl std::fmt::Display for LongInstallCapacity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "long M1 installation frame capacity: {} bytes exceeds {}", self.actual, LONG_INSTALL_FRAME)
    }
}
impl std::error::Error for LongInstallCapacity {}

fn long_capacity_error(error: &(dyn std::error::Error + 'static)) -> bool {
    use poc_session_manager::{CapacityKind, ManagerError};
    error.is::<LongInstallCapacity>() || matches!(error.downcast_ref::<poc_viewer_gfr::GfrError>(),
        Some(poc_viewer_gfr::GfrError::ReplayCapacity { .. }))
        || matches!(error.downcast_ref::<poc_publication_bridge::BridgeError>(),
            Some(poc_publication_bridge::BridgeError::RetainedCapacity { .. }))
        || matches!(error.downcast_ref::<poc_publisher::PublisherError>(),
            Some(poc_publisher::PublisherError::Store(poc_publisher::StoreError::SnapshotCapacity { .. })))
        || matches!(error.downcast_ref::<ManagerError>(),
            Some(ManagerError::Capacity { kind: CapacityKind::Programs | CapacityKind::Sessions |
                CapacityKind::Branches | CapacityKind::Records | CapacityKind::Actions | CapacityKind::Results, .. }))
}

fn wall_time_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("valid diagnostic wall time")
        .as_nanos() as u64
}

fn action_id(id: ActionId) -> Value {
    json!({"manager_id": id.manager_id, "worker": id.worker,
        "revision": id.origin_revision, "ordinal": id.ordinal})
}

fn persist_guard_only_close(
    worker_dir: &Path,
    manager: &Manager,
    intent: &ActionIntent,
    at: Key,
    has_target_config: bool,
) -> M1Result<(ActionReceipt, String)> {
    let ActionKind::Close { cid, instance_ref: None, cause } = &intent.kind else {
        return Err(problem("guard-only Close requires an absent instance reference"));
    };
    let view = manager.view();
    check(
        !has_target_config
            && view.guards().terminal(*cid) == Some(*cause)
            && view.program(*cid).is_some_and(|program| program.instance_ref.is_none()
                && program.prepared.is_none() && !program.entered)
            && view.action(intent.id).is_some_and(|action| action.status == ActionStatus::Pending
                && action.intent == *intent),
        "guard-only Close conflicts with the committed program or worker installation",
    )?;
    let id = intent.id;
    let manager_path = format!("manager/{:04}.json", id.origin_revision);
    let manager_bytes = fs::read(worker_dir.join(&manager_path))?;
    let manager_ref = Hash32::new(hash_parts(b"PoC/M1/manager-commit/v1", &[&manager_bytes]));
    let bytes = serde_json::to_vec(&json!({
        "action":action_id(id), "cid":cid, "cause":format!("{cause:?}"),
        "instance_ref":null, "tick_us":at.tick, "event_id":at.id,
        "manager_commit":{"path":manager_path,"commit_ref":manager_ref},
    }))?;
    let path = format!("close-guard-{:04}-{}.json", id.origin_revision, id.ordinal);
    durable_file(&worker_dir.join(&path), &bytes)?;
    let receipt_ref = Hash32::new(hash_parts(b"PoC/M1/guard-only-close/v1", &[&bytes]));
    Ok((ActionReceipt { id, receipt_ref, outcome: ReceiptOutcome::Closed { instance_ref: None } }, path))
}

impl Hub<'_> {
    fn commit_manager(&mut self, node: u32, input: ManagerInput) -> M1Result<()> {
        let worker = &mut self.workers[node as usize];
        let now = worker.last_manager_time_us;
        let outcome = worker.manager.plan(input, now)?;
        let PlanOutcome::Planned(delta) = outcome else {
            return Err(problem(format!(
                "M1 Manager unchanged or waited: {outcome:?}"
            )));
        };
        let cause = &delta.cause().input;
        let (kind, detail) = match cause {
            ManagerInput::ConsumeRecord(input) | ManagerInput::ConsumeResume {input,..} => (
                "Replay",
                json!({
                    "source_seq": input.seq, "source": input.source, "record_id": input.validation_ref,
                    "position": input.record.position,
                }),
            ),
            ManagerInput::PreparationCompleted(prepared) => (
                "Prepared",
                json!({
                    "action": action_id(prepared.prepare_action), "cid": prepared.cid,
                    "anchor": prepared.anchor, "execution_ref": prepared.execution_ref,
                    "instance_ref": prepared.instance_ref, "provenance_ref": prepared.provenance_ref,
                }),
            ),
            ManagerInput::Receipt(receipt) => (
                "Receipt",
                json!({
                    "action": action_id(receipt.id), "receipt_ref": receipt.receipt_ref,
                    "outcome": format!("{:?}", receipt.outcome),
                }),
            ),
            ManagerInput::ClockReady {
                generation,
                basis_ref,
            } => (
                "ClockReady",
                json!({"generation": generation, "basis_ref": basis_ref}),
            ),
            ManagerInput::ClockUnsafe { basis_ref } => (
                "ClockUnsafe",
                json!({"basis_ref": basis_ref}),
            ),
            ManagerInput::ObserveTime => ("ObserveTime", json!({"local_time_us":now})),
            ManagerInput::Schedule(session) => ("Schedule", json!({"session": session})),
            ManagerInput::RetainResult {
                key,
                verified_result_ref,
            } => (
                "RetainResult",
                json!({"cid":key.cid, "physical_id":key.block_hash, "result_ref":verified_result_ref}),
            ),
            _ => return Err(problem("unexpected Manager input for healthy smoke")),
        };
        let intents = delta
            .intents()
            .iter()
            .map(|intent| {
                json!({
                    "id": action_id(intent.id), "kind": format!("{:?}", intent.kind),
                })
            })
            .collect::<Vec<_>>();
        let revision = delta.target_revision();
        let bytes = serde_json::to_vec(&json!({
            "revision": revision, "local_time_us": now, "decision": kind, "input": detail,
            "intents": intents, "event_id": self.now.id,
        }))?;
        let durable_ref = Hash32::new(hash_parts(b"PoC/M1/manager-commit/v1", &[&bytes]));
        let path = self
            .root
            .join(format!("worker-{node}/manager/{revision:04}.json"));
        durable_file(&path, &bytes)?;
        let receipt = CommitRef::for_delta(&delta, durable_ref);
        checked(worker.manager.accept_commit(delta, receipt))?;
        self.log(
            "ManagerCommitted",
            Some(node),
            json!({
                "revision": revision, "local_time_us": now, "decision": kind,
                "input": detail, "intents": intents, "commit_ref": durable_ref,
            }),
        )
    }

    fn manager_receipt(
        &mut self,
        node: u32,
        id: ActionId,
        hash: Hash32,
        outcome: ReceiptOutcome,
    ) -> M1Result<()> {
        self.commit_manager(
            node,
            ManagerInput::Receipt(ActionReceipt {
                id,
                receipt_ref: hash,
                outcome,
            }),
        )
    }

    async fn manager_actions(&mut self, node: u32) -> M1Result<()> {
        let worker = &self.workers[node as usize];
        if worker.offline || ((self.scenario.is_some() || self.resume) && node < 5 && worker.config.is_none()
            && self.now.tick < START_US + u64::from(node) * STARTUP_SKEW_US)
        {
            return Ok(());
        }
        let multi_cid = self.multi_cid();
        loop {
            let worker = &self.workers[node as usize];
            let intent = worker
                .manager
                .dispatchable(worker.last_manager_time_us)
                .into_iter()
                .find(|intent| {
                    if !self.resume_worker_participates(node)
                        && matches!(intent.kind, ActionKind::Create { .. } | ActionKind::Prepare { .. }
                            | ActionKind::Enter { .. } | ActionKind::SelectBack { .. }) {
                        return false;
                    }
                    join_dispatchable(&worker.join_not_before, &intent.kind, self.now.tick)
                        && match intent.kind {
                            ActionKind::Prepare { cid, .. } => {
                                let withheld = worker.manager.view().program(cid).is_some_and(|entry| {
                                    let descriptor = &entry.descriptor;
                                    descriptor.plan.cause == BoundaryCause::Resume
                                        && self.resume_fault_gates.worker_anchors.contains(&(worker.pid, descriptor.anchor.block.height))
                                });
                                !withheld && worker.pending_prepare.is_none()
                                    && (!multi_cid || worker.next_config.is_none() || worker.terminal)
                            }
                            ActionKind::Publish { .. } => false,
                            _ => true,
                        }
                })
                .cloned();
            let Some(intent) = intent else {
                return Ok(());
            };
            let id = intent.id;
            match intent.kind.clone() {
                ActionKind::Create {
                    descriptor,
                    provenance_ref,
                } => {
                    check(
                        self.workers[node as usize].config.is_none()
                            || (multi_cid && self.workers[node as usize].next_config.is_none()),
                        "duplicate M1 instance installation",
                    )?;
                    let bytes = descriptor.encode_checked()?;
                    let instance = Hash32::new(hash_parts(
                        b"PoC/M1/instance/v1",
                        &[&node.to_be_bytes(), &bytes, provenance_ref.as_bytes()],
                    ));
                    let dir = self.root.join(format!("worker-{node}"));
                    let file = if multi_cid { format!("descriptor-{}.bin", poc_types::hex(descriptor.cid.as_bytes())) } else { "descriptor.bin".into() };
                    durable_file(&dir.join(file), &bytes)?;
                    let mut cfg = Resolved::normal(&self.public.finality.0, &descriptor)?;
                    if let Some(run) = self.suite_binding() { run.bind(&mut cfg); }
                    let worker = &mut self.workers[node as usize];
                    if worker.config.is_some() { worker.next_config = Some(Arc::new(cfg)); }
                    else { worker.config = Some(Arc::new(cfg)); }
                    self.log("Create", Some(node), json!({"action": action_id(id), "cid": descriptor.cid,
                        "descriptor": descriptor, "instance_ref": instance, "public_record_ref": provenance_ref}))?;
                    self.manager_receipt(
                        node,
                        id,
                        instance,
                        ReceiptOutcome::Created {
                            instance_ref: instance,
                        },
                    )?;
                }
                ActionKind::Prepare { cid, .. } => {
                    let join_not_before_us = self.workers[node as usize].join_not_before.get(&cid).copied();
                    let descriptor = self.workers[node as usize]
                        .manager
                        .view()
                        .program(cid)
                        .ok_or_else(|| problem("unknown Prepare cid"))?
                        .descriptor
                        .clone();
                    let install = if self.resume_probe || self.upstream.is_some() {
                        self.public.install_resume_lineage(descriptor, self.history.clone(), self.now.tick)?
                    } else {
                        self.public.install(descriptor, self.history.clone(), self.now.tick)?
                    };
                    let frame = if self.workers[node as usize].launched && multi_cid {
                        serde_json::to_vec(&install)?
                    } else { serde_json::to_vec(&Launch {
                        install: install.clone(),
                        inputs: self.public.inputs.clone(),
                        suite_run: self.suite_binding(),
                    })? };
                    let hot = multi_cid && self.workers[node as usize].launched;
                    let cold_wire = (!hot).then(|| self.install_wire_body(&frame, 0)).transpose()?;
                    // Fsync the exact controlled install input before delivering it.
                    durable_file(
                        &self.root.join(if multi_cid { format!("worker-{node}/install-grant-{}.json",poc_types::hex(cid.as_bytes())) }
                            else { format!("worker-{node}/install-grant.json") }),
                        &frame,
                    )?;
                    self.log(
                        "Prepare",
                        Some(node),
                        json!({
                            "action": action_id(id), "cid": cid, "anchor": install.execution.anchor,
                            "state_root": install.execution.state.root()?, "join_not_before_us": join_not_before_us,
                        }),
                    )?;
                    self.workers[node as usize].pending_prepare = Some((intent, install));
                    if let Some(wire) = cold_wire {
                        self.send_bounded(node, &wire, self.install_frame_limit()).await?;
                        self.workers[node as usize].launched = true;
                        self.schedule(self.now.tick, Event::Grant(node, input::Kind::RequestSample(p::Empty {})))?;
                    } else {
                        let worker = &self.workers[node as usize];
                        check(worker.terminal && worker.next_config.as_ref().is_some_and(|next| next.cid == *cid.as_bytes()),
                            "Force install before worker terminal or wrong cid")?;
                        self.grant_with_install(node, input::Kind::DriveReady(p::Empty {}), Some(&frame)).await?;
                    }
                }
                ActionKind::Enter {
                    cid, instance_ref, ..
                } => {
                    let join_not_before_us = self.workers[node as usize].join_not_before.get(&cid).copied();
                    let start = self.cfg(node)?.start();
                    let ack = self.grant(node, input::Kind::Start(start)).await?;
                    require_lifecycle(&ack, cid, "started")?;
                    let entry_time_us = self.workers[node as usize].last_manager_time_us;
                    self.log(
                        "Enter",
                        Some(node),
                        json!({
                            "cid": cid, "action": action_id(id), "local_time_us": entry_time_us,
                            "ack": ack.durable_step_hash, "logical_step_id": ack.logical_step_id,
                            "join_not_before_us": join_not_before_us,
                        }),
                    )?;
                    self.manager_receipt(
                        node,
                        id,
                        root_hash(&ack)?,
                        ReceiptOutcome::Entered {
                            instance_ref,
                            entry_time_us,
                        },
                    )?;
                }
                ActionKind::Close {
                    cid,
                    instance_ref,
                    cause,
                } => {
                    if instance_ref.is_none() {
                        let worker = &self.workers[node as usize];
                        let has_target_config = worker.config.iter().chain(&worker.next_config)
                            .any(|cfg| cfg.cid == *cid.as_bytes())
                            || worker.pending_prepare.as_ref().is_some_and(|(_, install)| install.descriptor.cid == cid);
                        let dir = self.root.join(format!("worker-{node}"));
                        let (receipt, path) = persist_guard_only_close(
                            &dir, &worker.manager, &intent, self.now, has_target_config)?;
                        let receipt_ref = receipt.receipt_ref;
                        self.commit_manager(node, ManagerInput::Receipt(receipt))?;
                        self.log("CloseGuardOnly", Some(node), json!({
                            "cid":cid,"action":action_id(id),"cause":format!("{cause:?}"),
                            "receipt_ref":receipt_ref,"path":format!("worker-{node}/{path}"),
                        }))?;
                        continue;
                    }
                    let native_stop=self.workers[node as usize].local_stop_ack.clone();
                    let ack=if let Some(ack)=native_stop {ack} else {
                        self.grant(node,input::Kind::Close(p::Cid {cid:cid.as_bytes().to_vec()})).await?
                    };
                    require_lifecycle(&ack, cid, "terminated")?;
                    self.workers[node as usize].terminal = true;
                    self.log(
                        "Close",
                        Some(node),
                        json!({
                            "cid": cid, "action": action_id(id), "cause": format!("{cause:?}"),
                            "ack": ack.durable_step_hash, "logical_step_id": ack.logical_step_id,
                            "retained_bodies": self.workers[node as usize].regional.bodies.len(),
                            "retained_proofs": self.workers[node as usize].regional.proofs.len(),
                        }),
                    )?;
                    self.manager_receipt(
                        node,
                        id,
                        root_hash(&ack)?,
                        ReceiptOutcome::Closed { instance_ref },
                    )?;
                    if self.force && self.suite.is_none() && cause == poc_session_manager::TerminalCause::Public(CloseReason::Force) {
                        let work = self.workers[node as usize].last_work.clone()
                            .ok_or_else(|| problem("old Force worker lacks prior native work"))?;
                        self.schedule(self.now.tick, Event::CloseProbe(node, work))?;
                    }
                }
                _ => return Err(problem("unexpected non-healthy Manager action")),
            }
        }
    }

    fn cfg(&self, node: u32) -> M1Result<Arc<Resolved>> {
        self.workers[node as usize]
            .config
            .clone()
            .ok_or_else(|| problem("worker not installed"))
    }

    fn multi_cid(&self) -> bool {
        self.suite.is_some() || self.resume_probe || self.upstream.is_some()
    }

    fn suite_binding(&self) -> Option<SuiteRun> {
        self.suite.as_ref().map(|suite| SuiteRun { run_id: suite.run_id, profile_hash: suite.profile_hash, cutoff_us: suite.end.condition.hard_end_us })
            .or_else(|| self.upstream.as_ref().map(|run| SuiteRun {
                run_id: run.run_id,
                profile_hash: super::force_suite::config::decode_sha(&run.input.scenario.profile.sha256)
                    .expect("already validated profile digest"),
                cutoff_us: run.input.scenario.end.hard_end_us,
            }))
            .or_else(|| self.resume_probe.then(|| SuiteRun {
                run_id: hash_parts(b"PoC/RS01/native-probe/run/v1", &[self.source.as_bytes()]),
                profile_hash: hash_parts(b"PoC/RS01/native-probe/profile/v1", &[&SEED.to_be_bytes()]),
                cutoff_us: 60 * SECOND,
            }))
    }

    fn long_install(&self) -> bool {
        self.multi_cid() && self.public.ordering_capacity() == sim_espresso::LogCapacity::LONG
    }

    fn n64_install_codec(&self) -> bool {
        self.upstream.as_ref().is_some_and(|run| run.formal && run.input.profile.sequence_window_blocks == 64)
    }

    fn install_frame_limit(&self) -> usize {
        if self.long_install() { LONG_INSTALL_FRAME } else { wire::MAX_FRAME }
    }

    fn check_install_frame(&self, bytes: usize) -> M1Result<()> {
        if self.long_install() && bytes > LONG_INSTALL_FRAME {
            return Err(Box::new(LongInstallCapacity { actual: bytes }));
        }
        check(bytes > 0 && bytes <= self.install_frame_limit(), "M1 outgoing frame bound")
    }

    fn install_wire_body<'b>(&self, raw: &'b [u8], prefix: usize) -> M1Result<Cow<'b, [u8]>> {
        if self.n64_install_codec() {
            return match install_codec::encode(raw, prefix) {
                Err(install_codec::CodecError::FrameTooLarge { actual }) =>
                    Err(Box::new(LongInstallCapacity { actual })),
                encoded => Ok(encoded?),
            };
        }
        let len = prefix.checked_add(raw.len()).ok_or_else(|| problem("M1 installation frame length overflow"))?;
        self.check_install_frame(len)?;
        Ok(Cow::Borrowed(raw))
    }

    async fn send(&mut self, node: u32, bytes: &[u8]) -> M1Result<()> {
        self.send_bounded(node, bytes, wire::MAX_FRAME).await
    }

    async fn send_bounded(&mut self, node: u32, bytes: &[u8], limit: usize) -> M1Result<()> {
        check(
            !bytes.is_empty() && bytes.len() <= limit,
            "M1 outgoing frame bound",
        )?;
        let tx = self.workers[node as usize]
            .tx
            .as_mut()
            .ok_or_else(|| problem("missing child control pipe"))?;
        tokio::time::timeout(WATCHDOG, async {
            tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
            tx.write_all(bytes).await?;
            tx.flush().await
        })
        .await??;
        Ok(())
    }

    fn frame(&mut self, direction: u8, node: u32, bytes: &[u8]) -> M1Result<()> {
        self.frames.write_all(&[direction])?;
        self.frames.write_all(&node.to_be_bytes())?;
        self.frames.write_all(&(bytes.len() as u32).to_be_bytes())?;
        self.frames.write_all(bytes)?;
        self.frames.sync_data()?;
        Ok(())
    }

    async fn grant(&mut self, node: u32, kind: input::Kind) -> M1Result<p::Ack> {
        self.grant_with_install(node, kind, None).await
    }

    async fn grant_with_install(&mut self, node: u32, kind: input::Kind, install: Option<&[u8]>) -> M1Result<p::Ack> {
        let multi_cid = self.multi_cid();
        let cfg = if install.is_some() {
            check(multi_cid && matches!(kind, input::Kind::DriveReady(_)), "invalid Force installation Grant kind")?;
            self.workers[node as usize].next_config.clone().ok_or_else(|| problem("Force successor config missing"))?
        } else {
            self.cfg(node)?
        };
        if self.next_step == 0 && let Some(suite) = &self.suite && let Some(delay) = suite.evidence.paused_grant_us()? {
            tokio::time::sleep(Duration::from_micros(delay)).await;
        }
        let paused_grant = if self.next_step == 0
            && let Some(capture) = &self.capture
            && let Some(pause) = capture.begin_first_grant_pause(self.now.tick, self.next_step, node)? {
            tokio::time::sleep(pause.duration()).await;
            Some(pause.finish(self.now.tick, self.next_step)?)
        } else { None };
        self.next_step += 1;
        let member = node % 5;
        let grant_event = if multi_cid {
            if let Some(run) = &self.upstream {
                self.check_event_capacity(run.input.profile.limits.max_events)?;
            }
            self.next_id += 1;
            self.next_id
        } else { self.now.id };
        let mut grant = p::Grant {
            binding: Some(cfg.binding(member)),
            logical_step_id: self.next_step,
            event_id: grant_event,
            tick_us: self.now.tick,
            causal_wave: self.now.wave,
            tie_rank: wire::tie_hash(SEED, grant_event).to_vec(),
            input: Some(p::Input {
                kind: Some(kind.clone()),
            }),
            grant_hash: vec![],
        };
        grant.grant_hash = wire::grant_hash(&grant).to_vec();
        let bytes = grant.encode_to_vec();
        let install = if let Some(install) = install {
            check(bytes.len() <= wire::MAX_FRAME, "M1 embedded Grant frame bound")?;
            Some(self.install_wire_body(install, FORCE_DISPATCH_PREFIX + bytes.len())?)
        } else { None };
        let grant_offset = self.frames.stream_position()? + 9;
        self.frame(0, node, &bytes)?;
        let mut detail = json!({
            "logical_step_id":grant.logical_step_id, "grant_hash": grant.grant_hash, "input": kind,
        });
        if multi_cid {
            detail["native_frame"] = json!({"codec":"rotation.native.v1/Grant","version":1,"path":"runtime/frames.bin",
                "offset":grant_offset,"length":bytes.len(),"event_id":grant.event_id,"cid":poc_types::hex(&cfg.cid),
                "native_config_hash":poc_types::hex(&cfg.config_hash)});
        }
        if self.force {
            detail["worker_l1_through"] = json!(self.public.ensure_worker_l1_projection(self.now.tick)?);
        }
        self.log("Grant", Some(node), detail)?;
        if multi_cid {
            let mut frame = Vec::with_capacity(FORCE_DISPATCH_PREFIX + bytes.len() + install.as_deref().map_or(0, |value| value.len()));
            frame.push(if install.is_some() { FORCE_INSTALL } else { FORCE_STEP });
            frame.extend_from_slice(&cfg.cid);
            frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            frame.extend_from_slice(&bytes);
            if let Some(install) = install.as_deref() { frame.extend_from_slice(install); }
            if install.is_some() {
                self.send_bounded(node, &frame, self.install_frame_limit()).await?;
            } else {
                self.send(node, &frame).await?;
            }
        } else { self.send(node, &bytes).await?; }
        let pause_receipt = if self.capture.is_some() {
            let raw = self.upstream.as_mut().expect("RESUME runtime").bytes(&bytes)?;
            let at = ResumeDelivery { event_id: grant.event_id, producer_seq: grant.logical_step_id,
                produced_tick_us: grant.tick_us, delivered_tick_us: grant.tick_us, causal_wave: grant.causal_wave };
            let pause_receipt = paused_grant.map(|pause| (pause, raw.clone()));
            self.capture_resume_event(at, "hub", &format!("worker-{node}"), "native_grant", raw, None, None)?;
            pause_receipt
        } else { None };
        let rx = &mut self.workers[node as usize].rx;
        let bytes = tokio::time::timeout(WATCHDOG, async {
            let len = rx.read_u32().await? as usize;
            if len == 0 || len > wire::MAX_FRAME {
                return Err(std::io::Error::other("invalid M1 Ack wire length"));
            }
            let mut bytes = vec![0; len];
            rx.read_exact(&mut bytes).await?;
            Ok::<_, std::io::Error>(bytes)
        })
        .await
        .map_err(|_| problem(format!("worker {node} Ack timeout")))?
        .map_err(|error| problem(format!("worker {node} failed to return Ack: {error}")))?;
        let bytes = if multi_cid {
            check(bytes.first() == Some(&FORCE_ACK), format!("Force worker {node} did not commit {:?}, private response {:?}",kind,bytes.first()))?;
            &bytes[1..]
        } else { &bytes };
        let ack_offset = self.frames.stream_position()? + 9;
        self.frame(1, node, bytes)?;
        let ack = p::Ack::decode(bytes)?;
        let worker = &mut self.workers[node as usize];
        let head = fs::read(self.root.join(format!("worker-{node}/root-step.head")))?;
        check(
            ack.binding == grant.binding
                && ack.logical_step_id == grant.logical_step_id
                && ack.event_id == grant.event_id
                && ack.grant_hash == grant.grant_hash
                && ack.logical_ack_hash == wire::ack_hash(&ack)
                && ack.durable_step_sequence == worker.steps + 1
                && ack
                    .witness_receipt
                    .as_ref()
                    .is_some_and(|r| r.sequence > 0 && r.hash.len() == 32)
                && ack.recovery_receipt.is_none()
                && matches!(
                    p::AckStatus::try_from(ack.status),
                    Ok(p::AckStatus::Quiescent | p::AckStatus::Rejected)
                )
                && head.len() == 88
                && &head[..8] == b"I1SHEAD1"
                && head[16..24] == ack.durable_step_sequence.to_be_bytes()
                && head[24..56] == ack.durable_step_hash
                && head[56..]
                    == hash_parts(
                        b"I1b/root-step-head/v1",
                        &[
                            &cfg.run_id,
                            &cfg.config_hash,
                            &node.to_be_bytes(),
                            &head[..56],
                        ],
                    ),
            format!("worker {node} invalid Ack or root commitment"),
        )?;
        if install.is_some() {
            let (pending, material) = worker.pending_prepare.as_ref()
                .ok_or_else(|| problem("hot installation has no pending Manager preparation"))?;
            prepared_from_ack(worker.pid, pending, material, &ack)?;
            worker.config = worker.next_config.take();
            worker.route_clock = None;
            worker.regional = Regional::default();
            worker.terminal = false;
            worker.local_stop_ack = None;
            worker.last_work = None;
        }
        worker.steps += 1;
        let runtime: Vec<Value> = serde_json::from_slice(&ack.runtime_events_json)?;
        if let Some(clock) = runtime.iter().find(|row| row["caller"] == "manager/clock") {
            let snapshot = &clock["snapshot"];
            worker.route_clock = RouteClock::from_snapshot(self.now.tick, snapshot);
        }
        if let Some(now) = runtime.iter().find_map(|row| {
            (row["caller"] == "manager/clock")
                .then(|| row["snapshot"]["local_time_us"].as_u64())
                .flatten()
        }) {
            check(
                now >= worker.last_manager_time_us && now.abs_diff(self.now.tick) <= 1000,
                "worker local Clock outside bound",
            )?;
            worker.last_manager_time_us = now;
        }
        let mut detail = json!({
            "logical_step_id": ack.logical_step_id, "durable_step_sequence": ack.durable_step_sequence,
            "root_hash": ack.durable_step_hash, "effects": ack.effects.len(),
        });
        if multi_cid {
            detail["native_frame"] = json!({"codec":"rotation.native.v1/Ack","version":1,"path":"runtime/frames.bin",
                "offset":ack_offset,"length":bytes.len(),"event_id":ack.event_id,"cid":poc_types::hex(&cfg.cid)});
            detail["root_step"] = json!({"codec":"I1b/root-step-record/v1","path":format!("runtime/worker-{node}/root-step"),
                "record":ack.durable_step_sequence,"head":poc_types::hex(&ack.durable_step_hash),"witness":ack.witness_receipt});
        }
        self.log("AckCommitted", Some(node), detail)?;
        if let Some((pause, grant_ref)) = pause_receipt {
            self.capture.as_mut().expect("RESUME capture").record_grant_pause(pause, &grant_ref)?;
        }
        if self.capture.is_some() {
            let raw = self.upstream.as_mut().expect("RESUME runtime").bytes(bytes)?;
            let at = ResumeDelivery { event_id: ack.event_id, producer_seq: ack.logical_step_id,
                produced_tick_us: grant.tick_us, delivered_tick_us: grant.tick_us, causal_wave: grant.causal_wave };
            self.capture_resume_event(at, &format!("worker-{node}"), "hub", "native_ack", raw, None, None)?;
        }
        for effect in &ack.effects {
            if let Some(effect) = &effect.kind {
                self.effect(node, &cfg, &ack, effect)?;
            }
        }
        let local_terminal = ack.effects.iter().find_map(|effect| match &effect.kind {
            Some(effect::Kind::Lifecycle(event)) if event.event == "terminated"
                && ((self.m5.is_some() || multi_cid) && event.reason == "LocalStop"
                    || multi_cid && event.reason == "ClockUnsafe") => Some(event.reason.as_str()),
            _ => None,
        });
        if let Some(reason) = local_terminal {
            let worker=&mut self.workers[node as usize];
            check(worker.local_stop_ack.is_none() && (reason == "ClockUnsafe"
                || worker.last_manager_time_us >= u64::try_from(cfg.base.stop)?),
                "invalid native local terminal acknowledgement")?;
            worker.local_stop_ack=Some(ack.clone());
            worker.terminal=true;
            let local=worker.last_manager_time_us;
            let input = if reason == "ClockUnsafe" {
                worker.local_ready = false;
                worker.route_clock = None;
                ManagerInput::ClockUnsafe { basis_ref: root_hash(&ack)? }
            } else {
                ManagerInput::ObserveTime
            };
            self.log(if reason == "ClockUnsafe" { "ClockUnsafe" } else { "LocalStopped" },
                Some(node),json!({"cid":Cid::new(Hash32::new(cfg.cid)),
                "local_time_us":local,"local_stop_us":cfg.base.stop,"ack":ack.durable_step_hash,
                "logical_step_id":ack.logical_step_id}))?;
            self.commit_manager(node,input)?;
            self.schedule(self.now.tick,Event::Actions(node))?;
        }
        self.maybe_publish(node, &ack)?;
        if let input::Kind::Sample(sample) = kind {
            check(
                runtime.iter().any(|row| {
                    row["kind"] == "sample_accepted" && row["sequence"] == sample.sequence
                }),
                format!("worker {node} rejected healthy Clock sample"),
            )?;
            if !self.workers[node as usize].local_ready {
                self.workers[node as usize].local_ready = true;
                self.commit_manager(
                    node,
                    ManagerInput::ClockReady {
                        generation: if multi_cid { sample.sequence } else { 1 },
                        basis_ref: root_hash(&ack)?,
                    },
                )?;
                let next = if self.workers[node as usize].terminal {
                    Event::Actions(node)
                } else {
                    Event::Grant(node, input::Kind::DriveReady(p::Empty {}))
                };
                self.schedule(self.now.tick, next)?;
            }
        }
        if matches!(
            grant.input.as_ref().and_then(|input| input.kind.as_ref()),
            Some(input::Kind::DriveReady(_))
        ) && let Some((pending, install)) = self.workers[node as usize].pending_prepare.take()
        {
            self.ready(node, pending, install, &ack)?;
        }
        Ok(ack)
    }

    fn ready(
        &mut self,
        node: u32,
        pending: ActionIntent,
        install: Install,
        ack: &p::Ack,
    ) -> M1Result<()> {
        let prepared = prepared_from_ack(self.workers[node as usize].pid, &pending, &install, ack)?;
        let join_not_before_us = self.workers[node as usize].join_not_before.get(&prepared.cid).copied();
        check(join_not_before_us.is_none_or(|tick| self.now.tick >= tick),
            "native preparation completed before the session join bound")?;
        self.log(
            "Ready",
            Some(node),
            json!({
                "cid": prepared.cid, "action": action_id(pending.id), "anchor": prepared.anchor,
                "state_root": install.execution.state.root()?, "execution_ref": prepared.execution_ref,
                "ack": ack.durable_step_hash, "logical_step_id": ack.logical_step_id,
                "join_not_before_us": join_not_before_us,
            }),
        )?;
        self.commit_manager(node, ManagerInput::PreparationCompleted(prepared.clone()))?;
        self.commit_manager(node, ManagerInput::Schedule(install.descriptor.plan.session))?;
        self.release_held_routes(node, &prepared)?;
        self.schedule(self.now.tick, Event::Actions(node))
    }

    fn effect(
        &mut self,
        node: u32,
        cfg: &Resolved,
        ack: &p::Ack,
        effect: &effect::Kind,
    ) -> M1Result<()> {
        let member = node % 5;
        match effect {
            effect::Kind::ClockRequest(request) => {
                let delay = self.suite.as_ref().map_or_else(|| self.m5.map_or(CLOCK_TRANSIT_US,m5::Mode::transit), |suite| suite.clocks.rpc_one_way_us);
                let refresh = self.suite.as_ref().map_or(REFRESH_US, |suite| suite.clocks.replica_refresh_us);
                let worker = &mut self.workers[node as usize];
                check(
                    worker.request_seq + 1 == request.request_id,
                    "M1 clock request sequence",
                )?;
                worker.request_seq = request.request_id;
                self.log(
                    "ClockRequestTransit",
                    Some(node),
                    json!({
                        "request_id": request.request_id, "delay_us": delay,
                    }),
                )?;
                self.schedule(
                    self.now.tick + delay,
                    Event::Clock(node, request.request_id),
                )?;
                self.schedule(
                    self.now.tick + refresh,
                    Event::Grant(node, input::Kind::RequestSample(p::Empty {})),
                )?;
            }
            effect::Kind::TimerArm(timer) => {
                check(timer.cid == cfg.cid && timer.id > 0, "M1 unbound timer")?;
                check(
                    self.timers
                        .insert((node, timer.id), timer.clone())
                        .is_none(),
                    "M1 duplicate timer",
                )?;
                let local_to_tick = timer.local_deadline_us - cfg.profile(member).epsilon_us;
                let tick = self.now.tick.max(u64::try_from(local_to_tick.max(0))?);
                self.schedule(tick, Event::Timer(node, timer.clone()))?;
            }
            effect::Kind::TimerCancel(timer) => {
                check(
                    timer.cid == cfg.cid && timer.id > 0,
                    "M1 unbound cancelled timer",
                )?;
                self.timers.remove(&(node, timer.id));
            }
            effect::Kind::Work(work) => {
                check(
                    work.cid == cfg.cid
                        && work.operation_id.len() == 32
                        && work.duration_us == WORK_US
                        && self
                            .scheduled_work
                            .insert((node, work.operation_id.clone())),
                    "invalid or duplicate M1 work continuation",
                )?;
                self.workers[node as usize].last_work = Some(work.clone());
                self.schedule(
                    self.now.tick + work.duration_us,
                    Event::Grant(node, input::Kind::WorkCompleted(work.clone())),
                )?;
            }
            effect::Kind::Send(envelope) => self.route(node, cfg, ack, envelope.clone())?,
            effect::Kind::Sign(sign) => {
                check(
                    !self.workers[node as usize].terminal
                        && sign.cid == cfg.cid
                        && sign.grant_id == ack.logical_step_id
                        && sign.tick_us == self.now.tick
                        && (1..=VIEW_MAX).contains(&sign.view)
                        && sign.epoch == 1
                        && cfg.members[member as usize].signer_index == sign.signer_index
                        && sign.local_time_us.abs_diff(i64::try_from(self.now.tick)?) <= 1000
                        && sign.tick_us < sign.lease_end_tick_us
                        && sign.local_time_us < cfg.base.stop
                        && cfg.base.stop == sign.local_stop_us,
                    "unsafe M1 sign audit",
                )?;
                if self.m5.is_some() && self.governance_applied
                    && sign.kind==p::SignKind::Notarize as i32 && sign.action==p::SignAction::Created as i32
                    && (sign.view-1)%5==u64::from(member)
                {
                    use commonware_codec::{Copying,DecodeExt};
                    use commonware_consensus::simplex::types::Proposal;
                    use commonware_cryptography::sha256::Digest;
                    let proposal=checked(Proposal::<Digest>::decode(Copying(&sign.subject_bytes)))?;
                    self.log("NativeProposal",Some(node),json!({"cid":Cid::new(Hash32::new(cfg.cid)),
                        "physical_id":Hash32::new(proposal.payload.0),"view":sign.view,
                        "logical_step_id":ack.logical_step_id,"ack":ack.durable_step_hash}))?;
                }
            }
            effect::Kind::Proof(proof) => {
                check(
                    proof.cid == cfg.cid
                        && proof.epoch == 1
                        && (1..=VIEW_MAX).contains(&proof.view),
                    "proof in a foreign M1 context",
                )?;
                let digest = id32(&proof.payload_digest)?;
                self.workers[node as usize]
                    .regional
                    .proofs
                    .entry(digest)
                    .or_insert_with(|| proof.clone());
                self.log("ProofObserved", Some(node), json!({
                    "logical_step_id": ack.logical_step_id, "cid": Cid::new(Hash32::new(cfg.cid)),
                    "physical_id": Hash32::new(digest), "view": proof.view,
                }))?;
            }
            effect::Kind::Delivered(delivery) => {
                let block = PhysicalBlock::decode(&delivery.block_bytes)?;
                let digest = block.digest()?;
                check(
                    delivery.cid == cfg.cid
                        && delivery.digest == digest.as_bytes()
                        && delivery.parent_digest == block.parent.as_bytes()
                        && delivery.height == block.metadata.height,
                    "M1 delivered body identity mismatch",
                )?;
                let prior = self.workers[node as usize]
                    .regional
                    .bodies
                    .insert(delivery.height, block);
                check(prior.is_none(), "M1 archive released duplicate delivery")?;
                self.log("RegionalDelivered", Some(node), json!({
                    "logical_step_id": ack.logical_step_id, "cid": Cid::new(Hash32::new(cfg.cid)),
                    "height": delivery.height, "physical_id": digest,
                }))?;
            }
            effect::Kind::Lifecycle(value) => {
                check(
                    value.cid == cfg.cid
                        && ["prepared", "started", "terminated"].contains(&value.event.as_str()),
                    "unexpected M1 lifecycle effect",
                )?;
            }
            _ => return Err(problem("recovery effect outside healthy M1 profile")),
        }
        Ok(())
    }

    fn route(
        &mut self,
        node: u32,
        cfg: &Resolved,
        ack: &p::Ack,
        envelope: p::Envelope,
    ) -> M1Result<()> {
        native_network::validate_envelope(cfg, &envelope)?;
        check(
            envelope.src_member_id == node % 5,
            "M1 envelope worker source mismatch",
        )?;
        let expected = self
            .attempts
            .entry(envelope.message_id.clone())
            .or_default();
        check(
            expected.last.checked_add(1) == Some(envelope.attempt),
            "M1 envelope attempt replay",
        )?;
        expected.last = envelope.attempt;
        let dest = cfg.public_pid(envelope.dst_member_id);
        let key = (node, dest, envelope.channel);
        let (prior, queued) = self.routes.entry(key).or_default();
        check(*queued < ROUTE_BOUND, "M1 link queue exhausted")?;
        let delay = self.suite.as_ref().map_or(LINK_US, |suite| suite.clocks.region_link_us);
        let due = (self.now.tick + delay).max(prior.saturating_add(1));
        *prior = due;
        *queued += 1;
        self.log("NetworkAdmitted", Some(node), json!({
            "dest": dest, "message_id": envelope.message_id, "attempt": envelope.attempt,
            "channel": envelope.channel, "due_tick_us": due, "logical_step_id": ack.logical_step_id,
        }))?;
        self.schedule(
            due,
            Event::Deliver(key, RoutedInput::from_sender_ack(envelope, ack)?),
        )
    }

    fn finish_route(&mut self, route: Route) -> M1Result<()> {
        let pending = &mut self
            .routes
            .get_mut(&route)
            .ok_or_else(|| problem("M1 pending route not found"))?
            .1;
        *pending = pending
            .checked_sub(1)
            .ok_or_else(|| problem("M1 route already finished"))?;
        Ok(())
    }

    fn release_held_routes(&mut self, node: u32, prepared: &PreparedRef) -> M1Result<()> {
        let manager = &self.workers[node as usize].manager;
        let Some((events, other)) =
            take_ready_routes(&mut self.held_routes, node, manager, prepared)
        else {
            return Ok(());
        };
        for event in events {
            self.schedule(self.now.tick, event)?;
        }
        for (route, frame) in other {
            let worker = &self.workers[node as usize];
            let previous = Cid::new(Hash32::new(id32(&frame.envelope.cid)?));
            if assigned_route(&worker.manager, previous, worker.last_manager_time_us) {
                self.held_routes
                    .entry(node)
                    .or_default()
                    .push((route, frame));
            } else {
                self.finish_route(route)?;
                let mut detail = frame.detail(route.0);
                detail["reason"] = json!("held_assignment_retired");
                self.log("NetworkWithheld", Some(node), detail)?;
            }
        }
        Ok(())
    }

    async fn deliver_route(&mut self, route: Route, frame: RoutedInput) -> M1Result<()> {
        let (source, dest, _) = route;
        let src = &self.workers[source as usize];
        let dst = &self.workers[dest as usize];
        let mut detail = frame.detail(source);
        if src.offline || dst.offline {
            self.finish_route(route)?;
            return self.log("NetworkDroppedOffline", Some(dest), detail);
        }
        if !self.resume_worker_participates(dest) {
            self.finish_route(route)?;
            return self.log("NetworkDroppedParticipation", Some(dest), detail);
        }
        let cid = Cid::new(Hash32::new(id32(&frame.envelope.cid)?));
        let assignment = assigned_route(&dst.manager, cid, dst.last_manager_time_us);
        // Production controls only completion of a Propose. This is an
        // already-admitted sender Ack, subject to the ordinary link faults.
        let linked = self.suite.as_ref().is_none_or(|suite| {
            suite.faults.participates(src.pid) && suite.faults.participates(dst.pid)
        });
        if linked && frame.held_at.is_none() && self.attempts[&frame.envelope.message_id].held {
            self.finish_route(route)?;
            return self.log("NetworkHeldDuplicate", Some(dest), detail);
        }
        match route_decision(
            route,
            &frame,
            src.into(),
            dst.into(),
            self.now.tick,
            linked,
            assignment,
        )? {
            RouteDecision::Hold => {
                let message_id = frame.envelope.message_id.clone();
                let queue = self.held_routes.entry(dest).or_default();
                let held = hold_original(queue, route, frame, self.now)?;
                if held {
                    self.attempts
                        .get_mut(&message_id)
                        .expect("admitted native message")
                        .held = true;
                } else {
                    self.finish_route(route)?;
                }
                self.log(
                    if held {
                        "NetworkHeldForInstall"
                    } else {
                        "NetworkHeldDuplicate"
                    },
                    Some(dest),
                    detail,
                )
            }
            RouteDecision::Drop(reason) => {
                self.finish_route(route)?;
                detail["reason"] = json!(reason);
                self.log("NetworkWithheld", Some(dest), detail)
            }
            RouteDecision::Deliver => {
                self.finish_route(route)?;
                self.log("NetworkDelivered", Some(dest), detail)?;
                self.grant(dest, frame.into_deliver()).await?;
                Ok(())
            }
        }
    }

    fn maybe_publish(&mut self, node: u32, ack: &p::Ack) -> M1Result<()> {
        if (self.publication_pending && self.upstream.is_none()) || self.workers[node as usize].terminal {
            return Ok(());
        }
        let selected = match &self.public.replay.public_state().tail {
            poc_viewer_gfr::Tail::Next(descriptor) => descriptor.clone(),
            _ if self.scenario.is_some() || self.resume || self.multi_cid() => return Ok(()),
            _ => return Err(problem("M1 expected an assigned session")),
        };
        let mut minimum = (self.public.replay.public_state().entries.len() as u64 + 1)
            .max(selected.plan.window.h_min);
        if let Some(height) = self.upstream.as_ref().and_then(|r| r.enqueued_through.get(&selected.cid)) {
            minimum = minimum.max(*height + 1);
        }
        let worker = &self.workers[node as usize];
        let Some(cfg) = &worker.config else {
            return Ok(());
        };
        if selected.cid.as_bytes() != &cfg.cid {
            return Ok(());
        }
        let Some((chain, proof)) = worker.regional.finalized_chain(&selected, minimum)? else {
            return Ok(());
        };
        let body = chain.last().expect("finalized regional tip");
        let height = body.metadata.height;
        check(
            self.public
                .finality
                .check(&selected, body, &proof.finalization_bytes),
            "real Final failed historical context verification",
        )?;
        let result = self
            .public
            .result(selected, chain, proof.finalization_bytes.clone())?;
        let key = result.key();
        let bytes = result.encode_store();
        let result_ref = Hash32::new(hash_parts(
            b"PoC/M1/retained-result/v1",
            &[&bytes, &ack.durable_step_hash],
        ));
        let dir = self.root.join("results");
        durable_file(&dir.join(format!("{height:02}.bin")), &bytes)?;
        self.commit_manager(
            node,
            ManagerInput::RetainResult {
                key,
                verified_result_ref: result_ref,
            },
        )?;
        let worker = &self.workers[node as usize];
        let action = worker.manager.dispatchable(worker.last_manager_time_us).into_iter()
            .find(|action| matches!(action.kind, ActionKind::Publish { key: current, .. } if current == key))
            .ok_or_else(|| problem("Manager Publish action was not dispatchable"))?;
        let id = action.id;
        if self.upstream.is_none() { self.publication_pending = true; }
        self.log("PublishScheduled", Some(node), json!({
            "action": action_id(id), "height": height, "cid": key.cid, "physical_id": key.block_hash,
            "ack": ack.durable_step_hash, "logical_step_id": ack.logical_step_id,
        }))?;
        if let Some(run) = &mut self.upstream {
            let inner = result.result();
            let input = ResumeRegional {
                key, height, delivered_by: Pid::new(u8::try_from(node)?)?,
                final_ref: run.bytes(&inner.final_proof)?,
                body_ref: run.bytes(&inner.block.encode_checked()?)?,
                ancestry_ref: run.bytes(&bytes)?,
                ack_ref: run.bytes(&ack.encode_to_vec())?,
            };
            run.enqueued_through.insert(key.cid, height);
            if let Some(relay) = &mut run.delivery { relay.note_result(key, input.ancestry_ref.clone()); }
            return self.schedule(self.now.tick, Event::ResumeUpstream(UpstreamInput::Regional(input)));
        }
        let due = if self.force && self.suite.is_none() && self.scenario.is_none() && !self.resume && selected_branch(&result) == 0 && height == 11 {
            self.log("LatePublicationHeld", Some(node), json!({
                "cid": key.cid, "physical_id": key.block_hash, "height": height, "until_us": l1::ACT_US,
            }))?;
            l1::ACT_US
        } else {
            self.now.tick + self.suite.as_ref().map_or(PUBLIC_LINK_US, |suite| suite.clocks.publisher_link_us)
        };
        self.schedule(due, Event::Publish(node, id, result))
    }

    fn accepted_result(&self, block_id: Hash32) -> M1Result<BridgeResult> {
        let height = self.public.replay.public_state().entries.iter()
            .find(|entry| entry.block.physical_digest == Some(block_id))
            .map(|entry| entry.block.state.metadata.height)
            .ok_or_else(|| problem("missing G physical anchor"))?;
        let result = checked(BridgeResult::decode_store(&fs::read(self.root.join("results").join(format!("{height:02}.bin")))?))?;
        check(result.key().block_hash == block_id, "stored result does not match G")?;
        Ok(result)
    }

    fn replay(&mut self, finalized: Option<&BridgeResult>) -> M1Result<()> {
        let old = if self.resume {self.public.replay.public_state().entries.iter()
            .map(|row|row.block.native_hash).collect::<Vec<_>>()} else {vec![]};
        let (before, records) = self.public.advance()?;
        self.record_committed_replay(before, old, records, finalized)
    }

    fn record_committed_replay(
        &mut self, mut before: usize, old: Vec<Hash32>, records: Vec<(u64, RecordDelivery)>,
        finalized: Option<&BridgeResult>,
    ) -> M1Result<()> {
        if let Some(effect)=records.iter().flat_map(|(_,event)| &event.record().effects)
            .find(|effect|matches!(effect,ReplayEffect::Reset{..})) {
            let ReplayEffect::Reset{resume_position,target_height,cut_digest}=effect else {unreachable!()};
            before=old.iter().zip(&self.public.replay.public_state().entries)
                .take_while(|(hash,row)|**hash==row.block.native_hash).count();
            self.log("GReset",None,json!({"resume_position":resume_position,"cut_digest":cut_digest,
                "old_height":old.len(),"common_height":before,"target_height":target_height,
                "old_hashes":&old[before..]}))?;
        }
        let rows = self.public.replay.public_state().entries[before..].to_vec();
        if !self.force {
            check(rows.len() == 1, "M1 expected exactly one new G block per finalized publication")?;
        }
        for (offset, row) in rows.iter().enumerate() {
            let source=match row.source {
                GlobalSource::Regional(source)=>source,
                GlobalSource::Derived{resume_position,height}=>{
                    self.log("GDerived",None,json!({"height":height,"resume_position":resume_position,
                        "native_hash":row.block.native_hash,"state_root":row.block.state.root()?,
                        "position":row.position}))?;
                    continue;
                }
            };
            let height = row.block.state.metadata.height;
            check(finalized.is_none_or(|result| self.resume || self.scenario.is_some() || self.suite.is_some() || source == result.key())
                && height == (before + offset + 1) as u64,
                "G append identity or height does not match its finalized result")?;
            if let Some(identity) = row.block.physical_digest {
                check(
                    !row.block.native_block.kept.is_empty(),
                    "G physical block lost the fixture transaction",
                )?;
                let parent = accepted_physical_parent(
                    &self.root,
                    self.public.replay.public_state(),
                    row,
                    finalized,
                )?;
                self.log("GAccepted", None, json!({
                    "height": height, "cid": source.cid, "physical_id": identity,
                    "parent": parent, "covering_result":source, "native_hash": row.block.native_hash,
                    "state_root": row.block.state.root()?, "position": row.position,
                }))?;
            } else {
                check(self.force && row.block.native_block.kept.is_empty(), "unexpected G padding")?;
                self.log("GPadding", None, json!({
                    "height": height, "cid": source.cid, "physical_id": source.block_hash,
                    "native_hash": row.block.native_hash, "state_root": row.block.state.root()?,
                    "position": row.position,
                }))?;
            }
            if self.suite.is_some() { self.archive_g_acceptance(row, source)?; }
        }
        let genesis_height = self.public.replay.public_state().genesis.anchor.block.height;
        let mut committed = genesis_height.checked_add(before as u64).ok_or_else(||problem("Force replay height overflow"))?;
        for (sequence, delivery) in &records {
            self.record_delivery(*sequence, delivery, finalized)?;
            if let Some(suite) = &self.suite {
                let record = delivery.record();
                let height = g1::commit_height(committed, record)?;
                if let Some(target)=suite.end.first_covering(height) {
                    self.freeze_suite_prefix(self.now.tick, &record.position, height,
                        &json!({"trigger":"first_g_covering","target":target,"previous_height":committed,
                            "replay_record_sequence":sequence,"record_id":delivery.id(),"causal_event_id":self.now.id,"wave":self.now.wave}))?;
                }
                committed=height;
            }
        }
        if self.suite.is_some() {
            check(genesis_height.checked_add(self.public.replay.public_state().entries.len() as u64) == Some(committed),
                "Force authoritative record heights disagree with G")?;
        }
        if (self.scenario.is_some() || self.resume || self.suite.is_some() || self.upstream.is_some()) && records.is_empty() {
            return Ok(());
        }
        if self.upstream.is_some() {
            for node in 0..15 {
                self.apply_manager_records(node, &records)?;
            }
        } else {
            let records: Arc<[_]> = records.into();
            for node in 0..15 {
                self.schedule(self.now.tick, Event::ApplyRecords(node, Arc::clone(&records)))?;
            }
        }
        Ok(())
    }

    fn apply_manager_records(&mut self, node: u32, records: &[(u64, RecordDelivery)]) -> M1Result<()> {
        let controlled_resume = self.upstream.is_some();
        let region = self.workers[node as usize].pid.region();
        let delay = 1_000 + u64::from(node % 5) * STARTUP_SKEW_US;
        let mut new_bound = None;
        let mut assigned = false;
        for (sequence, delivery) in records {
            for event in &delivery.record().events {
                if let LifecycleBody::SessionAssigned { descriptor } = &event.body
                    && descriptor.plan.region == region {
                    assigned = true;
                    if controlled_resume {
                        let worker = &mut self.workers[node as usize];
                        if let std::collections::btree_map::Entry::Vacant(entry) =
                            worker.join_not_before.entry(descriptor.cid)
                        {
                            let not_before = self.now.tick.checked_add(delay)
                                .ok_or_else(|| problem("session join tick overflow"))?;
                            entry.insert(not_before);
                            new_bound = Some(not_before);
                        }
                    }
                }
            }
            let verified = VerifiedReplayInput {
                source: self.source, seq: *sequence, record: delivery.record().clone(),
                validation_ref: delivery.id(),
            };
            let input = if verified.record.position.kind == ReplayKind::Resume {
                ManagerInput::ConsumeResume { input: verified, material: delivery.resume_material().cloned() }
            } else {
                ManagerInput::ConsumeRecord(verified)
            };
            self.commit_manager(node, input)?;
        }
        if let Some(not_before) = new_bound {
            self.schedule(not_before, Event::Actions(node))?;
        }
        // Other due work may run immediately. The per-cid bound also covers
        // wakeups from unrelated records, clock readiness and native receipts.
        let delay = if assigned && !controlled_resume { delay } else { 0 };
        self.schedule(self.now.tick + delay, Event::Actions(node))
    }

    fn freeze_suite_prefix(&mut self, tick_us:u64, position:&ReplayPosition, height:u64, boundary:&Value) -> M1Result<()> {
        let chain = poc_viewer_gfr::chain(&self.public.replay);
        let count = height.checked_sub(chain.genesis.anchor.block.height).ok_or_else(||problem("Force freeze before genesis"))?;
        let entries = chain.entries.get(..usize::try_from(count)?).ok_or_else(||problem("Force freeze beyond authoritative G"))?;
        let at_boundary = || poc_viewer_gfr::ChainView { genesis:chain.genesis, entries, pc:Some(position) };
        let suite = self.suite.as_mut().expect("Force mode");
        suite.evidence.freeze_prefix(tick_us,at_boundary(),boundary)?;
        suite.end.freeze(tick_us,at_boundary())
    }

    fn suite_end_boundary(&mut self, next_tick:Option<u64>) -> M1Result<Option<g1::Stop>> {
        let suite=self.suite.as_mut().expect("Force mode");
        if let Some(tick_us)=suite.end.tick_freeze_due(next_tick) {
            suite.end.tick_freeze_observed=true;
            let state=self.public.replay.public_state();
            let boundary=json!({"trigger":"at_tick","target_tick_us":tick_us,"last_processed_tick_us":self.now.tick,
                "last_processed_wave":self.now.wave,"causal_event_id":self.now.id});
            if let Some(position)=state.pc.clone() {
                let height=state.genesis.anchor.block.height.checked_add(state.entries.len() as u64)
                    .ok_or_else(||problem("Force replay height overflow"))?;
                self.freeze_suite_prefix(tick_us,&position,height,&boundary)?;
            } else {
                suite.evidence.record(tick_us,"gfr","hub","FreezePositionUnavailable",&boundary,TraceOutcome::Wait)?;
            }
        }
        Ok(self.suite.as_ref().expect("Force mode").end.stop_at_boundary(self.now.tick,next_tick))
    }

    fn archive_g_acceptance(&mut self, row: &ChainEntry, source: ResultKey) -> M1Result<()> {
        let state = self.public.replay.public_state();
        let height = row.block.virtual_block.metadata.height;
        let result_path = covering_result_path(&self.root, &state.entries, source)?;
        let archive = self.root.parent().ok_or_else(|| problem("Force evidence root missing"))?;
        let ancestry = evidence::from_path(archive, &result_path)?;
        let selected = state.publications.results.get(&source).ok_or_else(|| problem("Force G acceptance proof not indexed"))?;
        let q = selected.q_avail.ok_or_else(|| problem("Force G acceptance has no actual q_avail"))?;
        let public_bytes = evidence::from_path(archive, &self.root.join("espresso").join(format!("{q:04}.bin")))?;
        let position = poc_types::hex(&checked(poc_viewer_gfr::encode_position(&row.position))?);
        let record = json!({"height":height,"accepted_us":self.now.tick,"accept_seq":self.trace_seq,
            "entry_gpos":position,"position":row.position,"q_avail":q,"physical_digest":row.block.physical_digest,"source":source,
            "publication_ref":public_bytes,"physical_ancestry_ref":ancestry,"virtual_block":row.block.virtual_block,"native_block":row.block.native_block,
            "native_hash":row.block.native_hash,"state":row.block.state});
        durable_file(&self.root.join("g-accepted").join(format!("{height:06}.json")),&serde_json::to_vec(&record)?)?;
        let item = RowAcceptance { height, accept_seq:self.trace_seq, accepted_us:self.now.tick,
            source_ref:public_bytes, physical_ancestry_ref:ancestry };
        let entries = &mut self.suite.as_mut().expect("Force mode").delivery_inputs.accepts;
        check(entries.insert(height,item).is_none(), "Force G acceptance was recorded twice")?;
        for role in 0..2 { self.schedule(self.now.tick,Event::SuiteDeliveryCapture(role))?; }
        Ok(())
    }

    fn record_delivery(
        &mut self,
        seq: u64,
        delivery: &RecordDelivery,
        finalized: Option<&BridgeResult>,
    ) -> M1Result<()> {
        let record = delivery.record();
        let append = record.effects.iter().filter_map(|effect| match effect {
            ReplayEffect::Append { first, last, source: GlobalSource::Regional(key) } =>
                Some(json!({"first": first, "last": last, "cid":key.cid, "physical_id":key.block_hash})),
            _ => None,
        }).collect::<Vec<_>>();
        let mut detail = json!({
            "source_seq": seq, "id": delivery.id(), "position": record.position, "append": append,
            "events": record.events, "event_ids": delivery.event_ids(),
        });
        if let InputRef::L1(control) = &record.input_ref {
            detail["input"] = json!({
                "target_beta": control.force_branch(), "control_seq": control.control_seq,
                "position": control.position,
            });
        }
        if let Some(basis)=delivery.resume_material() {
            detail["resume"]=json!({"position":basis.position,"set_position":basis.set_position,
                "cut_digest":basis.digest,"target":basis.target});
        }
        self.log("GfrReplayRecord", None, detail)?;
        if self.resume_probe || self.upstream.is_some() {
            return self.record_resume_probe(delivery, finalized);
        }
        if let Some(basis)=delivery.resume_material() {
            let state=self.public.replay.public_state();
            if self.m5.is_some() {
                let descriptor = match &state.tail {
                    poc_viewer_gfr::Tail::Next(descriptor) => Some(descriptor),
                    _ => None,
                };
                if let Some(descriptor)=descriptor {
                    durable_file(&self.root.join("descriptor-b1-r0.bin"),&descriptor.encode_checked()?)?;
                }
                let activation=json!({"position":record.position,"resume_position":basis.position,
                    "set_position":basis.set_position,"record_id":delivery.id(),"descriptor":descriptor,
                    "cut_digest":basis.digest,"anchor_native_hash":basis.target.native_hash,
                    "target":basis.target,"l1_floor":state.l1_floor,"plan_basis_height":
                    descriptor.map(|d|state.plan_bases[&d.cid].height),
                    "halted":matches!(state.tail,poc_viewer_gfr::Tail::Halt{..})});
                self.pending_control=false;
                self.governance_applied=true;
                self.journal("Applied",activation.clone())?;
                self.log("ResumeActivated",None,activation)?;
                return Ok(());
            }
            let poc_viewer_gfr::Tail::Next(descriptor)=&state.tail else {return Err(problem("M4 missing assignment"));};
            check(descriptor.plan.region.get()==2 && descriptor.anchor==basis.target.anchor
                && descriptor.plan.window.h_min==21 && descriptor.plan.window.h_max==30,"M4 incorrect restoration")?;
            durable_file(&self.root.join("descriptor-b1-r0.bin"),&descriptor.encode_checked()?)?;
            self.log("ResumeActivated",None,json!({"position":record.position,"resume_position":basis.position,
                "set_position":basis.set_position,"record_id":delivery.id(),"descriptor":descriptor,
                "cut_digest":basis.digest,"anchor_native_hash":basis.target.native_hash,
                "plan_basis_height":state.plan_bases[&descriptor.cid].height,"l1_floor":state.l1_floor}))?;
            return Ok(());
        }
        if self.suite.is_some() {
            for event in &record.events {
                if let LifecycleBody::SessionAssigned { descriptor } = &event.body {
                    let anchor = &descriptor.anchor;
                    if anchor.block.height > self.public.inputs.genesis.anchor.block.height
                        && self.history.last().and_then(|step| step.chain.last()).map(|tip| tip.digest()).transpose()? != Some(anchor.block.block_id)
                    {
                        let accepted = match finalized {
                            Some(value) if value.key().block_hash == anchor.block.block_id => value.clone(),
                            _ => self.accepted_result(anchor.block.block_id)?,
                        };
                        let prior = accepted.result();
                        let basis = self.public.replay.public_state().plan_bases.get(&prior.descriptor.cid).map(|basis| basis.encode());
                        self.history.push(AnchorStep { descriptor: prior.descriptor.clone(), chain: prior.chain.clone(),
                            final_proof: prior.final_proof.clone(), plan_basis: basis });
                    }
                    let file = self.root.join(format!("descriptor-b{}-r{}.bin", descriptor.plan.session.beta, descriptor.plan.session.r));
                    durable_file(&file, &descriptor.encode_checked()?)?;
                    let binding = json!({"assignment_position":record.position,"record_id":delivery.id(),
                        "session":descriptor.plan.session,"cid":descriptor.cid,"events":record.events});
                    durable_file(&file.with_extension("assignment.json"), &serde_json::to_vec(&binding)?)?;
                }
            }
            let suite=self.suite.as_mut().expect("Force mode");
            let release=suite.governance.resolve(record,self.public.replay.public_state(),self.now.tick,&mut suite.evidence)?;
            self.suite_release(release)?;
            if record.position.kind == ReplayKind::Expire {
                self.log("PublicHalt",None,json!({"position":record.position,"record_id":delivery.id()}))?;
            }
            return Ok(());
        }
        if let [closed, assigned] = record.events.as_slice()
            && let (
                LifecycleBody::SessionClosed {
                    session,
                    reason: CloseReason::Complete,
                },
                LifecycleBody::SessionAssigned { descriptor },
            ) = (&closed.body, &assigned.body)
        {
            let anchored = match finalized {
                Some(result) if result.key().block_hash == descriptor.anchor.block.block_id => result.clone(),
                _ => self.accepted_result(descriptor.anchor.block.block_id)?,
            };
            let prior = anchored.result();
            check(
                &prior.descriptor.plan.session == session
                    && descriptor.anchor.block.block_id == anchored.key().block_hash,
                "M1 replay handoff did not bind accepted anchor",
            )?;
            self.history.push(AnchorStep {
                descriptor: prior.descriptor.clone(),
                chain: prior.chain.clone(),
                final_proof: prior.final_proof.clone(),
                plan_basis: None,
            });
            durable_file(
                &self
                    .root
                    .join(format!("descriptor-r{}.bin", descriptor.plan.session.r)),
                &descriptor.encode_checked()?,
            )?;
            let projections = record
                .events
                .iter()
                .map(lifecycle_projection)
                .collect::<std::result::Result<Vec<_>, _>>();
            self.log("Handoff", None, json!({
                "record_id": delivery.id(), "position": record.position, "old_cid": prior.descriptor.cid,
                "new_cid": descriptor.cid, "anchor": descriptor.anchor, "window": descriptor.plan.window,
                "reference_block": descriptor.plan.reference_block, "lifecycle_projection": projections?,
            }))?;
        } else if let [closed, assigned] = record.events.as_slice()
            && let (
                LifecycleBody::BranchClosed { branch, reason: CloseReason::Force },
                LifecycleBody::SessionAssigned { descriptor },
            ) = (&closed.body, &assigned.body)
        {
            let state = self.public.replay.public_state();
            let anchor = state.entries.iter().find(|entry|
                entry.block.physical_digest == Some(descriptor.anchor.block.block_id))
                .ok_or_else(|| problem("Force anchor is absent from G"))?;
            durable_file(&self.root.join(format!("descriptor-b{}-r{}.bin",
                descriptor.plan.session.beta, descriptor.plan.session.r)), &descriptor.encode_checked()?)?;
            let mut activation = json!({
                "position": record.position, "old_branch": branch, "new_branch": descriptor.plan.session.beta,
                "descriptor": descriptor, "anchor_native_hash": anchor.block.native_hash,
                "l1_floor": state.l1_floor, "head_height": descriptor.anchor.block.height,
                "espresso_q": self.public.next_q - 1, "record_id": delivery.id(),
            });
            if let Some(basis) = state.plan_bases.get(&descriptor.cid).copied() {
                activation["policy"] = json!({"enabled_mask":basis.active.policy.enabled_mask,
                    "order":basis.active.policy.order, "signed_floor":basis.active.policy.signed_floor,
                    "position":basis.active.force, "control_seq":basis.active.control_seq, "floor":basis.active.floor});
                activation["plan_basis"] = json!({"height":basis.height, "block_hash":basis.block_hash});
                let prior = self.accepted_result(descriptor.anchor.block.block_id)?;
                self.history.push(AnchorStep {
                    descriptor: prior.result().descriptor.clone(),
                    chain: prior.result().chain.clone(),
                    final_proof: prior.result().final_proof.clone(),
                    plan_basis: None,
                });
                self.pending_control = false;
                self.governance_applied = true;
                if self.suite.is_none() { self.journal("Applied", activation.clone())?; }
            }
            self.log("ForceActivated", None, activation)?;
        } else if self.m5.is_some() && record.position.kind==ReplayKind::Expire {
            self.log("PublicHalt",None,json!({"position":record.position,"record_id":delivery.id()}))?;
        } else if self.scenario.is_some() {
            if let InputRef::L1(control) = &record.input_ref
                && self.pending_control
                && self.governance_intent.as_ref().is_some_and(|request| {
                    request.control_seq == control.control_seq
                        && Some(request.target_beta) == control.force_branch()
                })
            {
                let phase = if record.events.is_empty() { "Noop" } else { "Applied" };
                self.pending_control = false;
                self.governance_intent = None;
                self.governance_signatures.clear();
                self.journal(phase, json!({"position":record.position,"record_id":delivery.id()}))?;
            }
        } else {
            check(record.events.is_empty(), "unexpected public lifecycle event")?;
        }
        Ok(())
    }

    fn record_resume_probe(&mut self, delivery: &RecordDelivery, finalized: Option<&BridgeResult>) -> M1Result<()> {
        let record = delivery.record();
        if let Some(basis) = delivery.resume_material() {
            self.history.clear();
            self.log("ResumeActivated", None, json!({
                "position": record.position, "resume_position": basis.position, "set_position": basis.set_position,
                "record_id": delivery.id(), "cut_digest": basis.digest, "target": basis.target,
            }))?;
        }
        for event in &record.events {
            let LifecycleBody::SessionAssigned { descriptor } = &event.body else { continue; };
            let state = self.public.replay.public_state();
            let anchor = &descriptor.anchor;
            let derived_or_genesis = anchor == &state.genesis.anchor
                || state.resumes.values().any(|cut| &cut.target.anchor == anchor);
            let previous_tip = self.history.last().and_then(|step| step.chain.last())
                .map(|tip| tip.digest()).transpose()?;
            if !derived_or_genesis && previous_tip != Some(anchor.block.block_id) {
                let accepted = match finalized {
                    Some(value) if value.key().block_hash == anchor.block.block_id => value.clone(),
                    _ => self.accepted_result(anchor.block.block_id)?,
                };
                let prior = accepted.result();
                self.history.push(AnchorStep {
                    descriptor: prior.descriptor.clone(), chain: prior.chain.clone(), final_proof: prior.final_proof.clone(),
                    plan_basis: state.plan_bases.get(&prior.descriptor.cid).map(|basis| basis.encode()),
                });
            }
            let file = self.root.join(format!("descriptor-b{}-r{}.bin", descriptor.plan.session.beta, descriptor.plan.session.r));
            durable_file(&file, &descriptor.encode_checked()?)?;
            self.log("SessionAssigned", None, json!({
                "position": record.position, "record_id": delivery.id(), "descriptor": descriptor,
            }))?;
        }
        Ok(())
    }

    fn resume_signer_input(&mut self, reader: ResumeReader, produced: u64, input: SignerInput) -> M1Result<()> {
        let mut at = self.resume_delivery()?;
        at.produced_tick_us = produced;
        self.resume_signer_input_at(reader, at, input)
    }

    fn resume_hold_signer(&mut self, reader: ResumeReader, at: ResumeDelivery, input: HeldSignerInput) {
        self.resume_fault_gates.signer_inputs.entry(reader).or_default().push((at, input));
    }

    fn resume_signer_input_at(&mut self, reader: ResumeReader, at: ResumeDelivery, input: SignerInput) -> M1Result<()> {
        let path_held = matches!(&input, SignerInput::PublisherPath(path)
            if self.resume_fault_gates.publisher_paths.contains(&(reader, path.region)));
        if !self.resume_signer_running(reader) || path_held {
            if let SignerInput::PublisherPath(path) = &input {
                self.log("ResumePublisherPathHeld", None,
                    json!({"reader":reader,"region":path.region,"source_ref":path.evidence_ref,"delivery":at}))?;
            }
            if !matches!(input, SignerInput::Clock(_)) {
                self.resume_hold_signer(reader, at, HeldSignerInput::Governance(input));
            }
            return Ok(());
        }
        self.live.as_mut().expect("live committee").governance.receive(at, reader, input)?;
        self.resume_schedule_gov_poll(self.now.tick + 1)
    }

    fn resume_release_signer_inputs(&mut self, reader: ResumeReader) -> M1Result<()> {
        if !self.resume_signer_running(reader) { return Ok(()); }
        let held = self.resume_fault_gates.signer_inputs.remove(&reader).unwrap_or_default();
        for (origin, input) in held {
            let at = ResumeDelivery { delivered_tick_us: self.now.tick, causal_wave: self.now.wave, ..origin };
            match input {
                HeldSignerInput::Governance(input) => self.resume_signer_input_at(reader, at, input)?,
                HeldSignerInput::Ordering(row, reference) => self.resume_receive_ordering(reader, row, reference, Some(at))?,
                HeldSignerInput::L1(slot) => self.resume_batch_l1_at(Some(reader), slot, at)?,
                HeldSignerInput::Cut(pending) => self.resume_receive_cut(pending, at)?,
                HeldSignerInput::Capability(sample) => self.resume_capability_at(reader, at, sample)?,
            }
        }
        self.resume_apply_cuts()
    }

    fn resume_schedule_gov_poll(&mut self, tick: u64) -> M1Result<()> {
        if let Some(live) = &mut self.live && live.polls.insert(tick) {
            self.schedule(tick, Event::ResumeGovPoll)?;
        }
        Ok(())
    }

    fn resume_signer_clock(&mut self, round: u64) -> M1Result<()> {
        use super::governance::resume::policy::ClockMaterial;
        let run = self.upstream.as_ref().expect("RESUME runtime");
        let lag = run.clock.rpc_one_way_us;
        let period = run.clock.replica_refresh_us;
        let lease = run.clock.replica_lease_us;
        let sample_at = self.now.tick.checked_sub(lag).ok_or_else(|| problem("signer clock reply before request"))?;
        let run_id = run.run_id;
        let cfg = self.public.inputs.config.reference()?;
        let received = self.now.tick;
        for (id, reader) in RESUME_SIGNERS.into_iter().enumerate() {
            let node = 100 + id as u32;
            let clock = ClockMaterial { received_us: received, sample: crate::ClockSample {
                run_id, node, incarnation: 1, request_id: round + 1, sequence: round + 1,
                clock_domain: hash_parts(b"I1/clock-domain/v1", &[&run_id, cfg.as_bytes(), &node.to_be_bytes()]),
                rate_profile: Profile::rate_profile(), as_of_tick_us: sample_at,
                node_time_at_as_of_us: i64::try_from(sample_at)?, uncertainty_us: 0,
                lease_end_tick_us: sample_at.checked_add(lease).ok_or_else(|| problem("signer lease overflow"))?,
            }};
            let reference = self.resume_raw(&clock)?;
            self.resume_signer_input(reader, sample_at, SignerInput::Clock(reference))?;
        }
        self.schedule(received + period, Event::ResumeSignerClock(round + 1))
    }

    fn resume_probe_round(&mut self, round: u64) -> M1Result<()> {
        use super::force_suite::{governance::ProbeReport, probe};
        let run = self.upstream.as_ref().expect("RESUME runtime");
        let id = Hash32::new(run.run_id);
        let config = Hash32::new(*self.public.inputs.config.reference()?.as_bytes());
        let half = run.clock.probe_response_us / 2;
        let close = run.clock.probe_close_us;
        let period = run.clock.probe_round_us;
        check(self.now.tick == round.checked_mul(period).ok_or_else(|| problem("probe tick overflow"))?,
            "probe scheduler differs from registered round")?;
        let mut requests = Vec::new();
        for region in 0..3 {
            let region = RegionId::new(region)?;
            let mut incomplete = ProbeReport { region, round, requests: Vec::new(), replies: Vec::new() };
            for member in 0..5 {
                let pid = Pid::new(region.get() * 5 + member)?;
                let request = probe::challenge(id, config, pid, round, 0)
                    .ok_or_else(|| problem("probe interval overflow"))?;
                incomplete.requests.push(request.clone());
                requests.push(request);
            }
            self.live.as_mut().expect("governance").probes.insert((round, region), incomplete);
            self.schedule(self.now.tick + close, Event::ResumeProbeClose(round, region))?;
        }
        for request in requests {
            self.schedule(self.now.tick + 2 * half, Event::ResumeProbeReply(request))?;
        }
        self.schedule(self.now.tick + period, Event::ResumeProbeRound(round + 1))
    }

    fn resume_probe_reply(&mut self, request: ProbeRequest) -> M1Result<()> {
        use super::force_suite::{probe, types::ProbeReply};
        let worker = &mut self.workers[usize::from(request.pid.get())];
        if !Self::resume_region_member_allowed(self.resume_fault_gates.reachability, request.pid)
            || worker.offline || worker.child.try_wait()?.is_some() { return Ok(()); }
        let key = commonware_cryptography::ed25519::PrivateKey::from_seed(303_000 + u64::from(request.pid.get()));
        let reply = ProbeReply { challenge_bytes: request.challenge_bytes.clone(), pid: request.pid,
            signature: probe::sign(&key, &request), received_us: self.now.tick };
        self.resume_raw(&json!({"kind":"authenticated_probe_reply","request":request,"reply":reply}))?;
        self.live.as_mut().expect("live").probes.get_mut(&(request.round, request.region))
            .ok_or_else(|| problem("reply outside closed round"))?.replies.push(reply);
        Ok(())
    }

    fn resume_probe_close(&mut self, round: u64, region: RegionId) -> M1Result<()> {
        let report = self.live.as_mut().expect("live").probes.remove(&(round, region))
            .ok_or_else(|| problem("missing open region probe round"))?;
        let reference = self.resume_raw(&report)?;
        let tick = self.now.tick;
        let delays = self.upstream.as_ref().expect("RESUME runtime").input.profile.reader_delays_us.signer;
        let live = self.live.as_mut().expect("live");
        if report.replies.len() >= 4 {
            live.anchor_members.insert(region, (tick, report.replies[0].pid));
        } else {
            live.anchor_members.remove(&region);
        }
        for (i, reader) in RESUME_SIGNERS.into_iter().enumerate() {
            self.schedule(tick + delays[i], Event::ResumeSignerInput(reader, tick, SignerInput::ClosedProbe {
                region, round, report_ref: reference.clone(), available: true,
            }))?;
        }
        Ok(())
    }

    fn resume_raw(&mut self, value: &impl serde::Serialize) -> M1Result<ResumeFileRef> {
        self.upstream.as_mut().expect("RESUME runtime").bytes(&serde_json::to_vec(value)?)
    }

    fn resume_native_record(&mut self, reader: ResumeReader, record: &RecordDelivery,
        before_branch: u64, state: &PublicReplayState,
    ) -> M1Result<ResumeFileRef> {
        let row = record.record();
        let input = match &row.input_ref {
            InputRef::L1(control) => json!({"kind":"l1", "control_kind":control.kind, "position":control.position,
                "control_seq":control.control_seq,"source_bytes":control.source_bytes}),
            InputRef::Espresso(q) => json!({"kind":"espresso","q":q}),
            InputRef::Expire(height) => json!({"kind":"expire","height":height}),
            InputRef::SessionEnd(session) => json!({"kind":"session_end","session":session}),
        };
        let mut outcome = None;
        let mut kind = if row.position.kind == ReplayKind::Expire { "g_expire" } else { "g_commit" };
        let effects = row.effects.iter().map(|effect| -> M1Result<Value> {
            Ok(match effect {
                ReplayEffect::Append { first,last,source:GlobalSource::Regional(key) } => {
                    let complete = state.publications.results.get(key).and_then(|entry|entry.q_avail)
                        .ok_or_else(||problem("committed regional append lacks its first complete position"))?;
                    let offset = last.checked_sub(state.genesis.anchor.block.height)
                        .and_then(|index|index.checked_sub(1)).ok_or_else(||problem("invalid G append height"))?;
                    let entry = state.entries.get(usize::try_from(offset)?)
                        .ok_or_else(||problem("G append outcome has no exact committed row"))?;
                    check(entry.position == row.position && entry.source == GlobalSource::Regional(*key)
                        && entry.block.physical_digest == Some(key.block_hash)
                        && entry.block.state.metadata.height == *last,
                        "G append outcome differs from the selected physical row")?;
                    kind = "g_append";
                    outcome = Some(json!({
                        "physical_hash":key.block_hash,"cid":key.cid,"first_complete_q":complete,
                        "first_height":first,"last_height":last,"height":last,
                        "origin":entry.block.state.metadata.origin,"native_hash":entry.block.native_hash,
                        "post_state_root":entry.block.state.root()?,
                    }));
                    json!({"kind":"append","first_height":first,"last_height":last,"cid":key.cid,
                        "physical_hash":key.block_hash})
                }
                ReplayEffect::Append { first,last,source:GlobalSource::Derived{resume_position,height} } =>
                    json!({"kind":"append","first_height":first,"last_height":last,"resume_position":resume_position,"height":height}),
                ReplayEffect::Reset { resume_position,target_height,cut_digest } => {
                    let witness=self.live.as_ref().and_then(|live|live.cut_witnesses.get(&(reader,*resume_position)))
                        .ok_or_else(||problem("GFR applied before recording its named cut evidence"))?;
                    let basis=record.resume_material()
                        .ok_or_else(||problem("RESUME record lacks its actual anchor"))?;
                    check(basis.position==*resume_position && basis.target.anchor.block.height==*target_height,
                        "captured anchor does not correspond to committed replacement")?;
                    kind = "g_replace";
                    outcome = Some(json!({
                        "l1_position":resume_position,"target_height":target_height,"cut_digest":cut_digest,
                        "cut":witness,"native_hash":basis.target.native_hash,
                        "post_state_root":basis.target.state.root()?,
                    }));
                    json!({"kind":"reset","resume_position":resume_position,"target_height":target_height,
                        "cut_digest":cut_digest,"cut_ref":witness.cut_ref})
                }
                ReplayEffect::Duty { .. } => json!({"kind":"duty"}),
            })
        }).collect::<M1Result<Vec<_>>>()?;
        let reference = self.resume_raw(&json!({"reader":reader,
            "position":poc_types::hex(&checked(poc_viewer_gfr::encode_position(&row.position))?),
            "record_id":record.id(),"event_ids":record.event_ids(),"branch_before":before_branch,
            "branch_after":state.branch,"events":row.events,"input":input,"effects":effects}))?;
        let at = self.resume_delivery()?;
        if kind=="g_replace" && let Some(value)=&mut outcome {
            value["applied"]=json!(at);
        }
        let outcome = outcome.as_ref().map(|value|self.resume_raw(value)).transpose()?;
        self.capture_resume_outcome(at, "gfr", resume_capture_reader(reader), kind,
            reference.clone(), Some(&row.position), None,outcome)?;
        if reader == ResumeReader::GfrA {
            let seq = self.capture.as_ref().expect("RESUME capture").last_seq();
            let live = self.live.as_mut().expect("live");
            live.authority_capture_seq = Some(seq);
            live.authority_record_ref = Some(reference.clone());
        }
        Ok(reference)
    }

    fn resume_follower_replay(&mut self, reader: ResumeReader) -> M1Result<()> {
        loop {
            let live = self.live.as_ref().expect("live committee");
            let actor = live.readers.get(&reader).expect("named public replay");
            if actor.public.is_stopped() { return Ok(()); }
            let (status, next) = actor.public.plan_resume_position(&self.public)?;
            let Some(next) = next else {
                let waiting = match status {
                    poc_viewer_gfr::ReplayStatus::Wait { next_position, missing } =>
                        Some(super::resume_suite::api::Wait { reader,
                            l1_position: next_position.as_ref().and_then(|p| match p.index {
                                ReplayIndex::L1(position) => Some(position), _ => None,
                            }),
                            next_gfr_position: next_position,
                            missing: missing.iter().map(|item| format!("{item:?}")).collect(),
                        }),
                    _ => None,
                };
                let observe = reader == ResumeReader::GfrB
                    && live.boundary.as_ref().is_some_and(|boundary| boundary.gfr_b_stream.is_some()
                        || boundary.material_phase.is_some())
                    && waiting.as_ref().is_some_and(|wait| {
                        actor.wait.as_ref().is_none_or(|prior| prior.next_gfr_position != wait.next_gfr_position
                            || prior.l1_position != wait.l1_position || prior.missing != wait.missing)
                    });
                if observe { self.capture_resume_reader_wait(waiting.as_ref().expect("actual reader wait"))?; }
                self.live.as_mut().expect("live committee").readers.get_mut(&reader).expect("named replay").wait = waiting;
                return Ok(());
            };
            let prior = actor.public.state().clone();
            let coverage = actor.public.l1_coverage();
            let record = RecordDelivery::from_replay(&next, prior.records.len())?;
            let archive = self.resume_native_record(reader, &record, prior.branch, next.public_state())?;
            if reader == ResumeReader::GfrB {
                let at = self.resume_delivery()?;
                let coverage = coverage.ok_or_else(|| problem("public B cannot commit without L1 coverage"))?;
                let result = self.upstream.as_mut().expect("resume").delivery.as_mut().expect("batch relay")
                    .commit(at, reader, &prior, next.public_state(), &record,
                        L1Position { block: coverage.height, tx: u64::MAX, log: u64::MAX })?;
                self.resume_batch_outputs(result.outputs)?;
            }
            let actor = self.live.as_mut().expect("live committee").readers.get_mut(&reader).expect("named replay");
            actor.public.commit_resume_position(next);
            actor.latest_record = Some(archive.clone());
            if reader == ResumeReader::GfrB && let Some(basis) = record.resume_material() {
                self.resume_t14_after_apply(basis.position, &archive)?;
            }
            if reader == ResumeReader::GfrB && record.record().position.kind == ReplayKind::Resume
                && self.resume_gfr_b_restart_point(&record.record().position, &archive)? {
                return Ok(());
            }
        }
    }

    fn resume_gfr_b_restart_point(&mut self, position: &ReplayPosition, applied: &ResumeFileRef) -> M1Result<bool> {
        let Some(x05) = self.live.as_ref().and_then(|live| live.x05.as_ref()) else { return Ok(false); };
        if x05.case_id != "B1-x05-after-apply" || x05.gfr_b_restart.is_some() { return Ok(false); }
        let ReplayIndex::L1(control_position) = position.index else {
            return Err(problem("X05 GFR B application has no L1 position"));
        };
        let (cut, original_cut_at) = x05.gfr_b_cuts.get(&control_position).cloned()
            .ok_or_else(|| problem("GFR B RESUME has no released cut at its actual position"))?;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let applied_at = self.resume_delivery()?;
        let at = self.resume_delivery()?;
        let live = self.live.as_mut().expect("RESUME live");
        let x05 = live.x05.as_mut().expect("X05");
        let boundary = live.boundary.as_mut().expect("X05 boundary");
        let pair = boundary.controls.get(&cut.pair.resume_recorded).map(|control| control.pair.clone())
            .ok_or_else(|| problem("GFR B applied before the boundary saw its finalized receipt"))?;
        let mut cut_pair = cut.pair.clone();
        check(cut_pair.receipt_ref.sha256 == pair.receipt_ref.sha256, "GFR B cut has a different control receipt")?;
        cut_pair.receipt_ref = pair.receipt_ref.clone();
        check(cut_pair == pair, "GFR B cut names a different finalized control")?;
        boundary.observe(applied_at, boundary::Observation::ReaderResumeApplied {
            reader: ResumeReader::GfrB, pair: &pair, application_ref: applied,
        })?;
        let actor = &mut live.readers.get_mut(&ResumeReader::GfrB).expect("GFR B").public;
        let point = reader_recovery::RecoveryPoint {
            id: x05.case_id.clone(), reader: ResumeReader::GfrB, stage: reader_recovery::Stage::AfterApply,
            resume: position.clone(), recovered_batch: None, trigger_ref: applied.clone(),
        };
        let prepared = reader_recovery::prepare_gfr(&attempt, at, point, actor.replay(), &x05.gfr_b_inputs)?;
        let Some(request) = boundary.observe(at, boundary::Observation::RestartPoint {
            reader: ResumeReader::GfrB, phase: boundary::RestartPhase::AfterApply, pair: &pair,
            checkpoint: prepared.checkpoint_ref(), recovered: None,
        })?.restart else { return Ok(false); };
        let state = actor.state();
        let genesis = poc_viewer_gfr::InitInput::Genesis {
            config: state.config.clone(), genesis: state.genesis.clone(), parameters: state.parameters,
            expected_verification: state.verification.clone(),
        };
        let stopped = reader_recovery::retire_gfr(&attempt, at, prepared, actor.recovery_slot())?;
        let stop_ref = stopped.stop_ref().clone();
        x05.gfr_b_restart = Some(GfrBRestart {
            request, stop_ref: stop_ref.clone(), genesis, cut, original_cut_at, reopened: None,
        });
        self.capture_resume_event(at, "hub", "gfr_b", "x05_stopped", stop_ref, Some(position), None)?;
        self.schedule(self.now.tick, Event::ResumeReopenGfrB)?;
        Ok(true)
    }

    fn resume_reopen_gfr_b(&mut self) -> M1Result<()> {
        use reader_recovery::{GfrInputs, Reopened};
        let at = self.resume_delivery()?;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let live = self.live.as_mut().expect("RESUME live");
        let x05 = live.x05.as_mut().expect("X05");
        let actor = &mut live.readers.get_mut(&ResumeReader::GfrB).expect("GFR B").public;
        let restart = x05.gfr_b_restart.as_ref().ok_or_else(|| problem("missing GFR B restart request"))?;
        check(actor.is_stopped(), "X05 must reopen the actual stopped GFR B slot")?;
        let (stopped, restored) = actor.recovery_context(&self.public, |reads, services| {
            let inputs = || GfrInputs { reads, services };
            match reader_recovery::materialize_stopped_gfr(&attempt, at, &restart.stop_ref, &restart.genesis, inputs())? {
                Reopened::Ready { instance, .. } => {
                    let restored = reader_recovery::reopen_gfr(&attempt, at, &instance, inputs(), inputs())?;
                    Ok((Some(instance), restored))
                }
                Reopened::Wait { evidence } => Ok((None, Reopened::Wait { evidence })),
            }
        })?;
        match restored {
            Reopened::Wait { evidence } => {
                let run_id = self.upstream.as_ref().expect("RESUME").input.scenario.run_id.clone();
                self.capture.as_mut().expect("RESUME capture").record(EventRecord {
                    schema_version: 1, run_id, seq: 0, producer: "hub".into(), recipient: "gfr_b".into(),
                    kind: "x05_restore_wait".into(), delivery: at, tie_rank: poc_types::hex(&self.now.tie),
                    public_key_us: None, replay_position: None, l1_position: Some(restart.request.position),
                    local_clock: None, raw_ref: evidence, committed_ack_ref: None,
                    outcome: TraceOutcome::Wait, outcome_ref: None,
                })?;
            }
            Reopened::Ready { instance, evidence } => {
                let position = instance.public_state().pc.clone()
                    .ok_or_else(|| problem("reopened GFR B has no public position"))?;
                actor.commit_resume_position(instance);
                let request = restart.request.clone();
                live.boundary.as_mut().expect("X05 boundary").observe(at, boundary::Observation::Restarted {
                    request: &request, loaded_checkpoint: &request.checkpoint, raw_ref: &evidence,
                })?;
                x05.gfr_b_restart.as_mut().expect("restart").reopened =
                    Some((stopped.expect("reopened from durable checkpoint"), evidence.clone()));
                let held = std::mem::take(&mut x05.held);
                self.capture_resume_event(at, "hub", "gfr_b", "x05_reopened", evidence, Some(&position), None)?;
                self.resume_apply_cuts()?;
                self.resume_follower_replay(ResumeReader::GfrB)?;
                for event in held {
                    match event {
                        HeldGfrB::L1(source) => self.resume_gfr_b_l1(source)?,
                        HeldGfrB::Ordering(row, reference) =>
                            self.resume_reader_ordering(ResumeReader::GfrB, row, reference)?,
                        HeldGfrB::Cut(pending) => {
                            self.live.as_mut().expect("live").pending_cuts.push(pending);
                            self.resume_apply_cuts()?;
                        }
                    }
                }
                self.schedule(self.now.tick, Event::ResumeRedeliverGfrBCut)?;
            }
        }
        Ok(())
    }

    fn resume_redeliver_gfr_b_cut(&mut self) -> M1Result<()> {
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let at = self.resume_delivery()?;
        let restart = self.live.as_ref().expect("RESUME live").x05.as_ref().expect("X05")
            .gfr_b_restart.as_ref().ok_or_else(|| problem("X05 original cut missing"))?;
        let (cut, original_at) = (restart.cut.clone(), restart.original_cut_at);
        let duplicate = reader_recovery::ReleasedInput {
            reader: ResumeReader::GfrB, kind: reader_recovery::InputKind::Cut,
            delivery: original_at, raw_ref: cut.cut_ref.clone(),
        };
        let returned = ResumeDelivery {
            delivered_tick_us: at.delivered_tick_us, causal_wave: at.causal_wave, ..original_at
        };
        let actor = &mut self.live.as_mut().expect("RESUME live")
            .readers.get_mut(&ResumeReader::GfrB).expect("GFR B").public;
        let before = actor.replay().checkpoint();
        let receipt = serde_json::from_slice(&super::force_suite::config::reference_bytes(&attempt, &cut.pair.receipt_ref)?)?;
        let bytes = super::force_suite::config::reference_bytes(&attempt, &cut.cut_ref)?;
        require_original_cut_attachment(
            actor.attach_resume_cut(ResumeReader::GfrB, &cut, bytes, &receipt, &self.public.inputs)?,
        )?;
        self.capture_resume_event(returned, "d_b", "gfr_b", "g_cut_redelivery", cut.cut_ref, None, None)?;
        self.resume_follower_replay(ResumeReader::GfrB)?;
        let live = self.live.as_ref().expect("RESUME live");
        let x05 = live.x05.as_ref().expect("X05");
        let (stopped, reopened_ref) = x05.gfr_b_restart.as_ref().expect("restart").reopened.as_ref()
            .ok_or_else(|| problem("GFR B has not reopened"))?;
        let current = live.readers[&ResumeReader::GfrB].public.replay();
        let evidence = reader_recovery::verify_gfr_redelivery(&attempt, returned, stopped, reopened_ref,
            &x05.gfr_b_inputs, &duplicate, &before, current)?;
        self.capture_resume_event(at, "hub", "gfr_b", "x05_duplicate", evidence, None, None)
    }

    fn resume_d_b_holds_inputs(&self) -> bool {
        self.live.as_ref().and_then(|live| live.x05.as_ref())
            .and_then(|x05| x05.d_b.restart.as_ref())
            .is_some_and(|restart| !restart.resumed)
    }

    fn resume_d_b_before_cut(&mut self, wait: &super::resume_suite::api::Wait) -> M1Result<()> {
        if wait.reader != ResumeReader::DB || !wait.missing.iter().any(|reason| reason == "named_d_before_cursor_set") {
            return Ok(());
        }
        let at = self.resume_delivery()?;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let live = self.live.as_mut().expect("live");
        let x05 = live.x05.as_mut().expect("X05");
        let target = x05.d_b.target.as_ref().ok_or_else(|| problem("D B wait lacks its named finalized block"))?;
        check(wait.l1_position == Some(target.pair.cursor_set) && x05.d_b.restart.is_none(),
            "D B reached a different CursorSet or already stopped")?;
        let boundary = live.boundary.as_mut().expect("X05 boundary");
        let point = reader_recovery::RecoveryPoint {
            id: x05.case_id.clone(), reader: ResumeReader::DB, stage: reader_recovery::Stage::BeforeCut,
            resume: target.position.clone(), recovered_batch: None, trigger_ref: target.original.ledger_entry().raw_ref,
        };
        let relay = &mut self.upstream.as_mut().expect("resume").delivery.as_mut().expect("delivery").live;
        let (request, stop_ref) = relay.reader_recovery_context(ResumeReader::DB, |slot, _, _, _, _| {
            let old = slot.as_ref().ok_or_else(|| problem("D B is already stopped"))?;
            let prepared = reader_recovery::prepare_d(&attempt, at, point, old, &x05.d_b.inputs)?;
            let decision = boundary.observe(at, boundary::Observation::RestartPoint {
                reader: ResumeReader::DB, phase: boundary::RestartPhase::BeforeCut, pair: &target.pair,
                checkpoint: prepared.checkpoint_ref(), recovered: None,
            })?;
            let request = decision.restart.ok_or_else(|| problem("X05 selector did not select the actual D B checkpoint"))?;
            let stopped = reader_recovery::retire_d(&attempt, at, prepared, slot)?;
            Ok((request, stopped.stop_ref().clone()))
        })?;
        let position = target.position.clone();
        x05.d_b.restart = Some(DBRestart {request, stop_ref: stop_ref.clone(), reopened_ref: None, resumed: false, continued: false});
        self.capture_resume_event(at, "hub", "d_b", "x05_stopped", stop_ref, Some(&position), None)?;
        self.schedule(self.now.tick, Event::ResumeReopenDB)
    }

    fn resume_reopen_d_b(&mut self) -> M1Result<()> {
        use reader_recovery::{DInputs, Reopened};
        let at = self.resume_delivery()?;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let live = self.live.as_mut().expect("live");
        let x05 = live.x05.as_mut().expect("X05");
        let target = x05.d_b.target.as_ref().expect("D B cut boundary");
        let restart = x05.d_b.restart.as_mut().expect("D B stopped");
        let stopped = reader_recovery::materialize_stopped_d(&attempt, &restart.stop_ref)?;
        let relay = &mut self.upstream.as_mut().expect("resume").delivery.as_mut().expect("delivery").live;
        let restored = relay.reader_recovery_context(ResumeReader::DB, |slot, config, genesis, dep, verified| {
            reader_recovery::reopen_d(&attempt, at, &stopped, slot, DInputs {
                reader: ResumeReader::DB, config, genesis, dep, restored: verified, genesis_replay: verified,
            })
        })?;
        let position = target.position.clone();
        match restored {
            Reopened::Wait { evidence } => {
                let run_id = self.upstream.as_ref().expect("resume").input.scenario.run_id.clone();
                self.capture.as_mut().expect("capture").record(EventRecord {
                    schema_version: 1, run_id, seq: 0, producer: "hub".into(), recipient: "d_b".into(),
                    kind: "x05_restore_wait".into(), delivery: at, tie_rank: poc_types::hex(&self.now.tie),
                    public_key_us: Some(position.key_us),
                    replay_position: Some(poc_types::hex(&checked(poc_viewer_gfr::encode_position(&position))?)),
                    l1_position: Some(restart.request.position), local_clock: None, raw_ref: evidence,
                    committed_ack_ref: None, outcome: TraceOutcome::Wait, outcome_ref: None,
                })
            }
            Reopened::Ready { evidence, .. } => {
                live.boundary.as_mut().expect("X05 boundary").observe(at, boundary::Observation::Restarted {
                    request: &restart.request, loaded_checkpoint: &restart.request.checkpoint, raw_ref: &evidence,
                })?;
                restart.reopened_ref = Some(evidence.clone());
                let before_cut = restart.request.phase == boundary::RestartPhase::BeforeCut;
                self.capture_resume_event(at, "hub", "d_b", "x05_reopened", evidence, Some(&position), None)?;
                if before_cut {
                    self.schedule(self.now.tick, Event::ResumeContinueDB)
                } else {
                    self.resume_release_d_b_inputs()?;
                    self.schedule(self.now.tick, Event::ResumeRedeliverDB)
                }
            }
        }
    }

    fn resume_continue_d_b(&mut self) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let outputs = self.upstream.as_mut().expect("resume").delivery.as_mut().expect("delivery")
            .live.resume_reader_after_cut_boundary(at, ResumeReader::DB)?;
        self.resume_batch_outputs(outputs)?;
        self.resume_release_d_b_inputs()
    }

    fn resume_release_d_b_inputs(&mut self) -> M1Result<()> {
        let x05 = self.live.as_mut().expect("live").x05.as_mut().expect("X05");
        x05.d_b.restart.as_mut().expect("D B restart").resumed = true;
        let held = std::mem::take(&mut x05.d_b.held);
        for (origin, input) in held {
            let at = ResumeDelivery { delivered_tick_us: self.now.tick, causal_wave: self.now.wave, ..origin };
            match input {
                HeldDB::L1(slot) => self.resume_batch_l1_at(Some(ResumeReader::DB), slot, at)?,
                HeldDB::Da(request) => self.resume_da_at(request, at)?,
            }
        }
        Ok(())
    }

    fn resume_d_b_verify_continued(&mut self, cut: &super::resume_suite::api::HistoricalCut) -> M1Result<()> {
        if cut.reader != ResumeReader::DB { return Ok(()); }
        let Some(x05) = self.live.as_ref().and_then(|live| live.x05.as_ref()) else { return Ok(()); };
        let (Some(target), Some(restart)) = (&x05.d_b.target, &x05.d_b.restart) else { return Ok(()); };
        if restart.request.phase != boundary::RestartPhase::BeforeCut || restart.continued
            || target.pair.resume_recorded != cut.pair.resume_recorded { return Ok(()); }
        let Some(reopened_ref) = restart.reopened_ref.clone() else { return Ok(()); };
        let stop_ref = restart.stop_ref.clone();
        let position = target.position.clone();
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let at = self.resume_delivery()?;
        let stopped = reader_recovery::materialize_stopped_d(&attempt, &stop_ref)?;
        let x05 = self.live.as_mut().expect("live").x05.as_mut().expect("X05");
        let relay = &mut self.upstream.as_mut().expect("resume").delivery.as_mut().expect("delivery").live;
        let evidence = relay.reader_recovery_context(ResumeReader::DB, |slot, config, genesis, dep, verified| {
            let active = slot.as_ref().ok_or_else(|| problem("D B continuation is not installed"))?;
            reader_recovery::verify_d_continued(&attempt, at, &stopped, &reopened_ref, active,
                reader_recovery::DInputs { reader: ResumeReader::DB, config, genesis, dep,
                    restored: verified, genesis_replay: verified }, &x05.d_b.inputs)
        })?;
        x05.d_b.restart.as_mut().expect("D B restart").continued = true;
        self.capture_resume_event(at, "hub", "d_b", "x05_continued", evidence, Some(&position), None)?;
        self.schedule(self.now.tick, Event::ResumeRedeliverDB)
    }

    fn resume_redeliver_d_b(&mut self) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let x05 = self.live.as_ref().expect("live").x05.as_ref().expect("X05");
        let target = x05.d_b.target.as_ref().expect("D B cut boundary");
        let restart = x05.d_b.restart.as_ref().expect("D B restart");
        let original = &target.original;
        let duplicate = original.ledger_entry();
        let returned = ResumeDelivery { delivered_tick_us: at.delivered_tick_us, causal_wave: at.causal_wave, ..duplicate.delivery };
        let stop = reader_recovery::materialize_stopped_d(&attempt, &restart.stop_ref)?;
        let reopened = restart.reopened_ref.as_ref().ok_or_else(|| problem("D B redelivery requires committed reopen"))?;
        let relay = &mut self.upstream.as_mut().expect("resume").delivery.as_mut().expect("delivery").live;
        let before = relay.reader_recovery_context(ResumeReader::DB, |slot, _, _, _, _| {
            Ok(slot.as_ref().ok_or_else(|| problem("missing D B checkpoint before duplicate"))?.checkpoint())
        })?;
        let (producer, kind) = match original {
            DBOriginal::L1(original) => {
                let report = relay.finalized(returned, original.block.clone(), original.commands)?;
                check(report.source_ref == original.reference, "D B replay returned a different finalized original")?;
                ("anvil", "d_l1_redelivery")
            }
            DBOriginal::Da { request, body, .. } => {
                let outputs = relay.deliver_da(returned, request, body.clone())?;
                check(outputs.iter().any(|item| matches!(item, DownstreamOutput::Evidence(reference)
                    if reference.path.starts_with("rs03/live-da-delivery/"))),
                    "D B original body was not redelivered via its named DA input")?;
                ("da", "d_da_redelivery")
            }
        };
        let evidence = relay.reader_recovery_context(ResumeReader::DB, |slot, _, _, _, _| {
            let active = slot.as_ref().ok_or_else(|| problem("missing D B checkpoint after duplicate"))?;
            reader_recovery::verify_d_redelivery(&attempt, returned, &stop, reopened, &x05.d_b.inputs,
                &duplicate, &before, active)
        })?;
        let position = target.position.clone();
        self.capture_resume_event(returned, producer, "d_b", kind, duplicate.raw_ref, Some(&position), None)?;
        self.capture_resume_event(at, "hub", "d_b", "x05_duplicate", evidence, Some(&position), None)
    }

    fn resume_da(&mut self, request: DaRequest) -> M1Result<()> {
        let at = self.resume_delivery()?;
        if request.reader == ResumeReader::DB && self.resume_d_b_holds_inputs() {
            self.live.as_mut().expect("live").x05.as_mut().expect("X05").d_b.held.push((at, HeldDB::Da(request)));
            return Ok(());
        }
        self.resume_da_at(request, at)
    }

    fn resume_da_at(&mut self, request: DaRequest, at: ResumeDelivery) -> M1Result<()> {
        let directed = self.live.as_ref().and_then(|live| live.boundary.as_ref()).is_some_and(|boundary| boundary.gate_da);
        let relay = &mut self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut().expect("batch relay").live;
        let outputs = if directed {
            match relay.fetch_da(at, &request)? {
                DaFetch::Ready(body) => return self.resume_route_da(DirectedDa {request,body,origin:at}, at, false),
                DaFetch::Wait(outputs) => outputs,
            }
        } else {
            relay.da(at, &request)?
        };
        self.resume_da_outputs(&request, at, outputs)
    }

    fn resume_route_da(&mut self, original: DirectedDa, at: ResumeDelivery, redelivery: bool) -> M1Result<()> {
        let request = &original.request;
        let decision = self.live.as_mut().expect("live").boundary.as_mut().expect("DA boundary")
            .observe(at, boundary::Observation::ReaderOffer {
                origin:original.origin,reader:request.reader,
                object:boundary::ReaderObject::Da {commitment:request.commitment},raw_ref:&original.body,
            })?;
        match decision.route {
            boundary::Route::HoldUntilTick {tick_us} => {
                check(!redelivery && tick_us > self.now.tick, "DA hold did not advance time")?;
                self.schedule(tick_us, Event::ResumeReleaseDa(original))
            }
            boundary::Route::Pass => {
                let outputs = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
                    .live.deliver_da(at, request, original.body)?;
                self.resume_da_outputs(request,at,outputs)
            }
            _ => Err(problem("DA reader boundary requires a virtual tick")),
        }
    }

    fn resume_da_outputs(&mut self, request: &DaRequest, at: ResumeDelivery, outputs: Vec<DownstreamOutput>)
        -> M1Result<()> {
        let mut drain_proof_arrived = false;
        for item in &outputs {
            if let DownstreamOutput::Evidence(reference) = item && reference.path.starts_with("rs03/live-da-delivery/") {
                drain_proof_arrived |= RESUME_SIGNERS.contains(&request.reader)
                    && self.resume_old_batch_drain_commitment() == Some(request.commitment);
                if self.capture.is_none() { continue; }
                let root = self.root.parent().ok_or_else(|| problem("missing attempt root"))?;
                let value: Value = serde_json::from_slice(&super::force_suite::config::reference_bytes(root, reference)?)?;
                let raw: ResumeFileRef = serde_json::from_value(value["raw_body_ref"].clone())?;
                if request.reader == ResumeReader::DB && let Some(x05) = self.live.as_mut().and_then(|live| live.x05.as_mut()) {
                    x05.record_d_b(reader_recovery::InputKind::Da, at, reference.clone());
                }
                self.capture_resume_event(at, "da", resume_capture_reader(request.reader), "d_da", raw.clone(), None, None)?;
                self.resume_d_b_after_first_batch(request, at, raw, reference.clone())?;
            }
        }
        self.resume_batch_outputs(outputs)?;
        if drain_proof_arrived {
            let sample = self.live.as_ref().and_then(|live| live.boundary.as_ref())
                .and_then(|boundary| boundary.old_batch_drain.as_ref())
                .and_then(|drain| drain.signer_samples.get(&request.reader)).cloned();
            if let Some((produced, sample)) = sample {
                self.schedule(self.now.tick, Event::ResumeCapability(request.reader, produced, sample))?;
            }
        }
        Ok(())
    }

    fn resume_d_b_after_first_batch(&mut self, da: &DaRequest, origin: ResumeDelivery, body: ResumeFileRef,
        reference: ResumeFileRef) -> M1Result<()> {
        if da.reader != ResumeReader::DB { return Ok(()); }
        let Some(live) = self.live.as_ref() else { return Ok(()); };
        let Some(x05) = live.x05.as_ref() else { return Ok(()); };
        if x05.case_id != "B1-x05-after-first-batch" || x05.d_b.restart.is_some() { return Ok(()); }
        let Some(applied) = live.applied_resume.as_ref() else { return Ok(()); };
        let resume = applied.position;
        let branch = applied.branch;
        let attempt = self.root.parent().ok_or_else(|| problem("missing X05 attempt root"))?.to_owned();
        let at = self.resume_delivery()?;
        let live = self.live.as_mut().expect("live");
        let x05 = live.x05.as_mut().expect("X05");
        let boundary = live.boundary.as_mut().expect("X05 boundary");
        let control = boundary.controls.get(&resume).ok_or_else(|| problem("D B first batch lacks its finalized control"))?;
        let pair = control.pair.clone();
        let position = ReplayPosition { key_us: control.activation_us, kind: ReplayKind::Resume, index: ReplayIndex::L1(resume) };
        let relay = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("delivery");
        let store = relay.artifacts.clone();
        let selected = relay.live.reader_recovery_after_first_batch(at, ResumeReader::DB, resume, da,
            |proof, slot, _, _, _, _| {
                check(proof.da_body_ref == body && proof.l1_source_ref == da.source_ref,
                    "D B first-batch proof changed its actual named DA/L1 input")?;
                let original = store.record("x05-first-batch-trigger", proof)?;
                let point = reader_recovery::RecoveryPoint {
                    id: x05.case_id.clone(), reader: ResumeReader::DB, stage: reader_recovery::Stage::AfterRecoveredBatch,
                    resume: position.clone(), recovered_batch: Some(reader_recovery::RecoveredBatch {
                        position: proof.position, first_height: proof.first_height, receipt_ref: proof.receipt_ref.clone(),
                    }), trigger_ref: original,
                };
                let active = slot.as_ref().ok_or_else(|| problem("first-batch D B is not running"))?;
                let prepared = reader_recovery::prepare_d(&attempt, at, point, active, &x05.d_b.inputs)?;
                let recovered = boundary::RecoveredBatch {
                    accepted: boundary::AcceptedBatch {
                        position:proof.position,tx_hash:proof.transaction_hash,first:proof.first_height,
                        last:proof.last_height,commitment:proof.commitment,raw_ref:proof.receipt_ref.clone(),
                    },
                    branch,parent_native_hash:proof.parent_native_hash,
                };
                let decision = boundary.observe(at, boundary::Observation::RestartPoint {
                    reader:ResumeReader::DB,phase:boundary::RestartPhase::AfterFirstBatch,pair:&pair,
                    checkpoint:prepared.checkpoint_ref(),recovered:Some(&recovered),
                })?;
                let Some(request) = decision.restart else { return Ok(None); };
                let stopped = reader_recovery::retire_d(&attempt, at, prepared, slot)?;
                Ok(Some((request, stopped.stop_ref().clone())))
            })?.flatten();
        let Some((request, stop_ref))=selected else { return Ok(()); };
        x05.d_b.target = Some(DBRecoveryTarget {
            pair,position:position.clone(), original:DBOriginal::Da { request:da.clone(),body,reference,delivery:origin }
        });
        x05.d_b.restart = Some(DBRestart {request,stop_ref:stop_ref.clone(),reopened_ref:None,resumed:false,continued:false});
        self.capture_resume_event(at,"hub","d_b","x05_stopped",stop_ref,Some(&position),None)?;
        self.schedule(self.now.tick,Event::ResumeReopenDB)
    }

    fn resume_deliver_cut(&mut self, pending: PendingHistoricalCut) -> M1Result<()> {
        let reader = cut_recipient(pending.cut.reader);
        if reader == ResumeReader::GfrB && self.resume_gfr_b_gate(GfrBStream::Cut) {
            return self.resume_offer_gfr_b(HeldGfrB::Cut(pending), None);
        }
        let mut at = self.resume_delivery()?;
        at.produced_tick_us = pending.produced.produced_tick_us;
        if !self.resume_signer_running(reader) {
            self.resume_hold_signer(reader, at, HeldSignerInput::Cut(pending));
            return Ok(());
        }
        self.resume_receive_cut(pending, at)
    }

    fn resume_receive_cut(&mut self, mut pending: PendingHistoricalCut, at: ResumeDelivery) -> M1Result<()> {
        pending.delivered = Some(at);
        let reader = cut_recipient(pending.cut.reader);
        self.capture_resume_event(at, resume_capture_reader(pending.cut.reader), resume_capture_reader(reader),
            "g_cut_delivery", pending.cut.cut_ref.clone(), None, None)?;
        self.live.as_mut().expect("live").pending_cuts.push(pending);
        self.resume_apply_cuts()
    }

    fn resume_apply_cuts(&mut self) -> M1Result<()> {
        let Some(live) = &mut self.live else { return Ok(()); };
        let pending = std::mem::take(&mut live.pending_cuts);
        let mut matched = BTreeSet::new();
        for pending in pending {
            let source_reader=pending.cut.reader;
            let reader=cut_recipient(source_reader);
            if !self.resume_signer_running(reader) {
                self.live.as_mut().expect("live").pending_cuts.push(pending);
                continue;
            }
            if reader == ResumeReader::GfrB
                && self.live.as_ref().expect("live").readers[&reader].public.is_stopped() {
                self.live.as_mut().expect("live").x05.as_mut().expect("X05").held.push(HeldGfrB::Cut(pending));
                continue;
            }
            let mut bound=pending.cut.clone();
            bound.reader=reader;
            let archive = self.root.parent().ok_or_else(|| problem("missing attempt root"))?;
            let bytes = super::force_suite::config::reference_bytes(archive, &bound.cut_ref)?;
            let receipt: Value = serde_json::from_slice(&super::force_suite::config::reference_bytes(archive, &bound.pair.receipt_ref)?)?;
            let ready = match reader {
                ResumeReader::GfrA => self.public.attach_resume_cut(&bound, bytes, &receipt)?,
                ResumeReader::Certifier => self.upstream.as_mut().expect("resume").delivery.as_mut()
                    .expect("batch relay").certifier_gfr.attach_resume_cut(reader,&bound,bytes,&receipt,&self.public.inputs)?,
                _ => self.live.as_mut().expect("live").readers.get_mut(&reader).expect("named reader")
                    .public.attach_resume_cut(reader,&bound,bytes,&receipt,&self.public.inputs)?,
            };
            if ready {
                let key=(reader,bound.pair.resume_recorded);
                let verified=self.resume_delivery()?;
                let evidence=CutWitness { source_reader, cut_ref:bound.cut_ref.clone(),receipt_ref:bound.pair.receipt_ref.clone(),
                    produced:pending.produced, delivered:pending.delivered.expect("cut scheduled for actual delivery"),verified };
                let witnesses=&mut self.live.as_mut().expect("live").cut_witnesses;
                if let Some(old)=witnesses.get(&key) {
                    check(old.cut_ref==evidence.cut_ref && old.receipt_ref==evidence.receipt_ref,
                        "conflicting named cut witness")?;
                } else {
                    witnesses.insert(key,evidence);
                    if reader == ResumeReader::GfrB
                        && let Some(x05) = self.live.as_mut().expect("live").x05.as_mut()
                        && x05.case_id == "B1-x05-after-apply" {
                        let at = pending.delivered.expect("named original cut delivery");
                        x05.record_gfr_b(reader_recovery::InputKind::Cut, at, bound.cut_ref.clone());
                        x05.gfr_b_cuts.insert(bound.pair.resume_recorded, (bound, at));
                    }
                }
                matched.insert(reader);
            } else { self.live.as_mut().expect("live").pending_cuts.push(pending); }
        }
        for reader in matched {
            match reader {
                ResumeReader::GfrA => self.replay_upstream_prefix()?,
                ResumeReader::Certifier => self.resume_certifier_replay()?,
                _ => self.resume_follower_replay(reader)?,
            }
        }
        Ok(())
    }

    fn resume_plan_anchor_paths(&mut self, reader: ResumeReader) -> M1Result<()> {
        let live = self.live.as_ref().expect("live committee");
        let state = live.readers[&reader].public.state();
        let branch = state.branch;
        let Some(view) = self.upstream.as_ref().expect("resume").delivery.as_ref().expect("batch relay").live.view(reader) else {
            return Ok(());
        };
        let (Some(l1), Some(d)) = (view.verified_l1, view.d) else { return Ok(()); };
        let fallback_or_conflict = (matches!(state.tail, poc_viewer_gfr::Tail::Halt { .. })
            && d.height > state.entries.len() as u64)
            || d.height.checked_sub(1).and_then(|h| state.entries.get(h as usize))
                .is_some_and(|row| row.block.native_hash != d.native_hash);
        if !fallback_or_conflict || live.active_control.is_some() { return Ok(()); }
        let candidates = live.anchor_members.clone();
        let tick = self.now.tick;
        let transport = self.upstream.as_ref().expect("resume").clock.rpc_one_way_us;
        for (region, (seen, pid)) in candidates {
            if tick.saturating_sub(seen) > 2_300_000 {
                continue;
            }
            let token = (branch, l1.block.height, d.native_hash, seen);
            if self.live.as_ref().expect("live").anchor_requests.get(&(reader, region)) == Some(&token) {
                continue;
            }
            let at = self.resume_delivery()?;
            let live = self.live.as_mut().expect("live");
            let Some(request) = live.governance.plan_anchor_path(at, reader, region, branch, None)? else {
                continue;
            };
            live.anchor_requests.insert((reader, region), token);
            self.capture_resume_event(at,"gfr",resume_capture_reader(reader),"anchor_path_requested",
                request.reference().clone(),None,None)?;
            self.schedule(tick + transport, Event::ResumeAnchorWork(reader, region, branch, pid, request))?;
        }
        Ok(())
    }

    fn resume_anchor_work(&mut self, reader: ResumeReader, region: RegionId, branch:u64,
        pid:Pid, request: super::resume_suite::live_governance::anchor_path::Request,
    ) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let worker = &mut self.workers[usize::from(pid.get())];
        let work = if !Self::resume_region_member_allowed(self.resume_fault_gates.reachability, pid)
            || worker.offline || worker.child.try_wait()?.is_some() {
            None
        } else {
            let scope = AnchorServiceBytes {
                root: self.root.parent().ok_or_else(||problem("missing attempt root"))?,
                files: std::iter::once(request.reference()).chain(request.materials()).collect(),
            };
            super::resume_suite::live_governance::anchor_path::retrieve_at_region(&request,pid,at,&scope)?
        };
        let Some(work) = work else { return self.resume_withdraw_anchor(reader,region,branch); };
        let raw = self.upstream.as_mut().expect("resume").bytes(&work.reply_bytes()?)?;
        self.capture_resume_event(at,"regional-state","hub","anchor_path_region_reply",raw.clone(),None,Some(raw.clone()))?;
        let delay = self.upstream.as_ref().expect("resume").clock.rpc_one_way_us;
        self.schedule(self.now.tick + delay, Event::ResumeAnchorCommit(reader,region,branch,request,work,raw))
    }

    fn resume_anchor_commit(&mut self, reader:ResumeReader, region:RegionId, branch:u64,
        request: super::resume_suite::live_governance::anchor_path::Request,
        work: super::resume_suite::live_governance::anchor_path::Work, raw:ResumeFileRef,
    ) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let output = self.live.as_mut().expect("live").governance.finish_anchor_path(at,&request,&work,&raw)?;
        if let Some(output) = output {
            self.schedule(self.now.tick, Event::ResumeSignerInput(reader,self.now.tick,output))
        } else {
            self.resume_withdraw_anchor(reader,region,branch)
        }
    }

    fn resume_withdraw_anchor(&mut self,reader:ResumeReader,region:RegionId,branch:u64)->M1Result<()> {
        let at = self.resume_delivery()?;
        let output = self.live.as_mut().expect("live").governance.withdraw_anchor_path(at,reader,region,branch)?;
        if let Some(output) = output {
            self.schedule(self.now.tick, Event::ResumeSignerInput(reader,self.now.tick,output))?;
        }
        Ok(())
    }

    fn resume_capability_source_changed(&mut self) -> M1Result<()> {
        if let Some(live)=&mut self.live {
            live.capability_revision=live.capability_revision.checked_add(1)
                .ok_or_else(||problem("capability evidence revision overflow"))?;
            self.resume_schedule_gov_poll(self.now.tick.saturating_add(1))?;
        }
        Ok(())
    }

    fn resume_sample_capabilities(&mut self) -> M1Result<()> {
        use super::resume_suite::downstream::live::capability::{DriverCapabilities, DriverQueueSnapshot};
        use super::force_suite::types::SubmissionBudget;
        let live = self.live.as_ref().expect("live committee");
        let run = self.upstream.as_ref().expect("resume");
        if live.active_control.is_some() || !run.l1.lane_available(L1Lane::Governance) {
            return Ok(());
        }
        let height = run.l1.finalized_slot;
        let included = run.l1.included_slot;
        let nonce = run.l1.next_nonce;
        let revision = live.capability_revision;
        if height < run.l1.config.genesis_origin || live.capability_sample.as_ref().is_some_and(|prior|
            (prior.finalized,prior.included,prior.nonce,prior.revision) == (height,included,nonce,revision)
                && prior.retry_at.is_none_or(|due| self.now.tick < due)) {
            return Ok(());
        }
        if !RESUME_SIGNERS.iter().any(|reader| {
            let Some(view) = run.delivery.as_ref().expect("batch relay").live.view(*reader) else { return false; };
            let (Some(tip), Some(d)) = (view.verified_l1, view.d) else { return false; };
            let g = live.readers[reader].public.state();
            tip.block.height == height && ((matches!(g.tail, poc_viewer_gfr::Tail::Halt { .. })
                && d.height > g.entries.len() as u64)
                || d.height.checked_sub(1).and_then(|h|g.entries.get(h as usize))
                   .is_some_and(|row| row.block.native_hash != d.native_hash))
        }) { return Ok(()); }
        let at = self.resume_delivery()?;
        let run = self.upstream.as_mut().expect("resume");
        l1::ready(&run.l1.apply(l1_adapter::Action::Tick { reference_us:at.delivered_tick_us })?)?;
        let block=run.l1.deliver("public-a",height)?;
        let prefix=L1BlockRef {
            height,
            hash:Hash32::new(batch_services::crypto::decode_fixed(block.raw_block()["hash"].as_str()
                .ok_or_else(||problem("missing finalized header hash"))?, "finalized header")?),
        };
        let (batch_reads, batcher)=run.l1.cursor_with_trace(BATCHER_L1_READER,height)?;
        let (cert_reads, certifier)=run.l1.cursor_with_trace(l1_reader_name(ResumeReader::Certifier),height)?;
        let (batcher,certifier)=match (batcher,certifier) {
            (Ok(a),Ok(b))=>(a,b),
            (Err(batch_services::accepted_view::ReadError::Wait(reason)),_) |
            (_,Err(batch_services::accepted_view::ReadError::Wait(reason))) => {
                let raw=self.resume_raw(&json!({"delivery":at,"finalized_prefix":prefix,
                    "reason":reason,"named_cursor_reads":[batch_reads,cert_reads]}))?;
                return self.log("ResumeCapabilityWait",None,json!({"raw_ref":raw,"reason":reason}));
            }
            (Err(err),_)|(_,Err(err))=>return Err(err.into()),
        };
        let batch=run.delivery.as_mut().expect("batch relay");
        let mut inputs=batch.live.cursor(at,BatchService::Batcher,Ok(batcher))?;
        inputs.extend(batch.live.cursor(at,BatchService::Certifier,Ok(certifier))?);
        let (releases, replies)=run.l1.batch_queue_evidence(height)?;
        let next_nonce=run.l1.next_nonce;
        let lo=included+1;
        let hi=lo+1;
        let slot_s=run.l1.config.slot_seconds;
        let source=run.bytes(&serde_json::to_vec(&json!({
            "finalized_prefix":prefix,"observed_tick_us":self.now.tick,"next_nonce":next_nonce,
            "through_block":hi,"releases":releases,"actual_canonical_header":block.raw_block(),
            "named_cursor_reads":[batch_reads,cert_reads],"owned_submit_replies":replies,
        }))?)?;
        let queue_ref=self.resume_raw(&DriverQueueSnapshot {
            l1_prefix:prefix.clone(),observed_tick_us:self.now.tick,next_nonce,through_block:hi,
            source_ref:source.clone(),releases,
        })?;
        let expiry=lo.checked_mul(slot_s).and_then(|seconds|seconds.checked_mul(SECOND))
            .ok_or_else(||problem("driver quote expiry overflow"))?;
        let broadcast_by=expiry.checked_sub(1).ok_or_else(||problem("driver quote has no release interval"))?;
        let commitment=self.resume_raw(&json!({"source_ref":source,"l1_prefix":prefix,
            "as_of_tick_us":self.now.tick,"first_slot":lo,"last_slot":hi,
            "broadcast_by_us":broadcast_by,"valid_until_us":expiry}))?;
        let write=self.resume_raw(&json!({"source_ref":source,"l1_prefix":prefix,"observed_tick_us":self.now.tick,
            "next_nonce":next_nonce,"first_writable_slot":lo}))?;
        let budget=SubmissionBudget {as_of_tick_us:self.now.tick,
            broadcast_by_us:broadcast_by,inclusion_min_s:lo*slot_s,inclusion_max_s:hi*slot_s,
            valid_until_us:expiry,commitment_ref:commitment};
        let driver=DriverCapabilities {l1_prefix:prefix,budget,write_ref:Some(write),queue_ref:Some(queue_ref)};
        let run=self.upstream.as_mut().expect("resume");
        let sample=Arc::new(run.delivery.as_mut().expect("batch relay").live.sample_capabilities(at,driver)?);
        let delay=run.input.profile.reader_delays_us.signer;
        let period=run.clock.governance_poll_us;
        let root=self.root.parent().ok_or_else(||problem("missing attempt root"))?;
        let raw: Value=serde_json::from_slice(&super::force_suite::config::reference_bytes(root,sample.evidence_ref())?)?;
        let missing=raw["missing"].as_array().ok_or_else(||problem("capability sample omitted missing set"))?;
        let retry_at=(!missing.is_empty()).then(||self.now.tick.saturating_add(period));
        self.live.as_mut().expect("live").capability_sample=Some(CapabilityAttempt {
            finalized:height,included,nonce,revision,retry_at,
        });
        if let Some(tick)=retry_at {
            self.log("ResumeCapabilityWait",None,json!({"raw_ref":sample.evidence_ref(),"missing":missing}))?;
            self.resume_schedule_gov_poll(tick)?;
        }
        for (i,reader) in RESUME_SIGNERS.into_iter().enumerate() {
            self.schedule(self.now.tick + delay[i] + 1,
                Event::ResumeCapability(reader,self.now.tick,Arc::clone(&sample)))?;
        }
        self.resume_batch_outputs(inputs)
    }

    fn resume_deliver_capability(&mut self, reader:ResumeReader, produced:u64,
        sample:Arc<super::resume_suite::downstream::live::capability::CapabilitySample>) -> M1Result<()> {
        let mut at=self.resume_delivery()?;
        at.produced_tick_us=produced;
        if !self.resume_signer_running(reader) {
            self.resume_hold_signer(reader, at, HeldSignerInput::Capability(sample));
            return Ok(());
        }
        self.resume_capability_at(reader, at, sample)
    }

    fn resume_capability_at(&mut self, reader: ResumeReader, at: ResumeDelivery,
        sample: Arc<super::resume_suite::downstream::live::capability::CapabilitySample>) -> M1Result<()> {
        if let Some(drain) = self.live.as_mut().filter(|live| live.applied_resume.is_none())
            .and_then(|live| live.boundary.as_mut()).and_then(|boundary| boundary.old_batch_drain.as_mut()) {
            let produced = at.produced_tick_us;
            if drain.signer_samples.get(&reader).is_none_or(|(previous, _)| produced >= *previous) {
                drain.signer_samples.insert(reader, (produced, Arc::clone(&sample)));
            }
        }
        let output=self.upstream.as_mut().expect("resume").delivery.as_mut().expect("batch relay")
            .live.deliver_capabilities(at,reader,&sample)?;
        self.capture_resume_event(at,"batch-services",resume_capture_reader(reader),
            "service_capability",sample.evidence_ref().clone(),None,None)?;
        self.resume_batch_outputs(output)
    }

    fn resume_refresh_expired_capabilities(&mut self, tick:u64) -> M1Result<()> {
        let run=self.upstream.as_mut().expect("resume");
        let relay=run.delivery.as_mut().expect("batch relay");
        let prior=RESUME_SIGNERS.into_iter().map(|r|(r,relay.live.view(r)
            .and_then(|view|view.pending_jobs_ref))).collect::<Vec<_>>();
        relay.live.expire_capabilities(tick);
        let expired=prior.into_iter().filter_map(|(r,old)| {
            let view=relay.live.view(r)?;
            (old.is_some()&&view.pending_jobs_ref.is_none()).then_some((r,view))
        }).collect::<Vec<_>>();
        for (r,view) in expired {
            if !self.resume_signer_running(r) { continue; }
            let at=self.resume_delivery()?;
            self.live.as_mut().expect("live").governance.receive(at,r, SignerInput::DeliveryView(Box::new(view)))?;
        }
        Ok(())
    }

    fn resume_governance_poll(&mut self) -> M1Result<()> {
        let tick = self.now.tick;
        self.live.as_mut().expect("live").polls.remove(&tick);
        self.resume_refresh_expired_capabilities(tick)?;
        self.resume_sample_capabilities()?;
        let readers = self.live.as_ref().expect("live").governance.needs_observation(tick);
        for reader in readers {
            let at = self.resume_delivery()?;
            let live = self.live.as_mut().expect("live");
            let actor = live.readers.get(&reader).expect("signer");
            let result = live.governance.observe(at, reader, actor.public.state(),
                actor.latest_record.as_ref(), actor.wait.as_ref(), &self.upstream.as_ref().expect("resume").l1)?;
            self.resume_governance_outputs(result)?;
            self.resume_plan_anchor_paths(reader)?;
        }
        let at = self.resume_delivery()?;
        let outputs = self.live.as_mut().expect("live").governance.poll(at, &self.upstream.as_ref().expect("resume").l1)?;
        self.resume_governance_outputs(outputs)
    }

    fn resume_governance_outputs(&mut self, outputs: Vec<GovernanceOutput>) -> M1Result<()> {
        for output in outputs {
            match output {
                GovernanceOutput::Evidence(reference) => {
                    let at = self.resume_delivery()?;
                    self.capture_resume_event(at, "committee", "hub", "governance_evidence", reference, None, None)?;
                }
                GovernanceOutput::WakeAt(tick) => self.resume_schedule_gov_poll(tick)?,
                GovernanceOutput::Probe(request) => self.schedule(self.now.tick + 10_000, Event::ResumeProbeReply(request))?,
                GovernanceOutput::Submit(intent) => self.resume_governance_release(intent)?,
                GovernanceOutput::Reconcile(intent) => self.resume_governance_reconcile(intent)?,
            }
        }
        Ok(())
    }

    fn resume_governance_release(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        check(intent.lane == L1Lane::Governance, "unexpected governance lane")?;
        let live = self.live.as_ref().expect("live");
        if live.releases.contains_key(&intent.tx_hash) {
            return self.resume_governance_reconcile(intent);
        }
        if let Some(held) = live.boundary.as_ref().and_then(|boundary| boundary.held_tx.as_ref())
            && held.intent.lane == L1Lane::Governance {
            return check(held.matches(&intent), "governance changed the held original transaction");
        }
        check(live.active_control.is_none(), "second active governance transaction")?;
        if live.boundary.is_some() {
            let class = self.resume_control_class(&intent)?;
            return self.resume_boundary_offer_tx(intent, class);
        }
        self.resume_broadcast_governance(intent)
    }

    fn resume_control_class(&self, intent: &super::resume_suite::api::TxIntent) -> M1Result<boundary::TxClass> {
        let root = self.root.parent().ok_or_else(|| problem("missing control evidence root"))?;
        let evidence: Value = serde_json::from_slice(&super::force_suite::config::reference_bytes(
            root, &intent.request_or_job_ref)?)?;
        let request: gov::resume::ControlRequest = serde_json::from_value(evidence["request"].clone())?;
        Ok(match request.intent {
            gov::resume::ControlIntent::Resume(request) =>
                boundary::TxClass::VerifiedResume {target_height:request.target_height},
            gov::resume::ControlIntent::Force(_) => boundary::TxClass::Other,
        })
    }

    fn resume_boundary_offer_tx(&mut self, intent: super::resume_suite::api::TxIntent, class: boundary::TxClass)
        -> M1Result<()> {
        let at = self.resume_delivery()?;
        let driver = &mut self.upstream.as_mut().expect("resume").l1;
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("boundary");
        let next_block = driver.included_slot + 1;
        let decision = boundary.observe(at, boundary::Observation::Tx { next_block, origin: at, intent: &intent, class })?;
        match decision.route {
            boundary::Route::Pass => self.resume_dispatch_boundary_tx(intent),
            boundary::Route::HoldUntilBlock { block } => {
                check(boundary.held_tx.is_none() && block > next_block, "invalid boundary transaction hold")?;
                driver.hold_boundary_nonce(intent.lane, intent.tx_hash, intent.nonce)?;
                boundary.held_tx = Some(BoundaryTx { origin: at, release_block: block, intent, class });
                Ok(())
            }
            boundary::Route::HoldUntilTick { .. } => Err(problem("transaction boundary requires an L1 slot")),
        }
    }

    fn resume_boundary_before_mine(&mut self, slot: u64) -> M1Result<()> {
        let Some(boundary) = self.live.as_mut().and_then(|live| live.boundary.as_mut()) else { return Ok(()); };
        if boundary.held_tx.as_ref().is_none_or(|held| slot < held.release_block) { return Ok(()); }
        let held = boundary.held_tx.take().expect("boundary original transaction");
        let at = self.resume_delivery()?;
        let driver = &mut self.upstream.as_mut().expect("resume").l1;
        check(slot == driver.included_slot + 1, "boundary release is outside the driver's actual next slot")?;
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("boundary");
        let decision = boundary.observe(at, boundary::Observation::Tx {
            next_block: slot, origin: held.origin, intent: &held.intent, class: held.class,
        })?;
        check(matches!(decision.route, boundary::Route::Pass), "boundary did not release the original at its slot")?;
        driver.release_boundary_nonce(held.intent.lane, held.intent.tx_hash, held.intent.nonce)?;
        self.resume_dispatch_boundary_tx(held.intent)
    }

    fn resume_dispatch_boundary_tx(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        match intent.lane {
            L1Lane::Governance => self.resume_broadcast_governance(intent),
            L1Lane::Batch => self.resume_broadcast_batch(intent),
        }
    }

    fn resume_broadcast_governance(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        let directed = self.live.as_ref().and_then(|live| live.boundary.as_ref())
            .is_some_and(|boundary| boundary.reconcile_ordering && boundary.reconcile_intent.is_none())
            && matches!(self.resume_control_class(&intent)?, boundary::TxClass::VerifiedResume { .. });
        let original = directed.then(|| intent.clone());
        let hide_reply = self.resume_lost_reply_armed(L1Lane::Governance);
        let at = self.resume_delivery()?;
        let run = self.upstream.as_mut().expect("resume");
        let root = self.root.parent().ok_or_else(|| problem("missing evidence root"))?;
        let action = L1Enqueue {
            lane: intent.lane, action_id: intent.action_id, raw_tx_ref: intent.raw_tx_ref,
            tx_hash: intent.tx_hash, nonce: intent.nonce, request_or_job_ref: intent.request_or_job_ref,
            release_seq: at.event_id,
        };
        check(!run.l1.was_queued(action.tx_hash), "control transaction already has an original release")?;
        let receipt = run.l1.enqueue(root, self.now.tick, action.clone(), hide_reply)?;
        let driver = run.l1.submission_receipt(root, &action)?;
        let release_ref = self.resume_raw(&json!({
            "tx_hash": action.tx_hash, "raw_tx_ref": action.raw_tx_ref, "nonce": action.nonce,
            "request_or_job_ref": action.request_or_job_ref, "action_id": action.action_id,
            "release_seq": action.release_seq, "delivery": at, "driver": driver,
        }))?;
        self.capture_resume_event(at, "committee", "anvil", "control_release",
            release_ref.clone(), None, Some(driver.command_reply_ref.clone()))?;
        if hide_reply { self.resume_record_lost_reply(at, &action, &release_ref, &driver)?; }
        if driver.driver_ready && let Some(original) = original {
            self.resume_directed_release(at, original, &release_ref)?;
        }
        let live = self.live.as_mut().expect("live");
        live.active_control = Some(action.tx_hash);
        live.releases.insert(action.tx_hash, ReleasedGovernanceTx {
            action, release_ref, command_id: driver.command_id, status: receipt.status,
            last_reconcile_tick: None, finalized_control: None, batch_range: None,
        });
        let confirmed = live.governance.enqueue_receipt(at, receipt, &self.upstream.as_ref().expect("resume").l1)?;
        self.resume_governance_outputs(confirmed)
    }

    fn resume_governance_reconcile(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        if let Some(held) = self.live.as_ref().and_then(|live| live.boundary.as_ref())
            .and_then(|boundary| boundary.held_tx.as_ref()).filter(|held| held.intent.lane == L1Lane::Governance) {
            return check(held.matches(&intent), "governance reconciliation changed the unbroadcast original");
        }
        if let Some((at, receipt)) = self.resume_reconcile_driver(&intent)? {
            let outputs = self.live.as_mut().expect("live").governance.enqueue_receipt(
                at, receipt, &self.upstream.as_ref().expect("resume").l1)?;
            self.resume_governance_outputs(outputs)?;
        }
        Ok(())
    }

    fn resume_reconcile_driver(&mut self, intent: &super::resume_suite::api::TxIntent)
        -> M1Result<Option<(ResumeDelivery, L1EnqueueReceipt)>> {
        self.resume_reconcile_driver_with_cause(intent, false)
    }

    fn resume_reconcile_driver_with_cause(&mut self, intent: &super::resume_suite::api::TxIntent, ordering_outage: bool)
        -> M1Result<Option<(ResumeDelivery, L1EnqueueReceipt)>> {
        let live = self.live.as_mut().expect("live");
        let releases = match intent.lane {
            L1Lane::Governance => &mut live.releases,
            L1Lane::Batch => &mut live.batch_releases,
        };
        let release = releases.get_mut(&intent.tx_hash)
            .ok_or_else(|| problem("reconciliation has no original driver release"))?;
        let action = &release.action;
        check(action.lane == intent.lane && action.action_id == intent.action_id
            && action.raw_tx_ref == intent.raw_tx_ref && action.tx_hash == intent.tx_hash
            && action.nonce == intent.nonce && action.request_or_job_ref == intent.request_or_job_ref,
            "reconciliation changed the original release")?;
        let tick = self.now.tick;
        let first = release.last_reconcile_tick.is_none();
        if !ordering_outage && ((release.status != L1EnqueueStatus::Unknown && (!first || intent.lane == L1Lane::Batch))
            || release.last_reconcile_tick.is_some_and(|prior| tick < prior.saturating_add(100_000))) {
            return Ok(None);
        }
        release.last_reconcile_tick = Some(tick);
        let root = self.root.parent().ok_or_else(|| problem("missing evidence root"))?;
        let l1 = &mut self.upstream.as_mut().expect("resume").l1;
        let Some(reconciled) = l1.reconcile_submission(root, action, tick, first || ordering_outage)? else {
            return Ok(None);
        };
        let receipt = reconciled.queue_receipt.clone();
        let previous_status = release.status;
        release.status = receipt.status;
        let release_ref = release.release_ref.clone();
        let release_seq = action.release_seq;
        let command_id = release.command_id;
        let at = self.resume_delivery()?;
        let raw = self.resume_raw(&json!({
            "lane":intent.lane, "tx_hash": batch_services::crypto::hex(intent.tx_hash.as_bytes()),
            "nonce": intent.nonce, "raw_tx_ref": intent.raw_tx_ref,
            "release_ref": release_ref, "release_seq": release_seq, "command_id": command_id,
            "previous_status": previous_status, "driver": reconciled, "delivery": at, "ordering_outage":ordering_outage,
        }))?;
        let recipient = if intent.lane == L1Lane::Governance { "committee" } else { "batcher" };
        self.capture_resume_event(at, "anvil", recipient, "l1_reconcile", raw.clone(), None,
            Some(reconciled.driver_observation_ref))?;
        if ordering_outage {
            self.live.as_mut().expect("live").boundary.as_mut().expect("reconcile boundary")
                .observe(at, boundary::Observation::ResumeReconciled {intent,reconcile_ref:&raw})?;
        }
        Ok((receipt.status != previous_status).then_some((at, receipt)))
    }

    fn resume_directed_release(&mut self, at:ResumeDelivery, intent:super::resume_suite::api::TxIntent,
        release_ref:&ResumeFileRef) -> M1Result<()> {
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("reconcile boundary");
        let decision = boundary.observe(at,boundary::Observation::ResumeReleased {intent:&intent,release_ref})?;
        boundary.reconcile_intent = Some(intent);
        for change in decision.ordering {
            self.schedule(change.tick_us,Event::ResumeDirectedOrdering(change))?;
        }
        Ok(())
    }

    fn resume_directed_ordering(&mut self, change:boundary::OrderingChange) -> M1Result<()> {
        let at = self.resume_delivery()?;
        self.resume_upstream_step_at(at, UpstreamInput::OrderingMode(change.mode))?;
        let root = self.root.parent().ok_or_else(|| problem("missing ordering evidence root"))?;
        let path = format!("raw/upstream/events/{:016}-ordering-mode.json",at.event_id);
        let bytes = fs::read(root.join(&path))?;
        let actual: Value = serde_json::from_slice(&bytes)?;
        check(actual["delivery"] == json!(at) && actual["detail"]["mode"] == json!(change.mode),
            "ordering transition receipt differs from the actual controlled change")?;
        let raw = ResumeFileRef {path,sha256:poc_types::hex(&super::force_suite::config::sha(&bytes))};
        self.live.as_mut().expect("live").boundary.as_mut().expect("reconcile boundary")
            .observe(at, boundary::Observation::OrderingTransitionApplied {change,raw_ref:&raw})?;
        self.capture_resume_event(at,"espresso","hub","ordering_transition",raw,None,None)?;
        if change.mode == super::resume_suite::config::EspressoMode::StopFinalized {
            self.schedule(self.now.tick,Event::ResumeDirectedReconcile)?;
        }
        Ok(())
    }

    fn resume_lost_reply_armed(&self, lane: L1Lane) -> bool {
        self.live.as_ref().is_some_and(|live| live.lost_replies.iter().any(|loss| loss.lane == lane))
    }

    fn resume_record_lost_reply(&mut self, at: ResumeDelivery, action: &L1Enqueue, release_ref: &ResumeFileRef,
        driver: &l1::DriverSubmitReceipt) -> M1Result<()> {
        if !driver.driver_ready { return Ok(()); }
        let armed = &mut self.live.as_mut().expect("live").lost_replies;
        let index = armed.iter().position(|loss| loss.lane == action.lane).ok_or_else(|| problem("missing armed reply loss"))?;
        let loss = armed.remove(index);
        let raw = self.resume_raw(&json!({
            "batch_id":loss.batch_id, "armed_tick_us":loss.armed_tick_us, "delivery":at,
            "action":action, "release_ref":release_ref, "driver":driver,
        }))?;
        let observed = self.resume_delivery()?;
        let recipient = if action.lane == L1Lane::Governance { "committee" } else { "batcher" };
        self.capture_resume_event(observed, "anvil", recipient, "broadcast_reply_lost", raw, None, None)
    }

    fn resume_governance_transaction(&mut self, block: &Value, finalized: Option<&batch_services::accepted_view::FinalizedBlock>)
        -> M1Result<()> {
        let Some(action) = self.live.as_ref().and_then(|live| live.active_control.and_then(|hash| live.releases.get(&hash)))
            .map(|release| &release.action)
            else { return Ok(()); };
        let (hash, nonce) = (action.tx_hash, action.nonce);
        let transaction_hash = batch_services::crypto::hex(hash.as_bytes());
        let Some((index,receipt)) = block["receipts"].as_array().into_iter().flatten().enumerate()
            .find(|(_,row)|row["transactionHash"] == transaction_hash) else { return Ok(()); };
        let raw = self.resume_raw(receipt)?;
        let tx = L1Transaction { lane:L1Lane::Governance,tx_hash:hash,nonce,
            block:L1BlockRef { height:block["number"].as_u64().ok_or_else(||problem("missing included block height"))?,
                hash:Hash32::new(batch_services::crypto::decode_fixed(block["hash"].as_str()
                    .ok_or_else(||problem("missing included block hash"))?, "included block")?) },
            timestamp_s:block["timestamp"].as_u64().ok_or_else(||problem("missing block timestamp"))?,
            transaction_index:index as u64, successful:receipt["status"]=="0x1",
            stage:if finalized.is_some(){ L1Stage::Finalized }else{ L1Stage::Included },receipt_ref:raw.clone() };
        let at=self.resume_delivery()?;
        let source = finalized.map_or(DriverReceipt::Included(block),DriverReceipt::Finalized);
        let live = self.live.as_mut().expect("live");
        let outputs = live.governance.transaction(at, tx.clone(), source, &self.upstream.as_ref().expect("resume").l1)?;
        if tx.stage == L1Stage::Finalized {
            if tx.successful {
                let mut effects = block["events"].as_array().into_iter().flatten()
                    .filter(|event| matches!(event["event"].as_str(), Some("resume" | "force"))
                        && event["position"]["tx_hash"] == transaction_hash);
                let position = effects.next().ok_or_else(|| problem("successful governance receipt lacks its control log"))?;
                check(effects.next().is_none(), "governance receipt has several control actions")?;
                let control = finalized_control_position(&position["position"], tx.block.height, tx.transaction_index)?;
                live.releases.get_mut(&hash).expect("released governance transaction").finalized_control = Some(control);
            } else {
                live.active_control = None;
                self.resume_capability_source_changed()?;
            }
        }
        self.capture_resume_event(at,"anvil","committee",if finalized.is_some(){"GovernanceFinalized"}else{"GovernanceIncluded"},raw,None,None)?;
        self.resume_governance_outputs(outputs)
    }

    fn resume_applied_control(&mut self, commit:&GCommit, record:&RecordDelivery) -> M1Result<()> {
        if !matches!(commit.position.kind, ReplayKind::Resume | ReplayKind::Force) { return Ok(()); }
        let at=self.resume_delivery()?;
        let live=self.live.as_mut().expect("live");
        if let GChange::Replace { .. } = commit.change && let Some(basis)=record.resume_material() {
            live.applied_resume = Some(AppliedResume {
                position: basis.position, branch: commit.after_branch, target_height: basis.target.anchor.block.height,
            });
            live.completed_recovery = None;
            if let Some(boundary) = &mut live.boundary {
                let pair = boundary.controls.get(&basis.position).map(|control| control.pair.clone())
                    .ok_or_else(|| problem("boundary activation lacks the verified paired receipt"))?;
                boundary.observe(at, boundary::Observation::ResumeActivated {
                    pair: &pair, branch: commit.after_branch, anchor_height: basis.target.anchor.block.height,
                    anchor_native_hash: basis.target.native_hash, raw_ref: &commit.replay_ref,
                })?;
            }
        }
        let outputs=live.governance.control_applied(at,commit,record,&self.upstream.as_ref().expect("resume").l1)?;
        if let ReplayIndex::L1(position) = commit.position.index
            && let Some(hash) = live.active_control
            && live.releases[&hash].finalized_control == Some(position) {
            live.active_control = None;
            self.resume_capability_source_changed()?;
        }
        self.resume_governance_outputs(outputs)
    }

    fn capture_resume_event(&mut self, at:ResumeDelivery, producer:&str, recipient:&str, kind:&str,
        raw_ref:ResumeFileRef, position:Option<&ReplayPosition>, committed_ack_ref:Option<ResumeFileRef>) -> M1Result<()> {
        self.capture_resume_outcome(at,producer,recipient,kind,raw_ref,position,committed_ack_ref,None)
    }

    fn capture_resume_reader_wait(&mut self, wait: &super::resume_suite::api::Wait) -> M1Result<()> {
        if self.capture.is_none() { return Ok(()); }
        let run=self.upstream.as_ref().expect("RESUME runtime");
        let run_id=run.input.scenario.run_id.clone();
        let view=run.delivery.as_ref().and_then(|relay|relay.live.view(wait.reader));
        let l1_prefix=view.as_ref().and_then(|view|view.verified_l1.as_ref())
            .map(|tip|tip.prefix_ref.clone());
        let snapshot=view.and_then(|view|view.d.map(|tip|tip.prefix_ref));
        let at=self.resume_delivery()?;
        let raw=self.resume_raw(&json!({"reader":wait.reader,"delivery":at,
            "l1_position":wait.l1_position,"next_gfr_position":wait.next_gfr_position,
            "missing":wait.missing,"verified_l1_prefix":l1_prefix,"snapshot_ref":snapshot}))?;
        let position=wait.next_gfr_position.as_ref();
        self.capture.as_mut().expect("RESUME capture").record(EventRecord {
            schema_version:1,run_id,seq:0,producer:"derivation".into(),
            recipient:resume_capture_reader(wait.reader).into(),
            kind:if DELIVERY_READERS.contains(&wait.reader) {"d_wait"} else {"delivery_wait"}.into(),
            delivery:at,tie_rank:poc_types::hex(&self.now.tie),public_key_us:position.map(|p|p.key_us),
            replay_position:position.map(poc_viewer_gfr::encode_position).transpose()?.map(|b|poc_types::hex(&b)),
            l1_position:wait.l1_position,local_clock:None,raw_ref:raw,committed_ack_ref:None,
            outcome:TraceOutcome::Wait,outcome_ref:snapshot,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn capture_resume_outcome(&mut self, at:ResumeDelivery, producer:&str, recipient:&str, kind:&str,
        raw_ref:ResumeFileRef, position:Option<&ReplayPosition>, committed_ack_ref:Option<ResumeFileRef>,
        outcome_ref:Option<ResumeFileRef>,
    ) -> M1Result<()> {
        let Some(capture)=&mut self.capture else { return Ok(()); };
        let run=self.upstream.as_ref().expect("resume");
        capture.record(EventRecord { schema_version:1,run_id:run.input.scenario.run_id.clone(),seq:0,
            producer:producer.into(),recipient:recipient.into(),kind:kind.into(),delivery:at,
            tie_rank:poc_types::hex(&self.now.tie),public_key_us:position.map(|p|p.key_us),
            replay_position:position.map(poc_viewer_gfr::encode_position).transpose()?.map(|bytes|poc_types::hex(&bytes)),
            l1_position:position.and_then(|p|match p.index{ReplayIndex::L1(pos)=>Some(pos),_=>None}),
            local_clock:None,raw_ref,committed_ack_ref,outcome:TraceOutcome::Committed,outcome_ref })
    }

    fn resume_observe_recovery_endpoint(&mut self) -> M1Result<()> {
        let Some(live) = self.live.as_ref() else { return Ok(()); };
        let Some(applied) = live.applied_resume.as_ref() else { return Ok(()); };
        if live.completed_recovery.is_some() { return Ok(()); }
        let target = applied.target_height;
        let height = target.checked_add(11).ok_or_else(|| problem("recovery endpoint overflow"))?;
        let g = self.public.replay.public_state();
        if g.branch != applied.branch { return Ok(()); }
        let Some(anchor) = g.resumes.get(&applied.position) else { return Ok(()); };
        let Some(prev) = g.selected.get(&(g.branch, 0)) else { return Ok(()); };
        let Some(next) = g.selected.get(&(g.branch, 1)) else { return Ok(()); };
        let offset = |h: u64| h.checked_sub(g.genesis.anchor.block.height)?.checked_sub(1)
            .and_then(|i| usize::try_from(i).ok());
        let Some(end) = offset(height) else { return Ok(()); };
        let Some(entry) = g.entries.get(end) else { return Ok(()); };
        let Some(predecessor) = end.checked_sub(1).and_then(|index| g.entries.get(index)) else { return Ok(()); };
        if prev.anchor != anchor.target.anchor
            || prev.plan.window.h_min != target + 1 || prev.plan.window.h_max != height - 1
            || next.plan.cause != BoundaryCause::Handoff || next.plan.window.h_min != height
            || next.plan.source_region != Some(prev.plan.region) || next.plan.reference_block != prev.anchor.block
            || next.anchor.block.height != height - 1
            || predecessor.block.physical_digest != Some(next.anchor.block.block_id)
            || entry.block.physical_digest.is_none()
            || entry.block.native_block.parent != predecessor.block.native_hash {
            return Ok(());
        }
        let GlobalSource::Regional(regular) = entry.source else { return Ok(()); };
        if regular.cid != next.cid { return Ok(()); }
        let Some(first_complete_q) = g.publications.results.get(&regular).and_then(|row| row.q_avail)
            else { return Ok(()); };
        let batch = &self.upstream.as_ref().expect("resume").delivery.as_ref().expect("batch relay").live;
        let peer = &live.readers.get(&ResumeReader::GfrB).expect("public B").public;
        if peer.is_stopped() { return Ok(()); }
        let peer = peer.state();
        if peer.branch != g.branch || peer.selected.get(&(g.branch, 1)) != Some(next) { return Ok(()); }
        let mut expected = BTreeMap::new();
        for h in target+1..=height {
            let index = offset(h).expect("height is after genesis");
            let authoritative = &g.entries[index];
            let Some(remote) = peer.entries.get(index) else { return Ok(()); };
            let serving_cid = if h == height { next.cid } else { prev.cid };
            let root = authoritative.block.state.root()?;
            let hash = authoritative.block.native_hash;
            if !matches!(authoritative.source, GlobalSource::Regional(key) if key.cid == serving_cid)
                || remote.source != authoritative.source || remote.position != authoritative.position
                || remote.block.native_hash != hash || remote.block.state.root()? != root
                || [ResumeReader::DA, ResumeReader::DB].into_iter().any(|reader|
                    batch.native_hash_at(reader, h) != Some(hash)) {
                return Ok(());
            }
            expected.insert(h, (hash, root));
        }
        let attempt = self.root.parent().ok_or_else(|| problem("missing recovery attempt root"))?;
        let mut corroboration = Vec::with_capacity(2);
        for reader in [ResumeReader::DA, ResumeReader::DB] {
            let Some(view) = batch.view(reader) else { return Ok(()); };
            let (Some(prefix), Some(l1)) = (view.d.as_ref(), view.verified_l1.as_ref()) else { return Ok(()); };
            let Some(rows) = Self::resume_d_endpoint_rows(attempt, reader, &prefix.prefix_ref, &expected)?
                else { return Ok(()); };
            corroboration.push(json!({
                "reader":reader, "d_prefix_ref":prefix.prefix_ref, "l1_prefix_ref":l1.prefix_ref,
                "inbox_cursor":view.inbox_cursor, "rows":rows,
            }));
        }
        let branch = g.branch;
        let position = entry.position.clone();
        let detail = json!({"target_height":target,"height":height,"branch":branch,
            "cid":next.cid,"position":entry.position,"native_hash":entry.block.native_hash,
            "state_root":entry.block.state.root()?, "resume_position":applied.position,
            "control_tx":anchor.transaction_hash, "first_complete_q":first_complete_q,
            "regular_result":regular, "regular_physical_digest":entry.block.physical_digest,
            "regular_parent":predecessor.block.native_hash,
            "gfr_a_record":live.authority_record_ref,
            "gfr_b_record":live.readers[&ResumeReader::GfrB].latest_record,
            "d_readers":corroboration});
        let raw = self.resume_raw(&detail)?;
        let at = self.resume_delivery()?;
        self.capture_resume_event(at,"hub","observer","recovery_endpoint",raw.clone(),Some(&position),None)?;
        self.live.as_mut().expect("live").completed_recovery = Some(RecoveryEndpoint {
            tick_us: self.now.tick, branch, height, reference: raw,
        });
        self.log("ResumeRecoveryEndpoint",None,detail)
    }

    fn resume_d_endpoint_rows(
        attempt: &Path, reader: ResumeReader, tip: &ResumeFileRef, expected: &BTreeMap<u64, (Hash32, Hash32)>,
    ) -> M1Result<Option<BTreeMap<u64, Value>>> {
        use poc_derivation::DerivationCause;
        use super::resume_suite::downstream::DerivedPrefix;
        let mut rows = BTreeMap::new();
        let mut cursor = Some(tip.clone());
        let mut visited = BTreeSet::new();
        while rows.len() < expected.len() {
            let Some(reference) = cursor.take() else { return Ok(None); };
            check(visited.insert(reference.sha256.clone()), "cycle in named D prefix")?;
            let part: DerivedPrefix = serde_json::from_slice(
                &super::force_suite::config::reference_bytes(attempt, &reference)?)?;
            check(part.reader == reader, "recovery evidence uses another D reader's prefix")?;
            for row in part.rows {
                let height = row.native_block.metadata.height;
                let Some(&(hash, root)) = expected.get(&height) else { continue; };
                let DerivationCause::AcceptedBatch { position, commitment, record_index, substituted: false } = row.cause
                    else { return Ok(None); };
                if row.native_hash != hash || row.native_block.post_state_root != root || row.state.root()? != root {
                    return Ok(None);
                }
                check(rows.insert(height, json!({"native_hash":hash,"post_state_root":root,
                    "origin":row.native_block.metadata.origin,"inbox_position":position,"commitment":commitment,
                    "record_index":record_index,"source_ref":reference})).is_none(),"overlapping named D prefix rows")?;
            }
            cursor = part.previous;
        }
        Ok(Some(rows))
    }

    fn resume_freeze_prefix(&mut self) -> M1Result<()> {
        let live = self.live.as_ref().expect("formal RESUME capture");
        check(live.frozen.is_none(), "RESUME froze its public prefix twice")?;
        let state = self.public.replay.public_state();
        let position = state.pc.clone().ok_or_else(|| problem("freeze has no committed public position"))?;
        let g_event_seq = live.authority_capture_seq
            .ok_or_else(|| problem("freeze has no original authority capture event"))?;
        let genesis_height = state.genesis.anchor.block.height;
        let height = genesis_height.checked_add(u64::try_from(state.entries.len())?)
            .ok_or_else(|| problem("frozen G height overflow"))?;
        let native_hash = state.entries.last().map_or(state.genesis.native_hash, |row| row.block.native_hash);
        let hashes = std::iter::once((genesis_height, state.genesis.native_hash))
            .chain(state.entries.iter().map(|row| (row.block.state.metadata.height, row.block.native_hash)))
            .collect::<Vec<_>>();
        let rows = state.entries.iter().map(|row| Ok(json!({
            "height": row.block.state.metadata.height, "origin": row.block.state.metadata.origin,
            "native_hash": row.block.native_hash, "post_state_root": row.block.state.root()?,
            "position": poc_types::hex(&checked(poc_viewer_gfr::encode_position(&row.position))?),
        }))).collect::<M1Result<Vec<_>>>()?;
        let raw = self.resume_raw(&json!({
            "replay_position": poc_types::hex(&checked(poc_viewer_gfr::encode_position(&position))?),
            "branch": state.branch, "height": height, "native_hash": native_hash,
            "tick_us": self.now.tick, "g_event_seq": g_event_seq,
            "genesis_native_hash": hashes[0].1, "rows": rows,
        }))?;
        let at = self.resume_delivery()?;
        self.capture_resume_event(at, "gfr", "gfr_a", "g_freeze", raw.clone(), Some(&position), None)?;
        self.capture.as_mut().expect("capture").bind_frozen_prefix(&raw)?;
        self.live.as_mut().expect("live").frozen = Some(FrozenResumePrefix { reference: raw, hashes });
        Ok(())
    }

    fn resume_observe_frozen_delivery(&mut self) -> M1Result<()> {
        let Some(frozen) = self.live.as_ref().and_then(|live| live.frozen.as_ref()) else { return Ok(()); };
        let relay = &self.upstream.as_ref().expect("RESUME").delivery.as_ref().expect("batch relay").live;
        let readers = [ResumeReader::DA, ResumeReader::DB].map(|reader| {
            let view = relay.view(reader);
            let mut matched_height = None;
            let mut first_difference = None;
            for &(height, expected) in &frozen.hashes {
                let actual = relay.native_hash_at(reader, height);
                if actual != Some(expected) {
                    first_difference = Some(json!({"height":height,"expected":expected,"actual":actual}));
                    break;
                }
                matched_height = Some(height);
            }
            let d = view.as_ref().and_then(|value| value.d.as_ref()).map(|tip| json!({
                "height":tip.height, "native_hash":tip.native_hash, "origin":tip.origin,
                "post_state_root":tip.post_state_root, "prefix_ref":tip.prefix_ref,
            }));
            json!({"reader":reader,"matched_height":matched_height,"first_difference":first_difference,
                "d":d,
                "verified_l1":view.as_ref().and_then(|value|value.verified_l1.as_ref()),
                "inbox_cursor":view.as_ref().and_then(|value|value.inbox_cursor)})
        });
        let raw = self.resume_raw(&json!({
            "tick_us": self.now.tick, "freeze_ref": frozen.reference, "readers": readers,
        }))?;
        let at = self.resume_delivery()?;
        self.capture_resume_event(at, "hub", "observer", "frozen_delivery_frontier", raw, None, None)
    }

    fn seal_resume_capture(&mut self, success:bool)-> M1Result<()> {
        if self.capture.is_none() { return Ok(()); }
        self.resume_record_unhit_faults(success && !matches!(self.resume_stop, Some(ResumeStop::EventLimit)))?;
        if let Some(boundary) = self.live.as_mut().and_then(|live| live.boundary.as_mut()) {
            let receipts = boundary.selector.finish(self.now.tick)?;
            boundary.write_receipts(&receipts)?;
        }
        self.resume_observe_frozen_delivery()?;
        let root = self.root.parent().ok_or_else(||problem("missing attempt root"))?;
        let frontier = root.join("rs04-governance/checkpoint.json");
        if frontier.is_file() && !matches!(self.resume_stop, Some(ResumeStop::EventLimit)) {
            let raw = self.upstream.as_mut().expect("resume").bytes(&fs::read(frontier)?)?;
            let at = self.resume_delivery()?;
            self.capture_resume_event(at,"committee","hub","governance_frontier",raw,None,None)?;
        }
        let capture=self.capture.take().expect("capture");
        let mut positions=BTreeMap::new();
        if let Some(pos)=self.public.replay.public_state().pc.as_ref() { positions.insert("gfr_a".into(),json!(pos)); }
        if let Some(live)=&self.live {
            for (reader,gfr) in &live.readers {
                if !gfr.public.is_stopped() && let Some(pos)=gfr.public.state().pc.as_ref(){
                    positions.insert(resume_capture_reader(*reader).into(),json!(pos));
                }
            }
        }
        let copied=self.upstream.as_ref().and_then(|run|run.committee_artifact.clone())
            .map(|path|fs::read(path)).transpose()?;
        let artifact=copied.as_ref().map(|bytes|self.upstream.as_mut().expect("resume").bytes(bytes)).transpose()?;
        let genesis=self.upstream.as_ref().expect("resume").genesis_ref.clone();
        let (termination, reason) = match (success, self.resume_stop) {
            (false, _) => (CaptureTermination::InfrastructureError, "runtime_failed"),
            (true, Some(ResumeStop::RecoveryEndpoint)) => (CaptureTermination::Complete, "both_d_verify_next_regular"),
            (true, Some(ResumeStop::HardLimit)) => (CaptureTermination::Truncated, "recovery_endpoint_missing_at_hard_end"),
            (true, Some(ResumeStop::EventLimit)) => (CaptureTermination::Truncated, "event_limit"),
            (true, None) => (CaptureTermination::Complete, "hard_end"),
        };
        capture.finish(termination, reason.into(),self.now.tick,positions,artifact,genesis)?;
        Ok(())
    }

    fn resume_upstream_start(&mut self) -> M1Result<()> {
        let run = self.upstream.as_ref().expect("RESUME upstream");
        let timed = run.input.scenario.fault_batches.iter().filter_map(|batch| match batch.trigger {
            ResumeTrigger::Tick { tick_us } => Some((tick_us, batch.clone())),
            ResumeTrigger::PublisherBeforeSubmit { .. } => None,
        }).collect::<Vec<_>>();
        let slots = run.cutoff / l1::L1_SLOT_US;
        let finality = run.clock.l1_finality_us;
        let freeze = match run.input.scenario.end.freeze {
            super::resume_suite::config::Freeze::Tick { tick_us } if run.formal => Some(tick_us),
            _ => None,
        };
        if run.delivery_probe {
            let path = run.batcher_driver.clone().ok_or_else(|| problem("missing bound RESUME_SUITE_BATCHER_DRIVER"))?;
            let actual = std::env::var_os("RESUME_SUITE_BATCHER_DRIVER").map(PathBuf::from)
                .ok_or_else(|| problem("missing RESUME_SUITE_BATCHER_DRIVER"))?;
            check(path.canonicalize()? == actual.canonicalize()? && path.is_file(), "Batcher driver path differs from invocation")?;
            let at = self.resume_delivery()?;
            let opened = self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut()
                .expect("batch relay").enable_batcher(at, path)?;
            self.log("ResumeBatcherOpened", None, json!({"raw_ref":opened}))?;
            self.resume_schedule_batch_reads(FinalizedL1Source::GENESIS)?;
            self.schedule(150_000, Event::ResumeBatchPoll)?;
        }
        for (tick, batch) in timed {
            self.schedule(tick, Event::ResumeFault(batch, None))?;
        }
        if let Some(tick_us) = freeze { self.schedule(tick_us, Event::ResumeFreeze)?; }
        self.schedule(0, Event::ResumeL1(FinalizedL1Source::GENESIS))?;
        for slot in 1..=slots {
            let tick = slot * l1::L1_SLOT_US;
            self.schedule(tick, Event::ResumeMine(slot))?;
            self.schedule(tick + finality, Event::ResumeFinalize(slot))?;
        }
        if self.live.is_some() {
            self.schedule(250, Event::ResumeSignerClock(0))?;
            self.schedule(0, Event::ResumeProbeRound(0))?;
            self.resume_schedule_gov_poll(100_000)?;
            self.schedule(0, Event::ResumeSecondaryL1(FinalizedL1Source::GENESIS))?;
        }
        self.resume_poll_at(10 * SECOND)
    }

    fn resume_poll_at(&mut self, tick: u64) -> M1Result<()> {
        if self.upstream_polls.insert(tick) {
            self.schedule(tick, Event::ResumeUpstream(UpstreamInput::Poll))?;
        }
        Ok(())
    }

    fn resume_upstream_fault(
        &mut self, batch: ResumeFaultBatch, hit: Option<super::resume_suite::api::FileRef>,
    ) -> M1Result<()> {
        if !self.resume_fault_attempts.insert(batch.id) { return Ok(()); }
        let operations_ref = self.resume_raw(&batch.operations)?;
        let before = self.resume_fault_snapshot();
        let mut applied = Vec::new();
        let mut outputs = Vec::new();
        let mut l1_changed = false;
        let mut drain_reopened = false;
        let mut failure = self.resume_check_fault_dispatch(&batch, hit.as_ref()).err()
            .map(|error| (error,json!({"phase":"dispatch_preconditions"})));
        for (index, operation) in batch.operations.iter().cloned().enumerate() {
            if failure.is_some() { break; }
            let prior = self.resume_fault_snapshot();
            let queued = outputs.len();
            let result = self.resume_apply_fault_operation(batch.id, operation, &mut outputs, &mut l1_changed, &mut drain_reopened);
            let after = self.resume_fault_snapshot();
            match result {
                Ok(()) => {
                    let references = outputs[queued..].iter().filter_map(|output| match output {
                        DownstreamOutput::Evidence(reference) => Some(reference), _ => None,
                    }).collect::<Vec<_>>();
                    applied.push(json!({"operation_index":index,"before":prior,"after":after,"evidence_refs":references}));
                }
                Err(error) => {
                    failure = Some((error, json!({"operation_index":index,"before":prior,"after":after})));
                    break;
                }
            }
        }
        if failure.is_none() && (!outputs.is_empty() || l1_changed || drain_reopened)
            && let Err(error) = self.schedule(self.now.tick, Event::ResumeFaultEffects(outputs, l1_changed, drain_reopened)) {
            failure = Some((error, json!({"phase":"deferred_effects"})));
        }
        let after = self.resume_fault_snapshot();
        let delta = self.resume_raw(&json!({
            "before":before,"after":after,"applied":applied,
            "failure":failure.as_ref().map(|(error, context)| json!({"reason":error.to_string(),"context":context})),
        }))?;
        let run = self.upstream.as_ref().expect("RESUME upstream");
        let status = if failure.is_none() { FaultStatus::Committed } else { FaultStatus::Rejected };
        let bound = FaultReceipt {
            run_id: run.input.scenario.run_id.clone(), batch_id: batch.id, trigger: batch.trigger,
            resolved_tick_us: self.now.tick, status,
            operations_ref, hit_ref: hit, before_after_ref: Some(delta),
        };
        if let Some(capture) = &mut self.capture { capture.fault(&bound)?; }
        let raw_ref = self.resume_raw(&bound)?;
        if status == FaultStatus::Committed {
            self.upstream.as_mut().expect("resume").facts.insert(batch.id, self.now.tick);
            self.resume_arm_x02(&bound)?;
        }
        self.log(if status == FaultStatus::Committed { "ResumeFaultCommitted" } else { "ResumeFaultRejected" },
            None, json!({"receipt":bound,"raw_ref":raw_ref}))?;
        if let Some((error, _)) = failure { return Err(error); }
        Ok(())
    }

    fn resume_check_fault_dispatch(&mut self, batch: &ResumeFaultBatch, hit: Option<&ResumeFileRef>) -> M1Result<()> {
        let now = self.now.tick;
        match batch.trigger {
            ResumeTrigger::Tick {tick_us} => check(hit.is_none() && tick_us == now, "fault missed its actual tick")?,
            ResumeTrigger::PublisherBeforeSubmit {armed_tick_us, deadline_tick_us, ..} => {
                check((armed_tick_us..=deadline_tick_us).contains(&now), "fault used a source outside its trigger window")?;
                let reference = hit.ok_or_else(|| problem("before-Submit fault has no actual Publisher receipt"))?;
                let attempt = self.root.parent().ok_or_else(|| problem("missing fault evidence root"))?;
                super::force_suite::config::reference_bytes(attempt, reference)?;
            }
        }
        let keys = batch.operations.iter().map(|operation| Ok((now,operation.destination()?)))
            .collect::<M1Result<Vec<_>>>()?;
        check(keys.iter().all(|key| !self.resume_fault_destinations.contains(key)),
            "two fault batches changed the same target at the same actual tick")?;
        self.resume_fault_destinations.extend(keys);
        Ok(())
    }

    fn resume_arm_x02(&mut self, receipt: &FaultReceipt) -> M1Result<()> {
        let Some(boundary) = self.live.as_mut().and_then(|live| live.boundary.as_mut()) else { return Ok(()); };
        let Some(arm) = boundary.selector.take_x02_arm(receipt)? else { return Ok(()); };
        let phase = match arm.phase {
            boundary::X02Phase::DaBytesWithoutReceipt => BatcherBoundaryPhase::DaBytesWithoutReceipt,
            boundary::X02Phase::IncludedBeforeReconcile => BatcherBoundaryPhase::IncludedBeforeReconcile,
        };
        let target = BatcherBoundaryTarget {phase,first_height:arm.first_height};
        let at = self.resume_delivery()?;
        self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
            .live.arm_batcher_boundary(at,target)?;
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("X02 boundary");
        check(boundary.x02.is_none(),"X02 armed twice")?;
        boundary.x02=Some(LiveX02 {target,hit:None,continued:false});
        let source = self.resume_raw(&json!({"target":target,"after_actual_reopen":receipt}))?;
        self.capture_resume_event(at,"hub","batcher","batch_x02_armed",source,None,None)
    }

    fn resume_arm_old_batch_drain(&mut self, batch_id: u64, role: ResumeService) -> M1Result<bool> {
        let Some(boundary) = self.live.as_ref().and_then(|live| live.boundary.as_ref()) else { return Ok(false); };
        let Some(authorization) = boundary.selector.old_batch_drain_authorization(batch_id, role).cloned()
            else { return Ok(false); };
        check(boundary.old_batch_drain.is_none(), "old batch drain armed twice")?;
        let at = self.resume_delivery()?;
        let receipt = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
            .live.arm_old_batch_drain(at, authorization.clone())?;
        self.live.as_mut().expect("live").boundary.as_mut().expect("boundary").old_batch_drain =
            Some(OldBatchDrain { arm: receipt.clone(), commitment: None, signer_samples: BTreeMap::new() });
        let raw = self.resume_raw(&json!({
            "delivery":at,"authorization_ref":authorization,"reopen_fault_batch":batch_id,"service":role,
            "arm_receipt":receipt,
        }))?;
        self.capture_resume_event(at, "hub", "batcher", "old_batch_drain_armed", raw, None, Some(receipt))?;
        for reader in RESUME_SIGNERS {
            let view = self.upstream.as_ref().expect("RESUME").delivery.as_ref().expect("batch relay")
                .live.view(reader).ok_or_else(|| problem("missing named signer view after drain arm"))?;
            self.resume_signer_input(reader, self.now.tick, SignerInput::DeliveryView(Box::new(view)))?;
        }
        let prior_releases = self.live.as_ref().expect("live").batch_releases.values()
            .filter_map(|release| release.batch_range.as_ref().map(|range| (release.release_ref.clone(), range.clone())))
            .collect::<Vec<_>>();
        for (reference, range) in prior_releases {
            self.resume_observe_old_batch_drain_release(at, &reference, &range)?;
        }
        self.resume_capability_source_changed()?;
        Ok(true)
    }

    fn resume_old_batch_drain_commitment(&self) -> Option<Hash32> {
        let live = self.live.as_ref()?;
        if live.applied_resume.is_some() { return None; }
        live.boundary.as_ref()?.old_batch_drain.as_ref()?.commitment
    }

    fn resume_x02_waiting(&self) -> bool {
        self.live.as_ref().and_then(|live|live.boundary.as_ref()).and_then(|boundary|boundary.x02.as_ref())
            .is_some_and(|x02|x02.hit.is_none())
    }

    fn resume_observe_x02_driver(&mut self, command:&l1_adapter::Command, reply:&l1_adapter::Reply)
        -> M1Result<()> {
        let root = self.root.parent().ok_or_else(|| problem("missing X02 driver evidence root"))?;
        let run = self.upstream.as_ref().expect("RESUME");
        let command_ref = run.l1.command_reply_ref(root,command.id)?;
        let rpc_ref = run.l1.command_rpc_ref(root,command.id)?;
        let at = self.resume_delivery()?;
        let hit = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
            .live.observe_batcher_l1_boundary(at,command,reply,&command_ref,&rpc_ref)?;
        if let Some(hit)=hit { self.resume_observe_x02_hit(hit)?; }
        Ok(())
    }

    fn resume_observe_x02_hit(&mut self, hit:BatcherBoundary) -> M1Result<()> {
        let x02 = self.live.as_mut().expect("live").boundary.as_mut().expect("X02 boundary")
            .x02.as_mut().ok_or_else(|| problem("Batcher reached an unarmed X02 boundary"))?;
        check(x02.target==hit.target,"actual Batcher hit another X02 target")?;
        if let Some(previous)=&x02.hit {
            return check(previous==&hit.evidence_ref,"X02 original hit changed while held");
        }
        x02.hit=Some(hit.evidence_ref.clone());
        let at = self.resume_delivery()?;
        self.capture_resume_event(at,"batcher","hub","batch_x02_hit",hit.evidence_ref,None,None)?;
        self.schedule(self.now.tick,Event::ResumeX02Batcher(X02BatcherStep::Exit))
    }

    fn resume_x02_batcher_step(&mut self, step:X02BatcherStep) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let relay = &mut self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay").live;
        match step {
            X02BatcherStep::Exit => {
                let outputs = relay.feedback(at,BatchFeedback::BatcherRunning(false))?;
                self.resume_capability_source_changed()?;
                self.resume_batch_outputs(outputs)?;
                self.schedule(self.now.tick,Event::ResumeX02Batcher(X02BatcherStep::Reopen))
            }
            X02BatcherStep::Reopen => {
                let outputs = relay.feedback(at,BatchFeedback::BatcherRunning(true))?;
                self.resume_capability_source_changed()?;
                self.resume_batch_outputs(outputs)?;
                self.schedule(self.now.tick,Event::ResumeX02Batcher(X02BatcherStep::Continue))
            }
            X02BatcherStep::Continue => {
                let continuation = relay.resume_batcher_boundary(at)?;
                let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("X02 boundary");
                let x02 = boundary.x02.as_mut().expect("X02 arm");
                check(!x02.continued,"X02 original process resumed twice")?;
                let hit = x02.hit.as_ref().ok_or_else(|| problem("X02 continuation has no process hit"))?.clone();
                let Some(receipt)=boundary.selector.record_x02_restart(at,&hit,&continuation)? else {
                    return Err(problem("X02 continuation was not associated with its declared plan"));
                };
                x02.continued=true;
                boundary.write_receipts(&[receipt])?;
                self.resume_capability_source_changed()?;
                self.capture_resume_event(at,"batcher","hub","batch_x02_release",continuation,None,Some(hit))
            }
        }
    }

    fn resume_record_unhit_faults(&mut self, drained: bool) -> M1Result<()> {
        let run = self.upstream.as_ref().expect("RESUME upstream");
        let run_id = run.input.scenario.run_id.clone();
        let batches = run.input.scenario.fault_batches.iter().filter(|batch| {
            !self.resume_fault_attempts.contains(&batch.id)
                && matches!(batch.trigger, ResumeTrigger::PublisherBeforeSubmit { deadline_tick_us, .. }
                    if deadline_tick_us < self.now.tick || (deadline_tick_us == self.now.tick && drained))
        }).cloned().collect::<Vec<_>>();
        for batch in batches {
            let reference = self.resume_raw(&batch.operations)?;
            let receipt = FaultReceipt {
                run_id:run_id.clone(),batch_id:batch.id,trigger:batch.trigger,
                resolved_tick_us:self.now.tick,status:FaultStatus::Unhit,
                operations_ref:reference,hit_ref:None,before_after_ref:None,
            };
            self.capture.as_mut().expect("capture").fault(&receipt)?;
            self.resume_fault_attempts.insert(batch.id);
        }
        Ok(())
    }

    fn resume_fault_snapshot(&self) -> Value {
        let driver = &self.upstream.as_ref().expect("RESUME upstream").l1;
        let mut snapshot = json!({"hub_seq":self.trace_seq,"tick_us":self.now.tick,"causal_wave":self.now.wave,
            "mining":self.resume_l1_gates.mining,"finality":self.resume_l1_gates.finality,
            "included":driver.included_slot,"finalized":driver.finalized_slot,
            "next_nonce":driver.next_nonce,
            "signer_running":self.resume_fault_gates.signer_running,
            "reachability":self.resume_fault_gates.reachability,
            "participation":self.resume_fault_gates.participation,
            "worker_anchors":self.resume_fault_gates.worker_anchors,
            "publisher_paths":self.resume_fault_gates.publisher_paths});
        if let Some(drain) = self.live.as_ref().and_then(|live| live.boundary.as_ref())
            .and_then(|boundary| boundary.old_batch_drain.as_ref()) {
            snapshot["old_batch_drain_arm"] = json!(drain.arm);
        }
        snapshot
    }

    fn resume_apply_fault_operation(
        &mut self, batch_id:u64, operation:ResumeFaultOperation,
        staged:&mut Vec<DownstreamOutput>, l1_changed:&mut bool, drain_reopened:&mut bool,
    ) -> M1Result<()> {
        let input = match operation {
                ResumeFaultOperation::Espresso { mode } => UpstreamInput::OrderingMode(mode),
                ResumeFaultOperation::Service { role: ResumeService::Publisher, running } => UpstreamInput::PublisherRunning(running),
                ResumeFaultOperation::Reachability { region, mask } => {
                    check(mask <= 31, "invalid replica reachability mask")?;
                    self.resume_fault_gates.reachability[usize::from(region.get())] = mask;
                    return Ok(());
                }
                ResumeFaultOperation::Participation { region, mask } => {
                    check(mask <= 31, "invalid replica participation mask")?;
                    let slot = &mut self.resume_fault_gates.participation[usize::from(region.get())];
                    let enabled = mask & !*slot;
                    *slot = mask;
                    let workers = self.workers.iter().filter(|worker| worker.pid.region() == region
                        && enabled & (1 << worker.pid.member().get()) != 0)
                        .map(|worker| (u32::from(worker.pid.get()), worker.launched && !worker.terminal))
                        .collect::<Vec<_>>();
                    for (node, running) in workers {
                        self.schedule(self.now.tick, Event::Actions(node))?;
                        if running { self.schedule(self.now.tick, Event::Grant(node, input::Kind::RequestSample(p::Empty {})))?; }
                    }
                    return Ok(());
                }
                ResumeFaultOperation::WorkerMaterial { pid, object_key, withheld } => {
                    let height = object_key.strip_prefix("resume_anchor/h").ok_or_else(|| problem("unknown worker material key"))?
                        .parse::<u64>()?;
                    let key = (pid, height);
                    if withheld { self.resume_fault_gates.worker_anchors.insert(key); }
                    else {
                        self.resume_fault_gates.worker_anchors.remove(&key);
                        self.schedule(self.now.tick, Event::Actions(u32::from(pid.get())))?;
                    }
                    return Ok(());
                }
                ResumeFaultOperation::Signer { signer, running } => {
                    let index = usize::from(signer);
                    let reader = *RESUME_SIGNERS.get(index).ok_or_else(|| problem("unknown live signer"))?;
                    self.live.as_mut().ok_or_else(|| problem("signer fault requires live governance"))?
                        .governance.set_signer_running(reader, running)?;
                    self.resume_fault_gates.signer_running[index] = running;
                    self.schedule(self.now.tick, Event::ResumeReleaseSigner(reader))?;
                    self.resume_schedule_gov_poll(self.now.tick + 1)?;
                    return Ok(());
                }
                ResumeFaultOperation::Withhold { reader, stream: ResumeReaderStream::PublisherPath, object_key, withheld } => {
                    check(RESUME_SIGNERS.contains(&reader), "Publisher path requires a named signer")?;
                    let number = object_key.strip_prefix("region/").ok_or_else(|| problem("unknown Publisher path key"))?
                        .parse::<u8>()?;
                    let region = RegionId::new(number)?;
                    let key = (reader, region);
                    if withheld { self.resume_fault_gates.publisher_paths.insert(key); }
                    else {
                        self.resume_fault_gates.publisher_paths.remove(&key);
                        self.schedule(self.now.tick, Event::ResumeReleaseSigner(reader))?;
                    }
                    return Ok(());
                }
                ResumeFaultOperation::LoseBroadcastReply { lane } => {
                    self.live.as_mut().ok_or_else(|| problem("reply loss requires live RESUME routing"))?
                        .lost_replies.push(LostL1Reply { lane, batch_id, armed_tick_us: self.now.tick });
                    return Ok(());
                }
                ResumeFaultOperation::Service { role: role @ (ResumeService::L1Mining | ResumeService::L1Finality), running } => {
                    self.resume_l1_service(role, running)?;
                    *l1_changed = true;
                    return Ok(());
                }
                ResumeFaultOperation::Service { role, running } => {
                    let drain = running && matches!(role, ResumeService::Batcher | ResumeService::Certifier)
                        && self.resume_arm_old_batch_drain(batch_id, role)?;
                    let input = match role {
                        ResumeService::Batcher => ResumeDeliveryInput::BatcherRunning(running),
                        ResumeService::Certifier => ResumeDeliveryInput::CertifierRunning(running),
                        ResumeService::DaWrite => ResumeDeliveryInput::DaWritable(running),
                        _ => return Err(problem("unsupported fault lane in this RESUME probe")),
                    };
                    let at = self.resume_delivery()?;
                    let input = match input {
                        ResumeDeliveryInput::BatcherRunning(running) => BatchFeedback::BatcherRunning(running),
                        ResumeDeliveryInput::CertifierRunning(running) => BatchFeedback::CertifierRunning(running),
                        ResumeDeliveryInput::DaWritable(writable) => BatchFeedback::DaWritable(writable),
                        _ => unreachable!("service fault"),
                    };
                    let outputs = self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut()
                        .ok_or_else(|| problem("downstream fault requires a batch relay"))?.live.feedback(at, input)?;
                    self.resume_capability_source_changed()?;
                    staged.extend(outputs);
                    *drain_reopened |= drain;
                    return Ok(());
                }
                _ => return Err(problem("upstream probe received a downstream fault")),
        };
        self.resume_upstream_step(input)
    }

    fn resume_delivery(&mut self) -> M1Result<ResumeDelivery> {
        let run = self.upstream.as_ref().expect("RESUME runtime");
        self.check_event_capacity(run.input.profile.limits.max_events)?;
        self.next_id += 1;
        Ok(ResumeDelivery {
            event_id: self.next_id, producer_seq: self.next_id, produced_tick_us: self.now.tick,
            delivered_tick_us: self.now.tick, causal_wave: self.now.wave,
        })
    }

    fn resume_upstream_step(&mut self, input: UpstreamInput) -> M1Result<()> {
        let at = self.resume_delivery()?;
        self.resume_upstream_step_at(at,input)
    }

    fn resume_upstream_step_at(&mut self, at:ResumeDelivery, input:UpstreamInput) -> M1Result<()> {
        use super::resume_suite::upstream::{OrderingDecision, OrderingRoute};
        if let UpstreamInput::Regional(result) = &input {
            self.capture_resume_event(at, &format!("worker-{}",result.delivered_by.get()), "publisher",
                "regional_result", result.ancestry_ref.clone(),None,Some(result.ack_ref.clone()))?;
        }
        let terminal_limit = self.resume_requires_next_regular();
        let boundary = self.live.as_mut().and_then(|live|live.boundary.as_mut())
            .filter(|boundary|boundary.gate_ordering);
        let gated = boundary.is_some();
        let run = self.upstream.as_mut().expect("RESUME upstream");
        let mut finalized = BTreeMap::new();
        let outputs = if let Some(boundary) = boundary {
            let max = run.input.profile.limits.max_events;
            let counter = &mut self.next_id;
            let step = run.step_with_ordering_gate(&self.public,at,input,|candidate| {
                if *counter >= max && terminal_limit { return Err(Box::new(ResumeEventLimit)); }
                check(*counter < max,"M1 scheduler bound")?;
                *counter += 1;
                let offered = ResumeDelivery {event_id:*counter,producer_seq:*counter,..candidate.offered_at};
                let origin = candidate.origin.unwrap_or(offered);
                let decision = boundary.observe(offered,boundary::Observation::OrderingOffer {
                    origin,empty_heartbeat:candidate.empty_heartbeat,raw_ref:&candidate.raw_ref,
                })?;
                let route = match decision.route {
                    boundary::Route::Pass => OrderingRoute::Pass,
                    boundary::Route::HoldUntilTick {tick_us} => OrderingRoute::HoldUntil(tick_us),
                    _ => return Err(problem("ordering boundary requires a virtual tick")),
                };
                Ok(OrderingDecision {origin,route})
            })?;
            for item in step.finalized {
                check(finalized.insert(item.q,item).is_none(),"duplicate committed ordering finalization")?;
            }
            step.outputs
        } else {
            run.step(&self.public,at,input)?
        };
        for output in outputs {
            match output {
                UpstreamOutput::WakeAt(tick) => self.resume_poll_at(tick)?,
                UpstreamOutput::Finalized(row, raw_ref) => {
                    if gated {
                        let original = finalized.remove(&row.proposal.q);
                        if let Some(item) = &original {
                            check(item.raw_ref == raw_ref && item.theta_us == row.proposal.theta_us.0
                                && item.message_count == row.proposal.messages.len(),
                                "finalized gated PELG differs from the actual producer record")?;
                        }
                        let observed = self.resume_delivery()?;
                        self.live.as_mut().expect("live").boundary.as_mut().expect("ordering boundary")
                            .observe(observed,boundary::Observation::OrderingFinalized {
                                offer_event_id:original.map(|item|item.origin.event_id),q:row.proposal.q,
                                theta_us:row.proposal.theta_us.0,message_count:row.proposal.messages.len(),raw_ref:&raw_ref,
                            })?;
                    }
                    self.log("ResumeEspressoFinalized", None, json!({"q":row.proposal.q,
                        "theta_us":row.proposal.theta_us.0,"raw_ref":raw_ref}))?;
                    if let Some(run) = self.upstream.as_ref().filter(|run| run.delivery.is_some()) {
                        let tick = self.now.tick + run.input.profile.reader_delays_us.certifier;
                        self.schedule(tick, Event::ResumeCertifierOrder(row.clone()))?;
                    }
                    if self.live.is_some() {
                        let delays = self.upstream.as_ref().expect("RESUME runtime").input.profile.reader_delays_us;
                        self.schedule(self.now.tick + delays.gfr[1], Event::ResumeReaderOrdering(ResumeReader::GfrB, row.clone(), raw_ref.clone()))?;
                        for (i, signer) in RESUME_SIGNERS.into_iter().enumerate() {
                            self.schedule(self.now.tick + delays.signer[i], Event::ResumeReaderOrdering(signer, row.clone(), raw_ref.clone()))?;
                        }
                    }
                    self.schedule(self.now.tick, Event::ResumeOrder(row, raw_ref))?;
                }
                UpstreamOutput::Publication(row) => {
                    self.log("ResumePublisherProgress", None, json!({"stage":row.stage,"height":row.height,
                        "key":row.key,"raw_ref":row.raw_ref}))?;
                    if row.stage == PublisherStage::Queued {
                        let run = self.upstream.as_ref().expect("RESUME upstream");
                        let tick = self.now.tick;
                        let matches = run.input.scenario.fault_batches.iter().filter(|batch|
                            !run.facts.contains_key(&batch.id)
                                && matches!(batch.trigger, ResumeTrigger::PublisherBeforeSubmit {
                                    height, armed_tick_us, deadline_tick_us,
                                } if height == row.height && (armed_tick_us..=deadline_tick_us).contains(&tick)))
                            .cloned().collect::<Vec<_>>();
                        for batch in matches {
                            self.schedule(tick, Event::ResumeFault(batch, Some(row.raw_ref.clone())))?;
                        }
                    }
                }
                UpstreamOutput::Path(path) => {
                    self.log("ResumePublisherPath",None,json!({"region":path.region,
                        "ready":path.ready,"publisher_id":path.publisher_id,"endpoint_id":path.endpoint_id,
                        "observed_tick_us":path.observed_tick_us,"raw_ref":path.evidence_ref}))?;
                    if self.live.is_some() {
                        let delays = self.upstream.as_ref().expect("RESUME runtime").input.profile.reader_delays_us.signer;
                        for (i, signer) in RESUME_SIGNERS.into_iter().enumerate() {
                            self.schedule(self.now.tick + delays[i],
                                Event::ResumeSignerInput(signer, self.now.tick, SignerInput::PublisherPath(path.clone())))?;
                        }
                    }
                }
                UpstreamOutput::Complete(row) => {
                    if let Some(relay) = self.upstream.as_mut().and_then(|r|r.delivery.as_mut()) {
                        relay.note_publication(row.key,row.provenance_ref.clone())?;
                    }
                    self.log("ResumePublicComplete",None,json!({"key":row.key,
                        "q":row.first_complete.q,"message_index":row.first_complete.message_index,
                        "theta_us":row.theta_us,"raw_ref":row.provenance_ref}))?;
                }
            }
        }
        check(finalized.is_empty(),"gated finalization had no committed producer output")?;
        Ok(())
    }

    fn resume_l1_service(&mut self, role: ResumeService, running: bool) -> M1Result<()> {
        let gates = &mut self.resume_l1_gates;
        let previous = match role {
            ResumeService::L1Mining => std::mem::replace(&mut gates.mining, running),
            ResumeService::L1Finality => std::mem::replace(&mut gates.finality, running),
            _ => return Err(problem("not a controlled L1 service")),
        };
        let l1 = &self.upstream.as_ref().expect("RESUME").l1;
        let detail = json!({"service":role,"previous":previous,"running":running,
            "included":l1.included_slot,"finalized":l1.finalized_slot,
            "mine_offered":gates.mine_offered,"finality_offered":gates.finality_offered});
        let raw = self.resume_raw(&detail)?;
        let at = self.resume_delivery()?;
        self.capture_resume_event(at, "hub", "anvil", "l1_service_transition", raw, None, None)
    }

    fn resume_offer_mine(&mut self, slot: u64) -> M1Result<()> {
        self.resume_l1_gates.mine_offered = slot;
        self.resume_drain_mines()
    }

    fn resume_drain_mines(&mut self) -> M1Result<()> {
        while self.resume_l1_gates.mining {
            let slot = self.upstream.as_ref().expect("RESUME").l1.included_slot + 1;
            if slot > self.resume_l1_gates.mine_offered { break; }
            self.resume_upstream_mine(slot)?;
            self.resume_l1_gates.included_ticks.insert(slot, self.now.tick);
        }
        self.resume_drain_finality()
    }

    fn resume_offer_finality(&mut self, slot: u64) -> M1Result<()> {
        self.resume_l1_gates.finality_offered = slot;
        self.resume_drain_finality()
    }

    fn resume_drain_finality(&mut self) -> M1Result<()> {
        let run = self.upstream.as_ref().expect("RESUME");
        let gates = &self.resume_l1_gates;
        let slot = run.l1.finalized_slot + 1;
        if !gates.finality || slot > gates.finality_offered || slot > run.l1.included_slot { return Ok(()); }
        let included = *gates.included_ticks.get(&slot).ok_or_else(|| problem("actual Mine tick missing"))?;
        let earliest = included.checked_add(run.clock.l1_finality_us)
            .ok_or_else(|| problem("actual finality tick overflow"))?.max(gates.next_finality_tick);
        if earliest > self.now.tick {
            if gates.retry_tick != Some(earliest) {
                self.resume_l1_gates.retry_tick = Some(earliest);
                self.schedule(earliest, Event::ResumeDrainFinality(earliest))?;
            }
            return Ok(());
        }
        self.resume_l1_gates.retry_tick = None;
        self.resume_upstream_finalize(slot)?;
        self.resume_l1_gates.included_ticks.remove(&slot);
        // Keep recovered finalized prefixes ordered on every named delivery leg.
        self.resume_l1_gates.next_finality_tick = self.now.tick.checked_add(1)
            .ok_or_else(|| problem("next actual finality tick overflow"))?;
        let run = self.upstream.as_ref().expect("RESUME");
        if slot < self.resume_l1_gates.finality_offered && slot < run.l1.included_slot {
            let tick = self.resume_l1_gates.next_finality_tick;
            self.resume_l1_gates.retry_tick = Some(tick);
            self.schedule(tick, Event::ResumeDrainFinality(tick))?;
        }
        Ok(())
    }

    fn resume_upstream_mine(&mut self, slot: u64) -> M1Result<()> {
        self.resume_boundary_before_mine(slot)?;
        let l1 = &mut self.upstream.as_mut().expect("RESUME upstream").l1;
        l1::ready(&l1.apply(l1_adapter::Action::Tick { reference_us: self.now.tick })?)?;
        let deployment = slot == l1.config.genesis_origin;
        if deployment { l1.deploy(slot)?; }
        let result = l1.apply(l1_adapter::Action::Mine { slot })?;
        let block = &l1::ready(&result)?["included_block"];
        if deployment { l1.verify_deployment(block)?; }
        l1.note_mined_caller(slot,block)?;
        self.log("L1Included", None, json!({"height":slot,"block":block}))?;
        if self.resume_x02_waiting() {
            let command = l1_adapter::Command {id:result.id,action:l1_adapter::Action::Mine {slot}};
            self.resume_observe_x02_driver(&command,&result)?;
        }
        self.resume_batch_transactions(block, result.id, L1Stage::Included)?;
        self.resume_governance_transaction(block, None)
    }

    fn resume_upstream_finalize(&mut self, slot: u64) -> M1Result<()> {
        let l1 = &mut self.upstream.as_mut().expect("RESUME upstream").l1;
        l1::ready(&l1.apply(l1_adapter::Action::Tick { reference_us: self.now.tick })?)?;
        let finalized = l1.apply(l1_adapter::Action::Finalize { through_height: slot })?;
        l1::ready(&finalized)?;
        let source = FinalizedL1Source { slot, tick_us: finalized.reference_us, command_id: Some(finalized.id) };
        self.log("L1Finalized", None, json!({"height":slot}))?;
        self.resume_schedule_batch_reads(source)?;
        if self.live.is_some() {
            let delay = self.upstream.as_ref().expect("RESUME runtime").input.profile.reader_delays_us.gfr[1];
            self.schedule(self.now.tick + delay, Event::ResumeSecondaryL1(source))?;
        }
        self.schedule(self.now.tick, Event::ResumeL1(source))
    }

    fn resume_upstream_l1(&mut self, source: FinalizedL1Source) -> M1Result<()> {
        let slot = source.slot;
        let (block, commands) = self.upstream.as_mut().expect("RESUME upstream").l1.deliver_with_commands("public-a", slot)?;
        self.resume_batch_transactions(block.verified_block(), commands[1], L1Stage::Finalized)?;
        self.resume_boundary_finalized(&block)?;
        self.public.deliver_anvil(block.verified_block())?;
        if self.capture.is_some() {
            let raw = self.resume_raw(&json!({
                "reader":block.reader(),"commands":commands,"block":block.verified_block(),
                "finalize_command":source.command_id,
            }))?;
            let at = ResumeDelivery {
                event_id: self.now.id, producer_seq: self.now.id, produced_tick_us: source.tick_us,
                delivered_tick_us: self.now.tick, causal_wave: self.now.wave,
            };
            self.capture_resume_event(at, "anvil", "gfr_a", "L1FinalizedDelivery", raw, None, None)?;
        }
        // A second named gateway cursor gives Publisher its own verified prefix.
        let run = self.upstream.as_mut().expect("RESUME upstream");
        let publisher = run.l1.deliver("slow-gfr-control", slot)?;
        run.publisher_l1.receive(publisher.verified_block(), &self.public.inputs)?;
        self.log("L1ReaderVisible", None, json!({"reader":"public-a","height":slot}))?;
        self.resume_governance_transaction(block.verified_block(), Some(&block))?;
        self.resume_apply_cuts()?;
        self.replay_upstream_prefix()
    }

    fn resume_batch_transactions(&mut self, block: &Value, command_id: u64, stage: L1Stage) -> M1Result<()> {
        if self.capture.is_none() { return Ok(()); }
        let number = |value: &Value| value.as_u64().ok_or_else(|| problem("missing actual batch receipt coordinate"));
        let hash = |value: &Value| -> M1Result<Hash32> {
            let encoded = value.as_str().ok_or_else(|| problem("missing actual batch receipt hash"))?;
            Ok(Hash32::new(batch_services::crypto::decode_fixed(encoded, "batch receipt hash")?))
        };
        for (index, receipt) in block["receipts"].as_array().into_iter().flatten().enumerate() {
            let tx_hash = hash(&receipt["transactionHash"])?;
            let live = self.live.as_ref().expect("capture uses live ports");
            let Some(release) = live.batch_releases.get(&tx_hash) else { continue; };
            let range = release.batch_range.as_ref().ok_or_else(|| problem("released batch has no original signed range"))?;
            let index = u64::try_from(index)?;
            let height = number(&block["number"])?;
            let transaction = &block["header_and_transactions"]["transactions"][index as usize];
            let run = self.upstream.as_ref().expect("RESUME");
            let successful = receipt["status"] == "0x1";
            check(hash(&transaction["hash"])? == tx_hash && transaction["from"] == run.l1.config.submitter
                && transaction["nonce"] == format!("{:#x}", release.action.nonce)
                && matches!(receipt["status"].as_str(), Some("0x0" | "0x1")),
                "actual batch receipt changed the original submitter or transaction nonce")?;
            let mut effects = block["events"].as_array().into_iter().flatten().filter(|row| {
                row["event"] == "cursor_advanced" && row["position"]["tx_hash"] == receipt["transactionHash"]
            });
            let position = if successful {
                let event = effects.next().ok_or_else(|| problem("successful submitted batch has no Inbox receipt"))?;
                let batch = &event["batch"];
                let pos = &event["position"];
                let exact = L1Position { block: number(&pos["block"])?, tx: number(&pos["tx"])?, log: number(&pos["log"])? };
                check(effects.next().is_none() && exact.block == height && exact.tx == index
                    && number(&batch["first_height"])? == range.first && number(&batch["last_height"])? == range.last
                    && hash(&batch["commitment"])? == range.commitment && batch["gpos"] == format!("0x{}", range.gpos),
                    "actual Inbox acceptance differs from the original signed batch range")?;
                Some(exact)
            } else { None };
            let attempt = self.root.parent().ok_or_else(|| problem("missing batch evidence root"))?;
            let command_ref = run.l1.command_reply_ref(attempt, command_id)?;
            let release_ref = release.release_ref.clone();
            let action = release.action.clone();
            let range = range.clone();
            let receipt_ref = self.resume_raw(receipt)?;
            let raw = self.resume_raw(&json!({
                "lane":L1Lane::Batch, "stage":stage, "tx_hash":tx_hash, "nonce":action.nonce,
                "action_id":action.action_id,"release_seq":action.release_seq,"release_ref":release_ref,
                "raw_tx_ref":action.raw_tx_ref,"request_or_job_ref":action.request_or_job_ref,"range":range,
                "block":L1BlockRef {height,hash:hash(&block["hash"])?},"timestamp_s":number(&block["timestamp"])?,
                "transaction_index":index,"successful":successful,"position":position,"receipt_ref":receipt_ref,
                "driver_command_id":command_id,"driver_command_ref":command_ref,
            }))?;
            self.capture_batch_l1("l1_transaction", "batcher", raw, position, command_ref)?;
        }
        Ok(())
    }

    fn capture_batch_l1(
        &mut self, kind: &str, recipient: &str, raw_ref: ResumeFileRef, position: Option<L1Position>,
        committed_ack_ref: ResumeFileRef,
    ) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let run_id = self.upstream.as_ref().expect("RESUME").input.scenario.run_id.clone();
        self.capture.as_mut().expect("RESUME capture").record(EventRecord {
            schema_version: 1, run_id, seq: 0, producer: "anvil".into(), recipient: recipient.into(),
            kind: kind.into(), delivery: at, tie_rank: poc_types::hex(&self.now.tie),
            public_key_us: None, replay_position: None, l1_position: position, local_clock: None,
            raw_ref, committed_ack_ref: Some(committed_ack_ref), outcome: TraceOutcome::Committed, outcome_ref: None,
        })
    }

    fn resume_boundary_finalized(&mut self, block: &batch_services::accepted_view::FinalizedBlock) -> M1Result<()> {
        use super::resume_suite::api::ResumePair;
        if self.live.as_ref().and_then(|live| live.boundary.as_ref()).is_none() { return Ok(()); }
        check(block.reader() == "public-a", "boundary needs the actual finalized authority reader")?;
        let original = block.verified_block();
        let numeric = |value: &Value| value.as_u64().ok_or_else(|| problem("missing verified L1 number"));
        let hash = |value: &Value| -> M1Result<Hash32> {
            let value = value.as_str().ok_or_else(|| problem("missing verified L1 hash"))?;
            Ok(Hash32::new(batch_services::crypto::decode_fixed(value, "verified L1 hash")?))
        };
        if self.resume_gfr_b_gate(GfrBStream::L1) {
            let reference = self.resume_raw(original)?;
            let frontier = &mut self.live.as_mut().expect("live").boundary.as_mut().expect("boundary").finalized_l1;
            check(frontier.insert(block.height(), (hash(&original["hash"])?, reference, self.now.tick)).is_none(),
                "duplicate finalized source for named L1 offer")?;
        }
        for requirement in block.overrides()? {
            let event = |name: &str, position: L1Position| {
                original["events"].as_array().into_iter().flatten().find(|event| {
                    let loc = &event["position"];
                    event["event"] == name && loc["block"] == position.block
                        && loc["tx"] == position.tx && loc["log"] == position.log
                }).ok_or_else(|| problem("paired boundary control log missing"))
            };
            let set = event("cursor_set", requirement.set)?;
            let resume = event("resume", requirement.resume)?;
            let receipt = block.raw_receipts().get(usize::try_from(requirement.set.tx)?)
                .ok_or_else(|| problem("paired boundary control receipt missing"))?;
            let tx_hash = hash(&resume["position"]["tx_hash"])?;
            let block_hash = hash(&original["hash"])?;
            check(receipt["status"] == "0x1" && hash(&receipt["transactionHash"])? == tx_hash
                && hash(&set["position"]["tx_hash"])? == tx_hash && hash(&receipt["blockHash"])? == block_hash,
                "paired boundary control differs from the successful receipt")?;
            let pair = ResumePair {
                block: L1BlockRef { height: block.height(), hash: block_hash },
                timestamp_s: numeric(&original["timestamp"])?,
                tx_hash, request_id: hash(&resume["request_id"])?,
                control_seq: requirement.control_seq, cursor_set: requirement.set, resume_recorded: requirement.resume,
                cursor_set_rpc_log_index: numeric(&set["position"]["rpc_log_index"])?,
                resume_rpc_log_index: numeric(&resume["position"]["rpc_log_index"])?,
                prev_cursor: numeric(&set["old"]["height"])?,
                target_height: numeric(&resume["height"])?,
                signed_origin: numeric(&resume["origin"])?,
                receipt_ref: self.resume_raw(receipt)?,
            };
            let activation_us = numeric(&resume["act"])?.checked_mul(1_000_000)
                .ok_or_else(|| problem("boundary activation tick overflow"))?;
            let at = self.resume_delivery()?;
            let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("boundary");
            boundary.observe(at, boundary::Observation::ResumeFinalized { pair: &pair, activation_us })?;
            let resume = pair.resume_recorded;
            check(boundary.controls.insert(resume, BoundaryControl { pair, activation_us }).is_none(),
                "duplicate boundary finalized position")?;
            if boundary.material_phase == Some(boundary::MaterialPhase::Fill) {
                self.resume_offer_t14_dep(resume, boundary::MaterialPhase::Fill)?;
            }
        }
        for accepted in block.accepted() {
            let wire = accepted.submission();
            let receipt = &accepted.evidence().receipt;
            let batch = boundary::AcceptedBatch {
                position: accepted.position(),
                tx_hash: hash(&receipt["transactionHash"])?,
                first: wire.first_height, last: wire.last_height,
                commitment: accepted.commitment(),
                raw_ref: self.resume_raw(receipt)?,
            };
            let at = self.resume_delivery()?;
            self.live.as_mut().expect("live").boundary.as_mut().expect("boundary")
                .observe(at, boundary::Observation::BatchAccepted { batch: &batch })?;
        }
        Ok(())
    }

    fn resume_t14_after_apply(&mut self, resume: L1Position, application: &ResumeFileRef) -> M1Result<()> {
        let Some(boundary) = self.live.as_ref().and_then(|live| live.boundary.as_ref()) else { return Ok(()); };
        if boundary.material_phase != Some(boundary::MaterialPhase::FirstChild) { return Ok(()); }
        let pair = boundary.controls.get(&resume).ok_or_else(|| problem("T14 GFR B application lacks its finalized pair"))?.pair.clone();
        let at = self.resume_delivery()?;
        self.live.as_mut().expect("live").boundary.as_mut().expect("boundary")
            .observe(at, boundary::Observation::ReaderResumeApplied {
                reader:ResumeReader::GfrB, pair:&pair, application_ref:application,
            })?;
        self.resume_offer_t14_dep(resume, boundary::MaterialPhase::FirstChild)
    }

    fn resume_offer_t14_dep(&mut self, resume: L1Position, phase: boundary::MaterialPhase) -> M1Result<()> {
        let boundary = self.live.as_ref().expect("live").boundary.as_ref().expect("T14 boundary");
        let pair = &boundary.controls.get(&resume).ok_or_else(|| problem("T14 DEP offer lacks the actual control"))?.pair;
        let height = pair.target_height.checked_add(u64::from(phase == boundary::MaterialPhase::FirstChild))
            .ok_or_else(|| problem("T14 actual DEP height overflow"))?;
        let object = boundary::ReaderObject::ResumeDependency {
            position:resume,tx_hash:pair.tx_hash,height,phase,
        };
        let dep = &self.public.inputs.dep;
        let index = height.checked_sub(dep.first_height).and_then(|i| usize::try_from(i).ok())
            .ok_or_else(|| problem("T14 height precedes the bound DEP material"))?;
        let row = dep.rows.get(index).ok_or_else(|| problem("T14 height is outside the bound DEP material"))?;
        let encoded = row.iter().map(|credit| credit.encode_raw()).collect::<Vec<_>>();
        let reference = self.resume_raw(&json!({
            "source_ref":self.upstream.as_ref().expect("RESUME").input.profile.materials.dep,
            "reader":ResumeReader::GfrB,"height":height,"credits":encoded,"position":resume,"phase":phase,
        }))?;
        let origin = self.resume_delivery()?;
        self.resume_route_t14_dep(T14Delivery { object, reference, origin }, origin, false)
    }

    fn resume_route_t14_dep(&mut self, original: T14Delivery, at: ResumeDelivery, redelivery: bool) -> M1Result<()> {
        let boundary::ReaderObject::ResumeDependency { height, .. } = original.object else {
            return Err(problem("T14 delivery is not a positioned DEP row"));
        };
        let decision = self.live.as_mut().expect("live").boundary.as_mut().expect("T14 boundary")
            .observe(at, boundary::Observation::ReaderOffer {
                origin:original.origin, reader:ResumeReader::GfrB, object:original.object, raw_ref:&original.reference,
            })?;
        let actor = &mut self.live.as_mut().expect("live").readers.get_mut(&ResumeReader::GfrB).expect("GFR B").public;
        match decision.route {
            boundary::Route::HoldUntilTick { tick_us } => {
                check(!redelivery && tick_us > self.now.tick, "T14 DEP hold did not advance time")?;
                actor.withhold_dep(height, true);
                self.schedule(tick_us, Event::ResumeReleaseDep(original))
            }
            boundary::Route::Pass => {
                actor.withhold_dep(height, false);
                self.capture_resume_event(at,"dep","gfr_b","dep_delivery",original.reference,None,None)?;
                if redelivery { self.resume_follower_replay(ResumeReader::GfrB)?; }
                Ok(())
            }
            _ => Err(problem("T14 DEP release requires a virtual tick")),
        }
    }

    fn resume_gfr_b_l1(&mut self, source: FinalizedL1Source) -> M1Result<()> {
        if source.slot != 0 && self.resume_gfr_b_gate(GfrBStream::L1) {
            return self.resume_offer_gfr_b(HeldGfrB::L1(source), None);
        }
        self.resume_receive_gfr_b_l1(source, None)
    }

    fn resume_receive_gfr_b_l1(&mut self, source: FinalizedL1Source, delivered: Option<ResumeDelivery>) -> M1Result<()> {
        let live = self.live.as_mut().expect("governance");
        let actor = live.readers.get_mut(&ResumeReader::GfrB).expect("public B");
        if actor.public.is_stopped() {
            live.x05.as_mut().expect("X05").held.push(HeldGfrB::L1(source));
            return Ok(());
        }
        let run = self.upstream.as_mut().expect("RESUME runtime");
        let (block, commands) = run.l1.deliver_with_commands("public-b", source.slot)?;
        let reference = run.bytes(&serde_json::to_vec(&json!({
            "reader":"public-b","commands":commands,"block":block.verified_block(),
            "finalize_command":source.command_id,
        }))?)?;
        actor.public.receive_l1(&block, &self.public.inputs)?;
        let mut at = match delivered { Some(at) => at, None => self.resume_delivery()? };
        at.produced_tick_us = source.tick_us;
        if let Some(x05) = self.live.as_mut().expect("live").x05.as_mut() {
            x05.record_gfr_b(reader_recovery::InputKind::L1, at, reference.clone());
        }
        self.capture_resume_event(at, "anvil", "public-b", "L1FinalizedDelivery", reference, None, None)?;
        self.resume_apply_cuts()?;
        self.resume_follower_replay(ResumeReader::GfrB)
    }

    fn resume_reader_ordering(&mut self, reader: ResumeReader, row: FinalizedBlock, reference: ResumeFileRef)
        -> M1Result<()> {
        if !self.resume_signer_running(reader) {
            let mut at = self.resume_delivery()?;
            at.produced_tick_us = row.finalized_at_us.0;
            self.resume_hold_signer(reader, at, HeldSignerInput::Ordering(row, reference));
            return Ok(());
        }
        if reader == ResumeReader::GfrB && self.resume_gfr_b_gate(GfrBStream::Watermark) {
            return self.resume_offer_gfr_b(HeldGfrB::Ordering(row, reference), None);
        }
        self.resume_receive_ordering(reader, row, reference, None)
    }

    fn resume_receive_ordering(
        &mut self, reader: ResumeReader, row: FinalizedBlock, reference: ResumeFileRef,
        delivered: Option<ResumeDelivery>,
    ) -> M1Result<()> {
        let live = self.live.as_mut().expect("governance");
        let actor = live.readers.get_mut(&reader).expect("reader");
        if actor.public.is_stopped() {
            check(reader == ResumeReader::GfrB, "unexpected paused ordering reader")?;
            live.x05.as_mut().expect("X05").held.push(HeldGfrB::Ordering(row, reference));
            return Ok(());
        }
        let produced = row.finalized_at_us.0;
        actor.public.receive_espresso(row, self.now.tick)?;
        if RESUME_SIGNERS.contains(&reader) {
            self.resume_signer_input(reader, produced, SignerInput::Espresso(reference.clone()))?;
        }
        let mut at = match delivered { Some(at) => at, None => self.resume_delivery()? };
        at.produced_tick_us = produced;
        if reader == ResumeReader::GfrB && let Some(x05) = self.live.as_mut().expect("live").x05.as_mut() {
            x05.record_gfr_b(reader_recovery::InputKind::Espresso, at, reference.clone());
        }
        self.capture_resume_event(at, "espresso", resume_capture_reader(reader), "espresso_delivery", reference, None, None)?;
        self.resume_follower_replay(reader)
    }

    fn resume_gfr_b_gate(&self, stream: GfrBStream) -> bool {
        self.live.as_ref().and_then(|live| live.boundary.as_ref())
            .and_then(|boundary| boundary.gfr_b_stream) == Some(stream)
    }

    fn resume_offer_gfr_b(&mut self, input: HeldGfrB, origin: Option<ResumeDelivery>) -> M1Result<()> {
        let boundary = self.live.as_ref().expect("live").boundary.as_ref().expect("named boundary");
        let ready = boundary.held_reader_inputs.keys().next().copied().filter(|tick| *tick <= self.now.tick);
        if origin.is_none() && let Some(tick) = ready {
            self.resume_release_gfr_b(tick)?;
        }
        let boundary = self.live.as_ref().expect("live").boundary.as_ref().expect("named boundary");
        let (object, raw_ref, produced_tick_us) = match &input {
            HeldGfrB::L1(source) => {
                let (hash, reference, finalized_at) = boundary.finalized_l1.get(&source.slot)
                    .ok_or_else(|| problem("named L1 offer has not reached the authority's finalized source"))?;
                check(*finalized_at == source.tick_us, "named L1 offer differs from the actual finalized source tick")?;
                (boundary::ReaderObject::L1 { block: source.slot, block_hash: *hash }, reference.clone(), source.tick_us)
            }
            HeldGfrB::Ordering(row, reference) =>
                (boundary::ReaderObject::Watermark { q: row.proposal.q, theta_us: row.proposal.theta_us.0 },
                    reference.clone(), row.finalized_at_us.0),
            HeldGfrB::Cut(pending) => {
                let cut = &pending.cut;
                (boundary::ReaderObject::Cut { position: cut.pair.resume_recorded, tx_hash: cut.pair.tx_hash },
                    cut.cut_ref.clone(), pending.produced.produced_tick_us)
            }
        };
        let (at, origin) = if let Some(origin) = origin {
            (ResumeDelivery { delivered_tick_us: self.now.tick, causal_wave: self.now.wave, ..origin }, origin)
        } else {
            let mut at = self.resume_delivery()?;
            at.produced_tick_us = produced_tick_us;
            (at, at)
        };
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("named boundary");
        let decision = boundary.observe(at, boundary::Observation::ReaderOffer {
            origin, reader: ResumeReader::GfrB, object, raw_ref: &raw_ref,
        })?;
        match decision.route {
            boundary::Route::Pass => match input {
                HeldGfrB::L1(source) => self.resume_receive_gfr_b_l1(source, Some(at)),
                HeldGfrB::Ordering(row, reference) => self.resume_receive_ordering(ResumeReader::GfrB, row, reference, Some(at)),
                HeldGfrB::Cut(pending) => self.resume_receive_cut(pending, at),
            },
            boundary::Route::HoldUntilTick { tick_us } => {
                check(tick_us > self.now.tick, "named reader hold did not advance time")?;
                let observed = !std::mem::replace(&mut boundary.recorded_reader_hold, true);
                let queue = boundary.held_reader_inputs.entry(tick_us).or_default();
                let first = queue.is_empty();
                queue.push((origin, input));
                if observed {
                    let live = self.live.as_ref().expect("live");
                    let actor = &live.readers[&ResumeReader::GfrB];
                    let state = actor.public.state();
                    let raw = self.resume_raw(&json!({
                        "reader":ResumeReader::GfrB,"object":object,"input_ref":raw_ref,
                        "origin":origin,"held_until_tick_us":tick_us,
                        "last_committed_position":state.pc,"branch":state.branch,"latest_record":actor.latest_record,
                    }))?;
                    self.capture_resume_event(at, "hub", "gfr_b", "held_reader_offer", raw, None, None)?;
                }
                if first { self.schedule(tick_us, Event::ResumeReleaseReader(tick_us))?; }
                Ok(())
            }
            boundary::Route::HoldUntilBlock { .. } => Err(problem("named reader hold needs an actual tick")),
        }
    }

    fn resume_release_gfr_b(&mut self, tick: u64) -> M1Result<()> {
        let boundary = self.live.as_mut().expect("live").boundary.as_mut().expect("named boundary");
        let Some(pending) = boundary.held_reader_inputs.remove(&tick) else { return Ok(()); };
        for (origin, input) in pending { self.resume_offer_gfr_b(input, Some(origin))?; }
        Ok(())
    }

    fn resume_schedule_batch_reads(&mut self, source: FinalizedL1Source) -> M1Result<()> {
        let run = self.upstream.as_ref().expect("RESUME runtime");
        if run.delivery.is_none() { return Ok(()); }
        let delays = run.input.profile.reader_delays_us;
        self.schedule(self.now.tick, Event::ResumeBatcherL1(source))?;
        for reader in DELIVERY_READERS {
            let lag = match reader {
                ResumeReader::DA => delays.d[0],
                ResumeReader::DB => delays.d[1],
                ResumeReader::Signer0 => delays.signer[0],
                ResumeReader::Signer1 => delays.signer[1],
                ResumeReader::Signer2 => delays.signer[2],
                ResumeReader::Certifier => delays.certifier,
                _ => unreachable!("derivation lanes"),
            };
            self.schedule(self.now.tick + lag, Event::ResumeDerivationL1(reader, source))?;
        }
        Ok(())
    }

    fn resume_batch_l1(&mut self, reader: Option<ResumeReader>, source: FinalizedL1Source) -> M1Result<()> {
        let slot = source.slot;
        let mut at = self.resume_delivery()?;
        at.produced_tick_us = source.tick_us;
        if let Some(reader) = reader && !self.resume_signer_running(reader) {
            self.resume_hold_signer(reader, at, HeldSignerInput::L1(slot));
            return Ok(());
        }
        if reader == Some(ResumeReader::DB) && self.resume_d_b_holds_inputs() {
            self.live.as_mut().expect("live").x05.as_mut().expect("X05").d_b.held.push((at, HeldDB::L1(slot)));
            return Ok(());
        }
        self.resume_batch_l1_at(reader, slot, at)
    }

    fn resume_batch_l1_at(&mut self, reader: Option<ResumeReader>, slot: u64, at: ResumeDelivery) -> M1Result<()> {
        let service_lane = reader.is_none() || reader == Some(ResumeReader::Certifier);
        let drain_commitment = reader.is_none().then(|| self.resume_old_batch_drain_commitment()).flatten();
        let name = reader.map_or(BATCHER_L1_READER, l1_reader_name);
        let run = self.upstream.as_mut().expect("RESUME runtime");
        let (block, commands) = run.l1.deliver_with_commands(name, slot)?;
        let drain_finalized = drain_commitment.is_some_and(|commitment|
            block.accepted().iter().any(|row| row.commitment() == commitment));
        let relay = run.delivery.as_mut().expect("batch relay");
        let before_cut = if reader == Some(ResumeReader::DB) && self.live.as_ref().and_then(|live| live.x05.as_ref())
            .is_some_and(|x05| x05.case_id == "B1-x05-before-cut" && x05.d_b.target.is_none()) {
            block.overrides()?.into_iter().next()
        } else { None };
        let report = match before_cut.as_ref() {
            Some(control) => relay.live.finalized_before_cut(at, block.clone(), commands, control.set)?,
            None => relay.live.finalized(at, block.clone(), commands)?,
        };
        if reader == Some(ResumeReader::DB) && let Some(x05) = self.live.as_mut().and_then(|live| live.x05.as_mut()) {
            x05.record_d_b(reader_recovery::InputKind::L1, at, report.source_ref.clone());
            if let Some(control) = before_cut {
                let boundary = self.live.as_ref().expect("live").boundary.as_ref().expect("X05 boundary");
                let observed = boundary.controls.get(&control.resume)
                    .ok_or_else(|| problem("D B cut gate has no verified authority control pair"))?;
                let target = DBRecoveryTarget {
                    pair: observed.pair.clone(),
                    position: ReplayPosition { key_us: observed.activation_us, kind: ReplayKind::Resume,
                        index: ReplayIndex::L1(control.resume) },
                    original: DBOriginal::L1(NamedDBBlock { block: block.clone(), commands, delivery: at, reference: report.source_ref.clone() }),
                };
                self.live.as_mut().expect("live").x05.as_mut().expect("X05").d_b.target = Some(target);
            }
        }
        let mut outputs = report.outputs;
        if service_lane {
            outputs.extend(relay.cursor(at, &mut run.l1,
                if reader.is_none() { BatchService::Batcher } else { BatchService::Certifier }, slot)?);
        }
        if reader == Some(ResumeReader::Certifier) {
            relay.certifier_gfr.receive_l1(&block, &self.public.inputs)?;
        }
        if self.capture.is_some() {
            self.resume_named_inbox_receipts(reader.map_or(name, resume_capture_reader), &block, &report.source_ref)?;
        }
        if let Some(reader) = reader.filter(|reader| RESUME_SIGNERS.contains(reader)) && self.live.is_some() {
            self.live.as_mut().expect("governance").readers.get_mut(&reader)
                .expect("named signer").public.receive_l1(&block, &self.public.inputs)?;
            self.resume_signer_input(reader, at.produced_tick_us, SignerInput::FinalizedL1 {
                block, block_ref: report.source_ref.clone(),
            })?;
            self.resume_follower_replay(reader)?;
        }
        self.capture_resume_event(at, "anvil", reader.map_or(name,resume_capture_reader),
            if reader.is_some() {"d_l1_block"} else {"l1_finalized_delivery"}, report.source_ref,None,None)?;
        self.resume_batch_outputs(outputs)?;
        for request in report.da_requests {
            self.schedule(self.now.tick, Event::ResumeDa(request))?;
        }
        if drain_finalized { self.schedule(self.now.tick, Event::ResumeDrainBatchWork)?; }
        self.resume_apply_cuts()?;
        if reader == Some(ResumeReader::Certifier) { self.resume_certifier_replay()?; }
        Ok(())
    }

    fn resume_named_inbox_receipts(
        &mut self, recipient: &str, block: &batch_services::accepted_view::FinalizedBlock,
        named_read_ref: &ResumeFileRef,
    ) -> M1Result<()> {
        for accepted in block.accepted() {
            let position = accepted.position();
            let tx_hash = accepted.identity().transaction_hash;
            let evidence = accepted.evidence();
            check(evidence.reader == block.reader() && block.height() == position.block
                && evidence.receipt["status"] == "0x1", "Inbox receipt belongs to another delivered reader or block")?;
            let wire = accepted.submission();
            let release = self.live.as_ref().expect("capture uses live ports").batch_releases.get(&tx_hash);
            let (action, release_ref) = release.map_or((None, None), |release| {
                (Some(release.action.clone()), Some(release.release_ref.clone()))
            });
            let receipt_ref = self.resume_raw(&evidence.receipt)?;
            let raw = self.resume_raw(&json!({
                "lane":L1Lane::Batch, "reader":recipient, "gateway_reader":block.reader(),
                "position":position, "rpc_log_index":accepted.rpc_log_index(),
                "tx_hash":tx_hash, "first":wire.first_height, "last":wire.last_height,
                "gpos":wire.gpos, "commitment":accepted.commitment(),
                "action":action, "release_ref":release_ref,
                "named_read_ref":named_read_ref, "receipt_ref":receipt_ref,
                "driver_read_command_id":evidence.command_id,
            }))?;
            self.capture_batch_l1("inbox_receipt", recipient, raw, Some(position), named_read_ref.clone())?;
        }
        Ok(())
    }

    fn resume_certifier_replay(&mut self) -> M1Result<()> {
        loop {
            let at = self.resume_delivery()?;
            let relay = self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut().expect("batch relay");
            let (_, next) = relay.certifier_gfr.plan_resume_position(&self.public)?;
            let Some(next) = next else { return Ok(()); };
            let prior = relay.certifier_gfr.state().clone();
            let delivery = RecordDelivery::from_replay(&next, prior.records.len())?;
            let coverage = relay.certifier_gfr.l1_coverage()
                .ok_or_else(|| problem("Certifier G has no finalized control coverage"))?;
            let outputs = relay.commit(at, ResumeReader::Certifier, &prior, next.public_state(),
                &delivery, L1Position { block: coverage.height, tx: u64::MAX, log: u64::MAX })?;
            relay.certifier_gfr.commit_resume_position(next);
            self.resume_batch_outputs(outputs.outputs)?;
        }
    }

    fn resume_batch_outputs(&mut self, outputs: Vec<DownstreamOutput>) -> M1Result<()> {
        for output in outputs {
            match output {
                DownstreamOutput::Batch(intent) => self.resume_offer_batch(intent)?,
                DownstreamOutput::View(view) => {
                    let tip = view.d.as_ref().map(|d| json!({"height":d.height,"native_hash":d.native_hash,
                        "origin":d.origin,"post_state_root":d.post_state_root,"prefix_ref":d.prefix_ref}));
                    self.log("ResumeDerivationView", None, json!({"reader":view.reader,"d":tip,
                        "inbox_cursor":view.inbox_cursor,"missing":view.missing}))?;
                    if self.capture.is_some() && let (Some(l1),Some(d))=(&view.verified_l1,&view.d) {
                        let at=self.resume_delivery()?;
                        self.capture_resume_outcome(at,"derivation",resume_capture_reader(view.reader),"d_snapshot",
                            l1.prefix_ref.clone(),None,None,Some(d.prefix_ref.clone()))?;
                    }
                    if self.live.is_some() && RESUME_SIGNERS.contains(&view.reader) {
                        let reader = view.reader;
                        self.resume_signer_input(reader, self.now.tick, SignerInput::DeliveryView(Box::new(view)))?;
                    }
                }
                DownstreamOutput::Cut(cut) => {
                    self.log("ResumeHistoricalCut", None, json!({"reader":cut.reader,
                        "position":cut.pair.resume_recorded,"raw_ref":cut.cut_ref}))?;
                    if self.live.is_some() {
                        self.resume_d_b_verify_continued(&cut)?;
                        let at=self.resume_delivery()?;
                        self.capture_resume_event(at,"derivation",resume_capture_reader(cut.reader),
                            "d_cut",cut.cut_ref.clone(),None,None)?;
                        self.schedule(self.now.tick, Event::ResumeHistoricalCut(PendingHistoricalCut {
                            cut:*cut, produced:at, delivered:None,
                        }))?;
                    }
                }
                DownstreamOutput::Wait(wait) => {
                    self.log("ResumeDeliveryWait", None, json!({"reader":wait.reader,
                        "l1_position":wait.l1_position,"missing":wait.missing}))?;
                    self.capture_resume_reader_wait(&wait)?;
                    self.resume_d_b_before_cut(&wait)?;
                }
                DownstreamOutput::Evidence(reference) => {
                    if reference.path.starts_with("rs03/batch-terminal/") {
                        self.resume_capability_source_changed()?;
                    }
                    self.log("ResumeBatchEvidence", None, json!({"raw_ref":reference}))?;
                }
                DownstreamOutput::WakeAt(tick) => self.schedule(tick, Event::ResumeBatchPoll)?,
            }
        }
        if self.resume_requires_next_regular() { Ok(()) } else { self.resume_observe_recovery_endpoint() }
    }

    fn replay_upstream_prefix(&mut self) -> M1Result<()> {
        loop {
            let (status, next) = self.public.plan_resume_position()?;
            let Some(next) = next else {
                if let poc_viewer_gfr::ReplayStatus::Wait { next_position, missing } = status {
                    self.log("ResumePublicWait", None, json!({"next_position":next_position,
                        "missing":missing.iter().map(|value|format!("{value:?}")).collect::<Vec<_>>()}))?;
                }
                return Ok(());
            };
            let before = self.public.replay.public_state();
            let sequence = before.records.len();
            let before_height = before.entries.len();
            let was_halted = matches!(before.tail, poc_viewer_gfr::Tail::Halt { .. });
            let old = before.entries.iter().map(|row| row.block.native_hash).collect::<Vec<_>>();
            let delivery = RecordDelivery::from_replay(&next, sequence)?;
            let prior = self.upstream.as_ref().and_then(|run| run.delivery.as_ref()).map(|_|before.clone());
            self.public.commit_resume_position(next, &delivery)?;
            if let Some(prior) = prior {
                let next = self.public.replay.public_state();
                if prior.branch != next.branch || prior.entries.len() != next.entries.len()
                    || was_halted != matches!(next.tail, poc_viewer_gfr::Tail::Halt { .. })
                {
                    self.resume_capability_source_changed()?;
                }
                let at = self.resume_delivery()?;
                let coverage = self.public.public_l1().finalized_tip().ok_or_else(||problem("uncovered G commit"))?.height;
                let outputs = self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut().expect("batch relay")
                    .commit(at, ResumeReader::GfrA, &prior, self.public.replay.public_state(), &delivery,
                        L1Position { block: coverage, tx: u64::MAX, log: u64::MAX })?;
                if self.live.is_some() {
                    let next = self.public.replay.public_state().clone();
                    let rec = self.resume_native_record(ResumeReader::GfrA, &delivery, prior.branch,&next)?;
                    if let Some(mut commit) = outputs.commit {
                        commit.replay_ref = rec.clone();
                        if let Some(sources) = self.live.as_mut().expect("live").boundary.as_mut()
                            .and_then(|boundary| boundary.batch_sources.as_mut()) {
                            sources.record_g(&prior, &next, &commit)?;
                        }
                        self.resume_applied_control(&commit, &delivery)?;
                    }
                }
                self.resume_batch_outputs(outputs.outputs)?;
            }
            self.record_committed_replay(before_height, old, vec![(sequence as u64, delivery)], None)?;
            let state = self.public.replay.public_state();
            if !was_halted && matches!(state.tail, poc_viewer_gfr::Tail::Halt { .. }) {
                self.log("ResumePublicHalt", None, json!({"height":state.entries.len(),"position":state.pc}))?;
            }
            let freeze_height = self.upstream.as_ref().and_then(|run| match run.input.scenario.end.freeze {
                super::resume_suite::config::Freeze::FirstGCovering { height } => Some(height),
                _ => None,
            });
            if self.live.as_ref().is_some_and(|live| live.frozen.is_none())
                && freeze_height.is_some_and(|height| self.public.replay.public_state().entries.len() as u64 >= height) {
                self.resume_freeze_prefix()?;
            }
        }
    }

    async fn run_inner(&mut self) -> M1Result<()> {
        self.spawn().await?;
        if self.upstream.is_some() {
            self.resume_upstream_start()?;
        } else if let Some(suite) = &self.suite {
            let fault_input = suite.fault_input.clone();
            let slot_us = self.public.inputs.config.l1_block_us;
            let end = suite.end.condition.hard_end_us;
            let finality_us = suite.clocks.l1_finality_us;
            for input in fault_input {
                self.schedule(input.batch.tick_us, Event::SuiteFault(input))?;
            }
            self.schedule(0, Event::SuiteDeliverL1(0))?;
            self.schedule(0, Event::SuiteSlowL1(Some(0)))?;
            self.suite_schedule_delivery_l1(0)?;
            self.schedule(100_000,Event::SuiteBatchPrepare)?;
            self.schedule(10 * SECOND, Event::Heartbeat)?;
            self.schedule(0, Event::SuiteProbeRound(0))?;
            self.schedule(100_000, Event::SuiteGovernancePoll)?;
            for signer in 0..3 { self.schedule(1_000, Event::SuiteSignerClock(signer))?; }
            for slot in 1..=end / slot_us {
                self.schedule(slot * slot_us, Event::SuiteMine(slot))?;
                self.schedule(slot * slot_us + finality_us, Event::SuiteFinalize(slot))?;
            }
        } else if self.force {
            self.schedule_l1()?;
        }
        fs::create_dir(self.root.join("results"))?;
        if let Some(mode)=self.m5 {
            self.journal("Observing",json!({"scenario":mode.name()}))?;
            self.schedule(10*SECOND,Event::Heartbeat)?;
            self.schedule(10*SECOND+gov::POLL,Event::GovernancePoll)?;
            self.schedule(11_500_000,Event::M4Batch(1))?;
            self.schedule(mode.stall(),Event::M5Stall)?;
            self.schedule(mode.recovery(),Event::M5Recover)?;
            if mode.recovery()>24*SECOND {
                self.schedule(24_100_000,Event::M5CoverageProbe)?;
            }
            if let Some(cutoff)=mode.contrast() {
                self.schedule(cutoff,Event::ContrastCutoff)?;
            }
            if mode != m5::Mode::Short {
                for node in 0..5 {
                    let offset= [-1000i64,-500,0,500,1000][node as usize];
                    self.schedule(u64::try_from(21_000_000-offset)?,Event::Grant(node,
                        input::Kind::RequestSample(p::Empty{})))?;
                }
            }
        } else if self.resume {
            self.schedule(10*SECOND, Event::Heartbeat)?;
            self.schedule(11_500_000,Event::M4Batch(1))?;
            self.schedule(15_750_000,Event::M4Batch(2))?;
            self.schedule(17*SECOND,Event::M4Resume)?;
        }
        if let Some(scenario) = self.scenario {
            self.journal("Observing", json!({"scenario":scenario.name()}))?;
            self.schedule(10 * SECOND, Event::Heartbeat)?;
            self.schedule(10 * SECOND + gov::POLL, Event::GovernancePoll)?;
            if scenario != Scenario::Healthy {
                self.schedule(gov::OUTAGE, Event::OfflineRegion)?;
            }
            if matches!(scenario, Scenario::OrderingStopped | Scenario::WatermarkFrozen) {
                self.schedule(16 * SECOND, Event::ContrastCutoff)?;
            }
        }
        let mut cutoff_scheduled = false;
        loop {
            let next=self.events.first_key_value().map(|(&key,_)|key);
            let height = self.public.replay.public_state().entries.len();
            let needs_recovery = self.resume_requires_next_regular();
            if needs_recovery && !cutoff_scheduled && next.is_none_or(|key| key.tick > self.now.tick) {
                self.resume_observe_recovery_endpoint()?;
            }
            let endpoint = self.live.as_ref().and_then(|live|live.completed_recovery.as_ref())
                .filter(|endpoint| endpoint.branch == self.public.replay.public_state().branch)
                .map(|endpoint|endpoint.tick_us)
                .filter(|_| needs_recovery);
            if let Some(run) = self.upstream.as_mut() {
                let cutoff = endpoint.unwrap_or(run.cutoff);
                if next.is_none_or(|key| key.tick > cutoff) {
                    if !cutoff_scheduled {
                        if needs_recovery {
                            self.resume_stop = Some(if endpoint.is_some() { ResumeStop::RecoveryEndpoint } else { ResumeStop::HardLimit });
                        }
                        run.stopped = true;
                        if self.now.tick < cutoff {
                            self.now = Key { tick: cutoff, wave: 0, tie: [0; 32], id: 0 };
                        }
                        let active = self.workers.iter().filter(|worker| worker.launched && !worker.terminal)
                            .map(|worker| u32::from(worker.pid.get())).collect::<Vec<_>>();
                        for node in active { self.schedule(cutoff, Event::CutoffRetire(node))?; }
                        cutoff_scheduled = true;
                        continue;
                    }
                    break;
                }
            } else if self.suite.is_some() {
                if cutoff_scheduled {
                    if !self.events.first_key_value().is_some_and(|(key,event)| key.tick==self.now.tick && matches!(event,Event::CutoffRetire(_))) {break;}
                } else if let Some(stop)=self.suite_end_boundary(next.map(|key|key.tick))? {
                    self.suite.as_mut().expect("Force mode").end.stopped=Some(stop);
                    if self.now.tick<stop.tick_us {
                        self.now=Key{tick:stop.tick_us,wave:0,tie:[0;32],id:0};
                    }
                    let active = self.workers.iter().filter(|worker| worker.launched && !worker.terminal)
                        .map(|worker| u32::from(worker.pid.get())).collect::<Vec<_>>();
                    for node in active { self.schedule(stop.tick_us,Event::CutoffRetire(node))?; }
                    cutoff_scheduled=true;
                    continue;
                }
            }
            let Some(next)=next else {break};
            if self.upstream.is_none() && self.suite.is_none() && self.reached_cutoff() && next.tick > self.now.tick {
                if cutoff_scheduled {
                    break;
                }
                let active: Vec<_> = self
                    .workers
                    .iter()
                    .filter(|worker| !worker.terminal && !worker.offline && ((self.scenario.is_none() && self.m5.is_none()) || worker.config.is_some()))
                    .map(|worker| u32::from(worker.pid.get()))
                    .collect();
                check(self.scenario.is_some() || self.m5.is_some() || active.len() == 5, "unexpected live committee at M1 cutoff")?;
                if active.is_empty() {
                    break;
                }
                for node in active {
                    self.schedule(self.now.tick, Event::CutoffRetire(node))?;
                }
                cutoff_scheduled = true;
                continue;
            }
            let (key, event) = self.events.pop_first().expect("peeked M1 next event");
            if self.upstream.is_none() && self.suite.is_none() && key.tick > if self.scenario.is_some() || self.resume { 60 * SECOND } else { CUT_US } {
                return Err(problem(format!("M1 virtual cutoff at G height {height}")));
            }
            self.now = key;
            for worker in &mut self.workers {
                if !worker.offline && let Some(status) = worker.child.try_wait()? {
                    return Err(problem(format!(
                        "unplanned PID {} exit at virtual {}: {status}",
                        worker.os_pid, self.now.tick
                    )));
                }
            }
            match event {
                Event::ResumeUpstream(input) => {
                    if matches!(input, UpstreamInput::Poll) { self.upstream_polls.remove(&self.now.tick); }
                    self.resume_upstream_step(input)?;
                }
                Event::ResumeFault(batch, hit) => self.resume_upstream_fault(batch, hit)?,
                Event::ResumeFaultEffects(outputs, l1_changed, drain_reopened) => {
                    self.resume_batch_outputs(outputs)?;
                    if l1_changed { self.resume_drain_mines()?; }
                    if drain_reopened { self.resume_poll_batch(true)?; }
                }
                Event::ResumeReleaseSigner(reader) => self.resume_release_signer_inputs(reader)?,
                Event::ResumeDirectedOrdering(change) => self.resume_directed_ordering(change)?,
                Event::ResumeX02Batcher(step) => self.resume_x02_batcher_step(step)?,
                Event::ResumeDirectedReconcile => {
                    let original = self.live.as_ref().and_then(|live|live.boundary.as_ref())
                        .and_then(|boundary|boundary.reconcile_intent.clone())
                        .ok_or_else(|| problem("directed reconciliation lacks its original release"))?;
                    if let Some((at,receipt)) = self.resume_reconcile_driver_with_cause(&original,true)? {
                        let outputs = self.live.as_mut().expect("live").governance.enqueue_receipt(
                            at,receipt,&self.upstream.as_ref().expect("RESUME").l1)?;
                        self.resume_governance_outputs(outputs)?;
                    }
                }
                Event::ResumeOrder(row, reference) => {
                    let mut at = self.resume_delivery()?;
                    at.produced_tick_us = row.finalized_at_us.0;
                    self.public.deliver_resume_ordering(row, self.now.tick)?;
                    self.capture_resume_event(at, "espresso", "gfr_a", "espresso_delivery", reference, None, None)?;
                    self.replay_upstream_prefix()?;
                }
                Event::ResumeMine(slot) => self.resume_offer_mine(slot)?,
                Event::ResumeFinalize(slot) => self.resume_offer_finality(slot)?,
                Event::ResumeDrainFinality(tick) => {
                    if self.resume_l1_gates.retry_tick == Some(tick) {
                        self.resume_l1_gates.retry_tick = None;
                        self.resume_drain_finality()?;
                    }
                }
                Event::ResumeL1(source) => self.resume_upstream_l1(source)?,
                Event::ResumeBatcherL1(source) => self.resume_batch_l1(None, source)?,
                Event::ResumeDerivationL1(reader, source) => self.resume_batch_l1(Some(reader), source)?,
                Event::ResumeCertifierOrder(row) => {
                    self.upstream.as_mut().expect("RESUME runtime").delivery.as_mut()
                        .expect("batch relay").certifier_gfr.receive_espresso(row, self.now.tick)?;
                    self.resume_certifier_replay()?;
                }
                Event::ResumeDa(request) => self.resume_da(request)?,
                Event::ResumeSecondaryL1(source) => self.resume_gfr_b_l1(source)?,
                Event::ResumeReleaseReader(tick) => self.resume_release_gfr_b(tick)?,
                Event::ResumeReleaseDep(original) => {
                    let at = ResumeDelivery {delivered_tick_us:self.now.tick,causal_wave:self.now.wave,..original.origin};
                    self.resume_route_t14_dep(original, at, true)?;
                }
                Event::ResumeReleaseDa(original) => {
                    let at = ResumeDelivery {delivered_tick_us:self.now.tick,causal_wave:self.now.wave,..original.origin};
                    self.resume_route_da(original,at,true)?;
                }
                Event::ResumeFreeze => {
                    if self.events.first_key_value().is_some_and(|(key, _)| key.tick == self.now.tick) {
                        self.schedule(self.now.tick, Event::ResumeFreeze)?;
                    } else {
                        self.resume_freeze_prefix()?;
                    }
                }
                Event::ResumeReopenGfrB => self.resume_reopen_gfr_b()?,
                Event::ResumeRedeliverGfrBCut => self.resume_redeliver_gfr_b_cut()?,
                Event::ResumeReopenDB => self.resume_reopen_d_b()?,
                Event::ResumeContinueDB => self.resume_continue_d_b()?,
                Event::ResumeRedeliverDB => self.resume_redeliver_d_b()?,
                Event::ResumeReaderOrdering(reader, row, reference) => self.resume_reader_ordering(reader, row, reference)?,
                Event::ResumeSignerInput(reader, produced, input) => self.resume_signer_input(reader, produced, input)?,
                Event::ResumeSignerClock(round) => self.resume_signer_clock(round)?,
                Event::ResumeProbeRound(round) => self.resume_probe_round(round)?,
                Event::ResumeProbeReply(request) => self.resume_probe_reply(request)?,
                Event::ResumeProbeClose(round, region) => self.resume_probe_close(round, region)?,
                Event::ResumeGovPoll => self.resume_governance_poll()?,
                Event::ResumeHistoricalCut(pending) => self.resume_deliver_cut(pending)?,
                Event::ResumeCapability(reader,produced,sample) => self.resume_deliver_capability(reader,produced,sample)?,
                Event::ResumeAnchorWork(reader,region,branch,pid,request) =>
                    self.resume_anchor_work(reader,region,branch,pid,request)?,
                Event::ResumeAnchorCommit(reader,region,branch,request,work,raw) =>
                    self.resume_anchor_commit(reader,region,branch,request,work,raw)?,
                Event::ResumeBatchPoll => {
                    self.resume_poll_batch(false)?;
                    let period = self.upstream.as_ref().expect("RESUME runtime").clock.governance_poll_us;
                    self.schedule(self.now.tick + period, Event::ResumeBatchPoll)?;
                }
                Event::ResumeDrainBatchWork => self.resume_poll_batch(true)?,
                Event::Actions(node) => self.manager_actions(node).await?,
                Event::ApplyRecords(node, records) => self.apply_manager_records(node, &records)?,
                Event::Grant(node, kind) => {
                    if self.workers[node as usize].offline || !self.resume_worker_participates(node) { continue; }
                    if self.workers[node as usize].terminal
                        && !self.multi_cid()
                        && matches!(kind, input::Kind::RequestSample(_) | input::Kind::Sample(_))
                    {
                        continue;
                    }
                    if self.multi_cid() && let input::Kind::WorkCompleted(work) = &kind {
                        let worker = &self.workers[node as usize];
                        if worker.terminal || worker.config.as_ref().is_none_or(|cfg| work.cid != cfg.cid)
                            || (work.kind == p::WorkKind::Propose as i32 && self.suite.as_ref().is_some_and(|suite| !suite.faults.produce(worker.pid.region()))) {
                            self.log("WorkWithheld",Some(node),json!({"work":work}))?;
                            continue;
                        }
                    }
                    self.grant(node, kind).await?;
                }
                Event::Clock(node, request_id) => {
                    if self.workers[node as usize].offline || (!self.multi_cid() && self.workers[node as usize].terminal) {
                        continue;
                    }
                    let cfg = self.cfg(node)?;
                    let member = node % 5;
                    let profile = cfg.profile(member);
                    let worker = &mut self.workers[node as usize];
                    worker.sample_seq += 1;
                    let sample = p::ClockSample {
                        run_id: cfg.run_id.to_vec(),
                        worker_id: node,
                        incarnation: 1,
                        clock_domain: profile.clock_domain().to_vec(),
                        rate_profile: Profile::rate_profile().to_vec(),
                        request_id,
                        sequence: worker.sample_seq,
                        as_of_tick_us: self.now.tick,
                        node_time_at_as_of_us: i64::try_from(self.now.tick)? + profile.epsilon_us,
                        uncertainty_us: profile.epsilon_us.unsigned_abs(),
                        lease_end_tick_us: self.now.tick + self.suite.as_ref().map_or(LEASE_US, |suite| suite.clocks.replica_lease_us),
                    };
                    self.log("ClockServiceSample", Some(node), json!(sample))?;
                    self.schedule(
                        self.now.tick + self.suite.as_ref().map_or_else(|| self.m5.map_or(CLOCK_TRANSIT_US,m5::Mode::transit), |suite| suite.clocks.rpc_one_way_us),
                        Event::Grant(node, input::Kind::Sample(sample)),
                    )?;
                }
                Event::Timer(node, timer) => {
                    if self.timers.get(&(node, timer.id)) == Some(&timer)
                        && !self.workers[node as usize].terminal
                        && !self.workers[node as usize].offline
                        && self.resume_worker_participates(node)
                    {
                        self.timers.remove(&(node, timer.id));
                        self.grant(node, input::Kind::TimerFired(timer)).await?;
                    }
                }
                Event::Deliver(route, frame) => {
                    self.deliver_route(route, frame).await?;
                }
                Event::Publish(node, action, result) => {
                    if let Some(suite) = &self.suite && (!suite.faults.publish(self.workers[node as usize].pid.region())
                        || !suite.faults.service(Service::Ordering)) {
                        let retry = self.now.tick + suite.clocks.governance_poll_us;
                        self.log("PublicationWithheld",Some(node),json!({"key":result.key(),"action":action_id(action)}))?;
                        self.schedule(retry, Event::Publish(node, action, result))?;
                        continue;
                    }
                    if self.m5.is_some_and(|mode| self.now.tick < mode.recovery()
                        && self.now.tick + FINALIZE_US >= mode.stall()) {
                        self.log("LatePublicationHeld",Some(node),json!({"height":result.result().block.metadata.height,
                            "cid":result.key().cid,"physical_id":result.key().block_hash,"action":action_id(action)}))?;
                        check(self.m5_held.replace((node,action,result)).is_none(),"duplicate M5 publication hold")?;
                        continue;
                    }
                    if (self.m5.is_some() || self.resume_probe) && !matches!(&self.public.replay.public_state().tail,
                        poc_viewer_gfr::Tail::Next(d) if d.cid==result.key().cid)
                    {
                        self.log("LatePublicationExcluded",Some(node),json!({"height":result.result().block.metadata.height,
                            "cid":result.key().cid,"physical_id":result.key().block_hash,"action":action_id(action),
                            "reason":"responsibility_closed_before_dispatch"}))?;
                        self.publication_pending=false;
                        continue;
                    }
                    if (self.scenario.is_some() || self.resume || self.suite.is_some()) && !self.public.espresso_idle() {
                        self.schedule(self.now.tick + FINALIZE_US, Event::Publish(node, action, result))?;
                        continue;
                    }
                    if self.force && self.suite.is_none() && self.scenario.is_none() && !self.resume && self.now.tick == l1::ACT_US && self.wall_pause_ms != 0 {
                        tokio::time::sleep(Duration::from_millis(self.wall_pause_ms)).await;
                    }
                    let staged = self.public.propose(result, self.now.tick)?;
                    let key = staged.result.key();
                    let hash = Hash32::new(id32(&staged.dispatch_ref)?);
                    self.log("PublisherDispatched", Some(node), json!({
                        "action":action_id(action), "q":staged.q, "height":staged.result.result().block.metadata.height,
                        "cid":key.cid, "physical_id":key.block_hash, "dispatch_ref":hash,
                        "attempt": staged.submission.stable_id.attempt_number, "messages":staged.submission.exact_payload.len(),
                    }))?;
                    self.manager_receipt(node, action, hash, ReceiptOutcome::Published { key })?;
                    self.schedule(self.now.tick + FINALIZE_US, Event::Finalize(staged))?;
                }
                Event::Finalize(staged) => {
                    let result = staged.result.clone();
                    let detail = self.public.finalize(staged, self.now.tick)?;
                    self.log("PublisherRecorded", None, detail)?;
                    self.replay(Some(&result))?;
                    if self.suite.is_some() { self.suite_ordering(self.public.finalized_row(self.public.next_q - 1)?)?; }
                    if self.scenario.is_some() || self.m5.is_some() {
                        let block = self.public.finalized_row(self.public.next_q - 1)?;
                        self.advertise_espresso(block)?;
                        if self.governance_applied && selected_branch(&result) > 0 {
                            self.journal("RecoveryObserved", json!({"height":result.result().block.metadata.height,"cid":result.key().cid}))?;
                        }
                    }
                    if self.force && self.suite.is_none() && self.scenario.is_none() && !self.resume && selected_branch(&result) == 0
                        && result.result().block.metadata.height == 11
                    {
                        check(self.public.replay.public_state().branch == 1
                            && self.public.replay.public_state().entries.len() == 10,
                            "same-key old Final changed G or won priority over Force")?;
                        self.log("LatePublicationExcluded", None, json!({
                            "q": self.public.next_q - 1, "height": 11,
                            "cid": result.key().cid, "physical_id": result.key().block_hash,
                            "head_height": 10, "branch": 1,
                        }))?;
                    }
                    self.publication_pending = false;
                }
                Event::SuiteFault(batch) => {
                    let id = batch.batch.batch_id;
                    let restores_slow_l1 = batch.batch.operations.iter().any(|op| matches!(op,
                        FaultOperation::ReaderMaterial{reader,stream:ReaderStream::L1Control,available:true,..}
                            if reader==g1::SLOW_PUBLIC_READER)
                        || matches!(op,FaultOperation::Service{service:Service::L1Reader,available:true}));
                    let seq = self.suite.as_mut().expect("Force mode").commit_fault(&self.root, batch, self.now.tick)?;
                    self.log("FaultBatchCommitted", None, json!({"batch_id":id,"receipt_seq":seq}))?;
                    if restores_slow_l1 {
                        self.schedule(self.now.tick,Event::SuiteSlowL1(None))?;
                    }
                }
                Event::SuiteMine(slot) => {
                    let host = &mut self.suite.as_mut().expect("Force mode").l1;
                    let tick = host.apply(l1_adapter::Action::Tick { reference_us: self.now.tick })?;
                    l1::ready(&tick)?;
                    let deployment = slot == host.config.genesis_origin;
                    if deployment { host.deploy(slot)?; }
                    let mined = host.apply(l1_adapter::Action::Mine { slot })?;
                    let block = &l1::ready(&mined)?["included_block"];
                    if deployment {
                        host.verify_deployment(block)?;
                        self.log("AuthorityDeployed",None,json!({"height":slot,"receipts":block["receipts"],"events":block["events"]}))?;
                    }
                    let suite=self.suite.as_mut().expect("Force mode");
                    suite.included.insert(slot,block.clone());
                    let release=suite.governance.receipt(block,false,self.now.tick,&mut suite.evidence)?;
                    let delivery=suite.delivery_inputs.leaf.as_ref().map(|leaf|leaf.observe_inclusion(&mined,self.now.tick,self.now.tick,&mut suite.delivery_inputs.next_event_id)).transpose()?.flatten();
                    self.suite_release(release)?;
                    if let Some(delivery)=delivery { self.suite_record_delivery_event(&delivery)?; }
                    self.log("L1Included", None, json!({"height":slot,"block":block}))?;
                }
                Event::SuiteFinalize(slot) => {
                    let host = &mut self.suite.as_mut().expect("Force mode").l1;
                    let tick = host.apply(l1_adapter::Action::Tick { reference_us: self.now.tick })?;
                    l1::ready(&tick)?;
                    let finalized = host.apply(l1_adapter::Action::Finalize { through_height: slot })?;
                    l1::ready(&finalized)?;
                    let suite=self.suite.as_mut().expect("Force mode");
                    let block=suite.included.get(&slot).ok_or_else(||problem("finalized Force block missing"))?;
                    let release=suite.governance.receipt(block,true,self.now.tick,&mut suite.evidence)?;
                    let delivery=suite.delivery_inputs.leaf.as_ref().map(|leaf|leaf.observe_finality(&finalized,&mut suite.delivery_inputs.next_event_id)).transpose()?.flatten();
                    self.suite_release(release)?;
                    if let Some(delivery)=delivery { self.suite_record_delivery_event(&delivery)?; }
                    self.suite_advertise_l1(slot)?;
                    self.log("L1Finalized", None, json!({"height":slot}))?;
                    self.schedule(self.now.tick, Event::SuiteDeliverL1(slot))?;
                    self.suite_schedule_delivery_l1(slot)?;
                    let delay=self.suite.as_ref().expect("Force mode").clocks.public_reader_delivery_us[1];
                    self.schedule(self.now.tick+delay,Event::SuiteSlowL1(Some(slot)))?;
                }
                Event::SuiteDeliverL1(height) => {
                    let covered = self.public.public_l1().finalized_tip().map(|tip| tip.height);
                    let next = covered.map_or(0, |height| height + 1);
                    for block in next..=height {
                        let suite = self.suite.as_mut().expect("Force mode");
                        if !suite.faults.service(Service::L1Reader)
                            || !suite.faults.reader("public-a", ReaderStream::L1Control, &format!("b{block}")) { break; }
                        let row = suite.l1.deliver("public-a", block)?;
                        self.public.deliver_anvil(row.verified_block())?;
                        if block == 0 { suite.included.insert(0,row.verified_block().clone()); }
                        self.log("L1ReaderVisible", None, json!({"reader":"public-a","height":block}))?;
                    }
                    if height==0 { self.suite_advertise_l1(0)?; }
                    self.replay(None)?;
                }
                Event::SuiteSlowL1(announced) => self.suite_slow_l1(announced)?,
                Event::SuiteSlowOrdering(block) => self.suite_slow_ordering(block)?,
                Event::SuiteProbeRound(round) => {
                    let suite = self.suite.as_mut().expect("Force mode");
                    let period = suite.clocks.probe_round_us;
                    let response = suite.clocks.probe_response_us;
                    let close = suite.clocks.probe_close_us;
                    let requests = suite.probe_round(round)?;
                    for request in requests { self.schedule(self.now.tick + response / 2, Event::SuiteProbeReply(request))?; }
                    for region in 0..3 { self.schedule(self.now.tick + close, Event::SuiteProbeClose(round, RegionId::new(region)?))?; }
                    self.schedule(self.now.tick + period, Event::SuiteProbeRound(round + 1))?;
                }
                Event::SuiteProbeReply(request) => {
                    let suite = self.suite.as_mut().expect("Force mode");
                    let delay = suite.clocks.probe_response_us - suite.clocks.probe_response_us / 2;
                    if let Some(ack) = suite.answer_probe(request, self.now.tick)? {
                        self.schedule(self.now.tick + delay, Event::SuiteProbeReceive(ack))?;
                    }
                }
                Event::SuiteProbeReceive(ack) => self.suite.as_mut().expect("Force mode").receive_probe(ack, self.now.tick)?,
                Event::SuiteProbeClose(round, region) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    let delays=suite.clocks.signer_reader_delivery_us;
                    let (count,report) = suite.close_probe(&self.root, &self.public.inputs.registry, round, region, self.now.tick)?;
                    let report=count.map(|_| Arc::new(report));
                    for (signer, delay) in delays.into_iter().enumerate() {
                        self.schedule(self.now.tick+10_000+delay,Event::SuiteSignerProbe(signer as u8,round,region,self.now.tick,report.clone()))?;
                    }
                    self.log("ProbeReport", None, json!({"round":round,"region":region,"authenticated_replies":count}))?;
                }
                Event::SuiteSignerClock(signer) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    suite.governance.clock(signer,self.now.tick,suite.clocks.rpc_one_way_us,suite.clocks.replica_lease_us,&mut suite.evidence)?;
                    let delay=suite.clocks.replica_refresh_us;
                    self.schedule(self.now.tick+delay,Event::SuiteSignerClock(signer))?;
                }
                Event::SuiteSignerL1(signer,height) => {
                    let name=format!("signer-{signer}");
                    let suite=self.suite.as_mut().expect("Force mode");
                    for h in suite.governance.next_l1_height(signer)..=height {
                        if !suite.faults.service(Service::L1Reader)||!suite.faults.reader(&name,ReaderStream::L1Control,&format!("b{h}")){break;}
                        let row=suite.l1.deliver(&name,h)?;
                        suite.governance.l1(signer,self.now.tick,row.verified_block(),&self.public.inputs,&mut suite.evidence)?;
                    }
                    let released=suite.governance.observe(signer,self.now.tick,&self.public,&suite.l1,&mut suite.evidence)?;
                    self.suite_release(released)?;
                }
                Event::SuiteSignerOrdering(signer,row) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    let name=format!("signer-{signer}");
                    if suite.faults.reader(&name,ReaderStream::Espresso,&format!("q{}",row.proposal.q)) {
                        suite.governance.espresso(signer,self.now.tick,(*row).clone(),&mut suite.evidence)?;
                    }
                    let release=suite.governance.observe(signer,self.now.tick,&self.public,&suite.l1,&mut suite.evidence)?;
                    self.suite_release(release)?;
                }
                Event::SuiteSignerProbe(signer,round,region,produced,report) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    let release=if let Some(report)=report {
                        suite.governance.probe(signer,self.now.tick,produced,region,round,&report,&mut suite.evidence)?
                    } else {
                        suite.governance.probe_unavailable(signer,self.now.tick,produced,region,round,&mut suite.evidence)?
                    };
                    self.suite_release(release)?;
                }
                Event::SuiteSignerSign(signer,id) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    let release=suite.governance.sign_due(signer,id,self.now.tick,&mut suite.evidence)?;
                    self.suite_release(release)?;
                }
                Event::SuitePrepareTx(id) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    if !suite.l1.lane_available(L1Lane::Governance) {
                        suite.evidence.record(self.now.tick,"l1-driver","governance","GovernanceNonceWait",&json!({"request_id":id}),TraceOutcome::Wait)?;
                        let retry=self.now.tick+suite.clocks.governance_poll_us;
                        self.schedule(retry,Event::SuitePrepareTx(id))?;
                        continue;
                    }
                    let release=suite.governance.prepare_due(id,suite.l1.next_nonce,self.now.tick,&mut suite.evidence)?;
                    self.suite_release(release)?;
                }
                Event::SuiteGovernancePoll => {
                    for which in 0..3 {
                        let suite=self.suite.as_mut().expect("Force mode");
                        let release=suite.governance.observe(which,self.now.tick,&self.public,&suite.l1,&mut suite.evidence)?;
                        self.suite_release(release)?;
                    }
                    let suite=self.suite.as_mut().expect("Force mode");
                    let release=suite.governance.poll(self.now.tick,&mut suite.evidence)?;
                    let period=suite.clocks.governance_poll_us;
                    self.suite_release(release)?;
                    self.schedule(self.now.tick+period,Event::SuiteGovernancePoll)?;
                }
                Event::SuiteDeliveryL1(role,height) => self.suite_deliver_l1_role(role,height)?,
                Event::SuiteDeliveryOrdering(role,row) => self.suite_deliver_ordering_role(role,row)?,
                Event::SuiteDeliveryCapture(role) => self.suite_capture_delivery_source(role)?,
                Event::SuiteTryDa(role) => self.suite_try_da(role)?,
                Event::SuiteBatchPrepare => self.suite_prepare_batch()?,
                Event::SuiteSignerDerived(signer,event) => {
                    let suite=self.suite.as_mut().expect("Force mode");
                    suite.governance.receive_derived(signer,&event,self.now.tick,&mut suite.evidence)?;
                }
                Event::L1(event) => self.run_l1(event)?,
                Event::M4Batch(height)=>self.m4_batch(height)?,
                Event::M4Resume=>self.m4_resume().await? ,
                Event::M5Stall => {
                    let tip=self.public.espresso_tip().ok_or_else(||problem("M5 no Espresso tip at fault"))?;
                    self.log("OrderingFault",None,json!({"scenario":self.m5.map(m5::Mode::name),
                        "q":tip.0,"theta_us":tip.1.0}))?;
                }
                Event::M5Recover => {
                    self.log("OrderingRecovered",None,json!({"scenario":self.m5.map(m5::Mode::name)}))?;
                    if let Some((node,action,result))=self.m5_held.take() {
                        self.schedule(self.now.tick+100_000,Event::Publish(node,action,result))?;
                    }
                }
                Event::M5CoverageProbe => {
                    let through=ReplayPosition { key_us:24*SECOND, kind:ReplayKind::Expire,
                        index:ReplayIndex::Height(2) };
                    let result=self.public.coverage_probe(&through)?;
                    check(matches!(result.status,poc_viewer_gfr::ReplayStatus::Wait{..})
                        && result.state.public_state().pc==self.public.replay.public_state().pc,
                        "M5 uncovered Expire did not WAIT at original replay position")?;
                    self.log("GfrCoverageWait",None,json!({"through":through,"status":format!("{:?}",result.status),
                        "pc":result.state.public_state().pc}))?;
                }
                Event::M5Release=>self.broadcast_governance(false)?,

                Event::OfflineRegion => self.offline_region().await?,
                Event::Heartbeat => self.heartbeat()?,
                Event::FinalizeHeartbeat(q) => {
                    let row = self.public.finalize_heartbeat(q, self.now.tick)?;
                    self.log("EspressoHeartbeat", None, json!({"q": q, "theta_us": row.proposal.theta_us.0,
                        "message_count": row.proposal.messages.len()}))?;
                    if self.m5.is_some() {
                        self.log("OrderingWatermark",None,json!({"q":q,"theta_us":row.proposal.theta_us.0,
                            "live_at_proposal":row.proposal.live_at_proposal}))?;
                    }
                    self.replay(None)?;
                    if self.suite.is_some() { self.suite_ordering(row.clone())?; }
                    self.advertise_espresso(row)?;
                }
                Event::GovernancePoll => {
                    self.schedule(self.now.tick + self.m5.map_or(CLOCK_TRANSIT_US,m5::Mode::transit), Event::GovernanceClock(self.now.tick))?;
                    self.schedule(self.now.tick + gov::POLL, Event::GovernancePoll)?;
                }
                Event::GovernanceClock(sample_us) => {
                    for signer in &mut self.governors {
                        signer.sample_clock(sample_us, self.now.tick);
                    }
                    if self.m5.is_some() {self.m5_poll(false)?;}
                    self.schedule(self.now.tick, Event::GovernanceEvaluate)?;
                }
                Event::GovernanceEvaluate => if self.m5.is_some() {self.m5_poll(true)?;} else {self.poll_governance()?;},
                Event::GovernanceL1(signer, block) => {
                    let header = self.governors[signer].l1.receive(&block, &self.public.inputs)?;
                    self.log("GovernanceL1Available", None, json!({"signer":signer,"height":header.height,"hash":header.hash}))?;
                }
                Event::GovernanceEspresso(signer, row) => {
                    checked(self.governors[signer].espresso.receive_block(SOURCE, (*row).clone(), TickUs(self.now.tick)))?;
                    self.log("GovernanceEspressoAvailable", None,
                        json!({"signer":signer,"q":row.proposal.q,"theta_us":row.proposal.theta_us.0}))?;
                    if self.m5.is_some() {self.m5_poll(false)?;}
                }
                Event::GovernanceSign(signer, request) => self.sign_governance(signer, request)?,
                Event::GovernanceSubmit(request) => self.submit_governance(request).await?,
                Event::GovernanceResolve => self.broadcast_governance(true)?,
                Event::ContrastCutoff => self.contrast_complete = true,
                Event::CloseProbe(node, work) => {
                    check(self.workers[node as usize].terminal, "Force probe before Close")?;
                    let ack = self.grant(node, input::Kind::WorkCompleted(work.clone())).await?;
                    let app: Value = serde_json::from_slice(&ack.application_events_json)?;
                    let discarded = app["work"].as_array().is_some_and(|items| items.iter().any(|item|
                        item["event"] == "work_discarded"
                            && item["reason"] == "unknown_or_retired_work"
                            && item["work"]["operation_id"] == json!(work.operation_id)
                    ));
                    check(discarded && ack.effects.iter().all(|effect| !matches!(
                        effect.kind, Some(effect::Kind::Sign(_) | effect::Kind::Send(_)))),
                        "old Force instance executed post-terminal work or emitted a new output")?;
                    self.log("CloseProbe", Some(node), json!({
                        "cid": Cid::new(Hash32::new(id32(&work.cid)?)),
                        "operation_id": work.operation_id, "discarded": true,
                        "reason": "unknown_or_retired_work", "ack": ack.durable_step_hash,
                        "logical_step_id": ack.logical_step_id,
                    }))?;
                }
                Event::CutoffRetire(node) => {
                    let cfg = self.cfg(node)?;
                    let cid = Cid::new(Hash32::new(cfg.cid));
                    // Retire process-local actors under a committed grant after the observation
                    // cut. The already accepted GFR position and Manager duty do not change.
                    self.workers[node as usize].terminal = true;
                    let ack = self
                        .grant(
                            node,
                            input::Kind::Close(p::Cid {
                                cid: cfg.cid.to_vec(),
                            }),
                        )
                        .await?;
                    require_lifecycle(&ack, cid, "terminated")?;
                    self.log(
                        "CutoffRetire",
                        Some(node),
                        json!({
                            "cid": cid, "ack": ack.durable_step_hash,
                            "logical_step_id": ack.logical_step_id, "height": height,
                        }),
                    )?;
                }
            }
        }
        if let Some(run) = &self.upstream {
            return check(run.stopped, "RESUME upstream probe missed its endpoint");
        }
        if let Some(suite)=&self.suite { return check(suite.end.stopped.is_some(),"Force run ended without an observed stop boundary"); }
        if self.m5.is_some() {return check(self.reached_cutoff(),"M5 acceptance cutoff not reached");}
        if self.resume {return check(self.reached_cutoff() && self.conflict_seen,"M4 cutoff failed");}
        if self.scenario.is_some() {
            return check(self.reached_cutoff(), "M3 acceptance cutoff not reached");
        }
        check(
            self.public.replay.public_state().entries.len() == self.stop_height()
                && self.history.len() == if self.force { 1 } else { 2 }
                && self
                    .workers
                    .iter()
                    .all(|worker| worker.config.is_some() && worker.terminal),
            "incomplete healthy smoke",
        )
    }

    fn stop_height(&self) -> usize {
        if self.resume_probe { 31 } else if self.force && !self.resume { 16 } else { 21 }
    }

    fn schedule_l1(&mut self) -> M1Result<()> {
        self.schedule(0, Event::L1(l1::Event::Genesis))?;
        self.schedule(5 * SECOND, Event::L1(l1::Event::Deploy))?;
        if self.scenario.is_none() && !self.resume {
            self.schedule(l1::SUBMIT_US, Event::L1(l1::Event::Submit))?;
            self.schedule(13 * SECOND, Event::L1(l1::Event::Retry))?;
        }
        for height in 1..=if self.scenario.is_some() || self.resume { 30 } else { 13 } {
            let inclusion = height * l1::L1_SLOT_US;
            self.schedule(inclusion, Event::L1(l1::Event::Mine(height)))?;
            self.schedule(inclusion + l1::FINALITY_US, Event::L1(l1::Event::Finalize(height)))?;
        }
        Ok(())
    }

    fn resume_poll_batch(&mut self, drain_work: bool) -> M1Result<()> {
        let at = self.resume_delivery()?;
        let run = self.upstream.as_mut().expect("RESUME runtime");
        let relay = run.delivery.as_mut().expect("batch relay");
        let outputs = relay.poll(at, &mut run.l1)?;
        let reached = relay.live.batcher_boundary().cloned();
        if let Some(hit) = reached { self.resume_observe_x02_hit(hit)?; }
        let reconciled = drain_work && outputs.iter().any(|output| matches!(output,
            DownstreamOutput::Evidence(reference) if reference.path.starts_with("rs03/batch-terminal/")));
        self.resume_batch_outputs(outputs)?;
        if reconciled { self.schedule(self.now.tick, Event::ResumeDrainBatchWork)?; }
        Ok(())
    }

    fn resume_observe_old_batch_drain_release(
        &mut self, at: ResumeDelivery, release_ref: &ResumeFileRef, range: &SignedBatchRange,
    ) -> M1Result<()> {
        let armed = self.live.as_ref().and_then(|live| live.boundary.as_ref())
            .and_then(|boundary| boundary.old_batch_drain.as_ref())
            .is_some_and(|drain| drain.commitment.is_none());
        if !armed { return Ok(()); }
        let observed = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
            .live.observe_old_batch_drain_release(at, release_ref.clone())?;
        if let Some(reference) = observed {
            self.live.as_mut().expect("live").boundary.as_mut().expect("boundary")
                .old_batch_drain.as_mut().expect("armed old batch drain").commitment = Some(range.commitment);
            self.capture_resume_event(at, "anvil", "batcher", "old_batch_drain_released", reference, None, None)?;
        }
        Ok(())
    }

    fn resume_broadcast_batch(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        let hide_reply = self.resume_lost_reply_armed(L1Lane::Batch);
        let x02_waiting = self.resume_x02_waiting();
        let at = self.resume_delivery()?;
        let run = self.upstream.as_mut().expect("RESUME runtime");
        let first = !run.l1.was_queued(intent.tx_hash);
        let action = L1Enqueue {
            lane: intent.lane, action_id: intent.action_id, raw_tx_ref: intent.raw_tx_ref,
            tx_hash: intent.tx_hash, nonce: intent.nonce, request_or_job_ref: intent.request_or_job_ref,
            release_seq: at.event_id,
        };
        let range = if first && self.capture.is_some() {
            let root = self.root.parent().ok_or_else(|| problem("missing evidence root"))?;
            Some(SignedBatchRange::read(root, &action.raw_tx_ref, &action.request_or_job_ref, action.tx_hash, action.nonce)?)
        } else { None };
        let (receipt, released) = run.delivery.as_mut().expect("batch relay").transmit(at, &mut run.l1, &action, hide_reply)?;
        let original_submit = if first && x02_waiting {
            let (_,command,reply)=run.l1.original_submission(&action)?;
            Some((command.clone(),reply.clone()))
        } else { None };
        if let Some(range) = range {
            let root = self.root.parent().ok_or_else(|| problem("missing evidence root"))?;
            let driver = run.l1.submission_receipt(root, &action)?;
            let release_ref = self.resume_raw(&json!({
                "lane":action.lane, "action_id":action.action_id, "tx_hash":action.tx_hash,
                "nonce":action.nonce, "raw_tx_ref":action.raw_tx_ref, "request_or_job_ref":action.request_or_job_ref,
                "release_seq":at.event_id, "delivery":at, "driver":driver, "range":range,
            }))?;
            self.capture_resume_event(at, "batcher", "anvil", "batch_release", release_ref.clone(), None,
                Some(driver.command_reply_ref.clone()))?;
            if hide_reply { self.resume_record_lost_reply(at, &action, &release_ref, &driver)?; }
            self.resume_observe_old_batch_drain_release(at, &release_ref, &range)?;
            self.live.as_mut().expect("live").batch_releases.insert(action.tx_hash, ReleasedGovernanceTx {
                action, release_ref, command_id: driver.command_id, status: receipt.status,
                last_reconcile_tick: None, finalized_control: None, batch_range: Some(range),
            });
        }
        if let Some((command,reply))=original_submit {
            self.resume_observe_x02_driver(&command,&reply)?;
        }
        self.resume_capability_source_changed()?;
        self.resume_batch_outputs(released)
    }

    fn resume_offer_batch(&mut self, intent: super::resume_suite::api::TxIntent) -> M1Result<()> {
        if self.upstream.as_ref().expect("RESUME").l1.was_queued(intent.tx_hash) {
            if self.live.is_some() {
                let reconciled = self.resume_reconcile_driver(&intent)?;
                if let Some((at, receipt)) = reconciled {
                    let outputs = self.upstream.as_mut().expect("RESUME").delivery.as_mut().expect("batch relay")
                        .live.feedback(at, BatchFeedback::Enqueue(receipt))?;
                    self.resume_capability_source_changed()?;
                    self.resume_batch_outputs(outputs)?;
                }
                let pending_drain = self.live.as_ref().and_then(|live| live.boundary.as_ref())
                    .and_then(|boundary| boundary.old_batch_drain.as_ref())
                    .is_some_and(|drain| drain.commitment.is_none());
                if pending_drain && let Some(release) = self.live.as_ref().expect("live").batch_releases.get(&intent.tx_hash)
                    && let Some(range) = release.batch_range.clone() {
                    let reference = release.release_ref.clone();
                    let at = self.resume_delivery()?;
                    self.resume_observe_old_batch_drain_release(at, &reference, &range)?;
                }
                return Ok(());
            }
            return self.resume_broadcast_batch(intent);
        }
        let boundary = self.live.as_ref().and_then(|live| live.boundary.as_ref());
        if let Some(held) = boundary.and_then(|boundary| boundary.held_tx.as_ref()) {
            return check(held.matches(&intent), "batch changed the held original caller transaction");
        }
        if let Some(sources) = boundary.and_then(|boundary| boundary.batch_sources.as_ref()) {
            let root = self.root.parent().ok_or_else(|| problem("missing batch archive root"))?;
            let class = sources.classify(root, &intent)?;
            return self.resume_boundary_offer_tx(intent, class);
        }
        self.resume_broadcast_batch(intent)
    }

    fn run_l1(&mut self, event: l1::Event) -> M1Result<()> {
        let port = self.l1.as_mut().ok_or_else(|| problem("no L1 driver"))?;
        let detail = port.step(event.command(self.now.tick))?;
        if let l1::Event::Deliver(height, reader)=event
            && let Some(signer)=m5::SIGNER_READERS.iter().position(|name| *name==reader)
        {
            let h=self.governors[signer].l1.receive(&detail,&self.public.inputs)?;
            check(h.height==height,"wrong M5 signer L1 height")?;
            self.governors[signer].d=if detail["derivation"]["observation"].is_null() {None}
                else {Some(serde_json::from_value(detail["derivation"]["observation"].clone())?)};
            self.log("GovernanceL1Available",None,json!({"signer":signer,"reader":reader,
                "height":height,"hash":h.hash,"d":self.governors[signer].d}))?;
            self.m5_poll(false)?;
            return Ok(());
        }
        match event {
            l1::Event::Genesis => {
                if self.m5.is_some() {
                    self.advertised_l1=Some(0);
                    for (id,name) in m5::SIGNER_READERS.into_iter().enumerate() {
                        self.schedule(self.now.tick+id as u64*10_000,Event::L1(l1::Event::Deliver(0,name)))?;
                    }
                }
                if self.scenario.is_some() {
                    self.advertised_l1 = Some(0);
                    self.advertise_l1(0, detail.clone())?;
                }
                let header = self.public.deliver_anvil(&detail)?;
                self.reader_b.receive(&detail, &self.public.inputs)?;
                for reader in ["A", "B"] {
                    self.log("L1ReaderAvailable", None, json!({
                        "reader": reader, "height": 0, "hash": header.hash,
                    }))?;
                }
            }
            l1::Event::Deploy | l1::Event::Submit | l1::Event::Retry => {
                let transactions = detail.as_array().ok_or_else(|| problem("missing submitted transactions"))?;
                for transaction in transactions {
                    let mut log = transaction.clone();
                    log["head_height"] = json!(self.public.replay.public_state().entries.len());
                    if matches!(event, l1::Event::Submit) {
                        check(self.public.replay.public_state().branch == 0
                            && self.public.replay.public_state().entries.len() == 1,
                            "governance did not submit during healthy R0 production")?;
                        log["reason"] = json!("scheduled_healthy_force");
                    }
                    self.log("L1Submitted", None, log)?;
                }
            }
            l1::Event::Mine(height) => {
                let before_inbox=self.included_cursor;
                if self.resume && let Some(cursor)=detail["cursor_at_end"]["cursor"]["height"].as_u64() {
                    self.included_cursor=cursor;
                }
                self.log("L1Included", None, json!({"height": height, "timestamp_s":detail["timestamp"],"hash":detail["hash"]}))?;
                if let Some(hash) = self.submitted_control.as_deref()
                    && let Some(receipt) = detail["receipts"].as_array().and_then(|rows|
                        rows.iter().find(|row| row["transactionHash"] == hash))
                {
                    if receipt["status"] == "0x1" {
                        self.journal("Included", json!({"height":height,"receipt":receipt}))?;
                        if let Some(plan)=self.m5_solution {
                            let t=self.now.tick;
                            let inside=plan.accepts_inclusion(t);
                            let g=self.public.replay.public_state().entries.len() as u64;
                            let d=self.derived_head.as_ref().map(|d|d.state.metadata.height)
                                .ok_or_else(||problem("M5 requires an observed D at inclusion"))?;
                            if inside {
                                check(g<=plan.g_max && d<=plan.d_max && before_inbox<=plan.inbox_max,
                                    "M5 violated its stated head growth bounds")?;
                            }
                            self.log("ResumeTiming",None,json!({"height":height,
                                "t_l_min_us":plan.t_l_min_us,"t_l_max_us":plan.t_l_max_us,
                                "actual_inclusion_us":t,"act_us":t+10*SECOND,"inside_interval":inside,
                                "transaction_hash":receipt["transactionHash"],"solution":plan,
                                "g_before":g,"d_verified_before":d,"inbox_before":before_inbox}))?;
                        }
                    } else {
                        self.pending_control = false;
                        self.journal("Failed", json!({"height":height,"receipt":receipt}))?;
                    }
                }
            },
            l1::Event::Finalize(height) => {
                if self.scenario.is_some() || self.m5.is_some() {
                    self.advertised_l1 = Some(height);
                }
                self.log("L1Finalized", None, json!({"height": height}))?;
                self.schedule(self.now.tick, Event::L1(l1::Event::Deliver(height, "A")))?;
                self.schedule(self.now.tick + 10_000, Event::L1(l1::Event::Deliver(height, "B")))?;
                if self.m5.is_some() {
                    for (id,name) in m5::SIGNER_READERS.into_iter().enumerate() {
                        self.schedule(self.now.tick+id as u64*10_000,Event::L1(l1::Event::Deliver(height,name)))?;
                    }
                }
            }
            l1::Event::Deliver(height, reader) => {
                let header = if reader == "A" {
                    if self.scenario.is_some() {
                        self.advertise_l1(height, detail.clone())?;
                        if detail["events"].as_array().is_some_and(|events| events.iter().any(|event|event["event"]=="force")) {
                            self.journal("Finalized", json!({"height":height,"control":detail["events"]}))?;
                        }
                    }
                    if self.m5.is_some() && detail["events"].as_array().is_some_and(|events|
                        events.iter().any(|event|event["event"]=="resume"))
                    {
                        self.journal("Finalized",json!({"height":height,"control":detail["events"]}))?;
                    }
                    self.public.deliver_anvil(&detail)?
                } else {
                    self.reader_b.receive(&detail, &self.public.inputs)?
                };
                self.log("L1ReaderAvailable", None, json!({
                    "reader": reader, "height": height, "hash": header.hash,
                }))?;
                if self.resume {
                    self.log("DerivationAvailable",None,json!({"reader":reader,"l1_height":height,
                        "head":detail["derivation"]["head"],"h1":detail["derivation"]["h1"],
                        "h2":detail["derivation"]["h2"],"wait":detail["derivation"]["wait"],
                        "cuts":detail["derivation"]["cuts"].as_array().map(|cuts| cuts.iter().map(|cut|
                            json!({"file":cut["file"],"position":cut["position"],"digest":cut["digest"]})).collect::<Vec<_>>())}))?;
                    if reader=="A" {
                        if !detail["derivation"]["head"].is_null() {
                            self.derived_head=Some(serde_json::from_value(detail["derivation"]["head"].clone())?);
                        }
                        if height==7 && self.m5.is_none() {
                            let current=&self.public.replay.public_state().entries;
                            let h1:Hash32=serde_json::from_value(detail["derivation"]["h1"].clone())?;
                            let h2:Hash32=serde_json::from_value(detail["derivation"]["h2"].clone())?;
                            check(current[0].block.native_hash==h1 && current[1].block.native_hash!=h2,
                                "M4 expected ordinary D h1 and conflicting fallback D h2")?;
                            let g2=current[1].block.native_hash;
                            self.conflict_seen=true;
                            self.log("DerivationConflict",None,json!({"height":2,"g_hash":g2,"d_hash":h2,"common_h1":h1}))?;
                        }
                    }
                    if let Some(cuts)=detail["derivation"]["cuts"].as_array() {
                        use poc_viewer_gfr::L1ControlReader;
                        for cut in cuts {
                            let pos:L1Position=serde_json::from_value(cut["position"].clone())?;
                            let a=self.public.public_l1().resume_cut(pos);
                            let b=self.reader_b.resume_cut(pos);
                            if let (InputStatus::Ready(a),InputStatus::Ready(b))=(a,b) {
                                check(a==b,"M4 independent reader cut mismatch")?;
                            }
                        }
                    }
                }
                if reader == "A" && (self.scenario.is_some() || self.resume) {
                    self.replay(None)?;
                }
            }
        }
        Ok(())
    }

    fn m4_batch(&mut self,height:u64)->M1Result<()> {
        use batch_services::source::FixtureSnapshot;
        let state=self.public.replay.public_state();
        let index=usize::try_from(height-1)?;
        let row=state.entries.get(index).ok_or_else(||problem("M4 target batch not committed in G"))?;
        check(!row.block.native_block.kept.is_empty(),"M4 requires ordinary transactions")?;
        let (parent,native_parent)=if index==0 {
            (state.genesis.state.clone(),state.genesis.native_hash)
        } else {(state.entries[index-1].block.state.clone(),state.entries[index-1].block.native_hash)};
        let l1=self.public.public_l1().finalized_tip().ok_or_else(||problem("M4 no finalized L1"))?;
        let snapshot=FixtureSnapshot {
            source_fixture:super::m4::SOURCE_FIXTURE.into(),
            gpos:checked(poc_viewer_gfr::encode_position(&row.position))?,
            position:row.position.clone(),config:self.public.inputs.config.clone(),dep:self.public.inputs.dep.clone(),
            parent,native_parent,blocks:vec![row.block.virtual_block.clone()],
            control_coverage:L1Position {block:l1.height,tx:u64::MAX,log:u64::MAX},processed_resumes:vec![],
        };
        let value=self.l1.as_mut().expect("M4 port").step(json!({"op":"m4_prepare_batch","tick_us":self.now.tick,
            "snapshot":snapshot}))?;
        self.log("BatchSubmitted",None,value)
    }

    async fn m4_resume(&mut self)->M1Result<()> {
        let state=self.public.replay.public_state();
        let d=self.derived_head.as_ref().ok_or_else(||problem("M4 no verified D head"))?.clone();
        check(self.conflict_seen && state.entries.len()<20 && d.state.metadata.height<20
            && self.included_cursor<20 && self.public.espresso_tip().is_some_and(|(_,theta)|
                theta.0<=self.now.tick && self.now.tick-theta.0<SECOND),
            "M4 scheduled governance prerequisites")?;
        let request=json!({"op":"m4_resume","tick_us":self.now.tick,"target":20,"origin":9,
            "g_head":state.entries.len(),"d_head":d.state.metadata.height,"inbox_height":self.included_cursor,
            "eshot":self.public.espresso_tip().map(|(q,theta)|(q,theta.0))});
        self.log("ResumePreset",None,request.clone())?;
        if self.wall_pause_ms>0 {tokio::time::sleep(Duration::from_millis(self.wall_pause_ms)).await;}
        let result=self.l1.as_mut().expect("M4 port").step(request)?;
        self.log("ResumeSubmitted",None,result)
    }

    fn reached_cutoff(&self) -> bool {
        let state = self.public.replay.public_state();
        if let Some(mode)=self.m5 {
            if mode.contrast().is_some() {
                return self.contrast_complete && (self.submitted_control.is_some()==(mode==m5::Mode::Divergence));
            }
            if mode==m5::Mode::Late {return self.governance_applied && matches!(state.tail,poc_viewer_gfr::Tail::Halt{..});}
            return self.governance_applied && state.entries.last().is_some_and(|entry| {
                matches!(entry.source,GlobalSource::Regional(key) if state.selected.values()
                    .any(|d|d.cid==key.cid && d.plan.session.beta>0))
            });
        }
        if self.resume {
            let height = self.stop_height();
            let session = if self.resume_probe { (1, 1) } else { (1, 0) };
            return state.branch == 1 && state.entries.len() == height
                && matches!(state.entries[height - 1].source, GlobalSource::Regional(key)
                    if state.selected.get(&session).is_some_and(|d| d.cid == key.cid));
        }
        match self.scenario {
            None => state.entries.len() == self.stop_height(),
            Some(Scenario::Healthy) => state.entries.len() >= 11 && self.submitted_control.is_none()
                && self.governance_signatures.is_empty(),
            Some(Scenario::OrderingStopped | Scenario::WatermarkFrozen) =>
                self.contrast_complete && self.submitted_control.is_none() && self.governance_signatures.is_empty(),
            Some(Scenario::Outage | Scenario::ReaderLag) => {
                self.governance_applied && state.entries.last().is_some_and(|entry| {
                    matches!(entry.source,GlobalSource::Regional(key) if state.selected.values().any(|d|d.cid==key.cid && d.plan.session.beta>0))
                })
            }
        }
    }

    async fn offline_region(&mut self) -> M1Result<()> {
        use std::os::unix::process::ExitStatusExt;
        let state = self.public.replay.public_state();
        let selected = initial_descriptor(&self.public.replay)?;
        check(state.entries.len() == 1 && selected.plan.region.get() == 0, "M3 outage must follow h1 on R0")?;
        let cid = selected.cid;
        for node in 0..5 {
            let worker = &mut self.workers[node];
            worker.child.start_kill()?;
            let status = tokio::time::timeout(WATCHDOG, worker.child.wait()).await??;
            check(status.signal() == Some(9), "unexpected worker outage exit")?;
            worker.offline = true;
            worker.tx.take();
            let info = json!({"os_pid":worker.os_pid,"signal":status.signal(),"cid":cid,"region":0});
            self.log("WorkerOffline", Some(node as u32), info)?;
        }
        Ok(())
    }

    fn heartbeat(&mut self) -> M1Result<()> {
        if let Some(suite) = &self.suite {
            let period = suite.clocks.espresso_heartbeat_us;
            let delay = suite.clocks.espresso_finalize_us;
            if !suite.faults.service(Service::Ordering) {
                return self.schedule(self.now.tick + period, Event::Heartbeat);
            }
            if !self.public.espresso_idle() {
                return self.schedule(self.now.tick + delay, Event::Heartbeat);
            }
            let q = self.public.heartbeat(self.now.tick, None)?;
            self.schedule(self.now.tick + delay, Event::FinalizeHeartbeat(q))?;
            return self.schedule(self.now.tick + period, Event::Heartbeat);
        }
        if let Some(mode)=self.m5 {
            let stalled=(mode.stall()..mode.recovery()).contains(&self.now.tick);
            let crosses_start=self.now.tick<mode.stall() && self.now.tick+FINALIZE_US>=mode.stall();
            if crosses_start || (stalled && mode!=m5::Mode::Frozen) {
                return self.schedule(self.now.tick+gov::HEARTBEAT,Event::Heartbeat);
            }
            if !self.public.espresso_idle() {
                return self.schedule(self.now.tick+FINALIZE_US,Event::Heartbeat);
            }
            let theta=if stalled {
                self.public.espresso_tip().map(|(_,theta)|theta.0)
            } else {None};
            let q=self.public.heartbeat_live(self.now.tick,theta,!stalled)?;
            self.schedule(self.now.tick+FINALIZE_US,Event::FinalizeHeartbeat(q))?;
            return self.schedule(self.now.tick+gov::HEARTBEAT,Event::Heartbeat);
        }
        let scenario = self.scenario.unwrap_or(Scenario::Healthy);
        if scenario == Scenario::OrderingStopped && self.now.tick >= gov::OUTAGE {
            return Ok(());
        }
        if !self.public.espresso_idle() {
            self.schedule(self.now.tick + FINALIZE_US, Event::Heartbeat)?;
            return Ok(());
        }
        let frozen = if scenario == Scenario::WatermarkFrozen && self.now.tick >= gov::OUTAGE {
            self.public.espresso_tip().map(|(_, theta)| theta.0)
        } else {
            None
        };
        let q = self.public.heartbeat(self.now.tick, frozen)?;
        self.schedule(self.now.tick + FINALIZE_US, Event::FinalizeHeartbeat(q))?;
        self.schedule(self.now.tick + gov::HEARTBEAT, Event::Heartbeat)
    }

    fn suite_release(&mut self, actions: fsgov::Released) -> M1Result<()> {
        for (signer,request_id) in actions.sign {
            self.schedule(self.now.tick+fsgov::SIGN_DELAY_US,Event::SuiteSignerSign(signer,request_id))?;
        }
        if let Some(request_id)=actions.prepare {
            self.schedule(self.now.tick+fsgov::SEND_DELAY_US,Event::SuitePrepareTx(request_id))?;
        }
        if let Some(tx)=actions.tx {
            let suite=self.suite.as_mut().expect("Force mode");
            let hide = !suite.l1.was_queued(tx.tx_hash) && suite.faults.take_lost_reply(L1Lane::Governance);
            let archive=self.root.parent().ok_or_else(||problem("Force attempt root missing"))?;
            let receipt=suite.l1.enqueue(archive,self.now.tick,tx.clone(),hide)?;
            self.log("GovernanceActionReleased",None,json!({"tx":tx,"receipt":receipt}))?;
        }
        Ok(())
    }

    fn suite_advertise_l1(&mut self, height:u64) -> M1Result<()> {
        let suite=self.suite.as_mut().expect("Force mode");
        let block=suite.included.get(&height).ok_or_else(||problem("advertised Force header missing"))?;
        let delays=suite.clocks.signer_reader_delivery_us;
        for (signer,_) in delays.iter().enumerate() {
            suite.governance.advertise_l1(signer as u8,self.now.tick,block,&mut suite.evidence)?;
        }
        for (signer,delay) in delays.into_iter().enumerate(){
            self.schedule(self.now.tick+delay,Event::SuiteSignerL1(signer as u8,height))?;
        }
        Ok(())
    }

    fn suite_ordering(&mut self,row:FinalizedBlock) -> M1Result<()> {
        let row=Arc::new(row);
        let suite=self.suite.as_mut().expect("Force mode");
        let delays=suite.clocks.signer_reader_delivery_us;
        let batch_delays=suite.clocks.public_reader_delivery_us;
        for (signer,_) in delays.iter().enumerate() {
            suite.governance.advertise_espresso(signer as u8,self.now.tick,&row,&mut suite.evidence)?;
        }
        for (signer,delay) in delays.into_iter().enumerate(){
            self.schedule(self.now.tick+delay,Event::SuiteSignerOrdering(signer as u8,Arc::clone(&row)))?;
        }
        for (role,delay) in batch_delays.into_iter().enumerate() {
            self.schedule(self.now.tick+delay,Event::SuiteDeliveryOrdering(role,Arc::clone(&row)))?;
        }
        self.schedule(self.now.tick+batch_delays[1],Event::SuiteSlowOrdering(row))?;
        Ok(())
    }

    fn suite_slow_l1(&mut self, announced: Option<u64>) -> M1Result<()> {
        let suite = self.suite.as_mut().expect("Force mode");
        let name = g1::SLOW_PUBLIC_READER;
        let slow = &mut suite.slow_public;
        if let Some(height) = announced {
            slow.advertised_l1 = Some(slow.advertised_l1.map_or(height, |old| old.max(height)));
        }
        let Some(through) = slow.advertised_l1 else {
            return Ok(());
        };
        let next = slow.delivered_l1.map_or(0, |height| height + 1);
        for height in next..=through {
            if !suite.faults.service(Service::L1Reader)
                || !suite
                    .faults
                    .reader(name, ReaderStream::L1Control, &format!("b{height}"))
            {
                suite.evidence.record(
                    self.now.tick,
                    "l1-driver",
                    name,
                    "SlowGfrL1Withheld",
                    &json!({"height":height,
                    "advertised_through":through,"verified_through":slow.delivered_l1}),
                    TraceOutcome::Wait,
                )?;
                break;
            }
            let (block, commands) = suite.l1.deliver_with_commands(name, height)?;
            check(
                block.domain() == suite.l1.gateway.domain()
                    && block.reader() == name
                    && block.height() == height,
                "slow GFR L1 block does not belong to its named gateway reader",
            )?;
            slow.reader.receive_l1(&block, &self.public.inputs)?;
            slow.delivered_l1 = Some(height);
            let refs = suite.evidence.delivered_l1_refs(commands)?;
            suite.evidence.record(self.now.tick,"l1-driver",name,"SlowGfrL1Delivered",&json!({"height":height,
                "advertised_through":through,"block_hash":block.verified_block()["hash"],"commands":refs}),TraceOutcome::Committed)?;
        }
        self.suite_advance_slow_public()
    }

    fn suite_slow_ordering(&mut self, block: Arc<FinalizedBlock>) -> M1Result<()> {
        let suite = self.suite.as_mut().expect("Force mode");
        let name = g1::SLOW_PUBLIC_READER;
        let q = block.proposal.q;
        let raw_ref = suite.evidence.ordering_ref(q)?;
        let input = json!({"q":q,"theta_us":block.proposal.theta_us.0,"raw_ref":raw_ref});
        if !suite
            .faults
            .reader(name, ReaderStream::Espresso, &format!("q{q}"))
        {
            suite.evidence.record_at(
                block.finalized_at_us.0,
                self.now.tick,
                "ordering",
                name,
                "SlowGfrOrderingWithheld",
                &input,
                TraceOutcome::Wait,
            )?;
            return Ok(());
        }
        suite
            .slow_public
            .reader
            .receive_espresso((*block).clone(), self.now.tick)?;
        suite.evidence.record_at(
            block.finalized_at_us.0,
            self.now.tick,
            "ordering",
            name,
            "SlowGfrOrderingDelivered",
            &input,
            TraceOutcome::Committed,
        )?;
        self.suite_advance_slow_public()
    }

    fn suite_advance_slow_public(&mut self) -> M1Result<()> {
        let suite = self.suite.as_mut().expect("Force mode");
        let slow = &mut suite.slow_public;
        let (status, commits) = slow.reader.advance_with_status(&self.public)?;
        for commit in commits {
            slow.record_commit(
                &mut suite.evidence,
                true,
                self.now.tick,
                commit.state.public_state(),
            )?;
        }
        if let Some(poc_viewer_gfr::ReplayStatus::Wait {
            next_position,
            missing,
        }) = status
        {
            use poc_viewer_gfr::Missing;
            let missing = missing
                .iter()
                .map(|item| match item {
                    Missing::L1Header { height } => json!({"kind":"L1Header","height":height}),
                    Missing::L1ControlCoverage { through_height } => {
                        json!({"kind":"L1ControlCoverage","through_height":through_height})
                    }
                    other => json!({"detail":format!("{other:?}")}),
                })
                .collect::<Vec<_>>();
            let state = slow.reader.state();
            suite.evidence.record(
                self.now.tick,
                g1::SLOW_PUBLIC_READER,
                "hub",
                "SlowGfrWait",
                &json!({
                "pc":state.pc,"branch":state.branch,"next_position":next_position,"missing":missing,
                "l1_advertised_through":slow.advertised_l1,"l1_verified_through":slow.delivered_l1,
                "ordering_tip":slow.reader.ordering_tip()}),
                TraceOutcome::Wait,
            )?;
        }
        Ok(())
    }

    fn suite_schedule_delivery_l1(&mut self, height:u64) -> M1Result<()> {
        let clocks=&self.suite.as_ref().expect("Force mode").clocks;
        let [batcher, certifier]=clocks.public_reader_delivery_us;
        let [a,b]=clocks.delivery_reader_delivery_us;
        for (role, delay) in [batcher,certifier,a,b].into_iter().enumerate() {
            self.schedule(self.now.tick+delay,Event::SuiteDeliveryL1(role,height))?;
        }
        Ok(())
    }

    fn suite_deliver_l1_role(&mut self, role:usize, height:u64) -> M1Result<()> {
        let name=g1::DELIVERY_READERS[role];
        let next=self.suite.as_ref().expect("Force mode").delivery_inputs.visible_l1[role].map_or(0,|h|h+1);
        for index in next..=height {
            let suite=self.suite.as_mut().expect("Force mode");
            let key=format!("b{index}");
            if !suite.faults.service(Service::L1Reader)
                || !suite.faults.reader(name,ReaderStream::L1Control,&key)
                || !suite.faults.reader(name,ReaderStream::L1Batch,&key) {
                suite.evidence.record(self.now.tick,"l1-driver",name,"DeliveryL1Unavailable",&json!({"height":index}),TraceOutcome::Wait)?;
                break;
            }
            let block=suite.l1.deliver(name,index)?;
            check(block.domain()==suite.l1.gateway.domain() && block.reader()==name && block.height()==index,
                "Force delivery L1 block does not belong to this named gateway reader")?;
            suite.evidence.record(self.now.tick,"l1-driver",name,"DeliveryL1Visible",block.verified_block(),TraceOutcome::Committed)?;
            if index==0 {
                suite.delivery_inputs.start_leaf(&self.root,&self.public.inputs,&suite.l1,&block)?;
            }
            let inputs=&mut suite.delivery_inputs;
            let mut emitted=Vec::new();
            if role<2 {
                inputs.sources[role].receive_l1(&block,&self.public.inputs)?;
                inputs.cursors[role]=match suite.l1.cursor(name,index)? {
                    Ok(cursor)=>Some(cursor),
                    Err(batch_services::accepted_view::ReadError::Wait(_))=>None,
                    Err(error)=>return Err(error.into()),
                };
                if role==0 {
                    for accepted in block.accepted() {
                        let position=accepted.position();
                        let submission=accepted.submission();
                        let accepted_path=self.root.join("inbox-accepted").join(format!("{:08}-{:04}-{:04}.json",position.block,position.tx,position.log));
                        durable_file(&accepted_path,&serde_json::to_vec(&json!({"reader":name,"position":position,
                            "rpc_log_index":accepted.rpc_log_index(),"visible_us":self.now.tick,
                            "first_height":submission.first_height,"last_height":submission.last_height,"accepted":accepted}))?)?;
                        inputs.inbox_height=submission.last_height;
                    }
                    inputs.batcher_prefix.push(block);
                    if inputs.batch_in_flight.is_some() {
                        let seq=inputs.service_grant(&self.root,self.now.tick,"BatchReconcile",&json!({"reader":name,"through":index}))?;
                        match inputs.leaf.as_mut().expect("Force leaf opened").reconcile(seq,&inputs.batcher_prefix) {
                            Ok(Some(terminal)) => {
                                suite.evidence.record(self.now.tick,"batcher","hub","BatchReconciled",&json!({"terminal":terminal,"height":index}),TraceOutcome::Committed)?;
                                inputs.batch_in_flight=None;
                                let reserved=inputs.leaf.as_ref().expect("Force leaf opened").reserved_terms();
                                suite.l1.batch_reservation(reserved)?;
                            }
                            Ok(None) => return Err(problem("released Force batch lost its durable outbox")),
                            Err(batch_services::accepted_view::ReadError::Wait(reason)) => {
                                suite.evidence.record(self.now.tick,"batcher","hub","BatchReconcileWait",&json!({"height":index,"reason":reason}),TraceOutcome::Wait)?;
                            }
                            Err(error)=>return Err(error.into()),
                        }
                    }
                }
            } else {
                let leaf=inputs.leaf.as_mut().expect("Force leaf opened");
                emitted=leaf.receive_block(d_reader_side(role),&block,self.now.tick,&mut inputs.next_event_id)?;
                for accepted in block.accepted() {
                    let position=accepted.position();
                    let commitment=accepted.commitment();
                    check(inputs.pending_da.insert((role,position),commitment).is_none(),"Force D received duplicate accepted data position")?;
                }
            }
            inputs.visible_l1[role]=Some(index);
            let da_delay=suite.clocks.rpc_one_way_us;
            for event in emitted { self.suite_record_delivery_event(&event)?; }
            if role<2 { self.suite_capture_delivery_source(role)?; }
            else { self.schedule(self.now.tick+da_delay,Event::SuiteTryDa(role))?; }
        }
        Ok(())
    }

    fn suite_deliver_ordering_role(&mut self,role:usize,row:Arc<FinalizedBlock>) -> M1Result<()> {
        let suite=self.suite.as_mut().expect("Force mode");
        let name=g1::DELIVERY_READERS[role];
        let q=row.proposal.q;
        if !suite.faults.reader(name,ReaderStream::Espresso,&format!("q{q}")) {
            suite.evidence.record_at(row.finalized_at_us.0,self.now.tick,"ordering",name,"DeliveryOrderingUnavailable",
                &json!({"q":q}),TraceOutcome::Wait)?;
            return Ok(());
        }
        let raw=checked(sim_espresso::encode_finalized(SOURCE,&row))?;
        suite.delivery_inputs.sources[role].receive_espresso((*row).clone(),self.now.tick)?;
        suite.evidence.record_at(row.finalized_at_us.0,self.now.tick,"ordering",name,"DeliveryOrderingVisible",
            &json!({"q":q,"raw":raw}),TraceOutcome::Committed)?;
        self.suite_capture_delivery_source(role)
    }

    fn suite_capture_delivery_source(&mut self, role:usize) -> M1Result<()> {
        let suite=self.suite.as_mut().expect("Force mode");
        let inputs=&mut suite.delivery_inputs;
        let Some(leaf)=inputs.leaf.as_mut() else{return Ok(())};
        let commits=inputs.sources[role].advance(&self.public)?;
        inputs.pending_g[role].extend(commits);
        let name=g1::DELIVERY_READERS[role];
        let mut emitted=Vec::new();
        while let Some(commit)=inputs.pending_g[role].front() {
            let chain=poc_viewer_gfr::chain(&commit.state);
            let position=chain.pc.ok_or_else(||problem("Force delivery commit missing exact position"))?;
            let gpos=poc_types::hex(&checked(poc_viewer_gfr::encode_position(position))?);
            let rows=chain.entries[commit.first_new_row..].iter().map(|row| {
                let height=row.block.virtual_block.metadata.height;
                inputs.accepts.get(&height).cloned()
            }).collect::<Option<Vec<_>>>();
            let Some(rows)=rows else {
                suite.evidence.record(self.now.tick,"gfr",name,"ExactGMaterialWait",&json!({"gpos":gpos}),TraceOutcome::Wait)?;
                break;
            };
            let source=if role==0 { BatchSourceSide::Batcher } else { BatchSourceSide::Certifier };
            let first_height=chain.entries.first().map(|row|row.block.virtual_block.metadata.height);
            let last_height=chain.entries.last().map(|row|row.block.virtual_block.metadata.height);
            let path=self.root.join("g-commits").join(format!("{name}-{gpos}.json"));
            let out=match leaf.capture(source,chain,commit.coverage,&[],self.now.tick,&rows,&mut inputs.next_event_id) {
                Ok(out)=>out,
                Err(batch_services::accepted_view::ReadError::Wait(reason))=>{
                    suite.evidence.record(self.now.tick,"gfr",name,"ExactGCaptureWait",&json!({"gpos":gpos,"reason":reason}),TraceOutcome::Wait)?;
                    break;
                }
                Err(error)=>return Err(error.into()),
            };
            durable_file(&path,&serde_json::to_vec(&json!({"reader":name,"record_position":position,"gpos":gpos,
                "control_coverage":commit.coverage,"first_height":first_height,"last_height":last_height,
                "local_visible_us":self.now.tick,"new_acceptances":rows.iter().map(|row|json!({
                    "height":row.height,"hub_accept_seq":row.accept_seq,"tick_us":row.accepted_us,
                    "source_ref":row.source_ref,"physical_ancestry_ref":row.physical_ancestry_ref})).collect::<Vec<_>>() }))?)?;
            if role==0 {
                suite.slow_public.record_commit(&mut suite.evidence,false,self.now.tick,commit.state.public_state())?;
            }
            emitted.extend(out);
            inputs.pending_g[role].pop_front();
        }
        for event in emitted { self.suite_record_delivery_event(&event)?; }
        Ok(())
    }

    fn suite_try_da(&mut self,role:usize) -> M1Result<()> {
        let suite=self.suite.as_mut().expect("Force mode");
        let inputs=&mut suite.delivery_inputs;
        let tick=self.now.tick;
        let reader=g1::DELIVERY_READERS[role];
        let allowed=suite.faults.service(Service::Da);
        let work=inputs.pending_da.iter().filter(|((side,_),_)|*side==role)
            .map(|(&key,&commitment)|(key,commitment)).collect::<Vec<_>>();
        let mut events=Vec::new();
        for (key,commitment) in work {
            if !allowed || !suite.faults.reader(reader,ReaderStream::Da,&poc_types::hex(commitment.as_bytes())) {
                suite.evidence.record(tick,"da",reader,"DeliveryDaUnavailable",&json!({"position":key.1,"commitment":commitment}),TraceOutcome::Wait)?;
                continue;
            }
            let seq=inputs.service_grant(&self.root,tick,"RetrieveVerifiedDa",&json!({"reader":reader,"position":key.1,"commitment":commitment}))?;
            let leaf=inputs.leaf.as_mut().expect("Force leaf opened");
            leaf.set_da_available(true);
            let data=match leaf.retrieve_da(seq,commitment) {
                Ok(data)=>data,
                Err(batch_services::accepted_view::ReadError::Wait(reason))=>{
                    suite.evidence.record(tick,"da",reader,"DeliveryDaWait",&json!({"position":key.1,"reason":reason}),TraceOutcome::Wait)?;
                    continue;
                }
                Err(error)=>return Err(error.into()),
            };
            events.push(leaf.offer_da(d_reader_side(role),key.1,data.payload(),tick,&mut inputs.next_event_id)?);
            inputs.pending_da.remove(&key);
        }
        let leaf=inputs.leaf.as_mut().expect("Force leaf opened");
        let progress=leaf.step(d_reader_side(role),tick,&mut inputs.next_event_id)?;
        let genesis_height=self.public.inputs.genesis.anchor.block.height;
        if !matches!(suite.end.condition.freeze,Freeze::None {}) && !suite.end.has_d(role-2,genesis_height)
            && let Some(head)=leaf.head(d_reader_side(role)) && head.anchor.block.height==genesis_height {
            let row=suite.evidence.record(tick,reader,"hub","DGenesisObserved",&serde_json::to_value(&head)?,TraceOutcome::Committed)?;
            suite.end.observe_d(role-2,genesis_height,g1::ObservedD{block:g1::BlockDigest::anchor(&head)?,parent:None,
                tick_us:tick,raw_ref:row.raw_ref})?;
        }
        events.extend(progress.events);
        if let Some(wait)=progress.wait {
            suite.evidence.record(tick,reader,"hub","DerivationWait",&json!({"reason":format!("{wait:?}")}),TraceOutcome::Wait)?;
        }
        for event in events {self.suite_record_delivery_event(&event)?;}
        Ok(())
    }

    fn suite_prepare_batch(&mut self) -> M1Result<()> {
        let tick=self.now.tick;
        let retry=self.suite.as_ref().expect("Force mode").clocks.governance_poll_us;
        self.schedule(tick+retry,Event::SuiteBatchPrepare)?;
        let suite=self.suite.as_mut().expect("Force mode");
        let inputs=&mut suite.delivery_inputs;
        let Some(leaf)=inputs.leaf.as_ref() else {return Ok(())};
        suite.l1.batch_reservation(leaf.reserved_terms())?;
        if inputs.batch_in_flight.is_some() || !suite.l1.lane_available(L1Lane::Batch) {return Ok(())}
        let [Some(batcher),Some(certifier),..]=inputs.visible_l1 else{return Ok(())};
        if !suite.faults.service(Service::Batcher) {
            suite.evidence.record(tick,"hub","batcher","BatcherUnavailable",&json!({"next_l1":batcher}),TraceOutcome::Wait)?;
            return Ok(());
        }
        let Some(batch_cursor)=inputs.cursors[0].clone() else{return Ok(())};
        check(batch_cursor.as_of()==batcher,"Force batcher cursor was not at its delivered tip")?;
        if inputs.accepts.last_key_value().is_none_or(|(&height,_)|height<=batch_cursor.cursor().height){return Ok(())}
        let cert_cursor=inputs.cursors[1].clone();
        check(cert_cursor.as_ref().is_none_or(|cursor|cursor.as_of()==certifier),"Force certifier cursor was not at its delivered tip")?;
        let terms=leaf.reserved_terms().unwrap_or(batch_services::transaction::LegacyTerms {
            nonce:suite.l1.next_nonce, gas_price:1_000_000_000, gas_limit:1_000_000,
        });
        let grant_input=json!({"lane":"batch","run_id":poc_types::hex(&suite.run_id),
            "profile_sha256":poc_types::hex(&suite.profile_hash),"event_id":self.now.id,
            "batcher_cursor":batch_cursor,"certifier_cursor":cert_cursor,"terms":terms});
        let service_seq=inputs.service_grant(&self.root,tick,"PrepareBatch",&grant_input)?;
        let leaf=inputs.leaf.as_mut().expect("Force leaf opened");
        leaf.set_batcher_available(true);
        leaf.set_certifier_available(suite.faults.service(Service::Certifier));
        leaf.set_da_available(suite.faults.service(Service::Da));
        let result=leaf.prepare(service_seq,tick,&batch_cursor,cert_cursor.as_ref(),terms);
        suite.l1.batch_reservation(leaf.reserved_terms())?;
        let prepared=match result {
            Ok(Some(prepared))=>prepared,
            Ok(None)=>return Ok(()),
            Err(batch_services::accepted_view::ReadError::Wait(reason))=>{
                suite.evidence.record(tick,"batcher","hub","BatchPrepareWait",&json!({"service_seq":service_seq,"reason":reason,
                    "reserved_terms":leaf.reserved_terms()}),TraceOutcome::Wait)?;
                return Ok(());
            }
            Err(error)=>return Err(error.into()),
        };
        check(leaf.reserved_terms().is_some_and(|held|held==terms&&held.nonce==prepared.nonce),
            "Force batch output did not bind its durable selection")?;
        let archive=self.root.parent().ok_or_else(||problem("Force attempt root missing"))?;
        let grant_path=self.root.join("delivery-grants").join(format!("{service_seq:08}-grant.json"));
        let grant=evidence::from_path(archive,&grant_path)?;
        let stored:Value=serde_json::from_slice(&super::force_suite::config::reference_bytes(archive,&grant)?)?;
        check(stored==json!({"service_seq":service_seq,"tick_us":tick,"kind":"PrepareBatch","input":grant_input}),
            "Force batch grant binding changed before Ack")?;
        let ack=json!({"grant_ref":grant,"scope":"batcher","event_id":self.now.id,"service_seq":service_seq,
            "run_id":poc_types::hex(&suite.run_id),"profile_sha256":poc_types::hex(&suite.profile_hash),
            "job_id":prepared.job_id,"job_ref":prepared.job_ref,"nonce":prepared.nonce,
            "tx_hash":prepared.tx_hash,"raw_tx_ref":prepared.raw_tx_ref});
        let event=suite.evidence.record(tick,"batcher","hub","BatchPreparedAck",&ack,TraceOutcome::Committed)?;
        let stored_ack:Value=serde_json::from_slice(&super::force_suite::config::reference_bytes(archive,&event.raw_ref)?)?;
        check(stored_ack==ack && event.recipient=="hub" && event.run_id==poc_types::hex(&suite.run_id),
            "Force batch Ack binding changed before release")?;
        let action=prepared.released(event.seq)?;
        let hide=suite.faults.take_lost_reply(L1Lane::Batch);
        let receipt=suite.l1.enqueue(archive,tick,action.clone(),hide)?;
        inputs.batch_in_flight=Some(action.tx_hash);
        self.log("BatchActionReleased",None,json!({"action":action,"receipt":receipt,"ack":event.raw_ref}))?;
        Ok(())
    }

    fn suite_record_delivery_event(&mut self,event:&DeliveryEvent) -> M1Result<()> {
        let suite=self.suite.as_mut().expect("Force mode");
        suite.evidence.record_at(event.tick_us,self.now.tick,"batch-delivery",event.reader.as_deref().unwrap_or("hub"),
            "DeliveryEvent",&serde_json::to_value(event)?,TraceOutcome::Committed)?;
        let delays=suite.clocks.signer_reader_delivery_us;
        if event.stage==DeliveryStage::DExecuted {
            let (side,readers):(usize,&[usize])=match event.reader.as_deref(){Some("d-a")=>(0,&[0,2]),Some("d-b")=>(1,&[1]),
                _=>return Err(problem("missing independent D delivery identity"))};
            if !matches!(suite.end.condition.freeze,Freeze::None {}) && let Some((height,parent,row))=suite.evidence.derived_row(event)? {
                let genesis_height=self.public.inputs.genesis.anchor.block.height;
                if parent.anchor.block.height==genesis_height && !suite.end.has_d(side,genesis_height) {
                    suite.end.observe_d(side,genesis_height,g1::ObservedD{block:g1::BlockDigest::anchor(&parent)?,parent:None,
                        tick_us:event.tick_us,raw_ref:event.raw_ref.clone()})?;
                }
                suite.end.observe_d(side,height,row)?;
            }
            for signer in readers {
                self.schedule(self.now.tick+delays[*signer],Event::SuiteSignerDerived(*signer as u8,event.clone()))?;
            }
        }
        Ok(())
    }

    fn advertise_l1(&mut self, _height: u64, block: Value) -> M1Result<()> {
        let block = Arc::new(block);
        for id in 0..self.governors.len() {
            self.schedule(self.now.tick + id as u64 * 10_000, Event::GovernanceL1(id, Arc::clone(&block)))?;
        }
        Ok(())
    }

    fn advertise_espresso(&mut self, row: FinalizedBlock) -> M1Result<()> {
        let row = Arc::new(row);
        for id in 0..self.governors.len() {
            let mut delivery = self.now.tick + id as u64 * 10_000;
            if self.m5==Some(m5::Mode::InputsWait) && id>0
                && self.now.tick>=m5::Mode::InputsWait.recovery()
            {
                continue;
            }
            if self.scenario == Some(Scenario::ReaderLag) && id > 0 && self.now.tick >= gov::OUTAGE {
                let release = if id == 1 { 13_650_000 } else { 13_800_000 };
                delivery = delivery.max(release + row.proposal.q * 10 + id as u64);
            }
            self.schedule(delivery, Event::GovernanceEspresso(id, Arc::clone(&row)))?;
        }
        Ok(())
    }

    fn advertised(&self) -> gov::Advertised {
        gov::Advertised { l1: self.advertised_l1, espresso: self.public.espresso_tip() }
    }

    fn m5_poll(&mut self, poll: bool) -> M1Result<()> {
        if self.governance_applied {
            return Ok(());
        }
        let advertised=self.advertised();
        let slots=if self.m5==Some(m5::Mode::NoTarget) {2} else {1};
        let mut votes=Vec::new();
        for id in 0..self.governors.len() {
            let (detail, request)=self.governors[id].poll_resume(
                &self.public,advertised,self.now.tick,self.pending_control,slots)?;
            if let Some(request)=request { votes.push((id,request,detail["solution"].clone())); }
            self.log(if poll {"GovernancePoll"} else {"ResumeInputEvaluation"},None,detail)?;
        }
        if self.pending_control {return Ok(());}
        let Some((_,request,solution))=votes.iter().find(|(_,request,_)| {
            votes.iter().filter(|(_,other,_)|other==request).count()>=gov::THRESHOLD
        }).cloned() else {
            return Ok(());
        };
        if self.m5_eligibility.as_ref().is_none_or(|(_,previous)|previous!=&request) {
            self.m5_eligibility=Some((self.now.tick,request.clone()));
            self.log("ResumeEligibility",None,json!({"t_eligible_us":self.now.tick,"request":request,
                "signers":votes.iter().filter_map(|(id,vote,_)|(vote==&request).then_some(id))
                    .collect::<Vec<_>>(),"solution":solution}))?;
        }
        if !poll || self.governance_intent.as_ref()==Some(&request) {return Ok(());}
        self.governance_intent=Some(request.clone());
        self.governance_signatures.clear();
        self.m5_solution=Some(serde_json::from_value(solution.clone())?);
        self.journal("Proposed",json!({"request":request,"solution":solution,
            "t_eligible_us":self.m5_eligibility.as_ref().map(|(tick,_)|tick)}))?;
        for (id,vote,_) in votes {
            if vote==request {
                self.schedule(self.now.tick+gov::SIGN_US,Event::GovernanceSign(id,vote))?;
            }
        }
        Ok(())
    }

    fn poll_governance(&mut self) -> M1Result<()> {
        let advertised = self.advertised();
        for id in 0..self.governors.len() {
            let (detail, vote) = self.governors[id].poll(
                &self.public, advertised, self.now.tick, self.pending_control, true,
            )?;
            self.log("GovernancePoll", None, detail)?;
            let Some(vote) = vote else { continue; };
            if self.governance_intent.as_ref() != Some(&vote) {
                self.governance_intent = Some(vote.clone());
                self.governance_signatures.clear();
                self.journal("Proposed", json!(&vote))?;
            }
            if !self.governance_signatures.contains_key(&id) {
                self.schedule(self.now.tick + gov::SIGN_US, Event::GovernanceSign(id, vote))?;
            }
        }
        Ok(())
    }

    fn journal(&mut self, phase: &str, detail: Value) -> M1Result<()> {
        let mut file = File::options().create(true).append(true).open(self.root.join("governance.jsonl"))?;
        serde_json::to_writer(&mut file, &json!({"phase":phase,"tick_us":self.now.tick,"detail":&detail}))?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        File::open(&self.root)?.sync_all()?;
        self.log("GovernanceState", None, json!({"phase":phase,"evidence":detail}))
    }

    fn sign_governance(&mut self, signer: usize, request: gov::Request) -> M1Result<()> {
        if self.pending_control || self.governance_signatures.contains_key(&signer)
            || self.governance_intent.as_ref() != Some(&request) {
            return Ok(());
        }
        let advertised = self.advertised();
        let (_, decision) = if self.m5.is_some() {
            self.governors[signer].poll_resume(&self.public,advertised,self.now.tick,false,1)?
        } else { self.governors[signer].poll(&self.public, advertised,self.now.tick,false,false)? };
        if decision.as_ref() != Some(&request) {
            return Ok(());
        }
        let response = self.l1.as_mut().ok_or_else(|| problem("M3 L1 port missing"))?
            .step(json!({"op":"governance_sign","signer":signer,"request":request,"tick_us":self.now.tick}))?;
        check(response["signer"] == signer as u64 && response["request"] == json!(&request),
            "signer output not bound to request")?;
        self.governance_signatures.insert(signer, response.clone());
        self.log("GovernanceSignature", None, response)?;
        if self.governance_signatures.len() == gov::THRESHOLD {
            self.journal("Signed", json!({"request":request,"signatures":self.governance_signatures}))?;
            self.schedule(self.now.tick + gov::BROADCAST_US, Event::GovernanceSubmit(request))?;
        }
        Ok(())
    }

    async fn submit_governance(&mut self, request: gov::Request) -> M1Result<()> {
        if self.pending_control || self.governance_intent.as_ref() != Some(&request) {
            return Ok(());
        }
        let advertised = self.advertised();
        let mut signers = Vec::new();
        for (&id, signature) in &self.governance_signatures {
            let (_, decision) = if self.m5.is_some() {
                self.governors[id].poll_resume(&self.public,advertised,self.now.tick,false,1)?
            } else { self.governors[id].poll(&self.public,advertised,self.now.tick,false,false)? };
            if decision.as_ref() == Some(&request) {
                signers.push(signature.clone());
            }
        }
        if signers.len() < gov::THRESHOLD {
            self.governance_intent = None;
            self.governance_signatures.clear();
            self.journal("ProposedSuperseded", json!(&request))?;
            return Ok(());
        }
        signers.truncate(gov::THRESHOLD);
        if self.m5.is_some() {
            let eligible=self.m5_eligibility.as_ref().filter(|(_,vote)|vote==&request)
                .map(|(tick,_)|*tick).ok_or_else(||problem("M5 missing eligible quorum"))?;
            let elapsed=self.now.tick.saturating_sub(eligible);
            check(elapsed<=gov::POLL+gov::SIGN_US+gov::BROADCAST_US,"M5 governance submission missed its budget")?;
            self.log("ResumeSubmissionBudget",None,json!({"t_eligible_us":eligible,
                "prepare_us":self.now.tick,"elapsed_us":elapsed,"budget_us":
                gov::POLL+gov::SIGN_US+gov::BROADCAST_US,"expected_inclusion_us":
                self.m5_solution.map(|p|[p.t_l_min_us,p.t_l_max_us])}))?;
        }

        if self.wall_pause_ms != 0 {
            tokio::time::sleep(Duration::from_millis(self.wall_pause_ms)).await;
        }
        let prepared = self.l1.as_mut().ok_or_else(|| problem("M3 L1 port missing"))?
            .step(json!({"op":"governance_prepare","request":request,"signers":signers,"tick_us":self.now.tick}))?;
        let hash = prepared["hash"].as_str().ok_or_else(|| problem("prepared transaction has no hash"))?;
        self.submitted_control = Some(hash.to_owned());
        self.pending_control = true;
        self.journal("Prepared", prepared.clone())?;
        self.log("GovernanceSubmission", None, prepared)?;
        if self.m5==Some(m5::Mode::Late) {
            self.journal("HeldBeforeDriver",json!({"release_us":m5::LATE_RELEASE_US,
                "transaction_hash":self.submitted_control}))?;
            self.schedule(m5::LATE_RELEASE_US,Event::M5Release)
        } else {
            self.broadcast_governance(false)
        }
    }

    fn broadcast_governance(&mut self, reconcile: bool) -> M1Result<()> {
        let op = if reconcile { "governance_reconcile" } else { "governance_broadcast" };
        let result = self.l1.as_mut().ok_or_else(|| problem("M3 L1 port missing"))?
            .step(json!({"op":op,"tick_us":self.now.tick}))?;
        let hash = self.submitted_control.as_ref().ok_or_else(|| problem("no durable control to broadcast"))?;
        check(result["hash"] == *hash, "broadcast changed request transaction")?;
        match result["status"].as_str() {
            Some("ready") => {
                self.journal("Submitted", result)?;
                Ok(())
            }
            Some("wait") => {
                self.journal("SubmittedUnknown", result)?;
                self.schedule(self.now.tick + 10_000, Event::GovernanceResolve)
            }
            _ => {
                self.pending_control = false;
                self.journal("Failed", result)?;
                Err(problem("governance broadcast rejected"))
            }
        }
    }

    fn complete(&mut self) -> M1Result<()> {
        if let Some(run) = &self.upstream {
            let state = self.public.replay.public_state();
            let live = self.live.as_ref();
            let endpoint = live.and_then(|live|live.completed_recovery.as_ref());
            let applied = live.and_then(|live|live.applied_resume.as_ref());
            let regular = applied.and_then(|resume| {
                let height = resume.target_height.checked_add(11)?;
                let next = state.selected.get(&(resume.branch, 1))?;
                let row = state.entries.iter().find(|entry| entry.block.state.metadata.height == height)?;
                matches!(row.source, GlobalSource::Regional(key) if key.cid == next.cid).then_some(height)
            });
            let derivation_tips = [ResumeReader::DA, ResumeReader::DB].map(|reader| {
                let view = run.delivery.as_ref().and_then(|relay| relay.live.view(reader));
                let tip = view.as_ref().and_then(|view|view.d.as_ref());
                json!({"reader":reader, "height":tip.map(|tip|tip.height), "prefix_ref":tip.map(|tip|&tip.prefix_ref)})
            });
            let summary = json!({"scope":if run.formal {"formal_resume"} else if run.delivery.is_some() {"native_delivery_probe"} else {"upstream_native_probe"},
                "recovery_completed_through":endpoint.map(|endpoint|endpoint.height),
                "recovery_endpoint_ref":endpoint.map(|endpoint|&endpoint.reference),
                "recovery_target_height":applied.map(|resume|resume.target_height),
                "recovery_control_position":applied.map(|resume|resume.position),
                "last_recovery_stage":if endpoint.is_some() { "both_d_verified_next_regular" }
                    else if regular.is_some() { "next_regular_in_g" }
                    else if applied.is_some() { "resume_applied" } else { "before_resume_application" },
                "next_regular_in_g":regular, "derivation_tips":derivation_tips,
                "run_id":run.input.scenario.run_id,
                "virtual_cutoff_us":run.cutoff,"actual_stop_tick_us":self.now.tick,
                "height":state.entries.len(),"branch":state.branch,
                "pc":state.pc,"halted":matches!(state.tail,poc_viewer_gfr::Tail::Halt{..}),
                "fault_batches": run.facts});
            durable_file(&self.root.join("summary.json"), &serde_json::to_vec_pretty(&summary)?)?;
            return Ok(());
        }
        if let Some(suite) = &self.suite {
            let state = self.public.replay.public_state();
            let heads=suite.delivery_inputs.leaf.as_ref().map(|leaf| [leaf.head(DReaderSide::A),leaf.head(DReaderSide::B)]);
            let info = json!({"height":state.entries.len(),"replay_pc":state.pc,"branch":state.branch,
                "hard_end_us":suite.end.condition.hard_end_us,"run_id":poc_types::hex(&suite.run_id),"workers_started":self.workers.len(),
                "governance_wired":true,"independent_delivery_wired":heads.is_some(),
                "inbox_height":heads.as_ref().map(|_|suite.delivery_inputs.inbox_height),"d_heads":heads,
                "end_state":suite.end.diagnostics(),"pending_events":self.events.len(),
                "pending_da":suite.delivery_inputs.pending_da.len(),"pending_batch":suite.delivery_inputs.batch_in_flight,
                "pending_g_captures":suite.delivery_inputs.pending_g.each_ref().map(|queue|queue.len())});
            self.log("ForceRuntimeStopped", None, info.clone())?;
            return Ok(durable_file(&self.root.join("summary.json"), &serde_json::to_vec_pretty(&info)?)?);
        }
        let entries = &self.public.replay.public_state().entries;
        let height = if self.scenario.is_some() || self.m5.is_some() { entries.len() } else { self.stop_height() };
        let tip = entries.get(height.saturating_sub(1)).ok_or_else(|| problem("no G tip at cutoff"))?;
        let result=match tip.source {
            GlobalSource::Regional(result)=>Some(result),
            GlobalSource::Derived{..} if self.m5==Some(m5::Mode::Late)=>None,
            _=>return Err(problem("cutoff requires a native result")),
        };
        let summary = json!({
            "status": "Completed", "height": height, "seed": SEED,
            "cid": result.map(|row|row.cid), "physical_id": result.map(|row|row.block_hash), "native_hash": tip.block.native_hash,
            "state_root": tip.block.state.root()?, "position": tip.position,
            "virtual_cutoff_us": self.now.tick, "worker_count": self.workers.len(),
            "pending_events": self.events.len(),
        });
        self.log("SmokeComplete", None, summary.clone())?;
        durable_file(
            &self.root.join("summary.json"),
            &serde_json::to_vec_pretty(&summary)?,
        )?;
        Ok(())
    }
}

fn selected_branch(result: &BridgeResult) -> u64 {
    result.result().descriptor.plan.session.beta
}

fn d_reader_side(role:usize) -> DReaderSide {
    if role==2 { DReaderSide::A } else { DReaderSide::B }
}

fn id32(bytes: &[u8]) -> M1Result<Id> {
    bytes
        .try_into()
        .map_err(|_| problem("M1 expected a 32-byte identifier"))
}

fn root_hash(ack: &p::Ack) -> M1Result<Hash32> {
    Ok(Hash32::new(id32(&ack.durable_step_hash)?))
}

fn require_lifecycle(ack: &p::Ack, cid: Cid, event: &str) -> M1Result<()> {
    check(ack.effects.iter().filter(|effect| matches!(&effect.kind,
        Some(effect::Kind::Lifecycle(value)) if value.cid == cid.as_bytes() && value.event == event
    )).count() == 1, format!("missing committed {event} lifecycle effect"))
}

fn prepared_from_ack(
    worker: Pid,
    pending: &ActionIntent,
    install: &Install,
    ack: &p::Ack,
) -> M1Result<PreparedRef> {
    let descriptor = &install.descriptor;
    require_lifecycle(ack, descriptor.cid, "prepared")?;
    let ActionKind::Prepare {
        cid,
        instance_ref,
        anchor,
        provenance_ref,
        validation_version,
    } = &pending.kind
    else {
        return Err(problem("wrong pending M1 Prepare action"));
    };
    check(
        *cid == descriptor.cid
            && ack.binding.as_ref().is_some_and(|binding| {
                binding.worker_id == u32::from(worker.get())
                    && binding.member_id == u32::from(worker.member().get())
            }),
        "prepared Ack does not bind the installed program and worker",
    )?;
    let execution_bytes = install.execution.encode_checked()?;
    let root = root_hash(ack)?;
    let execution_ref = Hash32::new(hash_parts(
        b"PoC/M1/verified-execution/v1",
        &[&execution_bytes, root.as_bytes()],
    ));
    Ok(PreparedRef {
        prepare_action: pending.id,
        worker,
        cid: *cid,
        instance_ref: *instance_ref,
        anchor: anchor.clone(),
        config_ref: descriptor.plan.config_ref,
        validation_version: *validation_version,
        execution_ref,
        provenance_ref: *provenance_ref,
    })
}

#[cfg(test)]
mod g4_tests {
    use super::*;
    use crate::m1_smoke::profile::g4_test_support::{build_at, final_for, late_material};
    use commonware_codec::Encode;

    #[test]
    fn resume_closes_a_never_created_program_with_a_durable_guard_receipt() {
        let (_, _, mut manager, install) = g5_route_fixture();
        let cid = install.descriptor.cid;
        let create = manager.dispatchable(0)[0].id;
        assert!(matches!(manager.view().action(create).unwrap().intent.kind, ActionKind::Create { .. }));
        let position = ReplayPosition { key_us: 88_037_000, kind: ReplayKind::Espresso, index: ReplayIndex::Espresso(278) };
        let input = VerifiedReplayInput {
            source: Hash32::new([2; 32]),
            seq: manager.view().next_source_seq(),
            validation_ref: Hash32::new([4; 32]),
            record: poc_viewer_gfr::ReplayRecord {
                position: position.clone(),
                input_ref: InputRef::Espresso(278),
                effects: vec![],
                events: vec![poc_viewer_gfr::LifecycleEvent {
                    position,
                    body: LifecycleBody::SessionClosed {
                        session: install.descriptor.plan.session,
                        reason: CloseReason::Complete,
                    },
                }],
            },
        };
        let PlanOutcome::Planned(delta) = manager.plan(ManagerInput::ConsumeRecord(input), 0).unwrap()
        else { panic!("public close must commit") };
        let dir = std::env::temp_dir().join(format!("rs01-guard-close-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }
        let _cleanup = Cleanup(dir.clone());
        fs::create_dir(dir.join("manager")).unwrap();
        let original = serde_json::to_vec(&json!({"revision":delta.target_revision(),"decision":"Replay"})).unwrap();
        let commit_ref = Hash32::new(hash_parts(b"PoC/M1/manager-commit/v1", &[&original]));
        let record = format!("manager/{:04}.json", delta.target_revision());
        durable_file(&dir.join(&record), &original).unwrap();
        let commit = CommitRef::for_delta(&delta, commit_ref);
        manager.accept_commit(delta, commit).unwrap();
        assert_eq!(manager.view().action(create).unwrap().status, ActionStatus::Cancelled);
        let pending = manager.dispatchable(0);
        assert_eq!(pending.len(), 1);
        let close = pending[0].clone();
        let at = Key { tick: 88_038_000, wave: 1, tie: [0; 32], id: 84_553 };
        assert!(persist_guard_only_close(&dir, &manager, &close, at, true).is_err());
        let (receipt, path) = persist_guard_only_close(&dir, &manager, &close, at, false).unwrap();
        let bytes = fs::read(dir.join(path)).unwrap();
        let witness: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(witness["manager_commit"], json!({"path":record,"commit_ref":commit_ref}));
        assert_eq!(witness["event_id"], at.id);
        assert_eq!(witness["action"], action_id(close.id));
        assert_eq!(witness["cid"], json!(cid));
        assert_eq!(receipt.outcome, ReceiptOutcome::Closed { instance_ref: None });
        assert_eq!(receipt.receipt_ref, Hash32::new(hash_parts(b"PoC/M1/guard-only-close/v1", &[&bytes])));

        let PlanOutcome::Planned(delta) = manager.plan(ManagerInput::Receipt(receipt.clone()), 0).unwrap()
        else { panic!("guard-only Close receipt must be accepted") };
        let commit = CommitRef::for_delta(&delta, receipt.receipt_ref);
        manager.accept_commit(delta, commit).unwrap();
        assert_eq!(manager.view().action(close.id).unwrap().status, ActionStatus::Applied);
        assert_eq!(manager.view().program(cid).unwrap().phase, Phase::Terminated);
        assert!(manager.dispatchable(0).is_empty());
        assert!(!dir.join("root-step").exists());
    }

    #[test]
    fn resume_rejects_mismatched_original_evidence() {
        let first_hash = Hash32::new([1; 32]);
        let parent = Hash32::new([2; 32]);
        let sources = BoundaryBatchSources {
            positions: BTreeMap::from([("gpos".to_owned(), (1, 70))]),
            rows: BTreeMap::from([((1, 69), (first_hash, parent))]),
        };
        let signed = SignedBatchRange {
            first: 69, last: 70, gpos: "gpos".to_owned(),
            commitment: Hash32::new([3; 32]), first_native_hash: first_hash,
        };
        assert!(sources.classify_range(signed.clone()).is_ok());
        assert!(sources.classify_range(SignedBatchRange { last: 71, ..signed.clone() }).is_err());
        assert!(sources.classify_range(SignedBatchRange { first_native_hash: parent, ..signed }).is_err());

        assert!(require_original_cut_attachment(true).is_ok());
        assert!(require_original_cut_attachment(false).is_err());

        let event = json!({"block":32,"tx":0,"log":1});
        assert_eq!(finalized_control_position(&event, 32, 0).unwrap(), L1Position { block:32, tx:0, log:1 });
        assert!(finalized_control_position(&event, 33, 0).is_err());
        assert!(finalized_control_position(&event, 32, 1).is_err());
    }

    #[test]
    fn resume_same_tick_wake_preserves_each_new_cid_join_bound() {
        let (_, _, manager, install) = g5_route_fixture();
        let assigned_at = 74_001_000;
        let cid = install.descriptor.cid;
        let create = &manager.dispatchable(11_012_000).into_iter()
            .find(|action| matches!(action.kind, ActionKind::Create { .. })).unwrap().kind;
        let pause = ActionKind::Pause { cid, instance_ref: Hash32::new([4; 32]) };
        let next_cid = Cid::new(Hash32::new([5; 32]));
        let mut regular = install.descriptor.clone();
        regular.cid = next_cid;
        let create_regular = ActionKind::Create { descriptor: regular, provenance_ref: Hash32::new([6; 32]) };
        let bounds = (0..5).map(|member| {
            BTreeMap::from([
                (cid, assigned_at + 1_000 + member * STARTUP_SKEW_US),
                (next_cid, assigned_at + 11_001_000 + member * STARTUP_SKEW_US),
            ])
        }).collect::<Vec<_>>();
        for (at, expected) in [
            (assigned_at, 0),
            (assigned_at + 7_000, 3),
            (assigned_at + 10_000, 4),
            (assigned_at + 13_000, 5),
        ] {
            assert_eq!(bounds.iter().filter(|worker| join_dispatchable(worker, create, at)).count(), expected);
            assert!(bounds.iter().all(|worker| join_dispatchable(worker, &pause, at)));
            assert!(bounds.iter().all(|worker| !join_dispatchable(worker, &create_regular, at)));
        }
    }

    #[test]
    fn final_capacity_hub_classifies_retention_without_relabeling_bad_evidence() {
        use poc_publication_bridge::BridgeError;
        use poc_publisher::{PublisherError, StoreError};
        use poc_session_manager::{CapacityKind, ManagerError};
        assert!(long_capacity_error(&BridgeError::RetainedCapacity {
            resource:"StopLedger snapshots", limit:4, actual:5,
        }));
        assert!(long_capacity_error(&PublisherError::Store(StoreError::SnapshotCapacity{limit:4,actual:5})));
        assert!(long_capacity_error(&ManagerError::Capacity {kind:CapacityKind::Records,limit:20_481}));
        assert!(!long_capacity_error(&ManagerError::Capacity {kind:CapacityKind::Events,limit:64}));
        assert!(!long_capacity_error(&BridgeError::Capacity));
        assert!(!long_capacity_error(&BridgeError::InvalidResult));
        assert!(!long_capacity_error(&PublisherError::Store(StoreError::Checksum)));
    }

    #[test]
    fn g5_ready_releases_original_route_to_first_real_worker_ingress() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(g5_ready_release)
            .unwrap()
            .join()
            .unwrap();
    }

    fn g5_ready_release() {
        use crate::native_replica::tests::{G5Peer, leader_ack};
        let (inputs, config, mut manager, mut install) = g5_route_fixture();
        let cid = install.descriptor.cid;
        let root = (0..u64::MAX)
            .map(|i| {
                std::env::temp_dir().join(format!("g5-ready-release-{}-{i}", std::process::id()))
            })
            .find(|path| fs::create_dir(path).is_ok())
            .unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let leader_root = root.join("leader");
        let follower_root = root.join("follower");
        let manager_root = root.join("manager");
        fs::create_dir(&leader_root).unwrap();
        fs::create_dir(&manager_root).unwrap();

        let leader_material =
            ReadyMaterial::prepare(inputs.clone(), &install, Pid::new(0).unwrap()).unwrap();
        let sent = leader_ack(&leader_root, config.clone(), leader_material, 11 * SECOND);
        let originals = sent
            .effects
            .iter()
            .filter_map(|effect| match &effect.kind {
                Some(effect::Kind::Send(frame))
                    if frame.dst_member_id == 1
                        && matches!(
                            p::Channel::try_from(frame.channel),
                            Ok(p::Channel::Body | p::Channel::Vote)
                        ) =>
                {
                    Some((frame.message_id.clone(), frame.clone()))
                }
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(originals.len(), 2);
        let clock = |ack: &p::Ack| {
            let rows: Vec<Value> = serde_json::from_slice(&ack.runtime_events_json).unwrap();
            let snapshot = &rows
                .iter()
                .find(|row| row["caller"] == "manager/clock")
                .unwrap()["snapshot"];
            RouteClock::from_snapshot(snapshot["tick_us"].as_u64().unwrap(), snapshot).unwrap()
        };
        let source = RoutePeer {
            config: Some(&config),
            launched: true,
            terminal: false,
            clock: Some(clock(&sent)),
        };
        let missing = RoutePeer {
            config: None,
            launched: false,
            terminal: false,
            clock: None,
        };
        let due = Key {
            tick: 11_012_000,
            wave: 0,
            tie: [0; 32],
            id: 10,
        };
        let dest = 1;
        let mut held = HeldRoutes::new();
        for envelope in originals.values() {
            let route = (0, dest, envelope.channel);
            let frame = RoutedInput::from_sender_ack(envelope.clone(), &sent).unwrap();
            let assigned = assigned_route(&manager, cid, due.tick);
            assert_eq!(
                route_decision(route, &frame, source, missing, due.tick, true, assigned).unwrap(),
                RouteDecision::Hold
            );
            assert!(hold_original(held.entry(dest).or_default(), route, frame, due).unwrap());
        }
        assert!(!follower_root.exists());

        let commit = |manager: &mut Manager, local_time, input| {
            let PlanOutcome::Planned(delta) = manager.plan(input, local_time).unwrap() else {
                panic!("expected actual Manager decision")
            };
            let bytes = format!("{:?}", delta.cause()).into_bytes();
            durable_file(
                &manager_root.join(format!("{}.bin", delta.target_revision())),
                &bytes,
            )
            .unwrap();
            let receipt = CommitRef::for_delta(
                &delta,
                Hash32::new(hash_parts(b"G5/manager/test", &[&bytes])),
            );
            manager.accept_commit(delta, receipt).unwrap();
        };
        let create = manager
            .dispatchable(due.tick)
            .into_iter()
            .find(|action| matches!(&action.kind, ActionKind::Create { .. }))
            .unwrap()
            .id;
        let instance = Hash32::new([4; 32]);
        commit(
            &mut manager,
            due.tick,
            ManagerInput::Receipt(ActionReceipt {
                id: create,
                receipt_ref: instance,
                outcome: ReceiptOutcome::Created {
                    instance_ref: instance,
                },
            }),
        );
        fs::create_dir(&follower_root).unwrap();
        install.prepared_at_us = 11_013_000;
        let member = Pid::new(dest as u8).unwrap();
        let material = ReadyMaterial::prepare(inputs, &install, member).unwrap();
        let mut follower = G5Peer::open(&follower_root, config.clone(), dest, material);
        crate::ControlledDriver::run_async(
            commonware_runtime::tokio::Config::default()
                .with_storage_directory(follower_root.join("native")),
            config.profile(dest),
            async |driver| {
                driver.configure_witness(config.witness(dest)?, &follower_root.join("witness"))?;
                driver.enable_native_clock_audit();
                let sampled = follower.calibrate(driver, 11_013_000, 1).await?;
                commit(
                    &mut manager,
                    clock(&sampled).local as u64,
                    ManagerInput::ClockReady {
                        generation: 1,
                        basis_ref: root_hash(&sampled).unwrap(),
                    },
                );
                let prepare = manager
                    .dispatchable(11_013_000)
                    .into_iter()
                    .find(|action| matches!(&action.kind, ActionKind::Prepare { .. }))
                    .unwrap()
                    .clone();
                assert!(prepared_from_ack(member, &prepare, &install, &sampled).is_err());
                let (_, ready) = follower
                    .step(driver, 11_014_000, input::Kind::DriveReady(p::Empty {}))
                    .await?;
                assert_eq!(ready.durable_step_sequence, 3);
                let installation = prepared_from_ack(member, &prepare, &install, &ready).unwrap();
                assert!(take_ready_routes(&mut held, dest, &manager, &installation).is_none());
                let current = clock(&ready);
                commit(
                    &mut manager,
                    current.local as u64,
                    ManagerInput::PreparationCompleted(installation.clone()),
                );
                commit(
                    &mut manager,
                    current.local as u64,
                    ManagerInput::Schedule(install.descriptor.plan.session.clone()),
                );
                let (events, other) =
                    take_ready_routes(&mut held, dest, &manager, &installation).unwrap();
                assert_eq!(events.len(), 2);
                assert!(other.is_empty());
                assert!(take_ready_routes(&mut held, dest, &manager, &installation).is_none());
                let destination = RoutePeer {
                    config: Some(&config),
                    launched: true,
                    terminal: false,
                    clock: Some(current),
                };
                let mut receipts = Vec::new();
                for (index, event) in events.into_iter().enumerate() {
                    let Event::Deliver(route, frame) = event else {
                        panic!("ordinary delivery required")
                    };
                    let tick = 11_015_000 + index as u64;
                    assert_eq!(frame.held_at, Some(due));
                    assert_eq!(frame.source_head, root_hash(&sent).unwrap());
                    assert_eq!(
                        (frame.source_step, frame.source_event),
                        (sent.logical_step_id, sent.event_id)
                    );
                    assert_eq!(
                        route_decision(
                            route,
                            &frame,
                            source,
                            destination,
                            tick,
                            true,
                            assigned_route(&manager, cid, current.local as u64)
                        )
                        .unwrap(),
                        RouteDecision::Deliver
                    );
                    let original = &originals[&frame.envelope.message_id];
                    let (grant, ack) = follower.step(driver, tick, frame.into_deliver()).await?;
                    assert_eq!(
                        grant.input.unwrap().kind,
                        Some(input::Kind::Deliver(original.clone()))
                    );
                    let audit: Value =
                        serde_json::from_slice(&ack.application_events_json).unwrap();
                    let received = audit["network"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| {
                            row["event"] == "receive"
                                && row["message_id"] == json!(original.message_id)
                                && row["attempt"] == original.attempt
                        })
                        .count();
                    assert_eq!(received, 1);
                    let local = clock(&ack).local;
                    assert!(local > due.tick as i64);
                    for pair in audit["work"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| row["event"] == "proposal_received")
                    {
                        assert_eq!(pair["local_time_us"], local);
                        receipts.push(local);
                    }
                    assert!(
                        !ack.effects
                            .iter()
                            .any(|effect| matches!(effect.kind, Some(effect::Kind::Sign(_))))
                    );
                }
                assert_eq!(receipts, vec![11_015_001 + config.profile(dest).epsilon_us]);
                Ok(())
            },
        )
        .unwrap();
    }

    fn g5_route_fixture() -> (PublicInputs, Arc<Resolved>, Manager, Install) {
        let inputs = PublicInputs::fixture().unwrap();
        let plans = inputs.plans().unwrap();
        let genesis = &inputs.genesis.anchor;
        let poc_authorization::PlanOutcome::Ready(plan) = plans.resolve(
            &PlanInput {
                cause: BoundaryCause::Genesis,
                session: SessionId { beta: 0, r: 0 },
                source_region: None,
                window: Window {
                    h_min: 1,
                    h_max: 10,
                },
                reference_block: genesis.block.clone(),
            },
            &Reference(genesis),
        ) else {
            panic!("fixture genesis plan");
        };
        let descriptor = plans.descriptor(&plan, genesis).unwrap();
        let cfg = Arc::new(Resolved::normal(&plans, &descriptor).unwrap());
        let manager = Manager::new(
            ManagerBinding {
                manager_id: Hash32::new([1; 32]),
                worker: Pid::new(1).unwrap(),
                public_config: inputs.config.reference().unwrap(),
                gfr_source: Hash32::new([2; 32]),
                preparation_version: 1,
            },
            inputs.config.clone(),
            VerifiedGenesis {
                descriptor: descriptor.clone(),
                source_ref: Hash32::new([3; 32]),
            },
        )
        .unwrap();
        let install = Install {
            descriptor,
            execution: inputs.genesis.clone(),
            history: vec![],
            prepared_at_us: 11 * SECOND,
            projected_l1_lag_us: None,
            plan_basis: None,
            resume_cut: None,
            resume_cut_digest: None,
        };
        (inputs, cfg, manager, install)
    }

    #[test]
    fn g5_route_preserves_only_the_original_assignment_bound_obligation() {
        let (inputs, cfg, manager, install) = g5_route_fixture();
        let cid = install.descriptor.cid;
        let material = ReadyMaterial::prepare(inputs, &install, Pid::new(0).unwrap()).unwrap();
        let body = build_at(&material, &[], 1);
        let cid_bytes = cfg.cid.to_vec();
        let digest = body.digest().unwrap();
        let body = p::BodyPacket {
            kind: Some(p::body_packet::Kind::Push(p::BodyPush {
                cid: cid_bytes,
                block_bytes: body.encode_checked().unwrap(),
            })),
        };
        let envelope = native_network::PacketFactory::new(cfg.clone(), 0)
            .packet(
                1,
                p::Channel::Body,
                body.encode_to_vec(),
                false,
                Some(p::envelope::Provenance::Body(p::BodyProvenance {
                    content_id: digest.into_bytes().to_vec(),
                    request_id: 0,
                })),
            )
            .unwrap();
        let frame = |envelope| RoutedInput {
            envelope,
            source_step: 17,
            source_event: 19,
            source_head: Hash32::new([4; 32]),
            held_at: None,
        };
        let route = (0, 1, p::Channel::Body as i32);
        let clock = Some(RouteClock {
            tick: 11 * SECOND,
            local: 11 * SECOND as i64,
            lease_end: 12 * SECOND,
        });
        let src = RoutePeer {
            config: Some(&cfg),
            launched: true,
            terminal: false,
            clock,
        };
        let missing = RoutePeer {
            config: None,
            launched: false,
            terminal: false,
            clock: None,
        };
        let installed = RoutePeer {
            config: Some(&cfg),
            launched: true,
            terminal: false,
            clock,
        };
        let due = Key {
            tick: 11_005_000,
            wave: 0,
            tie: [0; 32],
            id: 20,
        };
        let assignment = assigned_route(&manager, cid, due.tick);
        assert!(assignment);
        assert!(!assigned_route(
            &manager,
            Cid::new(Hash32::new([5; 32])),
            due.tick
        ));
        assert!(!assigned_route(&manager, cid, cfg.base.stop as u64));
        let original = frame(envelope.clone());
        assert_eq!(
            route_decision(route, &original, src, missing, due.tick, true, assignment).unwrap(),
            RouteDecision::Hold
        );
        assert!(matches!(
            route_decision(route, &original, src, missing, due.tick, true, false).unwrap(),
            RouteDecision::Drop(_)
        ));

        let mut queue = vec![];
        assert!(hold_original(&mut queue, route, original, due).unwrap());
        let mut duplicate = envelope.clone();
        duplicate.attempt += 1;
        assert!(!hold_original(&mut queue, route, frame(duplicate), due).unwrap());
        let mut conflicting = envelope.clone();
        conflicting.payload_bytes.push(0);
        assert!(hold_original(&mut queue, route, frame(conflicting), due).is_err());
        assert_eq!(queue.len(), 1);
        let (released_route, retained) = queue.pop().unwrap();
        assert_eq!(released_route, route);
        assert_eq!(retained.held_at, Some(due));
        assert_eq!(retained.source_step, 17);
        assert_eq!(retained.source_event, 19);
        assert_eq!(retained.envelope.encode_to_vec(), envelope.encode_to_vec());
        assert!(queue.is_empty());
        let tick = due.tick + 10_000;
        assert_eq!(
            route_decision(route, &retained, src, installed, tick, true, assignment).unwrap(),
            RouteDecision::Deliver
        );
        let mut wrong_config = (*cfg).clone();
        wrong_config.run_id = [5; 32];
        for (destination, linked) in [
            (
                RoutePeer {
                    terminal: true,
                    ..installed
                },
                true,
            ),
            (
                RoutePeer {
                    clock: None,
                    ..installed
                },
                true,
            ),
            (
                RoutePeer {
                    clock: Some(RouteClock {
                        tick,
                        local: cfg.base.stop,
                        lease_end: tick + 1,
                    }),
                    ..installed
                },
                true,
            ),
            (
                RoutePeer {
                    clock: Some(RouteClock {
                        tick,
                        local: 11 * SECOND as i64,
                        lease_end: tick,
                    }),
                    ..installed
                },
                true,
            ),
            (
                RoutePeer {
                    config: Some(&wrong_config),
                    ..installed
                },
                true,
            ),
            (missing, true),
            (installed, false),
        ] {
            assert!(matches!(
                route_decision(route, &retained, src, destination, tick, linked, assignment)
                    .unwrap(),
                RouteDecision::Drop(_)
            ));
        }
    }

    #[test]
    fn g4_committed_ancestor_uses_covering_tip_final_and_result_ref() {
        let root =
            std::env::temp_dir().join(format!("poc-g4-covering-result-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        fs::create_dir(root.join("results")).unwrap();
        // Real Publisher and authoritative GFR, with deterministic fixture
        // L1 and four Commonware fixture signatures per certificate.
        let mut public = Public::new(&root, true, true).unwrap();
        let l1_until = |public: &mut Public, tick| {
            let next = public
                .public_l1()
                .finalized_tip()
                .map_or(0, |tip| tip.height as usize + 1);
            let headers = public
                .inputs
                .l1
                .rows
                .iter()
                .skip(next)
                .take_while(|row| row.finalized_at_us <= tick)
                .map(|row| row.header.clone())
                .collect::<Vec<_>>();
            for header in headers {
                public.deliver_anvil(&json!({
                    "number":header.height, "timestamp":header.timestamp_s, "events":[],
                    "hash":format!("0x{}",poc_types::hex(header.hash.as_bytes())),
                    "header_and_transactions":{"parentHash":format!("0x{}",poc_types::hex(header.parent_hash.as_bytes()))}
                })).unwrap();
            }
        };
        l1_until(&mut public, 13 * SECOND);
        let a = initial_descriptor(&public.replay).unwrap().clone();
        let material_a = ReadyMaterial::prepare(
            public.inputs.clone(),
            &public.install(a.clone(), vec![], 13 * SECOND).unwrap(),
            Pid::new(0).unwrap(),
        )
        .unwrap();
        let config_a = Resolved::normal(&public.finality.0, &a).unwrap();
        let first = build_at(&material_a, &[], 1);
        let proof = final_for(&config_a, &first, 1).encode().to_vec();
        let result = public.result(a, vec![first], proof).unwrap();
        let submitted = public.propose(result, 13 * SECOND + 1_000).unwrap();
        public.finalize(submitted, 13 * SECOND + 2_000).unwrap();
        public.advance().unwrap();

        l1_until(&mut public, 24 * SECOND);
        let regular = public.heartbeat(24 * SECOND + 1_000, None).unwrap();
        public
            .finalize_heartbeat(regular, 24 * SECOND + 2_000)
            .unwrap();
        public.advance().unwrap();

        let (_, config_b, mut material_b) = late_material();
        assert_eq!(
            initial_descriptor(&public.replay).unwrap(),
            &material_b.descriptor
        );
        material_b.refresh(27 * SECOND).unwrap();
        let h14 = build_at(&material_b, &[], 14);
        let h17 = build_at(&material_b, std::slice::from_ref(&h14), 17);
        let proof = final_for(&config_b, &h17, 2).encode().to_vec();
        let result = public
            .result(
                material_b.descriptor,
                vec![h14.clone(), h17.clone()],
                proof.clone(),
            )
            .unwrap();
        let source = result.key();
        let result_path = root.join("results/17.bin");
        durable_file(&result_path, &result.encode_store()).unwrap();
        l1_until(&mut public, 27 * SECOND);
        let submitted = public.propose(result.clone(), 27 * SECOND + 1_000).unwrap();
        let recorded = public.finalize(submitted, 27 * SECOND + 2_000).unwrap();
        let (before, records) = public.advance().unwrap();
        assert_eq!(before, 1);
        assert_eq!(recorded["physical_id"], json!(source.block_hash));
        assert!(records.iter().flat_map(|(_, delivery)| &delivery.record().effects).any(|effect|
            matches!(effect, ReplayEffect::Append { first: 2, last: 17, source: GlobalSource::Regional(key) } if *key == source)
        ));
        let state = public.replay.public_state();
        let h14_row = &state.entries[13];
        let h17_row = &state.entries[16];
        assert_eq!(h14_row.position, h17_row.position);
        assert_eq!(h14_row.source, GlobalSource::Regional(source));
        assert_eq!(h17_row.source, GlobalSource::Regional(source));
        let id14 = h14.digest().unwrap();
        assert_ne!(id14, source.block_hash);
        assert_eq!(h14_row.block.physical_digest, Some(id14));
        assert_eq!(h17_row.block.physical_digest, Some(source.block_hash));
        assert_eq!(
            covering_result_path(&root, &state.entries, source).unwrap(),
            result_path
        );
        assert!(!root.join("results/14.bin").exists());
        assert_eq!(state.publications.results[&source].q_avail, Some(2));
        assert_eq!(
            BridgeResult::decode_store(&fs::read(&result_path).unwrap())
                .unwrap()
                .result()
                .final_proof,
            proof
        );
        for (row, parent) in [(h14_row, h14.parent), (h17_row, h17.parent)] {
            for finalized in [Some(&result), None] {
                assert_eq!(
                    accepted_physical_parent(&root, state, row, finalized).unwrap(),
                    parent
                );
            }
        }

        let mut sibling = h14.clone();
        sibling.transactions.clear();
        let sibling_id = sibling.digest().unwrap();
        assert_ne!(sibling_id, id14);
        let mut wrong_row = h14_row.clone();
        wrong_row.block.physical_digest = Some(sibling_id);
        assert!(accepted_physical_parent(&root, state, &wrong_row, Some(&result)).is_err());
        let mut wrong_path = result.result().clone();
        wrong_path.chain[0] = sibling;
        let wrong_path = BridgeResult::new(wrong_path).unwrap();
        assert_eq!(wrong_path.key(), source);
        assert!(accepted_physical_parent(&root, state, h14_row, Some(&wrong_path)).is_err());

        let other_cid = Cid::new(Hash32::new(config_a.cid));
        wrong_row = h14_row.clone();
        wrong_row.source = GlobalSource::Regional(ResultKey {
            cid: other_cid,
            ..source
        });
        assert!(accepted_physical_parent(&root, state, &wrong_row, Some(&result)).is_err());
        let mut wrong_proof = result.result().clone();
        wrong_proof.final_proof[0] ^= 1;
        let wrong_proof = BridgeResult::new(wrong_proof).unwrap();
        assert_eq!(wrong_proof.key(), source);
        assert!(accepted_physical_parent(&root, state, h14_row, Some(&wrong_proof)).is_err());
    }

    #[test]
    fn g4_publication_selects_actual_finalized_tip_and_sparse_digest_path() {
        let (inputs, config, mut material) = late_material();
        material.refresh(28 * SECOND).unwrap();
        let first = build_at(&material, &[], 14);
        let second = build_at(&material, std::slice::from_ref(&first), 17);
        let selected = &material.descriptor;
        let proof = |body: &PhysicalBlock, view| p::ProofObserved {
            cid: config.cid.to_vec(),
            epoch: 1,
            view,
            payload_digest: body.digest().unwrap().into_bytes().to_vec(),
            finalization_bytes: final_for(&config, body, view).encode().to_vec(),
        };
        let mut regional = Regional::default();
        let second_digest = second.digest().unwrap().into_bytes();
        regional.proofs.insert(second_digest, proof(&second, 2));
        regional.bodies.insert(17, second.clone());
        assert!(regional.finalized_chain(selected, 11).unwrap().is_none());
        regional.bodies.insert(14, first.clone());
        let (chain, proof_second) = regional.finalized_chain(selected, 11).unwrap().unwrap();
        assert_eq!(chain, vec![first.clone(), second.clone()]);
        assert!(NativeFinality(inputs.plans().unwrap()).check(
            selected,
            &second,
            &proof_second.finalization_bytes
        ));

        let first_digest = first.digest().unwrap().into_bytes();
        regional.proofs.insert(first_digest, proof(&first, 1));
        let (chain, _) = regional.finalized_chain(selected, 11).unwrap().unwrap();
        assert_eq!(chain, vec![first.clone()]);
        let (chain, _) = regional.finalized_chain(selected, 15).unwrap().unwrap();
        assert_eq!(chain, vec![first, second]);
        assert!(regional.finalized_chain(selected, 21).unwrap().is_none());
    }
}
