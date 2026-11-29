//! External routing choices over real, immutable objects offered by the Hub.

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    PortResult,
    api::{Delivery, FileRef, Hash32, L1Lane, L1Position, ReaderId, ResumePair, TxIntent, VERSION},
    config::{BoundInput, EspressoMode, FaultOperation, Freeze, ServiceRole, Trigger},
};
use crate::m1_smoke::{
    check,
    force_suite::{
        config::{decode_sha, reference_bytes},
        request::Inclusion,
    },
    problem,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Route {
    Pass,
    HoldUntilBlock { block: u64 },
    HoldUntilTick { tick_us: u64 },
}

pub(crate) struct Decision {
    pub route: Route,
    pub receipts: Vec<Receipt>,
    pub ordering: Vec<OrderingChange>,
    pub restart: Option<RestartRequest>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct OrderingChange {
    pub mode: EspressoMode,
    pub tick_us: u64,
    pub cause: Delivery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    Hit,
    Release,
    Miss,
}

#[derive(Serialize)]
pub(crate) struct Receipt {
    pub schema_version: u16,
    pub run_id: String,
    pub case_id: String,
    pub plan: FileRef,
    pub tick_us: u64,
    pub delivery: Option<Delivery>,
    pub status: Status,
    pub reason: &'static str,
    pub route: Route,
    pub object: Option<Value>,
}

pub(crate) enum Observation<'a> {
    Tx {
        next_block: u64,
        origin: Delivery,
        intent: &'a TxIntent,
        class: TxClass,
    },
    ResumeFinalized {
        pair: &'a ResumePair,
        activation_us: u64,
    },
    ResumeActivated {
        pair: &'a ResumePair,
        branch: u64,
        anchor_height: u64,
        anchor_native_hash: Hash32,
        raw_ref: &'a FileRef,
    },
    BatchAccepted {
        batch: &'a AcceptedBatch,
    },
    ReaderOffer {
        origin: Delivery,
        reader: ReaderId,
        object: ReaderObject,
        raw_ref: &'a FileRef,
    },
    OrderingOffer {
        origin: Delivery,
        empty_heartbeat: bool,
        raw_ref: &'a FileRef,
    },
    OrderingFinalized {
        offer_event_id: Option<u64>,
        q: u64,
        theta_us: u64,
        message_count: usize,
        raw_ref: &'a FileRef,
    },
    /// Notify only after submitting the original signed RESUME to the actual gateway.
    ResumeReleased {
        intent: &'a TxIntent,
        release_ref: &'a FileRef,
    },
    /// Notify the actual emitted/handled recheck of the durable original outbox.
    ResumeReconciled {
        intent: &'a TxIntent,
        reconcile_ref: &'a FileRef,
    },
    OrderingTransitionApplied {
        change: OrderingChange,
        raw_ref: &'a FileRef,
    },
    ReaderResumeApplied {
        reader: ReaderId,
        pair: &'a ResumePair,
        application_ref: &'a FileRef,
    },
    RestartPoint {
        reader: ReaderId,
        phase: RestartPhase,
        pair: &'a ResumePair,
        checkpoint: &'a FileRef,
        recovered: Option<&'a RecoveredBatch>,
    },
    Restarted {
        request: &'a RestartRequest,
        loaded_checkpoint: &'a FileRef,
        raw_ref: &'a FileRef,
    },
    Clock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "range", rename_all = "snake_case")]
pub(crate) enum TxClass {
    Other,
    Resume,
    /// The caller read the real authorized outbox or directed release and validated its signed request.
    VerifiedResume {
        target_height: u64,
    },
    Batch(BatchRange),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct BatchRange {
    pub branch: u64,
    pub first: u64,
    pub last: u64,
    pub parent_native_hash: Hash32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct AcceptedBatch {
    pub position: L1Position,
    pub tx_hash: Hash32,
    pub first: u64,
    pub last: u64,
    pub commitment: Hash32,
    pub raw_ref: FileRef,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MaterialPhase {
    Fill,
    FirstChild,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RestartPhase {
    BeforeCut,
    AfterApply,
    AfterFirstBatch,
}

#[derive(Clone)]
pub(crate) struct RecoveredBatch {
    pub accepted: AcceptedBatch,
    pub branch: u64,
    pub parent_native_hash: Hash32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct RestartRequest {
    pub reader: ReaderId,
    pub phase: RestartPhase,
    pub point: Delivery,
    pub checkpoint: FileRef,
    pub position: L1Position,
    pub control_tx_hash: Hash32,
    pub control_receipt: FileRef,
    pub recovered_batch: Option<FileRef>,
    pub application_ref: Option<FileRef>,
}

struct PendingRestart {
    request: RestartRequest,
    completed: Option<FileRef>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "stream", rename_all = "snake_case")]
pub(crate) enum ReaderObject {
    Cut {
        position: L1Position,
        tx_hash: Hash32,
    },
    L1 {
        block: u64,
        block_hash: Hash32,
    },
    Watermark {
        q: u64,
        theta_us: u64,
    },
    Da {
        commitment: Hash32,
    },
    ResumeDependency {
        position: L1Position,
        tx_hash: Hash32,
        height: u64,
        phase: MaterialPhase,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResumeStream {
    Cut,
    L1,
    Watermark,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    OldBatchDrainOnly,
    DeferResumeOneBlock {
        reference_first_block: u64,
    },
    HoldRecoveryBatch {
        release_block: u64,
    },
    HoldResumeReader {
        reader: ReaderId,
        stream: ResumeStream,
        until_tick_us: u64,
    },
    HoldAcceptedDa {
        readers: Vec<ReaderId>,
        covers_height: u64,
        until_tick_us: u64,
    },
    HoldAuthorizedResume {
        target_height: u64,
        release_block: u64,
        #[serde(default)]
        directed_only: bool,
        directed_authorization: Option<DirectedAuthorization>,
    },
    HoldResumeMaterial {
        reader: ReaderId,
        phase: MaterialPhase,
        until_tick_us: u64,
    },
    RestartReader {
        reader: ReaderId,
        phase: RestartPhase,
    },
    BatcherRestartBoundary { phase: X02Phase, first_height: u64, after_reopen_batch_id: u64 },
    HeartbeatWindows {
        sustained_from_us: u64,
        reconcile: Option<ReconcilePlan>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectedAuthorization {
    raw_tx_sha256: String,
    request_sha256: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReconcilePlan {
    not_before_us: u64,
    restore_us: u64,
}

struct ReconcileRun {
    cause: Delivery,
    identity: Value,
    release_ref: FileRef,
    stop_tick: Option<u64>,
    stopped: Option<(Delivery, FileRef)>,
    restored: Option<(Delivery, FileRef)>,
    reconciled: bool,
}

impl ReconcileRun {
    fn context(&self) -> Value {
        json!({"cause":self.cause, "original":self.identity, "release_ref":self.release_ref,
               "stop_tick_us":self.stop_tick})
    }
}

fn strictly_after(after: Delivery, before: Delivery) -> bool {
    (after.delivered_tick_us, after.causal_wave) > (before.delivered_tick_us, before.causal_wave)
}

fn resume_identity(intent: &TxIntent) -> Value {
    json!({"lane":intent.lane, "action_id":intent.action_id, "tx_hash":intent.tx_hash,
           "nonce":intent.nonce, "raw_tx_ref":intent.raw_tx_ref, "request_or_job_ref":intent.request_or_job_ref})
}

/// Static selection. The real RS03 Batcher verifies the stage and supplies the hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum X02Phase { DaBytesWithoutReceipt, IncludedBeforeReconcile }

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct X02Arm { pub phase: X02Phase, pub first_height: u64 }

#[derive(Deserialize)]
struct Invocation {
    run_id: String,
    case_id: Option<String>,
    scenario: Option<FileRef>,
    boundary_plan_ref: Option<FileRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    schema_version: u16,
    case_id: String,
    rule: Rule,
    scenario_sha256: Option<String>,
    old_batch_drain: Option<OldBatchDrain>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum OldBatchDrain {
    FirstCommittedFifoRange {
        reopen_batch_id: u64,
        service: ServiceRole,
    },
}

impl OldBatchDrain {
    fn validate(self, input: &BoundInput) -> PortResult<()> {
        let Self::FirstCommittedFifoRange {
            reopen_batch_id,
            service,
        } = self;
        check(
            matches!(service, ServiceRole::Batcher | ServiceRole::Certifier)
                && input.profile.sequence_window_blocks == 28
                && matches!(input.scenario.end.freeze, Freeze::None {}),
            "old-batch drain requires an N28 Batcher or Certifier outage",
        )?;
        let mut edges = input.scenario.fault_batches.iter().flat_map(|batch| {
            batch.operations.iter().filter_map(move |op| match op {
                FaultOperation::Service { role, running } if *role == service => {
                    Some((batch.id, matches!(batch.trigger, Trigger::Tick { .. }), *running))
                }
                _ => None,
            })
        });
        check(
            matches!(edges.next(), Some((stop, true, false)) if stop < reopen_batch_id)
                && edges.next() == Some((reopen_batch_id, true, true))
                && edges.next().is_none(),
            "old-batch drain restore differs from the original Scenario",
        )?;
        Ok(())
    }
}

#[derive(PartialEq)]
struct Control {
    pair: ResumePair,
    activation_us: u64,
}

#[derive(PartialEq, Serialize)]
struct Anchor {
    pair: ResumePair,
    branch: u64,
    anchor_height: u64,
    anchor_native_hash: Hash32,
    raw_ref: FileRef,
}

struct Pending {
    object: Value,
    route: Route,
    released: bool,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum ReaderKey {
    Cut(u64, u64, u64),
    L1(u64),
    Watermark(u64),
    Da,
    ResumeDependency(MaterialPhase, u64, u64),
}

impl ReaderObject {
    fn key(self, origin: Delivery) -> ReaderKey {
        match self {
            Self::Cut { position, .. } => ReaderKey::Cut(position.block, position.tx, position.log),
            Self::L1 { block, .. } => ReaderKey::L1(block),
            Self::Watermark { q, .. } => ReaderKey::Watermark(q),
            Self::Da { .. } => ReaderKey::Da,
            Self::ResumeDependency { phase, height, .. } => {
                ReaderKey::ResumeDependency(phase, height, origin.event_id)
            }
        }
    }
}

struct HeldTx {
    lane: L1Lane,
    action_id: String,
    tx_hash: Hash32,
    nonce: u64,
    pending: Pending,
}

struct Window {
    start: u64,
    end: u64,
    offer: Option<(u64, Value)>,
    finalized: Option<Value>,
    invalid: bool,
    reported: bool,
}

struct Enabled {
    run_id: String,
    case_id: String,
    plan_ref: FileRef,
    rule: Rule,
    old_batch_drain: Option<OldBatchDrain>,
    last_tick: u64,
    hard_end: u64,
    finished: bool,
    control: Option<Control>,
    anchor: Option<Anchor>,
    accepted: Option<AcceptedBatch>,
    tx: Option<HeldTx>,
    readers: BTreeMap<(ReaderId, ReaderKey), Pending>,
    reader_misses: BTreeMap<ReaderId, Value>,
    ordering: BTreeMap<u64, Pending>,
    windows: Vec<Window>,
    ordering_stopped_from: Option<u64>,
    finalized_ordering: BTreeMap<u64, Value>,
    reconcile: Option<ReconcileRun>,
    restart: Option<PendingRestart>,
    material_applied: Option<FileRef>,
    x02_armed_tick: Option<u64>,
    x02_result: Option<(FileRef, FileRef)>,
}

pub(crate) struct Boundary(Option<Enabled>);

struct Note {
    status: Status,
    reason: &'static str,
    route: Route,
    object: Option<Value>,
}

impl Note {
    fn new(status: Status, reason: &'static str, route: Route, object: Value) -> Self {
        Self {
            status,
            reason,
            route,
            object: Some(object),
        }
    }

    fn miss(reason: &'static str, object: Option<Value>) -> Self {
        Self {
            status: Status::Miss,
            reason,
            route: Route::Pass,
            object,
        }
    }
}

impl Boundary {
    pub(crate) fn load(
        attempt: &Path,
        invocation: &FileRef,
        input: &BoundInput,
    ) -> PortResult<Self> {
        let root = attempt.canonicalize()?;
        let doc: Invocation = serde_json::from_slice(&reference_bytes(&root, invocation)?)?;
        check(
            doc.run_id == input.scenario.run_id,
            "boundary invocation run ID mismatch",
        )?;
        let Some(plan_ref) = doc.boundary_plan_ref else {
            return Ok(Self(None));
        };
        check(
            doc.case_id.as_deref() == Some(input.scenario.case_id.as_str()),
            "boundary invocation case mismatch",
        )?;
        let scenario = doc
            .scenario
            .ok_or_else(|| problem("boundary scenario FileRef missing"))?;
        check(
            scenario.sha256 == input.scenario_sha256,
            "boundary invocation scenario mismatch",
        )?;
        reference_bytes(&root, &scenario)?;
        let plan: Plan = serde_json::from_slice(&reference_bytes(&root, &plan_ref)?)?;
        check(
            plan.schema_version == VERSION && plan.case_id == input.scenario.case_id,
            "boundary plan version or case differs",
        )?;
        check(
            plan.old_batch_drain.is_some() == plan.scenario_sha256.is_some()
                && (!matches!(&plan.rule, Rule::OldBatchDrainOnly) || plan.old_batch_drain.is_some()),
            "old-batch drain requires its paired Scenario digest and authorization",
        )?;
        if let Some(drain) = plan.old_batch_drain {
            check(
                plan.scenario_sha256.as_deref() == Some(input.scenario_sha256.as_str()),
                "old-batch drain Scenario digest differs from the original",
            )?;
            drain.validate(input)?;
        }
        let (ordering_stopped_from, windows) = plan.rule.validate(input)?;
        let hard_end = input.scenario.end.hard_end_us;
        Ok(Self(Some(Enabled {
            run_id: doc.run_id,
            case_id: plan.case_id,
            plan_ref,
            rule: plan.rule,
            old_batch_drain: plan.old_batch_drain,
            last_tick: 0,
            hard_end,
            finished: false,
            control: None,
            anchor: None,
            accepted: None,
            tx: None,
            readers: BTreeMap::new(),
            reader_misses: BTreeMap::new(),
            ordering: BTreeMap::new(),
            windows,
            ordering_stopped_from,
            finalized_ordering: BTreeMap::new(),
            reconcile: None,
            restart: None,
            material_applied: None,
            x02_armed_tick: None,
            x02_result: None,
        })))
    }

    /// The Hub calls this with the actual successful service restore and archives its own effects.
    pub(crate) fn old_batch_drain_authorization(
        &self,
        reopen_batch_id: u64,
        service: ServiceRole,
    ) -> Option<&FileRef> {
        let state = self.0.as_ref()?;
        let OldBatchDrain::FirstCommittedFifoRange {
            reopen_batch_id: approved_id,
            service: approved_service,
        } = state.old_batch_drain?;
        (reopen_batch_id == approved_id && service == approved_service && !state.finished)
            .then_some(&state.plan_ref)
    }

    pub(crate) fn observe(&mut self, at: Delivery, input: Observation<'_>) -> PortResult<Decision> {
        let mut notes = Vec::new();
        let mut route = Route::Pass;
        let mut receipts = Vec::new();
        let mut ordering = Vec::new();
        let mut restart = None;
        if let Some(state) = self.0.as_mut() {
            let now = at.delivered_tick_us;
            check(
                !state.finished && (state.last_tick..=state.hard_end).contains(&now),
                "boundary observation out of order or after stop",
            )?;
            check(
                at.produced_tick_us <= now,
                "boundary observation precedes production",
            )?;
            state.last_tick = now;
            state.close_windows(now, &mut notes);
            match input {
                Observation::ResumeReleased { .. }
                | Observation::ResumeReconciled { .. }
                | Observation::OrderingTransitionApplied { .. } => {
                    state.reconcile_observation(at, input, &mut ordering, &mut notes)?;
                }
                Observation::ReaderResumeApplied { .. }
                | Observation::RestartPoint { .. }
                | Observation::Restarted { .. } => {
                    restart = state.followup_observation(at, input, &mut notes)?
                }
                _ => route = state.observe(at, input, &mut notes)?,
            }
            receipts = notes
                .into_iter()
                .map(|note| state.receipt(now, Some(at), note))
                .collect();
        }
        Ok(Decision {
            route,
            receipts,
            ordering,
            restart,
        })
    }

    /// Call after actual committed B1 feedback has reopened the original child.
    pub(crate) fn take_x02_arm(&mut self, receipt: &super::api::FaultReceipt) -> PortResult<Option<X02Arm>> {
        let Some(state) = self.0.as_mut() else { return Ok(None); };
        let Rule::BatcherRestartBoundary { phase, first_height, after_reopen_batch_id } = state.rule
            else { return Ok(None); };
        if receipt.batch_id != after_reopen_batch_id || receipt.status != super::api::FaultStatus::Committed {
            return Ok(None);
        }
        check(!state.finished && receipt.run_id == state.run_id
              && receipt.resolved_tick_us <= state.hard_end, "invalid X02 baseline reopen receipt")?;
        if let Some(previous) = state.x02_armed_tick {
            check(previous == receipt.resolved_tick_us, "X02 baseline reopen receipt changed")?;
            return Ok(None);
        }
        state.x02_armed_tick = Some(receipt.resolved_tick_us);
        Ok(Some(X02Arm { phase, first_height }))
    }

    /// Record the two true owner artifacts after the original process exit and reopen.
    pub(crate) fn record_x02_restart(&mut self, at: Delivery, hit: &FileRef, continuation: &FileRef)
        -> PortResult<Option<Receipt>> {
        let Some(state) = self.0.as_mut() else { return Ok(None); };
        let Rule::BatcherRestartBoundary { phase, first_height, .. } = state.rule else {
            return Ok(None);
        };
        let start = state.x02_armed_tick.ok_or_else(|| problem("X02 continuation has no actual reopen arm"))?;
        let tick = at.delivered_tick_us;
        check(!state.finished && tick >= start && tick >= state.last_tick && tick <= state.hard_end
              && hit.sha256 != continuation.sha256, "X02 continuation lacks original causal evidence")?;
        let refs = (hit.clone(), continuation.clone());
        if let Some(previous) = &state.x02_result {
            check(*previous == refs, "X02 original process evidence changed")?;
            return Ok(None);
        }
        state.x02_result = Some(refs);
        state.last_tick = tick;
        Ok(Some(state.receipt(tick, Some(at), Note::new(Status::Hit, "x02_restart_continued",
            Route::Pass, json!({"phase":phase, "first_height":first_height, "armed_tick_us":start,
                                 "hit_ref":hit,"continuation_ref":continuation})))))
    }

    pub(crate) fn finish(&mut self, tick_us: u64) -> PortResult<Vec<Receipt>> {
        let Some(state) = self.0.as_mut() else {
            return Ok(Vec::new());
        };
        if state.finished {
            return Ok(Vec::new());
        }
        check(
            (state.last_tick..=state.hard_end).contains(&tick_us),
            "invalid boundary terminal tick",
        )?;
        state.finished = true;
        let mut notes = Vec::new();
        state.close_windows(tick_us, &mut notes);
        state.unreleased(&mut notes);
        state.reconcile_gaps(&mut notes);
        Ok(notes
            .into_iter()
            .map(|note| state.receipt(tick_us, None, note))
            .collect())
    }
}

impl Rule {
    fn validate(&self, input: &BoundInput) -> PortResult<(Option<u64>, Vec<Window>)> {
        let hard = input.scenario.end.hard_end_us;
        let last_block = input.profile.limits.l1_through_block;
        match self {
            Self::OldBatchDrainOnly => {}
            Self::DeferResumeOneBlock {
                reference_first_block,
            } => {
                check(
                    (1..last_block).contains(reference_first_block),
                    "invalid RESUME delay reference slot",
                )?;
            }
            Self::HoldRecoveryBatch { release_block } => {
                check(
                    (1..=last_block).contains(release_block),
                    "invalid recovery batch release slot",
                )?;
            }
            Self::HoldResumeReader { until_tick_us, .. } => {
                check(
                    (1..=hard).contains(until_tick_us),
                    "invalid reader delay end",
                )?;
            }
            Self::HoldAcceptedDa {
                readers,
                covers_height,
                until_tick_us,
            } => {
                let mut unique = readers.clone();
                unique.sort_unstable();
                unique.dedup();
                check(
                    !readers.is_empty()
                        && unique.len() == readers.len()
                        && (1..=input.profile.limits.dep_through_height).contains(covers_height)
                        && (1..=hard).contains(until_tick_us),
                    "invalid named DA delay",
                )?;
            }
            Self::HoldAuthorizedResume {
                target_height,
                release_block,
                directed_only,
                directed_authorization,
            } => {
                if let Some(auth) = directed_authorization {
                    check(
                        *directed_only
                            && decode_sha(&auth.raw_tx_sha256)? != [0; 32]
                            && decode_sha(&auth.request_sha256)? != [0; 32],
                        "directed RESUME authorization must pin both original SHA-256 values",
                    )?;
                }
                check(
                    (1..=input.profile.limits.dep_through_height).contains(target_height)
                        && (1..=last_block).contains(release_block),
                    "invalid directed RESUME target or inclusion slot",
                )?;
            }
            Self::HoldResumeMaterial { until_tick_us, .. } => {
                check(
                    (1..=hard).contains(until_tick_us),
                    "invalid named RESUME material release time",
                )?;
            }
            Self::RestartReader { reader, phase } => {
                check(
                    matches!(
                        (reader, phase),
                        (
                            ReaderId::DA | ReaderId::DB,
                            RestartPhase::BeforeCut | RestartPhase::AfterFirstBatch
                        ) | (ReaderId::GfrA | ReaderId::GfrB, RestartPhase::AfterApply)
                    ),
                    "restart phase does not belong to the named GFR/D reader",
                )?;
            }
            Self::BatcherRestartBoundary { first_height, after_reopen_batch_id, .. } => {
                let actual_reopen = input.scenario.fault_batches.iter().any(|batch| {
                    batch.id == *after_reopen_batch_id && batch.operations.iter().any(|op| matches!(op,
                        FaultOperation::Service { role: super::config::ServiceRole::Batcher, running: true }))
                });
                check(actual_reopen && (1..=input.profile.limits.dep_through_height).contains(first_height),
                      "X02 needs the bound B1 reopen batch and valid first height")?;
            }
            Self::HeartbeatWindows {
                sustained_from_us,
                reconcile,
            } => {
                if let Some(spec) = reconcile {
                    check(
                        *sustained_from_us <= spec.not_before_us
                            && spec.not_before_us < spec.restore_us
                            && spec.restore_us <= hard,
                        "invalid reconcile ordering window",
                    )?;
                    check(!input.scenario.fault_batches.iter().any(|batch| {
                        matches!(batch.trigger, Trigger::Tick { tick_us } if tick_us > *sustained_from_us)
                            && batch.operations.iter().any(|op| matches!(op, FaultOperation::Espresso { .. }))
                    }), "reconcile ordering interruption cannot also be a static fault")?;
                }
                return windows(input, *sustained_from_us);
            }
        }
        Ok((None, Vec::new()))
    }
}

fn windows(input: &BoundInput, sustained: u64) -> PortResult<(Option<u64>, Vec<Window>)> {
    let mut windows = Vec::new();
    let mut start = None;
    let mut stopped = false;
    let mut stopped_from = None;
    for batch in &input.scenario.fault_batches {
        let Trigger::Tick { tick_us } = batch.trigger else {
            continue;
        };
        if tick_us > sustained {
            break;
        }
        for operation in &batch.operations {
            let FaultOperation::Espresso { mode } = operation else {
                continue;
            };
            match mode {
                EspressoMode::StopFinalized => {
                    stopped_from.get_or_insert(tick_us);
                    if let Some(start) = start.take() {
                        check(
                            start < tick_us && tick_us < sustained,
                            "invalid E3b window interval",
                        )?;
                        windows.push(Window {
                            start,
                            end: tick_us,
                            offer: None,
                            finalized: None,
                            invalid: false,
                            reported: false,
                        });
                    }
                    check(!stopped && tick_us < sustained, "duplicate E3b stop")?;
                    stopped = true;
                }
                EspressoMode::Running => {
                    check(stopped, "E3b reopen without a stop")?;
                    stopped = false;
                    if tick_us == sustained {
                        check(
                            !windows.is_empty() && sustained <= input.scenario.end.hard_end_us,
                            "E3b sustained recovery lacks a short window or exceeds end",
                        )?;
                        return Ok((stopped_from, windows));
                    }
                    start = Some(tick_us);
                }
                EspressoMode::FreezeTheta => {
                    return Err(problem("E3b needs live finalized heartbeats"));
                }
            }
        }
    }
    Err(problem(
        "E3b sustained recovery is absent from scenario service faults",
    ))
}

impl Pending {
    fn new(object: Value, route: Route) -> Self {
        Self {
            object,
            route,
            released: false,
        }
    }

    fn reoffer(&mut self, object: &Value, ready: bool, notes: &mut Vec<Note>) -> PortResult<Route> {
        check(
            self.object == *object,
            "boundary held object or original coordinates changed",
        )?;
        if self.released {
            return Ok(Route::Pass);
        }
        if ready {
            self.released = true;
            notes.push(Note::new(
                Status::Release,
                "same_object_reoffered",
                Route::Pass,
                object.clone(),
            ));
            Ok(Route::Pass)
        } else {
            Ok(self.route)
        }
    }
}

impl Enabled {
    fn receipt(&self, tick_us: u64, delivery: Option<Delivery>, note: Note) -> Receipt {
        Receipt {
            schema_version: VERSION,
            run_id: self.run_id.clone(),
            case_id: self.case_id.clone(),
            plan: self.plan_ref.clone(),
            tick_us,
            delivery,
            status: note.status,
            reason: note.reason,
            route: note.route,
            object: note.object,
        }
    }

    fn observe(
        &mut self,
        at: Delivery,
        input: Observation<'_>,
        notes: &mut Vec<Note>,
    ) -> PortResult<Route> {
        match input {
            Observation::Tx {
                next_block,
                origin,
                intent,
                class,
            } => {
                return self.offer_tx(at, next_block, origin, intent, class, notes);
            }
            Observation::ResumeFinalized {
                pair,
                activation_us,
            } => {
                if matches!(
                    self.rule,
                    Rule::HoldResumeReader { .. }
                        | Rule::HoldResumeMaterial { .. }
                        | Rule::RestartReader { .. }
                ) {
                    check(
                        pair.resume_recorded.block == pair.block.height,
                        "boundary RESUME receipt block differs",
                    )?;
                    let receipt = Inclusion {
                        hash: pair.tx_hash,
                        block_hash: pair.block.hash,
                        block: pair.block.height,
                        tx: pair.resume_recorded.tx,
                        timestamp_s: pair.timestamp_s,
                        succeeded: true,
                        control: Some(pair.resume_recorded),
                    };
                    check(
                        receipt.act_us() == Some(activation_us),
                        "boundary activation differs from the actual L1 receipt",
                    )?;
                    let source = Control {
                        pair: pair.clone(),
                        activation_us,
                    };
                    match &self.control {
                        Some(old) if old.pair.resume_recorded == pair.resume_recorded => {
                            check(*old == source, "boundary RESUME receipt changed")?;
                        }
                        Some(_) => {}
                        None => self.control = Some(source),
                    }
                }
            }
            Observation::ResumeActivated {
                pair,
                branch,
                anchor_height,
                anchor_native_hash,
                raw_ref,
            } => {
                if matches!(
                    self.rule,
                    Rule::HoldRecoveryBatch { .. }
                        | Rule::RestartReader {
                            phase: RestartPhase::AfterFirstBatch,
                            ..
                        }
                ) {
                    check(
                        pair.target_height == anchor_height && anchor_height < u64::MAX,
                        "boundary recovery anchor height disagrees with the actual control",
                    )?;
                    let anchor = Anchor {
                        pair: pair.clone(),
                        branch,
                        anchor_height,
                        anchor_native_hash,
                        raw_ref: raw_ref.clone(),
                    };
                    match &self.anchor {
                        Some(old) if old.pair.resume_recorded == pair.resume_recorded => {
                            check(*old == anchor, "boundary activated anchor changed")?;
                        }
                        Some(_) => {}
                        None => self.anchor = Some(anchor),
                    }
                }
            }
            Observation::BatchAccepted { batch } => {
                if let Rule::HoldAcceptedDa { covers_height, .. } = self.rule {
                    check(
                        batch.first <= batch.last,
                        "boundary accepted batch range is inverted",
                    )?;
                    if (batch.first..=batch.last).contains(&covers_height) {
                        match &self.accepted {
                            Some(old) if old.position == batch.position => {
                                check(old == batch, "boundary accepted DA commitment changed")?;
                            }
                            Some(_) => {}
                            None => self.accepted = Some(batch.clone()),
                        }
                    }
                }
            }
            Observation::ReaderOffer {
                origin,
                reader,
                object,
                raw_ref,
            } => {
                return self.offer_reader(at, origin, reader, object, raw_ref, notes);
            }
            Observation::OrderingOffer {
                origin,
                empty_heartbeat,
                raw_ref,
            } => {
                return self.offer_ordering(at, origin, empty_heartbeat, raw_ref, notes);
            }
            Observation::OrderingFinalized {
                offer_event_id,
                q,
                theta_us,
                message_count,
                raw_ref,
            } => {
                self.observe_finalized(
                    at,
                    offer_event_id,
                    q,
                    theta_us,
                    message_count,
                    raw_ref,
                    notes,
                )?;
            }
            Observation::ReaderResumeApplied { .. }
            | Observation::RestartPoint { .. }
            | Observation::Restarted { .. } => unreachable!("handled by Boundary::observe"),
            Observation::Clock => {}
            Observation::ResumeReleased { .. }
            | Observation::ResumeReconciled { .. }
            | Observation::OrderingTransitionApplied { .. } => {
                unreachable!("handled by Boundary::observe")
            }
        }
        Ok(Route::Pass)
    }

    fn reconcile_observation(
        &mut self,
        at: Delivery,
        input: Observation<'_>,
        actions: &mut Vec<OrderingChange>,
        notes: &mut Vec<Note>,
    ) -> PortResult<()> {
        let Rule::HeartbeatWindows {
            reconcile: Some(spec),
            ..
        } = self.rule
        else {
            return Ok(());
        };
        let now = at.delivered_tick_us;
        match input {
            Observation::ResumeReleased {
                intent,
                release_ref,
            } => {
                check(
                    intent.lane == L1Lane::Governance,
                    "boundary release must be an actual governance RESUME",
                )?;
                let identity = resume_identity(intent);
                if let Some(original) = &self.reconcile {
                    if original.identity["action_id"] == identity["action_id"]
                        || original.identity["tx_hash"] == identity["tx_hash"]
                        || original.identity["nonce"] == identity["nonce"]
                    {
                        check(
                            original.identity == identity,
                            "boundary original RESUME release identity changed",
                        )?;
                    }
                    return Ok(());
                }
                let stop = now.max(spec.not_before_us);
                let original = ReconcileRun {
                    cause: at,
                    identity,
                    release_ref: release_ref.clone(),
                    stop_tick: (stop < spec.restore_us).then_some(stop),
                    stopped: None,
                    restored: None,
                    reconciled: false,
                };
                let context = original.context();
                if original.stop_tick.is_some() {
                    actions.extend([
                        OrderingChange {
                            mode: EspressoMode::StopFinalized,
                            tick_us: stop,
                            cause: at,
                        },
                        OrderingChange {
                            mode: EspressoMode::Running,
                            tick_us: spec.restore_us,
                            cause: at,
                        },
                    ]);
                    notes.push(Note::new(
                        Status::Hit,
                        "reconcile_original_resume_released",
                        Route::Pass,
                        context,
                    ));
                } else {
                    notes.push(Note::miss(
                        "reconcile_first_release_after_window",
                        Some(context),
                    ));
                }
                self.reconcile = Some(original);
            }
            Observation::OrderingTransitionApplied { change, raw_ref } => {
                let original = self.reconcile.as_mut().ok_or_else(|| {
                    problem("boundary ordering change has no actual RESUME release")
                })?;
                check(
                    original.cause == change.cause
                        && change.tick_us == now
                        && strictly_after(at, original.cause),
                    "boundary ordering change lacks its release cause or actual tick",
                )?;
                let applied = (at, raw_ref.clone());
                let record =
                    json!({"resume":original.context(), "change":change, "raw_ref":raw_ref});
                match change.mode {
                    EspressoMode::StopFinalized => {
                        check(
                            original.stop_tick == Some(now),
                            "boundary ordering stop occurred outside its requested slot",
                        )?;
                        if let Some(previous) = &original.stopped {
                            return check(
                                *previous == applied,
                                "boundary repeated ordering stop differs",
                            );
                        }
                        original.stopped = Some(applied);
                        notes.push(Note::new(
                            Status::Hit,
                            "reconcile_ordering_stopped",
                            Route::Pass,
                            record,
                        ));
                    }
                    EspressoMode::Running => {
                        check(
                            original
                                .stopped
                                .as_ref()
                                .is_some_and(|(stop, _)| strictly_after(at, *stop))
                                && now == spec.restore_us,
                            "boundary ordering restart lacks its actual stop or restoration tick",
                        )?;
                        if let Some(previous) = &original.restored {
                            return check(
                                *previous == applied,
                                "boundary repeated ordering recovery differs",
                            );
                        }
                        original.restored = Some(applied);
                        notes.push(Note::new(
                            Status::Release,
                            "reconcile_ordering_restored",
                            Route::Pass,
                            record,
                        ));
                    }
                    EspressoMode::FreezeTheta => {
                        return Err(problem(
                            "reconcile uses the normal Espresso stop and recovery",
                        ));
                    }
                }
            }
            Observation::ResumeReconciled {
                intent,
                reconcile_ref,
            } => {
                let Some(original) = self.reconcile.as_mut() else {
                    return Ok(());
                };
                let identity = resume_identity(intent);
                if identity["action_id"] != original.identity["action_id"]
                    && identity["tx_hash"] != original.identity["tx_hash"]
                    && identity["nonce"] != original.identity["nonce"]
                {
                    return Ok(());
                }
                check(
                    identity == original.identity && strictly_after(at, original.cause),
                    "boundary reconciliation did not preserve the original RESUME transaction",
                )?;
                // A real recheck after the outage starts exercises the directed arm.
                if original
                    .stopped
                    .as_ref()
                    .is_some_and(|(stop, _)| strictly_after(at, *stop))
                    && !original.reconciled
                {
                    original.reconciled = true;
                    notes.push(Note::new(
                        Status::Hit,
                        "reconcile_same_original_tx",
                        Route::Pass,
                        json!({"resume":original.context(), "raw_ref":reconcile_ref}),
                    ));
                }
            }
            _ => unreachable!("only reconcile observations reach this method"),
        }
        Ok(())
    }

    fn reconcile_gaps(&self, notes: &mut Vec<Note>) {
        let Rule::HeartbeatWindows {
            reconcile: Some(_), ..
        } = self.rule
        else {
            return;
        };
        match &self.reconcile {
            None => notes.push(Note::miss("reconcile_original_resume_never_released", None)),
            Some(run) if run.stop_tick.is_none() => {}
            Some(run) => {
                if run.stopped.is_none() {
                    notes.push(Note::miss(
                        "reconcile_ordering_stop_not_observed",
                        Some(run.context()),
                    ));
                }
                if run.restored.is_none() {
                    notes.push(Note::miss(
                        "reconcile_ordering_restore_not_observed",
                        Some(run.context()),
                    ));
                }
                if !run.reconciled {
                    notes.push(Note::miss(
                        "reconcile_original_tx_recheck_not_observed",
                        Some(run.context()),
                    ));
                }
            }
        }
    }

    fn followup_observation(
        &mut self,
        at: Delivery,
        input: Observation<'_>,
        notes: &mut Vec<Note>,
    ) -> PortResult<Option<RestartRequest>> {
        match input {
            Observation::ReaderResumeApplied {
                reader,
                pair,
                application_ref,
            } => {
                let expects_apply = matches!(self.rule,
                    Rule::HoldResumeMaterial { reader: owner, phase: MaterialPhase::FirstChild, .. }
                    | Rule::RestartReader { reader: owner, phase: RestartPhase::AfterApply }
                        if reader == owner);
                if expects_apply
                    && self
                        .control
                        .as_ref()
                        .is_some_and(|known| known.pair == *pair)
                {
                    if let Some(previous) = &self.material_applied {
                        check(
                            previous == application_ref,
                            "named RESUME application evidence changed",
                        )?;
                    } else {
                        self.material_applied = Some(application_ref.clone());
                    }
                }
            }
            Observation::RestartPoint {
                reader,
                phase,
                pair,
                checkpoint,
                recovered,
            } => {
                let Rule::RestartReader {
                    reader: owner,
                    phase: wanted,
                } = self.rule
                else {
                    return Ok(None);
                };
                if reader != owner
                    || phase != wanted
                    || !self
                        .control
                        .as_ref()
                        .is_some_and(|known| known.pair == *pair)
                {
                    return Ok(None);
                }
                let application_ref = if phase == RestartPhase::AfterApply {
                    let Some(applied) = self.material_applied.clone() else {
                        return Ok(None);
                    };
                    Some(applied)
                } else {
                    None
                };
                let recovered_ref = if phase == RestartPhase::AfterFirstBatch {
                    let (Some(batch), Some(anchor)) = (recovered, &self.anchor) else {
                        return Ok(None);
                    };
                    let row = &batch.accepted;
                    if anchor.pair != *pair
                        || batch.branch != anchor.branch
                        || batch.parent_native_hash != anchor.anchor_native_hash
                        || row.first != anchor.anchor_height + 1
                        || row.last < row.first
                        || row.position.block < pair.block.height
                    {
                        return Ok(None);
                    }
                    Some(row.raw_ref.clone())
                } else {
                    check(
                        recovered.is_none(),
                        "unrelated recovered batch on the named restart point",
                    )?;
                    None
                };
                let request = RestartRequest {
                    reader,
                    phase,
                    point: at,
                    checkpoint: checkpoint.clone(),
                    position: pair.resume_recorded,
                    control_tx_hash: pair.tx_hash,
                    control_receipt: pair.receipt_ref.clone(),
                    recovered_batch: recovered_ref,
                    application_ref,
                };
                if let Some(original) = &self.restart {
                    if original.request.point.event_id == at.event_id {
                        check(
                            original.request == request,
                            "same restart point has another checkpoint",
                        )?;
                    }
                    return Ok(None);
                }
                self.restart = Some(PendingRestart {
                    request: request.clone(),
                    completed: None,
                });
                notes.push(Note::new(
                    Status::Hit,
                    "named_restart_checkpoint",
                    Route::Pass,
                    json!(&request),
                ));
                return Ok(Some(request));
            }
            Observation::Restarted {
                request,
                loaded_checkpoint,
                raw_ref,
            } => {
                if !matches!(self.rule, Rule::RestartReader { .. }) {
                    return Ok(None);
                }
                let original = self
                    .restart
                    .as_mut()
                    .ok_or_else(|| problem("unsolicited named restart"))?;
                check(
                    original.request == *request
                        && &request.checkpoint == loaded_checkpoint
                        && strictly_after(at, request.point),
                    "restart did not reload the same named durable checkpoint",
                )?;
                if let Some(previous) = &original.completed {
                    check(previous == raw_ref, "named restart evidence changed")?;
                } else {
                    original.completed = Some(raw_ref.clone());
                    notes.push(Note::new(Status::Release, "named_restart_reopened", Route::Pass,
                        json!({"request":request, "loaded_checkpoint":loaded_checkpoint,"raw_ref":raw_ref})));
                }
            }
            _ => unreachable!("only the follow-up observations reach this method"),
        }
        Ok(None)
    }

    fn offer_tx(
        &mut self,
        at: Delivery,
        next: u64,
        origin: Delivery,
        intent: &TxIntent,
        class: TxClass,
        notes: &mut Vec<Note>,
    ) -> PortResult<Route> {
        if !matches!(
            self.rule,
            Rule::DeferResumeOneBlock { .. }
                | Rule::HoldRecoveryBatch { .. }
                | Rule::HoldAuthorizedResume { .. }
        ) {
            return Ok(Route::Pass);
        }
        check(
            origin.delivered_tick_us <= at.delivered_tick_us && next > 0,
            "invalid boundary tx offer coordinate",
        )?;
        let mut original = json!({
            "origin":origin, "lane":intent.lane, "action_id":intent.action_id, "tx_hash":intent.tx_hash,
            "nonce":intent.nonce, "raw_tx_ref":intent.raw_tx_ref, "request_or_job_ref":intent.request_or_job_ref,
            "class":class,
        });
        if let Some(held) = self.tx.as_mut() {
            if held.action_id == intent.action_id
                || held.tx_hash == intent.tx_hash
                || (held.lane == intent.lane && held.nonce == intent.nonce)
            {
                let Route::HoldUntilBlock { block } = held.pending.route else {
                    unreachable!();
                };
                let waiting = !held.pending.released;
                let route = held.pending.reoffer(&original, next >= block, notes)?;
                if waiting && next >= block {
                    let release = notes.last_mut().and_then(|note| note.object.as_mut());
                    if let Some(object) = release {
                        object["actual_next_block"] = json!(next);
                    }
                    if next > block {
                        notes.push(Note::miss(
                            "held_tx_reoffered_after_target_block",
                            Some(json!({"source": original, "actual_next_block": next, "target_block": block})),
                        ));
                    }
                }
                return Ok(route);
            }
            return Ok(Route::Pass);
        }
        let block = match (&self.rule, class, intent.lane) {
            (
                Rule::DeferResumeOneBlock {
                    reference_first_block,
                },
                TxClass::Resume | TxClass::VerifiedResume { .. },
                L1Lane::Governance,
            ) => {
                original["reference_first_block"] = json!(reference_first_block);
                next.checked_add(1)
                    .ok_or_else(|| problem("boundary L1 block overflow"))?
            }
            (
                Rule::HoldAuthorizedResume {
                    target_height,
                    release_block,
                    directed_only,
                    directed_authorization,
                },
                TxClass::VerifiedResume {
                    target_height: actual,
                },
                L1Lane::Governance,
            ) if actual == *target_height
                && (!directed_only
                    || directed_authorization.as_ref().is_some_and(|auth| {
                        auth.raw_tx_sha256 == intent.raw_tx_ref.sha256
                            && auth.request_sha256 == intent.request_or_job_ref.sha256
                    })) =>
            {
                if let Some(auth) = directed_authorization {
                    original["directed_authorization"] = json!({
                        "raw_tx_sha256":auth.raw_tx_sha256, "request_sha256":auth.request_sha256
                    });
                }
                *release_block
            }
            (Rule::HoldRecoveryBatch { release_block }, TxClass::Batch(batch), L1Lane::Batch) => {
                check(
                    batch.first <= batch.last,
                    "boundary offered batch range is inverted",
                )?;
                let Some(anchor) = &self.anchor else {
                    return Ok(Route::Pass);
                };
                if (batch.branch, batch.first, batch.parent_native_hash)
                    != (
                        anchor.branch,
                        anchor.anchor_height + 1,
                        anchor.anchor_native_hash,
                    )
                {
                    return Ok(Route::Pass);
                }
                original["actual_resume_anchor"] = json!(anchor);
                *release_block
            }
            _ => return Ok(Route::Pass),
        };
        if let Rule::DeferResumeOneBlock {
            reference_first_block,
        } = self.rule
            && next != reference_first_block
        {
            notes.push(Note::miss(
                "reference_first_block_deviation",
                Some(
                    json!({"reference_first_block":reference_first_block, "actual_next_block":next,
                            "source":original}),
                ),
            ));
        }
        let route = Route::HoldUntilBlock { block };
        let mut stable = original.clone();
        let fields = stable.as_object_mut().unwrap();
        fields.remove("reference_first_block");
        fields.remove("actual_resume_anchor");
        fields.remove("directed_authorization");
        let mut pending = Pending::new(stable, route);
        original["actual_next_block"] = json!(next);
        if next >= block {
            pending.released = true;
            if next == block
                && matches!(
                    self.rule,
                    Rule::HoldAuthorizedResume {
                        directed_only: true,
                        directed_authorization: Some(_),
                        ..
                    }
                )
            {
                notes.push(Note::new(
                    Status::Hit,
                    "directed_resume_at_named_slot",
                    Route::Pass,
                    original,
                ));
            } else {
                notes.push(Note::miss(
                    "tx_arrived_at_or_past_hold_slot",
                    Some(original),
                ));
            }
        } else {
            notes.push(Note::new(Status::Hit, "original_tx_held", route, original));
        }
        self.tx = Some(HeldTx {
            lane: intent.lane,
            action_id: intent.action_id.clone(),
            tx_hash: intent.tx_hash,
            nonce: intent.nonce,
            pending,
        });
        Ok(if next < block { route } else { Route::Pass })
    }

    fn reader_deadline(
        &self,
        reader: ReaderId,
        object: ReaderObject,
    ) -> PortResult<Option<(u64, Value)>> {
        if let Rule::HoldAcceptedDa {
            ref readers,
            until_tick_us,
            ..
        } = self.rule
            && readers.contains(&reader)
            && let Some(batch) = &self.accepted
            && object
                == (ReaderObject::Da {
                    commitment: batch.commitment,
                })
        {
            return Ok(Some((until_tick_us, json!(batch))));
        }
        if let (
            Rule::HoldResumeMaterial {
                reader: expected,
                phase: needed,
                until_tick_us,
            },
            ReaderObject::ResumeDependency {
                position,
                tx_hash,
                height,
                phase,
            },
            Some(control),
        ) = (&self.rule, object, &self.control)
        {
            let target = match phase {
                MaterialPhase::Fill => Some(control.pair.target_height),
                MaterialPhase::FirstChild if self.material_applied.is_some() => {
                    control.pair.target_height.checked_add(1)
                }
                MaterialPhase::FirstChild => None,
            };
            if reader == *expected
                && phase == *needed
                && target == Some(height)
                && position == control.pair.resume_recorded
                && tx_hash == control.pair.tx_hash
            {
                return Ok(Some((
                    *until_tick_us,
                    json!({"pair":control.pair, "application_ref":self.material_applied}),
                )));
            }
            return Ok(None);
        }
        let (
            Rule::HoldResumeReader {
                reader: expected,
                stream,
                until_tick_us,
            },
            Some(control),
        ) = (&self.rule, &self.control)
        else {
            return Ok(None);
        };
        if reader != *expected {
            return Ok(None);
        }
        let pair = &control.pair;
        let matches = match (stream, object) {
            (ResumeStream::Cut, ReaderObject::Cut { position, tx_hash }) => {
                position == pair.resume_recorded && tx_hash == pair.tx_hash
            }
            (ResumeStream::L1, ReaderObject::L1 { block, block_hash }) => {
                if block == pair.block.height {
                    check(
                        block_hash == pair.block.hash,
                        "boundary offered a different finalized L1 block hash",
                    )?;
                }
                block >= pair.block.height
            }
            (ResumeStream::Watermark, ReaderObject::Watermark { theta_us, .. }) => {
                theta_us >= control.activation_us
            }
            _ => false,
        };
        Ok(matches.then(|| {
            (
                *until_tick_us,
                json!({"pair":pair, "activation_us":control.activation_us}),
            )
        }))
    }

    fn offer_reader(
        &mut self,
        at: Delivery,
        origin: Delivery,
        reader: ReaderId,
        object: ReaderObject,
        raw_ref: &FileRef,
        notes: &mut Vec<Note>,
    ) -> PortResult<Route> {
        let Some((until, basis)) = self.reader_deadline(reader, object)? else {
            return Ok(Route::Pass);
        };
        check(
            origin.delivered_tick_us <= at.delivered_tick_us,
            "invalid boundary reader original coordinate",
        )?;
        let identity = json!({"origin":origin, "reader":reader, "object":object, "raw_ref":raw_ref,"basis":basis});
        let key = (reader, object.key(origin));
        let ready = at.delivered_tick_us >= until;
        if let Some(pending) = self.readers.get_mut(&key) {
            return pending.reoffer(&identity, ready, notes);
        }
        if ready {
            if !self.readers.keys().any(|(owner, _)| *owner == reader)
                && !self.reader_misses.contains_key(&reader)
            {
                notes.push(Note::miss(
                    "reader_offer_after_release_tick",
                    Some(identity.clone()),
                ));
                self.reader_misses.insert(reader, identity);
            }
            return Ok(Route::Pass);
        }
        let route = Route::HoldUntilTick { tick_us: until };
        self.readers
            .insert(key, Pending::new(identity.clone(), route));
        notes.push(Note::new(Status::Hit, "named_reader_hold", route, identity));
        Ok(route)
    }

    fn offer_ordering(
        &mut self,
        at: Delivery,
        origin: Delivery,
        empty: bool,
        raw_ref: &FileRef,
        notes: &mut Vec<Note>,
    ) -> PortResult<Route> {
        let Rule::HeartbeatWindows {
            sustained_from_us, ..
        } = self.rule
        else {
            return Ok(Route::Pass);
        };
        let tick = at.delivered_tick_us;
        check(
            origin.delivered_tick_us <= tick,
            "invalid boundary ordering original coordinate",
        )?;
        let identity = json!({"origin":origin, "empty_heartbeat":empty, "raw_ref":raw_ref});
        if let Some(pending) = self.ordering.get_mut(&origin.event_id) {
            return pending.reoffer(&identity, tick >= sustained_from_us, notes);
        }
        if let Some((_, offered)) = self
            .windows
            .iter()
            .filter_map(|w| w.offer.as_ref())
            .find(|(id, _)| *id == origin.event_id)
        {
            check(*offered == identity, "boundary heartbeat original changed")?;
            return Ok(Route::Pass);
        }
        let Some(window) = self
            .windows
            .iter_mut()
            .find(|w| (w.start..w.end).contains(&tick))
        else {
            return Ok(Route::Pass);
        };
        if empty && !window.invalid && window.offer.is_none() && window.finalized.is_none() {
            window.offer = Some((origin.event_id, identity));
            return Ok(Route::Pass);
        }
        let route = Route::HoldUntilTick {
            tick_us: sustained_from_us,
        };
        self.ordering
            .insert(origin.event_id, Pending::new(identity.clone(), route));
        notes.push(Note::new(
            Status::Hit,
            "ordering_offer_kept_queued",
            route,
            identity,
        ));
        Ok(route)
    }

    fn observe_finalized(
        &mut self,
        at: Delivery,
        offer_id: Option<u64>,
        q: u64,
        theta: u64,
        count: usize,
        raw_ref: &FileRef,
        notes: &mut Vec<Note>,
    ) -> PortResult<()> {
        let Rule::HeartbeatWindows {
            sustained_from_us, ..
        } = self.rule
        else {
            return Ok(());
        };
        let original = json!({"offer_event_id":offer_id, "q":q, "theta_us":theta, "message_count":count, "raw_ref":raw_ref});
        if let Some(previous) = self.finalized_ordering.get(&q) {
            return check(
                *previous == original,
                "boundary finalized ordering object changed",
            );
        }
        let now = at.delivered_tick_us;
        if now >= sustained_from_us {
            if let Some(run) = &self.reconcile {
                if run.restored.is_none() {
                    self.finalized_ordering.insert(q, original.clone());
                    if run.stopped.is_some() {
                        notes.push(Note::miss(
                            "finalization_during_reconcile_ordering_stop",
                            Some(json!({"resume":run.context(), "finalized":original})),
                        ));
                    }
                }
            }
            return Ok(());
        }
        self.finalized_ordering.insert(q, original.clone());
        let Some(window) = self
            .windows
            .iter_mut()
            .find(|w| (w.start..w.end).contains(&now))
        else {
            if self.ordering_stopped_from.is_some_and(|start| now >= start) {
                notes.push(Note::miss(
                    "finalization_during_ordering_stop",
                    Some(original),
                ));
            }
            return Ok(());
        };
        if !window.invalid
            && window.finalized.is_none()
            && count == 0
            && window
                .offer
                .as_ref()
                .is_some_and(|(id, _)| Some(*id) == offer_id)
            && (window.start..window.end).contains(&theta)
        {
            window.finalized = Some(original);
        } else {
            window.invalid = true;
            notes.push(Note::miss(
                "unexpected_ordering_finalization_in_short_window",
                Some(original),
            ));
        }
        Ok(())
    }

    fn close_windows(&mut self, now: u64, notes: &mut Vec<Note>) {
        for window in self
            .windows
            .iter_mut()
            .filter(|w| !w.reported && w.end <= now)
        {
            window.reported = true;
            let object = json!({"start_tick_us":window.start, "end_tick_us":window.end,
                                "offer":window.offer, "finalized":window.finalized});
            if window.finalized.is_some() && !window.invalid {
                notes.push(Note::new(
                    Status::Hit,
                    "one_finalized_empty_heartbeat",
                    Route::Pass,
                    object,
                ));
            } else {
                notes.push(Note::miss(
                    "short_window_without_exactly_one_empty_finalization",
                    Some(object),
                ));
            }
        }
    }

    fn unreleased(&self, notes: &mut Vec<Note>) {
        match &self.rule {
            Rule::OldBatchDrainOnly => {}
            Rule::BatcherRestartBoundary { .. } if self.x02_result.is_none() =>
                notes.push(Note::miss("x02_actual_restart_not_observed", None)),
            Rule::BatcherRestartBoundary { .. } => {}

            Rule::HoldAuthorizedResume {
                directed_only: true,
                directed_authorization: None,
                ..
            } => notes.push(Note::miss("directed_resume_authorization_missing", None)),
            Rule::DeferResumeOneBlock { .. }
            | Rule::HoldRecoveryBatch { .. }
            | Rule::HoldAuthorizedResume { .. } => match &self.tx {
                None => notes.push(Note::miss("matching_tx_never_offered", None)),
                Some(tx) if !tx.pending.released => notes.push(Note::miss(
                    "held_tx_never_reoffered",
                    Some(tx.pending.object.clone()),
                )),
                _ => {}
            },
            Rule::RestartReader { reader, phase } => {
                if let Some(restart) = &self.restart {
                    if restart.completed.is_none() {
                        notes.push(Note::miss(
                            "named_restart_reopen_not_observed",
                            Some(json!(restart.request)),
                        ));
                    }
                } else {
                    notes.push(Note::miss(
                        "named_restart_checkpoint_never_offered",
                        Some(json!({"reader":reader,"phase":phase})),
                    ));
                }
            }
            Rule::HoldResumeMaterial { reader, .. } => self.missing_reader(*reader, notes),
            Rule::HoldResumeReader { reader, .. } => self.missing_reader(*reader, notes),
            Rule::HoldAcceptedDa { readers, .. } => {
                for reader in readers {
                    self.missing_reader(*reader, notes);
                }
            }
            Rule::HeartbeatWindows { .. } => {
                for window in self.windows.iter().filter(|w| !w.reported) {
                    notes.push(Note::miss("capture_stopped_before_window_closed", Some(json!({
                        "start_tick_us":window.start, "end_tick_us":window.end, "offer":window.offer,
                        "finalized":window.finalized,
                    }))));
                }
                for held in self.ordering.values().filter(|held| !held.released) {
                    notes.push(Note::miss(
                        "queued_ordering_offer_never_reoffered",
                        Some(held.object.clone()),
                    ));
                }
            }
        }
    }

    fn missing_reader(&self, reader: ReaderId, notes: &mut Vec<Note>) {
        let mut seen = false;
        for held in self
            .readers
            .iter()
            .filter_map(|((owner, _), held)| (*owner == reader).then_some(held))
        {
            seen = true;
            if !held.released {
                notes.push(Note::miss(
                    "held_reader_object_never_reoffered",
                    Some(held.object.clone()),
                ));
            }
        }
        if !seen && !self.reader_misses.contains_key(&reader) {
            notes.push(Note::miss(
                "matching_reader_object_never_offered",
                Some(json!({"reader":reader})),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m1_smoke::resume_suite::api::L1BlockRef;
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Input(PathBuf, BoundInput, FileRef);

    fn write(root: &Path, relative: &str, bytes: &[u8]) -> FileRef {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        FileRef {
            path: relative.into(),
            sha256: poc_types::hex(&Sha256::digest(bytes)),
        }
    }

    impl Input {
        fn new(case: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "rs06-boundary-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/resume-suite");
            let name = format!("cases/{case}.json");
            let raw = fs::read(source.join(&name)).unwrap();
            let scenario: Value = serde_json::from_slice(&raw).unwrap();
            let scenario_ref = write(&root, &name, &raw);
            let profile_name = scenario["profile"]["path"].as_str().unwrap();
            let profile_bytes = fs::read(source.join(profile_name)).unwrap();
            write(&root, profile_name, &profile_bytes);
            let profile: Value = serde_json::from_slice(&profile_bytes).unwrap();
            for r in profile["materials"].as_object().unwrap().values() {
                let path = r["path"].as_str().unwrap();
                write(&root, path, &fs::read(source.join(path)).unwrap());
            }
            let bound = BoundInput::load(&root.join(name), &root).unwrap();
            let port: Value =
                serde_json::from_slice(&fs::read(source.join("port-plan.json")).unwrap()).unwrap();
            let rule = &port["routing"][case];
            let drain = &port["old_batch_drain"][case];
            let plan = (!rule.is_null() || !drain.is_null()).then(|| {
                let rule = if rule.is_null() {
                    json!({"kind": "old_batch_drain_only"})
                } else {
                    rule.clone()
                };
                let mut plan = json!({"schema_version": 1, "case_id": case, "rule": rule});
                if !drain.is_null() {
                    plan["scenario_sha256"] = json!(scenario_ref.sha256);
                    plan["old_batch_drain"] = json!({
                        "kind": "first_committed_fifo_range",
                        "reopen_batch_id": drain["reopen_batch_id"],
                        "service": drain["service"],
                    });
                }
                write(
                    &root,
                    "inputs/boundary-plan.json",
                    &serde_json::to_vec(&plan).unwrap(),
                )
            });
            let invocation = write(
                &root,
                "inputs/runtime-invocation.json",
                &serde_json::to_vec(
                    &json!({"case_id":case, "run_id":bound.scenario.run_id, "scenario":scenario_ref,
                        "boundary_plan_ref":plan}),
                )
                .unwrap(),
            );
            Self(root, bound, invocation)
        }

        fn selector(&self) -> Boundary {
            Boundary::load(&self.0, &self.2, &self.1).unwrap()
        }
    }

    impl Drop for Input {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rs06_boundary_old_batch_drain_requires_the_actual_restore() {
        let input = Input::new("lost-batch-reply");
        let mut selector = input.selector();
        assert!(selector.old_batch_drain_authorization(2, ServiceRole::Batcher).is_none());
        assert!(selector.old_batch_drain_authorization(3, ServiceRole::Certifier).is_none());
        let received = selector.old_batch_drain_authorization(3, ServiceRole::Batcher).unwrap();
        assert_eq!(received.path, "inputs/boundary-plan.json");
        selector.finish(input.1.scenario.end.hard_end_us).unwrap();
        assert!(selector.old_batch_drain_authorization(3, ServiceRole::Batcher).is_none());
        assert!(Input::new("B1-batcher-b31").selector()
            .old_batch_drain_authorization(2, ServiceRole::Batcher).is_none());
    }

    fn delivery(id: u64, tick_us: u64) -> Delivery {
        Delivery {
            event_id: id,
            producer_seq: id,
            produced_tick_us: tick_us,
            delivered_tick_us: tick_us,
            causal_wave: 1,
        }
    }

    fn hash(byte: u8) -> Hash32 {
        Hash32::new([byte; 32])
    }

    fn reference(name: &str) -> FileRef {
        FileRef {
            path: name.into(),
            sha256: "f".repeat(64),
        }
    }

    fn intent(lane: L1Lane) -> TxIntent {
        TxIntent {
            lane,
            action_id: "actual-job".into(),
            raw_tx_ref: reference("runtime/tx.bin"),
            tx_hash: hash(5),
            nonce: 9,
            request_or_job_ref: reference("runtime/job.json"),
        }
    }

    fn pair(height: u64, target: u64) -> ResumePair {
        ResumePair {
            block: L1BlockRef {
                height,
                hash: hash(7),
            },
            timestamp_s: 2 * height,
            tx_hash: hash(5),
            request_id: hash(4),
            control_seq: 1,
            cursor_set: L1Position {
                block: height,
                tx: 4,
                log: 2,
            },
            resume_recorded: L1Position {
                block: height,
                tx: 4,
                log: 3,
            },
            cursor_set_rpc_log_index: 6,
            resume_rpc_log_index: 7,
            prev_cursor: 1,
            target_height: target,
            signed_origin: height - 1,
            receipt_ref: reference("runtime/control.json"),
        }
    }

    #[test]
    fn rs06_boundary_digest_and_plain_e2() {
        let input = Input::new("E2");
        let mut selector = input.selector();
        assert!(
            selector
                .observe(delivery(1, 1), Observation::Clock)
                .unwrap()
                .receipts
                .is_empty()
        );
        assert!(selector.finish(1).unwrap().is_empty());
        let typed = Input::new("E2-late-control");
        fs::write(typed.0.join("inputs/boundary-plan.json"), b"{}").unwrap();
        assert!(Boundary::load(&typed.0, &typed.2, &typed.1).is_err());
        let clean = Input::new("E2-late-control");
        assert!(Boundary::load(&clean.0, &clean.2, &input.1).is_err());
    }

    #[test]
    fn rs06_boundary_late_control_preserves_original_and_next_slot() {
        let input = Input::new("E2-late-control");
        let mut selector = input.selector();
        let origin = delivery(2, 63_500_000);
        let tx = intent(L1Lane::Governance);
        let rule = |intent, class, next_block| Observation::Tx {
            next_block,
            origin,
            intent,
            class,
        };
        assert_eq!(
            selector
                .observe(origin, rule(&tx, TxClass::Other, 32))
                .unwrap()
                .route,
            Route::Pass
        );
        let chosen = selector
            .observe(origin, rule(&tx, TxClass::Resume, 32))
            .unwrap();
        assert_eq!(chosen.route, Route::HoldUntilBlock { block: 33 });
        assert_eq!(chosen.receipts[0].status, Status::Hit);
        assert!(
            selector
                .observe(origin, rule(&tx, TxClass::Resume, 32))
                .unwrap()
                .receipts
                .is_empty()
        );
        let mut replacement = intent(L1Lane::Governance);
        replacement.raw_tx_ref = reference("runtime/replacement.bin");
        assert!(
            selector
                .observe(origin, rule(&replacement, TxClass::Resume, 32))
                .is_err()
        );
        let release = selector
            .observe(delivery(3, 66_000_000), rule(&tx, TxClass::Resume, 33))
            .unwrap();
        assert_eq!(release.route, Route::Pass);
        assert_eq!(release.receipts[0].status, Status::Release);
        assert_eq!(
            release.receipts[0].object.as_ref().unwrap()["actual_next_block"],
            33
        );
        assert!(
            selector
                .observe(delivery(3, 66_000_000), rule(&tx, TxClass::Resume, 33))
                .unwrap()
                .receipts
                .is_empty()
        );
        assert!(selector.finish(160_000_000).unwrap().is_empty());
    }

    #[test]
    fn rs06_boundary_late_control_reference_drift_is_a_miss() {
        let input = Input::new("E2-late-control");
        let mut selector = input.selector();
        let origin = delivery(1, 63_000_000);
        let tx = intent(L1Lane::Governance);
        let verdict = selector
            .observe(
                origin,
                Observation::Tx {
                    origin,
                    next_block: 33,
                    intent: &tx,
                    class: TxClass::Resume,
                },
            )
            .unwrap();
        assert_eq!(verdict.route, Route::HoldUntilBlock { block: 34 });
        assert_eq!(
            verdict.receipts[0].reason,
            "reference_first_block_deviation"
        );
        assert_eq!(verdict.receipts[0].status, Status::Miss);
    }

    #[test]
    fn rs06_boundary_recovers_actual_new_parent_and_all_three_slots() {
        for slot in [60, 61, 62] {
            let input = Input::new(&format!("B1-recovery-b{slot}"));
            let mut selector = input.selector();
            let pair = pair(34, 73);
            let at = delivery(1, 78_000_000);
            selector
                .observe(
                    at,
                    Observation::ResumeActivated {
                        pair: &pair,
                        branch: 8,
                        anchor_height: 73,
                        anchor_native_hash: hash(9),
                        raw_ref: &reference("runtime/actual-anchor.bin"),
                    },
                )
                .unwrap();
            let intent = intent(L1Lane::Batch);
            let at = delivery(2, 83_000_000);
            let range = BatchRange {
                branch: 8,
                first: 74,
                last: 75,
                parent_native_hash: hash(9),
            };
            let offer = |range, next_block| Observation::Tx {
                next_block,
                origin: at,
                intent: &intent,
                class: TxClass::Batch(range),
            };
            assert_eq!(
                selector
                    .observe(
                        at,
                        offer(
                            BatchRange {
                                parent_native_hash: hash(8),
                                ..range
                            },
                            42
                        )
                    )
                    .unwrap()
                    .route,
                Route::Pass
            );
            let selected = selector.observe(at, offer(range, 42)).unwrap();
            assert_eq!(selected.route, Route::HoldUntilBlock { block: slot });
            let original = selected.receipts[0].object.as_ref().unwrap();
            assert_eq!(original["class"]["range"]["last"], 75);
            let release = selector
                .observe(delivery(3, 2 * slot * 1_000_000), offer(range, slot))
                .unwrap();
            assert_eq!(release.route, Route::Pass);
            assert_eq!(release.receipts[0].status, Status::Release);
        }
    }

    #[test]
    fn rs06_boundary_named_control_reads_follow_actual_positions() {
        for (arm, object) in [
            (
                "cut",
                ReaderObject::Cut {
                    position: pair(33, 73).resume_recorded,
                    tx_hash: hash(5),
                },
            ),
            (
                "l1",
                ReaderObject::L1 {
                    block: 33,
                    block_hash: hash(7),
                },
            ),
            (
                "espresso",
                ReaderObject::Watermark {
                    q: 312,
                    theta_us: 76_000_000,
                },
            ),
        ] {
            let input = Input::new(&format!("B1-{arm}-reader-delay"));
            let mut selector = input.selector();
            let pair = pair(33, 73);
            assert!(
                selector
                    .observe(
                        delivery(1, 67_500_000),
                        Observation::ResumeFinalized {
                            pair: &pair,
                            activation_us: 76_001_000,
                        }
                    )
                    .is_err()
            );
            selector
                .observe(
                    delivery(1, 67_500_000),
                    Observation::ResumeFinalized {
                        pair: &pair,
                        activation_us: 76_000_000,
                    },
                )
                .unwrap();
            let at = delivery(2, 76_700_000);
            let raw = reference("runtime/reader-object.bin");
            let offer = |reader| Observation::ReaderOffer {
                origin: at,
                reader,
                object,
                raw_ref: &raw,
            };
            assert_eq!(
                selector.observe(at, offer(ReaderId::GfrA)).unwrap().route,
                Route::Pass
            );
            assert_eq!(
                selector.observe(at, offer(ReaderId::GfrB)).unwrap().route,
                Route::HoldUntilTick {
                    tick_us: 77_200_000
                }
            );
            let release = selector
                .observe(delivery(3, 77_200_000), offer(ReaderId::GfrB))
                .unwrap();
            assert_eq!(release.receipts[0].status, Status::Release);
        }
    }

    #[test]
    fn rs06_boundary_da_only_after_actual_acceptance_and_per_reader() {
        let input = Input::new("DA-reader-wait");
        let mut selector = input.selector();
        let batch = AcceptedBatch {
            position: L1Position {
                block: 8,
                tx: 3,
                log: 2,
            },
            tx_hash: hash(4),
            first: 2,
            last: 3,
            commitment: hash(9),
            raw_ref: reference("runtime/actual-inbox.json"),
        };
        let at = delivery(1, 14_000_000);
        let raw = reference("runtime/da.bin");
        let offer = |reader, commitment| Observation::ReaderOffer {
            origin: at,
            reader,
            object: ReaderObject::Da { commitment },
            raw_ref: &raw,
        };
        assert_eq!(
            selector
                .observe(at, offer(ReaderId::DA, hash(9)))
                .unwrap()
                .route,
            Route::Pass
        );
        selector
            .observe(at, Observation::BatchAccepted { batch: &batch })
            .unwrap();
        assert_eq!(
            selector
                .observe(at, offer(ReaderId::Certifier, hash(9)))
                .unwrap()
                .route,
            Route::Pass
        );
        assert_eq!(
            selector
                .observe(at, offer(ReaderId::DA, hash(8)))
                .unwrap()
                .route,
            Route::Pass
        );
        let hold = Route::HoldUntilTick {
            tick_us: 64_000_000,
        };
        assert_eq!(
            selector
                .observe(at, offer(ReaderId::DA, hash(9)))
                .unwrap()
                .route,
            hold
        );
        assert_eq!(
            selector
                .observe(at, offer(ReaderId::Signer0, hash(9)))
                .unwrap()
                .route,
            hold
        );
        assert_eq!(
            selector
                .observe(delivery(2, 64_000_000), offer(ReaderId::DA, hash(9)))
                .unwrap()
                .receipts[0]
                .status,
            Status::Release
        );
        let miss = selector.finish(160_000_000).unwrap();
        assert_eq!(
            miss.iter()
                .filter(|row| row.reason == "held_reader_object_never_reoffered")
                .count(),
            1
        );
        assert_eq!(
            miss.iter()
                .filter(|row| row.reason == "matching_reader_object_never_offered")
                .count(),
            3
        );
        assert!(selector.finish(160_000_000).unwrap().is_empty());
    }

    #[test]
    fn rs06_boundary_t11_only_preserves_the_actual_authorized_target() {
        for (case, target, block) in [("E2-t11-late-expired", 68, 41)] {
            let input = Input::new(case);
            let mut selector = input.selector();
            let tx = intent(L1Lane::Governance);
            let origin = delivery(20, 63_520_000);
            let offer = |class, next_block| Observation::Tx {
                origin,
                next_block,
                intent: &tx,
                class,
            };
            assert_eq!(
                selector
                    .observe(origin, offer(TxClass::Resume, 32))
                    .unwrap()
                    .route,
                Route::Pass
            );
            assert_eq!(
                selector
                    .observe(
                        origin,
                        offer(
                            TxClass::VerifiedResume {
                                target_height: target + 1
                            },
                            32
                        )
                    )
                    .unwrap()
                    .route,
                Route::Pass
            );
            let kind = TxClass::VerifiedResume {
                target_height: target,
            };
            if let Rule::HoldAuthorizedResume {
                directed_authorization,
                ..
            } = &mut selector.0.as_mut().unwrap().rule
            {
                *directed_authorization = Some(DirectedAuthorization {
                    raw_tx_sha256: tx.raw_tx_ref.sha256.clone(),
                    request_sha256: tx.request_or_job_ref.sha256.clone(),
                });
            }
            let receipt = selector.observe(origin, offer(kind, 32)).unwrap();
            assert_eq!(receipt.route, Route::HoldUntilBlock { block });
            assert_eq!(
                receipt.receipts[0].object.as_ref().unwrap()["nonce"],
                tx.nonce
            );
            let reoffer = selector
                .observe(delivery(21, 2 * block * 1_000_000), offer(kind, block))
                .unwrap();
            assert_eq!(reoffer.receipts[0].status, Status::Release);
        }
        let input = Input::new("E2-t11-expire-equality");
        let mut unopened = input.selector();
        let tx = intent(L1Lane::Governance);
        let origin = delivery(30, 70_000_000);
        let offer = || Observation::Tx {
            origin,
            next_block: 36,
            intent: &tx,
            class: TxClass::VerifiedResume { target_height: 67 },
        };
        assert_eq!(
            unopened.observe(origin, offer()).unwrap().route,
            Route::Pass
        );
        assert_eq!(
            unopened.finish(160_000_000).unwrap()[0].reason,
            "directed_resume_authorization_missing"
        );
        let mut matched = input.selector();
        if let Rule::HoldAuthorizedResume {
            directed_authorization,
            ..
        } = &mut matched.0.as_mut().unwrap().rule
        {
            *directed_authorization = Some(DirectedAuthorization {
                raw_tx_sha256: tx.raw_tx_ref.sha256.clone(),
                request_sha256: tx.request_or_job_ref.sha256.clone(),
            });
        }
        assert_eq!(
            matched.observe(origin, offer()).unwrap().route,
            Route::HoldUntilBlock { block: 40 }
        );
        let mut direct = input.selector();
        if let Rule::HoldAuthorizedResume {
            directed_authorization,
            ..
        } = &mut direct.0.as_mut().unwrap().rule
        {
            *directed_authorization = Some(DirectedAuthorization {
                raw_tx_sha256: tx.raw_tx_ref.sha256.clone(),
                request_sha256: tx.request_or_job_ref.sha256.clone(),
            });
        }
        let hit = direct
            .observe(
                origin,
                Observation::Tx {
                    origin,
                    next_block: 40,
                    intent: &tx,
                    class: TxClass::VerifiedResume { target_height: 67 },
                },
            )
            .unwrap();
        assert_eq!(hit.route, Route::Pass);
        assert_eq!(hit.receipts[0].reason, "directed_resume_at_named_slot");
    }

    #[test]
    fn rs06_boundary_x05_binds_actual_named_checkpoint_and_reopen() {
        for (case, reader, phase) in [
            ("B1-x05-before-cut", ReaderId::DB, RestartPhase::BeforeCut),
            (
                "B1-x05-after-apply",
                ReaderId::GfrB,
                RestartPhase::AfterApply,
            ),
            (
                "B1-x05-after-first-batch",
                ReaderId::DB,
                RestartPhase::AfterFirstBatch,
            ),
        ] {
            let input = Input::new(case);
            let mut selector = input.selector();
            let paired = pair(33, 75);
            let source = reference("runtime/original-state.json");
            selector
                .observe(
                    delivery(1, 67_500_000),
                    Observation::ResumeFinalized {
                        pair: &paired,
                        activation_us: 76_000_000,
                    },
                )
                .unwrap();
            let mut recovered = RecoveredBatch {
                accepted: AcceptedBatch {
                    position: L1Position {
                        block: 44,
                        tx: 2,
                        log: 0,
                    },
                    tx_hash: hash(6),
                    first: 76,
                    last: 77,
                    commitment: hash(9),
                    raw_ref: reference("runtime/first-batch.json"),
                },
                branch: 7,
                parent_native_hash: hash(8),
            };
            let checkpoint = reference("runtime/checkpoint.bin");
            let tick = if phase == RestartPhase::AfterFirstBatch {
                selector
                    .observe(
                        delivery(2, 76_001_000),
                        Observation::ResumeActivated {
                            pair: &paired,
                            branch: 7,
                            anchor_height: 75,
                            anchor_native_hash: hash(8),
                            raw_ref: &source,
                        },
                    )
                    .unwrap();
                recovered.branch = 8;
                assert!(
                    selector
                        .observe(
                            delivery(3, 89_500_000),
                            Observation::RestartPoint {
                                reader,
                                phase,
                                pair: &paired,
                                checkpoint: &checkpoint,
                                recovered: Some(&recovered)
                            }
                        )
                        .unwrap()
                        .restart
                        .is_none()
                );
                recovered.branch = 7;
                89_500_000
            } else if phase == RestartPhase::AfterApply {
                76_001_000
            } else {
                67_500_000
            };
            let recovered = (phase == RestartPhase::AfterFirstBatch).then_some(&recovered);
            let at = delivery(4, tick);
            if phase == RestartPhase::AfterApply {
                assert!(
                    selector
                        .observe(
                            at,
                            Observation::RestartPoint {
                                reader,
                                phase,
                                pair: &paired,
                                checkpoint: &checkpoint,
                                recovered
                            }
                        )
                        .unwrap()
                        .restart
                        .is_none()
                );
                selector
                    .observe(
                        at,
                        Observation::ReaderResumeApplied {
                            reader,
                            pair: &paired,
                            application_ref: &source,
                        },
                    )
                    .unwrap();
            }
            let selected = selector
                .observe(
                    at,
                    Observation::RestartPoint {
                        reader,
                        phase,
                        pair: &paired,
                        checkpoint: &checkpoint,
                        recovered,
                    },
                )
                .unwrap();
            let request = selected.restart.unwrap();
            assert_eq!(request.position, paired.resume_recorded);
            assert!(
                selector
                    .observe(
                        at,
                        Observation::RestartPoint {
                            reader,
                            phase,
                            pair: &paired,
                            checkpoint: &checkpoint,
                            recovered
                        }
                    )
                    .unwrap()
                    .restart
                    .is_none()
            );
            assert!(
                selector
                    .observe(
                        delivery(5, tick + 1),
                        Observation::Restarted {
                            request: &request,
                            loaded_checkpoint: &source,
                            raw_ref: &source
                        }
                    )
                    .is_err()
            );
            let done = selector
                .observe(
                    delivery(6, tick + 1),
                    Observation::Restarted {
                        request: &request,
                        loaded_checkpoint: &checkpoint,
                        raw_ref: &source,
                    },
                )
                .unwrap();
            assert_eq!(done.receipts[0].reason, "named_restart_reopened");
            assert!(selector.finish(160_000_000).unwrap().is_empty());
        }
    }

    #[test]
    fn rs06_boundary_t14_distinguishes_actual_fill_and_named_first_child() {
        for (case, phase, height, until) in [
            ("B1-t14-fill-wait", MaterialPhase::Fill, 75, 77_200_000),
            (
                "B1-t14-first-child-wait",
                MaterialPhase::FirstChild,
                76,
                86_200_000,
            ),
        ] {
            let input = Input::new(case);
            let mut selector = input.selector();
            let paired = pair(33, 75);
            selector
                .observe(
                    delivery(1, 67_500_000),
                    Observation::ResumeFinalized {
                        pair: &paired,
                        activation_us: 76_000_000,
                    },
                )
                .unwrap();
            let at = delivery(2, 76_100_000);
            let raw = reference("runtime/real-dependency.bin");
            let offer = |reader, height, phase| Observation::ReaderOffer {
                origin: at,
                reader,
                raw_ref: &raw,
                object: ReaderObject::ResumeDependency {
                    position: paired.resume_recorded,
                    tx_hash: paired.tx_hash,
                    height,
                    phase,
                },
            };
            assert_eq!(
                selector
                    .observe(at, offer(ReaderId::GfrA, height, phase))
                    .unwrap()
                    .route,
                Route::Pass
            );
            assert_eq!(
                selector
                    .observe(at, offer(ReaderId::GfrB, height + 1, phase))
                    .unwrap()
                    .route,
                Route::Pass
            );
            if phase == MaterialPhase::FirstChild {
                assert_eq!(
                    selector
                        .observe(at, offer(ReaderId::GfrB, height, phase))
                        .unwrap()
                        .route,
                    Route::Pass
                );
                selector
                    .observe(
                        at,
                        Observation::ReaderResumeApplied {
                            reader: ReaderId::GfrB,
                            pair: &paired,
                            application_ref: &raw,
                        },
                    )
                    .unwrap();
            }
            assert_eq!(
                selector
                    .observe(at, offer(ReaderId::GfrB, height, phase))
                    .unwrap()
                    .route,
                Route::HoldUntilTick { tick_us: until }
            );
            let ready = selector
                .observe(delivery(3, until), offer(ReaderId::GfrB, height, phase))
                .unwrap();
            assert_eq!(ready.receipts[0].status, Status::Release);
        }
    }

    #[test]
    fn rs06_boundary_reconcile_requires_actual_release_and_same_original() {
        let input = Input::new("E3b-reconcile");
        let mut selector = input.selector();
        let original = intent(L1Lane::Governance);
        let raw = reference("runtime/gateway-release.json");
        let at = delivery(20, 68_531_000);
        let before = selector
            .observe(
                at,
                Observation::Tx {
                    next_block: 35,
                    origin: at,
                    intent: &original,
                    class: TxClass::Resume,
                },
            )
            .unwrap();
        assert!(before.ordering.is_empty());
        let emitted = selector
            .observe(
                at,
                Observation::ResumeReleased {
                    intent: &original,
                    release_ref: &raw,
                },
            )
            .unwrap();
        assert_eq!(
            emitted
                .ordering
                .iter()
                .map(|r| r.tick_us)
                .collect::<Vec<_>>(),
            vec![68_750_000, 82_000_000]
        );
        let stop = emitted.ordering[0];
        let restore = emitted.ordering[1];
        let duplicate = selector
            .observe(
                at,
                Observation::ResumeReleased {
                    intent: &original,
                    release_ref: &raw,
                },
            )
            .unwrap();
        assert!(duplicate.ordering.is_empty() && duplicate.receipts.is_empty());
        selector
            .observe(
                delivery(21, 68_750_000),
                Observation::OrderingTransitionApplied {
                    change: stop,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        let mut substituted = intent(L1Lane::Governance);
        substituted.raw_tx_ref = reference("runtime/substitution.bin");
        assert!(
            selector
                .observe(
                    delivery(22, 69_000_000),
                    Observation::ResumeReconciled {
                        intent: &substituted,
                        reconcile_ref: &raw
                    }
                )
                .is_err()
        );
        let recheck = selector
            .observe(
                delivery(23, 69_000_000),
                Observation::ResumeReconciled {
                    intent: &original,
                    reconcile_ref: &raw,
                },
            )
            .unwrap();
        assert!(
            recheck
                .receipts
                .iter()
                .any(|r| r.reason == "reconcile_same_original_tx")
        );
        let resumed = selector
            .observe(
                delivery(24, 82_000_000),
                Observation::OrderingTransitionApplied {
                    change: restore,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        assert_eq!(resumed.receipts[0].reason, "reconcile_ordering_restored");
        assert!(
            selector
                .finish(160_000_000)
                .unwrap()
                .iter()
                .all(|r| !r.reason.starts_with("reconcile_"))
        );

        let mut late = input.selector();
        let actual = late
            .observe(
                delivery(30, 82_000_000),
                Observation::ResumeReleased {
                    intent: &original,
                    release_ref: &raw,
                },
            )
            .unwrap();
        assert!(actual.ordering.is_empty());
        assert!(
            actual
                .receipts
                .iter()
                .any(|r| r.reason == "reconcile_first_release_after_window")
        );
    }

    #[test]
    fn rs06_boundary_e3b_records_actual_empty_and_preserves_prior_proposals() {
        let input = Input::new("E3b");
        let mut selector = input.selector();
        let raw = reference("runtime/ordering.bin");
        let body = delivery(1, 13_000_000);
        let data = || Observation::OrderingOffer {
            origin: body,
            empty_heartbeat: false,
            raw_ref: &raw,
        };
        assert_eq!(
            selector.observe(body, data()).unwrap().route,
            Route::HoldUntilTick {
                tick_us: 68_000_000
            }
        );
        let beat = delivery(2, 13_000_000);
        assert_eq!(
            selector
                .observe(
                    beat,
                    Observation::OrderingOffer {
                        origin: beat,
                        empty_heartbeat: true,
                        raw_ref: &raw
                    }
                )
                .unwrap()
                .route,
            Route::Pass
        );
        selector
            .observe(
                delivery(3, 13_001_000),
                Observation::OrderingFinalized {
                    offer_event_id: Some(2),
                    q: 42,
                    theta_us: 13_000_000,
                    message_count: 0,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        let closed = selector
            .observe(delivery(4, 13_100_000), Observation::Clock)
            .unwrap();
        assert_eq!(closed.receipts[0].reason, "one_finalized_empty_heartbeat");
        let close_edge = delivery(10, 13_100_000);
        let duplicate = selector
            .observe(
                close_edge,
                Observation::OrderingFinalized {
                    offer_event_id: Some(2),
                    q: 42,
                    theta_us: 13_000_000,
                    message_count: 0,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        assert!(duplicate.receipts.is_empty());
        let stopped = selector
            .observe(
                close_edge,
                Observation::OrderingFinalized {
                    offer_event_id: None,
                    q: 43,
                    theta_us: 13_100_000,
                    message_count: 1,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        assert_eq!(
            stopped.receipts[0].reason,
            "finalization_during_ordering_stop"
        );
        assert!(
            selector
                .observe(
                    close_edge,
                    Observation::OrderingOffer {
                        origin: beat,
                        empty_heartbeat: false,
                        raw_ref: &raw,
                    }
                )
                .is_err()
        );
        assert_eq!(
            selector
                .observe(
                    close_edge,
                    Observation::OrderingOffer {
                        origin: beat,
                        empty_heartbeat: true,
                        raw_ref: &raw,
                    }
                )
                .unwrap()
                .route,
            Route::Pass
        );
        let in_flight = selector
            .observe(
                delivery(5, 16_001_000),
                Observation::OrderingFinalized {
                    offer_event_id: None,
                    q: 44,
                    theta_us: 16_000_000,
                    message_count: 1,
                    raw_ref: &raw,
                },
            )
            .unwrap();
        assert_eq!(in_flight.route, Route::Pass);
        assert_eq!(in_flight.receipts[0].status, Status::Miss);
        let sustained = selector.observe(delivery(6, 68_000_000), data()).unwrap();
        assert_eq!(sustained.route, Route::Pass);
        assert!(
            sustained
                .receipts
                .iter()
                .any(|row| row.status == Status::Release)
        );
    }
}
