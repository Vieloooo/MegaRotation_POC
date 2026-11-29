//! The Force suite reducer. The caller resolves delivered public reader material,
//! commits State and Step together, and releases effects only after its durable Ack.

use std::collections::{BTreeMap, BTreeSet};

use poc_types::domain::{
    Cid, Hash32, PublicConfig, RegionId, RegistryRecord, ReplayIndex, ReplayKind, ReplayPosition,
    ResultKey,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    policy::{self, PolicyBasis, RecoveryBudget},
    probe::{self, Reachability, Region, Round},
    request::{Inclusion, Intent, Payload, PreparedTx, Requests, Signature, Stage, THRESHOLD},
    types::{
        ClockSample, DeliveredEvent, EventPoint, FileRef, GovernanceAction, GovernanceIntent,
        GovernanceTransaction, ProbeReply, ProbeRequest, SignerObservation, SignerStepOutput,
        Snapshot, SubmissionBudget, TraceOutcome,
    },
};

const STALL_US: u64 = 3_000_000;
const HEAD_AGE_US: u64 = 1_000_000;
const SIGN_US: u64 = 10_000;
const SEND_US: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Tip {
    pub q: u64,
    pub theta_us: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Clock {
    pub as_of_us: u64,
    pub received_us: u64,
    pub lease_end_us: u64,
    pub offset_us: i64,
    pub uncertainty_us: u64,
}

impl Clock {
    fn usable(self, now_us: u64) -> bool {
        self.as_of_us <= self.received_us
            && self.received_us <= now_us
            && now_us < self.lease_end_us
            && self.offset_us.unsigned_abs() <= 1_000
            && self.uncertainty_us <= 1_000
    }

    fn freshness(self, now_us: u64, theta_us: u64) -> Result<u64, &'static str> {
        if !self.usable(now_us) {
            return Err("CLOCK_UNSAFE");
        }
        let age = i128::from(now_us) + i128::from(self.offset_us) - i128::from(theta_us);
        if theta_us > now_us
            || age < 0
            || age + i128::from(self.uncertainty_us) > i128::from(HEAD_AGE_US)
        {
            return Err("ORDERING_STALE");
        }
        Ok(age as u64 + self.uncertainty_us)
    }
}

/// Parsed local facts. The adapter resolves the shared observation and exposes
/// a tip here only after both announced prefixes match verified prefixes and
/// reader replay has committed the corresponding Espresso position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct View {
    pub observation: SignerObservation,
    pub tip: Option<Tip>,
    pub clock: Option<Clock>,
    pub duty: Duty,
    pub next_height: u64,
    pub history: Option<(Hash32, PolicyBasis)>,
    pub on_chain_request: u64,
    pub on_chain_seq: u64,
    pub public_control_pending: bool,
    pub resume_reason: bool,
    pub budget: Option<SubmissionBudget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Duty {
    Next {
        cid: Cid,
        region: RegionId,
        h_min: u64,
        h_max: u64,
        assignment_key_us: u64,
    },
    Pending {
        no_eligible_plan: bool,
        source: Option<RegionId>,
    },
    Halt,
}

/// Decode the referenced material through the existing public reader and Clock
/// adapter. The resolved states include only facts delivered to this signer.
pub(crate) struct Observed {
    pub duty: Duty,
    pub next_height: u64,
    pub history: Option<(Hash32, PolicyBasis)>,
    pub on_chain_request: u64,
    pub on_chain_seq: u64,
    pub public_control_pending: bool,
    pub resume_reason: bool,
    pub clock: Option<(ClockSample, u64)>,
    pub budget: Option<(FileRef, SubmissionBudget)>,
    pub physical: Vec<Physical>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProbeReport {
    pub region: RegionId,
    pub round: u64,
    pub requests: Vec<ProbeRequest>,
    pub replies: Vec<ProbeReply>,
}

#[cfg(test)]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProbeGroupManifest {
    pub version: u8,
    pub run_id: Hash32,
    pub config_hash: Hash32,
    pub signer: u8,
    pub recipient: String,
    pub original_delivery_us: u64,
    pub round: u64,
    pub members: [ProbeGroupMemberRef; 3],
}

#[cfg(test)]
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProbeGroupMemberRef {
    pub region: RegionId,
    pub round: u64,
    pub source: String,
    pub source_seq: u64,
    pub produced_us: u64,
    pub recipient: String,
    pub delivered_us: u64,
    pub raw_ref: FileRef,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct ProbeGroup {
    config_hash: Hash32,
    original_delivery_us: u64,
    members: [CertifiedProbeReport; 3],
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct CertifiedProbeReport {
    envelope: DeliveredEvent,
    round: Round,
    report: Hash32,
    replies: Vec<probe::ReplyResult>,
}

fn budget_usable(budget: &SubmissionBudget, now_us: u64, send_in_us: u64) -> bool {
    budget.as_of_tick_us <= now_us
        && now_us < budget.valid_until_us
        && budget.inclusion_min_s <= budget.inclusion_max_s
        && now_us
            .checked_add(send_in_us)
            .is_some_and(|send| send <= budget.broadcast_by_us)
}

/// Derived only from the physical part of a committed, verified G append.
/// Regional proof and public availability events cannot produce this fact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Physical {
    pub branch: u64,
    pub result: ResultKey,
    pub native_hash: Hash32,
    pub available: Tip,
    pub accepted: ReplayPosition,
    pub qualified_at_us: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Delivery {
    pub branch: u64,
    pub gpos: ReplayPosition,
    pub height: u64,
    pub native_hash: Hash32,
    pub evidence: Hash32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum RecoveryState {
    Preparing {
        branch: u64,
        deadline_us: u64,
    },
    Waiting {
        branch: u64,
        cid: Cid,
        deadline_us: u64,
    },
    Recovered(Physical),
    BudgetExceeded(ReplayPosition),
    Replaced(ReplayPosition),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Activation {
    pub branch: u64,
    pub cid: Option<Cid>,
    pub deadline_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SignerState {
    view: Option<View>,
    regions: [Region; 3],
    tips: Vec<Tip>,
    begin_us: Option<u64>,
    progress_us: Option<u64>,
    accepted: BTreeSet<ResultKey>,
    delivery: BTreeMap<u64, BTreeMap<u64, Vec<Delivery>>>,
}

impl SignerState {
    fn unsafe_probe_clock(&self, tick: u64) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| view.clock.is_none_or(|clock| !clock.usable(tick)))
    }

    fn observe(
        &mut self,
        config: &PublicConfig,
        view: View,
        tick: u64,
    ) -> Result<(), &'static str> {
        let changed = self.view.as_ref().is_none_or(|old| {
            old.duty != view.duty || old.observation.branch != view.observation.branch
        });
        if changed {
            self.begin_us = match view.duty {
                Duty::Next {
                    h_min,
                    assignment_key_us,
                    ..
                } => Some(
                    poc_core::metadata::l2_timestamp_us(config, h_min)
                        .map_err(|_| "INVALID_DUTY")?
                        .max(assignment_key_us),
                ),
                Duty::Pending { .. } | Duty::Halt => None,
            };
            self.progress_us = self.begin_us;
        }
        let fresh_tip = view.tip.filter(|tip| {
            view.clock
                .is_some_and(|clock| clock.freshness(tick, tip.theta_us).is_ok())
        });
        if let Some(tip) = fresh_tip {
            if self.tips.last() != Some(&tip) {
                if self
                    .tips
                    .last()
                    .is_some_and(|old| tip.q <= old.q || tip.theta_us <= old.theta_us)
                {
                    self.tips.clear();
                } else if self.tips.len() == 3 {
                    self.tips.remove(0);
                }
                self.tips.push(tip);
            }
        } else {
            self.tips.clear();
        }
        self.view = Some(view);
        Ok(())
    }

    fn accept(&mut self, row: &Physical) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        let Duty::Next { cid, .. } = view.duty else {
            return false;
        };
        if view.observation.branch != row.branch
            || cid != row.result.cid
            || !self.accepted.insert(row.result)
        {
            return false;
        }
        self.progress_us = self.progress_us.map(|prior| prior.max(row.accepted.key_us));
        true
    }

    fn decide(&self, cfg: &Config<'_>, tick: u64, send_in_us: u64) -> Decision {
        let Some(view) = &self.view else {
            return Decision::with_reason("INPUTS_NOT_READY");
        };
        let mut decision = Decision {
            observation: Some(view.observation.delivered_event.raw_ref.clone()),
            budget_ref: view.observation.submission_budget_ref.clone(),
            probe_reports: self.regions.each_ref().map(|state| state.last_report),
            history_ref: view.history.map(|(reference, _)| reference),
            begin_us: self.begin_us,
            progress_us: self.progress_us,
            tips: self.tips.clone(),
            ..Decision::with_reason("INPUTS_NOT_READY")
        };
        decision.reason = match self.eligibility(cfg, tick, send_in_us, &mut decision) {
            Ok(reason) | Err(reason) => reason.into(),
        };
        decision
    }

    fn eligibility(
        &self,
        cfg: &Config<'_>,
        tick: u64,
        send_in_us: u64,
        decision: &mut Decision,
    ) -> Result<&'static str, &'static str> {
        let view = self.view.as_ref().ok_or("INPUTS_NOT_READY")?;
        let tip = view.tip.ok_or("INPUTS_NOT_READY")?;
        view.clock
            .ok_or("CLOCK_UNSAFE")?
            .freshness(tick, tip.theta_us)?;
        if view.public_control_pending {
            return Err("CONTROL_IN_FLIGHT");
        }
        if view.resume_reason {
            return Err("RESUME_PRIORITY");
        }
        let (incumbent, source, reason) = match view.duty {
            Duty::Halt => return Err("HALT"),
            Duty::Pending {
                no_eligible_plan: false,
                ..
            } => return Err("NO_ELIGIBLE_BOUNDARY"),
            Duty::Pending { source, .. } => (None, source, "NO_ELIGIBLE_PLAN_RECOVERY"),
            Duty::Next { region, h_max, .. } => {
                let start = self.begin_us.ok_or("INPUTS_NOT_READY")?;
                let stop = poc_core::metadata::l2_timestamp_us(
                    cfg.public,
                    h_max.checked_add(1).ok_or("INVALID_DUTY")?,
                )
                .map_err(|_| "INVALID_DUTY")?;
                if tip.theta_us < start {
                    return Err("BEFORE_WINDOW");
                }
                if tip.theta_us >= stop {
                    return Err("OUTSIDE_DUTY");
                }
                if tip
                    .theta_us
                    .saturating_sub(self.progress_us.ok_or("INPUTS_NOT_READY")?)
                    < STALL_US
                {
                    return Err("PROGRESSING");
                }
                (Some(region), Some(region), "STALL_ELIGIBLE")
            }
        };
        if self.tips.len() != 3 || self.tips.last() != Some(&tip) {
            return Err("ORDERING_NOT_ADVANCING");
        }
        let (_, basis) = view.history.ok_or("AUTHORIZATION_UNRESOLVED")?;
        let online = self
            .regions
            .iter()
            .enumerate()
            .fold(0, |mask, (idx, state)| {
                mask | (u8::from(state.fresh_online(tick)) << idx)
            });
        let (policy, target) = policy::candidates(basis, online, incumbent, source)?;
        decision.candidate_mask = Some(policy.enabled_mask);
        decision.order = Some(policy.order);
        decision.target = target;
        if target.is_none() {
            return Err("NO_TARGET");
        }
        let submission = view.budget.as_ref().ok_or("BUDGET_INPUT_MISSING")?;
        if !budget_usable(submission, tick, send_in_us) {
            return Err("WINDOW_BUDGET");
        }
        let budget = policy::budget(
            cfg.public,
            view.next_height,
            submission.inclusion_max_s,
            cfg.expiry_us,
            cfg.grace_us,
        )
        .ok_or("WINDOW_BUDGET")?;
        decision.recovery_budget = Some(budget);
        if !budget.timely() {
            return Err("WINDOW_BUDGET");
        }
        decision.intent = Some(Intent {
            target_beta: view.observation.branch,
            enabled_mask: policy.enabled_mask,
            order: policy.order,
            signed_floor: policy.signed_floor,
        });
        Ok(reason)
    }
}

pub(crate) struct Config<'a> {
    pub public: &'a PublicConfig,
    pub expiry_us: u64,
    pub grace_us: u64,
}

/// The crypto boundary is the existing Authority codec. Signature and prepared
/// results are authenticated against the fixed payload and expected identities.
pub(crate) trait AuthorityCodec {
    fn digest(&self, payload: Payload) -> Result<Hash32, &'static str>;
    fn sign(&self, signer: u8, payload: Payload) -> Result<Signature, &'static str>;
    fn verify_signature(&self, payload: Payload, proof: &Signature) -> bool;
    fn verify_prepared(
        &self,
        payload: Payload,
        signatures: [&Signature; THRESHOLD],
        tx: &PreparedTx,
    ) -> bool;
}

// Event payloads are the internal result of resolving FS01 raw references. These
// are persisted facts and actions, never a second on-wire observation encoding.
#[derive(Clone, Debug)]
pub(crate) enum Input {
    Observe {
        view: View,
        physical: Vec<Physical>,
    },
    Round {
        round: Round,
        report: Hash32,
        replies: Vec<probe::ReplyResult>,
    },
    #[cfg(test)]
    ProbeGroup(ProbeGroup),
    ProbeUnavailable {
        region: RegionId,
        round: Option<u64>,
    },
    Delivery(Delivery),
    Poll,
    SignDue {
        request_id: u64,
    },
    Signed {
        request_id: u64,
        proof: Signature,
    },
    Prepared {
        request_id: u64,
        tx: PreparedTx,
    },
    Receipt {
        request_id: u64,
        inclusion: Inclusion,
        finalized: bool,
    },
    Removed {
        request_id: u64,
        block_hash: Hash32,
    },
    Resolution {
        request_id: u64,
        at: ReplayPosition,
        applied: Option<Activation>,
    },
    FinalizedConflict,
    Reload {
        complete_rounds: bool,
    },
    StorageGap,
    StorageRestored,
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    envelope: DeliveredEvent,
    signer: Option<u8>,
    input: Input,
}

impl Event {
    pub fn delivered(
        envelope: DeliveredEvent,
        signer: Option<u8>,
        input: Input,
    ) -> Result<Self, &'static str> {
        if matches!(input, Input::Observe { .. } | Input::Round { .. }) {
            return Err("UNRESOLVED_GOVERNANCE_INPUT");
        }
        #[cfg(test)]
        if matches!(input, Input::ProbeGroup(_)) {
            return Err("UNRESOLVED_GOVERNANCE_INPUT");
        }
        Ok(Self {
            envelope,
            signer,
            input,
        })
    }

    pub fn observation(
        observation: SignerObservation,
        observed: Observed,
    ) -> Result<Self, &'static str> {
        let envelope = observation.delivered_event.clone();
        let signer = observation.signer_id;
        let ObservationTipParts { tip, clock } = observation_parts(&observation, &observed);
        let budget = observed
            .budget
            .filter(|(source, _)| observation.submission_budget_ref.as_ref() == Some(source))
            .map(|(_, budget)| budget);
        if let Duty::Next { cid, .. } = observed.duty
            && Some(cid) != observation.cid
        {
            return Err("OBSERVATION_DUTY_CONFLICT");
        }
        Ok(Self {
            envelope,
            signer: Some(signer),
            input: Input::Observe {
                view: View {
                    observation,
                    tip,
                    clock,
                    duty: observed.duty,
                    next_height: observed.next_height,
                    history: observed.history,
                    on_chain_request: observed.on_chain_request,
                    on_chain_seq: observed.on_chain_seq,
                    public_control_pending: observed.public_control_pending,
                    resume_reason: observed.resume_reason,
                    budget,
                },
                physical: observed.physical,
            },
        })
    }

    fn tick(&self) -> u64 {
        self.envelope.delivered_us
    }
}

struct ObservationTipParts {
    tip: Option<Tip>,
    clock: Option<Clock>,
}

fn observation_parts(observation: &SignerObservation, observed: &Observed) -> ObservationTipParts {
    let tip = observation
        .espresso_verified
        .as_ref()
        .filter(|tip| {
            observation.missing.is_empty()
                && observation.l1_advertised.is_some()
                && observation
                    .l1_advertised
                    .as_ref()
                    .zip(observation.l1_verified.as_ref())
                    .is_some_and(|(advertised, verified)| {
                        advertised.block == verified.block
                            && advertised.prefix_ref.sha256 == verified.prefix_ref.sha256
                    })
                && observation
                    .espresso_advertised
                    .as_ref()
                    .is_some_and(|advertised| {
                        advertised.q == tip.q
                            && advertised.theta_us == tip.theta_us
                            && advertised.prefix_ref.sha256 == tip.prefix_ref.sha256
                    })
                && observation.q == Some(tip.q)
                && observation.theta_us == Some(tip.theta_us)
                && observation.replay_pc.as_ref().is_some_and(|pc| {
                    pc.kind == ReplayKind::Espresso
                        && pc.index == ReplayIndex::Espresso(tip.q)
                        && pc.key_us == tip.theta_us
                })
        })
        .map(|tip| Tip {
            q: tip.q,
            theta_us: tip.theta_us,
        });
    let clock = observed.clock.as_ref().and_then(|(sample, received_us)| {
        if observation.delivered_event.run_id != poc_types::hex(&sample.run_id) {
            return None;
        }
        let as_of = i64::try_from(sample.as_of_tick_us).ok()?;
        Some(Clock {
            as_of_us: sample.as_of_tick_us,
            received_us: *received_us,
            lease_end_us: sample.lease_end_tick_us,
            uncertainty_us: sample.uncertainty_us,
            offset_us: sample.node_time_at_as_of_us.checked_sub(as_of)?,
        })
    });
    ObservationTipParts { tip, clock }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Decision {
    pub reason: String,
    pub observation: Option<FileRef>,
    pub budget_ref: Option<FileRef>,
    pub probe_reports: [Option<Hash32>; 3],
    pub history_ref: Option<Hash32>,
    pub begin_us: Option<u64>,
    pub progress_us: Option<u64>,
    pub tips: Vec<Tip>,
    pub target: Option<RegionId>,
    pub candidate_mask: Option<u8>,
    pub order: Option<[u8; 3]>,
    pub recovery_budget: Option<RecoveryBudget>,
    pub intent: Option<Intent>,
}

impl Decision {
    fn with_reason(reason: &str) -> Self {
        Self {
            reason: reason.into(),
            observation: None,
            budget_ref: None,
            probe_reports: [None; 3],
            history_ref: None,
            begin_us: None,
            progress_us: None,
            tips: Vec::new(),
            target: None,
            candidate_mask: None,
            order: None,
            recovery_budget: None,
            intent: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ForceAssessment {
    pub decision: Decision,
    pub replay_pc: Option<ReplayPosition>,
    pub budget: SubmissionBudget,
    pub on_chain_request: u64,
    pub on_chain_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Effect {
    Propose {
        payload: Payload,
        digest: Hash32,
        signer: u8,
    },
    Sign {
        payload: Payload,
        proof: Signature,
    },
    Submit {
        payload: Payload,
        tx: PreparedTx,
    },
    Reconcile {
        payload: Payload,
        tx: PreparedTx,
    },
}

pub(crate) struct ActionRefs {
    pub payload: FileRef,
    pub proof: FileRef,
    pub actor: String,
    pub raw_transaction: Option<FileRef>,
}

impl Effect {
    pub fn action_id(&self) -> String {
        match self {
            Self::Propose { payload, .. } => format!("gov/{}/propose", payload.request_id),
            Self::Sign { payload, proof } => {
                format!("gov/{}/sign/{}", payload.request_id, proof.signer)
            }
            Self::Submit { payload, .. } | Self::Reconcile { payload, .. } => {
                format!("gov/{}/submit", payload.request_id)
            }
        }
    }

    pub fn materialize(&self, refs: ActionRefs) -> Result<GovernanceAction, &'static str> {
        let intent = |payload: &Payload, digest| GovernanceIntent {
            request_id: payload.request_id,
            control_seq: payload.control_seq,
            digest,
            payload_ref: refs.payload.clone(),
            signer_or_sender: refs.actor.clone(),
            proof_ref: refs.proof.clone(),
        };
        Ok(match self {
            Self::Propose {
                payload, digest, ..
            } => GovernanceAction::Propose(intent(payload, *digest)),
            Self::Sign { payload, proof } => GovernanceAction::Sign(intent(payload, proof.digest)),
            Self::Submit { payload, tx } | Self::Reconcile { payload, tx } => {
                let transaction = GovernanceTransaction {
                    request_id: payload.request_id,
                    control_seq: payload.control_seq,
                    digest: tx.digest,
                    payload_ref: refs.payload,
                    signer_or_sender: refs.actor,
                    proof_ref: refs.proof,
                    raw_tx_ref: refs.raw_transaction.ok_or("MISSING_RAW_TRANSACTION")?,
                    tx_hash: tx.hash,
                    nonce: tx.nonce,
                };
                if matches!(self, Self::Submit { .. }) {
                    GovernanceAction::Submit(transaction)
                } else {
                    GovernanceAction::Reconcile(transaction)
                }
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProbeLog {
    pub signer: u8,
    pub region: RegionId,
    pub round: Option<u64>,
    pub responsive_count: Option<u32>,
    pub previous: Option<Reachability>,
    pub state: Reachability,
    pub close_us: Option<u64>,
    pub delivery_late: bool,
    pub replies: Vec<probe::ReplyResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub log_seq: u64,
    pub event: DeliveredEvent,
    pub tick_us: u64,
    pub decisions: [Decision; 3],
    pub probe_log: Vec<ProbeLog>,
    pub reason: Option<String>,
    pub actions: Vec<Effect>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    source: String,
    source_seq: u64,
    produced_us: u64,
    kind: String,
    raw_ref: FileRef,
    output: Step,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    run_id: Hash32,
    config_hash: Hash32,
    signers: [SignerState; 3],
    pub requests: Requests,
    pub recovery: BTreeMap<u64, RecoveryState>,
    ticks_us: u64,
    last_trace_seq: u64,
    seen: BTreeMap<String, BTreeMap<u64, Seen>>,
    log_seq: u64,
    storage_gap: bool,
    sign_actions: BTreeSet<(u64, u8)>,
    applied_branch_floor: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    version: u64,
    through: EventPoint,
    state: State,
}

impl State {
    pub fn new(run_id: Hash32, config_hash: Hash32) -> Self {
        Self {
            run_id,
            config_hash,
            signers: Default::default(),
            requests: Requests::default(),
            recovery: BTreeMap::new(),
            ticks_us: 0,
            last_trace_seq: 0,
            seen: BTreeMap::new(),
            log_seq: 0,
            storage_gap: false,
            sign_actions: BTreeSet::new(),
            applied_branch_floor: 0,
        }
    }

    /// Convert the intended effects to R1 actions by archiving their actual raw
    /// material. The returned state and actions are one controlled commit.
    pub fn reduce(
        mut self,
        cfg: &Config<'_>,
        crypto: &impl AuthorityCodec,
        event: Event,
        mut archive: impl FnMut(&Effect, &Step) -> Result<ActionRefs, &'static str>,
    ) -> Result<SignerStepOutput<Self, Step>, &'static str> {
        let release_tick = self.ticks_us.max(event.tick());
        let decision_log = self.step(cfg, crypto, event)?;
        let pending_actions = decision_log
            .actions
            .iter()
            .filter(|effect| self.can_release(effect, cfg, release_tick))
            .map(|effect| effect.materialize(archive(effect, &decision_log)?))
            .collect::<Result<_, _>>()?;
        Ok(SignerStepOutput {
            new_state: self,
            decision_log,
            pending_actions,
        })
    }

    fn can_release(&self, effect: &Effect, cfg: &Config<'_>, release_tick: u64) -> bool {
        let Some(active) = self.requests.active() else {
            return false;
        };
        if self.requests.stopped {
            return false;
        }
        let can_sign = |payload: &Payload, signer: u8, delay: u64| {
            !self.storage_gap
                && !active.released
                && active.payload == *payload
                && !active.expired(release_tick)
                && self.signers[signer as usize]
                    .decide(cfg, release_tick, delay)
                    .intent
                    == Some(payload.intent)
        };
        match effect {
            Effect::Propose {
                payload, signer, ..
            } => can_sign(payload, *signer, SIGN_US + SEND_US),
            Effect::Sign { payload, proof } => can_sign(payload, proof.signer, SEND_US),
            Effect::Submit { payload, tx } | Effect::Reconcile { payload, tx } => {
                active.stage == Stage::SubmittedUnknown
                    && active.payload == *payload
                    && active.prepared.as_ref() == Some(tx)
            }
        }
    }

    pub fn probe_event(
        &self,
        envelope: DeliveredEvent,
        signer: u8,
        origin_us: u64,
        region: RegionId,
        number: u64,
        registry: &RegistryRecord,
        report_bytes: &[u8],
    ) -> Event {
        let digest = Sha256::digest(report_bytes);
        let verified = (envelope.raw_ref.sha256 == poc_types::hex(&digest))
            .then(|| serde_json::from_slice::<ProbeReport>(report_bytes).ok())
            .flatten()
            .filter(|report| report.region == region && report.round == number)
            .and_then(|report| {
                probe::verify_round(
                    self.run_id,
                    self.config_hash,
                    origin_us,
                    region,
                    number,
                    registry,
                    &report.requests,
                    &report.replies,
                )
                .ok()
            });
        let input = match verified {
            Some((round, replies)) => Input::Round {
                round,
                report: Hash32::new(digest.into()),
                replies,
            },
            None => Input::ProbeUnavailable {
                region,
                round: Some(number),
            },
        };
        Event {
            envelope,
            signer: Some(signer),
            input,
        }
    }

    #[cfg(test)]
    pub(crate) fn probe_group_event(
        &self,
        envelope: DeliveredEvent,
        manifest_bytes: &[u8],
        reports: [&[u8]; 3],
        registry: &RegistryRecord,
    ) -> Result<Event, &'static str> {
        check_ref(&envelope.raw_ref, manifest_bytes).map_err(|_| "PROBE_GROUP_MANIFEST_REF")?;
        let manifest: ProbeGroupManifest =
            serde_json::from_slice(manifest_bytes).map_err(|_| "PROBE_GROUP_MANIFEST_ENCODING")?;
        if serde_json::to_vec(&manifest).as_deref().ok() != Some(manifest_bytes) {
            return Err("PROBE_GROUP_MANIFEST_ENCODING");
        }
        if manifest.version != 1
            || manifest.run_id != self.run_id
            || manifest.config_hash != self.config_hash
            || envelope.run_id != poc_types::hex(manifest.run_id.as_bytes())
            || manifest.signer >= 3
            || manifest.recipient != format!("signer{}", manifest.signer)
            || envelope.recipient != manifest.recipient
            || envelope.produced_us > manifest.original_delivery_us
        {
            return Err("PROBE_GROUP_SCOPE");
        }
        let mut members = Vec::with_capacity(3);
        for (index, (member, bytes)) in manifest.members.into_iter().zip(reports).enumerate() {
            if usize::from(member.region.get()) != index
                || member.round != manifest.round
                || member.recipient != manifest.recipient
                || member.delivered_us != manifest.original_delivery_us
                || member.produced_us > member.delivered_us
                || member.source.is_empty()
            {
                return Err("PROBE_GROUP_MEMBER_SCOPE");
            }
            check_ref(&member.raw_ref, bytes).map_err(|_| "PROBE_GROUP_REPORT_REF")?;
            let child = DeliveredEvent {
                source: member.source,
                source_seq: member.source_seq,
                produced_us: member.produced_us,
                delivered_us: member.delivered_us,
                raw_ref: member.raw_ref,
                ..envelope.clone()
            };
            let checked = self.probe_event(
                child,
                manifest.signer,
                0,
                member.region,
                member.round,
                registry,
                bytes,
            );
            let Input::Round {
                round,
                report,
                replies,
            } = checked.input
            else {
                return Err("PROBE_GROUP_REPORT_UNAVAILABLE");
            };
            members.push(CertifiedProbeReport {
                envelope: checked.envelope,
                round,
                report,
                replies,
            });
        }
        Ok(Event {
            envelope,
            signer: Some(manifest.signer),
            input: Input::ProbeGroup(ProbeGroup {
                config_hash: manifest.config_hash,
                original_delivery_us: manifest.original_delivery_us,
                members: members.try_into().map_err(|_| "PROBE_GROUP_MEMBER_SCOPE")?,
            }),
        })
    }

    pub fn checkpoint(
        &self,
        through: &EventPoint,
        trace_line: &[u8],
    ) -> Result<Vec<u8>, &'static str> {
        self.check_cut(through, trace_line)?;
        serde_json::to_vec(&Checkpoint {
            version: 1,
            through: through.clone(),
            state: self.clone(),
        })
        .map_err(|_| "GOVERNANCE_SNAPSHOT_ENCODING")
    }

    pub fn restore(
        snapshot: &Snapshot,
        run_id: Hash32,
        config_hash: Hash32,
        trace_line: &[u8],
        mut read: impl FnMut(&FileRef) -> Result<Vec<u8>, &'static str>,
    ) -> Result<Self, &'static str> {
        if snapshot.version != 1
            || snapshot.run_id != poc_types::hex(run_id.as_bytes())
            || snapshot.config_hash != poc_types::hex(config_hash.as_bytes())
        {
            return Err("GOVERNANCE_SNAPSHOT_SCOPE");
        }
        for supporting in [
            &snapshot.components.region_journals,
            &snapshot.components.public_readers,
        ] {
            check_ref(supporting, &read(supporting)?)?;
        }
        let governance = &snapshot.components.governance;
        let bytes = read(governance)?;
        check_ref(governance, &bytes)?;
        let checkpoint: Checkpoint =
            serde_json::from_slice(&bytes).map_err(|_| "GOVERNANCE_SNAPSHOT_ENCODING")?;
        if checkpoint.version != 1
            || checkpoint.through != snapshot.through
            || checkpoint.state.run_id != run_id
            || checkpoint.state.config_hash != config_hash
        {
            return Err("GOVERNANCE_SNAPSHOT_SCOPE");
        }
        checkpoint.state.check_cut(&snapshot.through, trace_line)?;
        checkpoint.state.requests.validate()?;
        Ok(checkpoint.state)
    }

    fn check_cut(&self, through: &EventPoint, trace_line: &[u8]) -> Result<(), &'static str> {
        if trace_line.last() != Some(&b'\n')
            || through.seq != self.last_trace_seq
            || through.tick_us != self.ticks_us
            || through.event_sha256 != poc_types::hex(&Sha256::digest(trace_line))
        {
            return Err("GOVERNANCE_SNAPSHOT_CUT");
        }
        let row: DeliveredEvent =
            serde_json::from_slice(trace_line).map_err(|_| "GOVERNANCE_SNAPSHOT_TRACE")?;
        let seen = self
            .seen
            .get(&row.recipient)
            .and_then(|events| events.get(&row.event_id));
        if row.outcome != TraceOutcome::Committed
            || row.seq != through.seq
            || row.delivered_us != through.tick_us
            || seen
                .is_none_or(|seen| seen.output.event != row || seen.output.log_seq != self.log_seq)
        {
            return Err("GOVERNANCE_SNAPSHOT_CUT");
        }
        Ok(())
    }

    pub fn step(
        &mut self,
        cfg: &Config<'_>,
        crypto: &impl AuthorityCodec,
        event: Event,
    ) -> Result<Step, &'static str> {
        self.step_inner(cfg, Some(crypto), event)
    }

    /// Replay Force observations while the caller owns the shared control slot.
    pub fn observe_for_shared_slot(
        &mut self,
        cfg: &Config<'_>,
        event: Event,
    ) -> Result<Step, &'static str> {
        if !self.requests.history.is_empty()
            || self.requests.stopped
            || matches!(
                event.input,
                Input::SignDue { .. }
                    | Input::Signed { .. }
                    | Input::Prepared { .. }
                    | Input::Receipt { .. }
                    | Input::Removed { .. }
                    | Input::Resolution { .. }
                    | Input::FinalizedConflict
            )
        {
            return Err("SHARED_SLOT_OWNS_FORCE_CONTROL");
        }
        self.step_inner(cfg, None, event)
    }

    pub fn assess_for_shared_slot(
        &self,
        cfg: &Config<'_>,
        signer: u8,
        tick_us: u64,
        send_in_us: u64,
    ) -> Option<ForceAssessment> {
        let signer = self.signers.get(usize::from(signer))?;
        let view = signer.view.as_ref()?;
        let budget = view.budget.clone()?;
        let mut decision = self.decision_at(signer, cfg, tick_us, send_in_us);
        if self.storage_gap || tick_us < self.ticks_us {
            decision.intent = None;
            decision.reason = "INPUTS_NOT_READY".into();
        }
        Some(ForceAssessment {
            decision,
            replay_pc: view.observation.replay_pc.clone(),
            budget,
            on_chain_request: view.on_chain_request,
            on_chain_seq: view.on_chain_seq,
        })
    }

    /// Install the branch floor after the shared slot's verified GFR application.
    pub fn advance_shared_branch_floor(&mut self, branch: u64) {
        self.applied_branch_floor = self.applied_branch_floor.max(branch);
    }

    fn decision_at(
        &self,
        signer: &SignerState,
        cfg: &Config<'_>,
        tick_us: u64,
        send_in_us: u64,
    ) -> Decision {
        let mut decision = signer.decide(cfg, tick_us, send_in_us);
        if decision
            .intent
            .is_some_and(|intent| intent.target_beta < self.applied_branch_floor)
        {
            decision.intent = None;
            decision.reason = "STALE_BRANCH".into();
        }
        decision
    }

    fn step_inner(
        &mut self,
        cfg: &Config<'_>,
        crypto: Option<&dyn AuthorityCodec>,
        event: Event,
    ) -> Result<Step, &'static str> {
        let delivered = &event.envelope;
        if delivered.run_id != poc_types::hex(self.run_id.as_bytes())
            || delivered.produced_us > delivered.delivered_us
        {
            return Err("INVALID_DELIVERED_EVENT");
        }
        #[cfg(test)]
        if let Input::ProbeGroup(group) = &event.input
            && group.config_hash != self.config_hash
        {
            return Err("PROBE_GROUP_SCOPE");
        }
        if let Some(seen) = self
            .seen
            .get(&delivered.recipient)
            .and_then(|events| events.get(&delivered.event_id))
        {
            return if seen.source == delivered.source
                && seen.source_seq == delivered.source_seq
                && seen.produced_us == delivered.produced_us
                && seen.kind == delivered.kind
                && seen.raw_ref == delivered.raw_ref
            {
                Ok(seen.output.clone())
            } else {
                Err("CONFLICTING_EVENT")
            };
        }
        if event.tick() < self.ticks_us
            || delivered.seq <= self.last_trace_seq
            || event.signer.is_some_and(|signer| signer >= 3)
        {
            return Err("INVALID_EVENT_ORDER_OR_SIGNER");
        }
        let seq = self
            .log_seq
            .checked_add(1)
            .ok_or("GOVERNANCE_LOG_EXHAUSTED")?;
        let mut step = Step {
            log_seq: seq,
            event: delivered.clone(),
            tick_us: event.tick(),
            decisions: std::array::from_fn(|_| Decision::with_reason("INPUTS_NOT_READY")),
            probe_log: Vec::new(),
            reason: None,
            actions: Vec::new(),
        };
        if let Err(reason) = self.apply(cfg, crypto, &event, &mut step) {
            #[cfg(test)]
            if matches!(event.input, Input::ProbeGroup(_)) {
                return Err(reason);
            }
            step.reason = Some(reason.into());
        }
        self.invalidate_unsafe_probes(event.tick(), &mut step);
        self.expire_probes(event.tick(), &mut step);
        for signer in &mut self.signers {
            if let Some(view) = &signer.view
                && !matches!((view.clock, view.tip), (Some(clock), Some(tip)) if clock.freshness(event.tick(), tip.theta_us).is_ok())
            {
                signer.tips.clear();
            }
        }

        let delay = match event.input {
            Input::Prepared { .. } => 0,
            Input::Signed { .. } | Input::SignDue { .. } => SEND_US,
            _ if self
                .requests
                .active()
                .is_some_and(|proposal| proposal.stage == Stage::Signed) =>
            {
                SEND_US
            }
            _ => SIGN_US + SEND_US,
        };
        step.decisions = self
            .signers
            .each_ref()
            .map(|signer| self.decision_at(signer, cfg, event.tick(), delay));
        if let Some(crypto) = crypto {
            self.progress_recovery();
            if step.reason.is_none() {
                self.control(crypto, &event, &mut step);
            }
        }
        self.log_seq = seq;
        self.ticks_us = event.tick();
        self.last_trace_seq = delivered.seq;
        self.seen
            .entry(delivered.recipient.clone())
            .or_default()
            .insert(
                delivered.event_id,
                Seen {
                    source: delivered.source.clone(),
                    source_seq: delivered.source_seq,
                    produced_us: delivered.produced_us,
                    kind: delivered.kind.clone(),
                    raw_ref: delivered.raw_ref.clone(),
                    output: step.clone(),
                },
            );
        Ok(step)
    }

    fn apply(
        &mut self,
        cfg: &Config<'_>,
        crypto: Option<&dyn AuthorityCodec>,
        event: &Event,
        step: &mut Step,
    ) -> Result<(), &'static str> {
        match &event.input {
            Input::Observe { view, physical } => {
                let id = event.signer.ok_or("MISSING_SIGNER")? as usize;
                let signer = &mut self.signers[id];
                let previously_selected = physical
                    .iter()
                    .filter(|row| signer.accept(row))
                    .cloned()
                    .collect::<Vec<_>>();
                signer.observe(cfg.public, view.clone(), event.tick())?;
                if let Duty::Next { cid, .. } = view.duty {
                    for recovery in self.recovery.values_mut() {
                        if let RecoveryState::Preparing {
                            branch,
                            deadline_us,
                        } = recovery
                            && *branch == view.observation.branch
                        {
                            *recovery = RecoveryState::Waiting {
                                branch: *branch,
                                cid,
                                deadline_us: *deadline_us,
                            };
                        }
                    }
                }
                for row in previously_selected
                    .iter()
                    .chain(physical.iter().filter(|row| signer.accept(row)))
                {
                    for recovery in self.recovery.values_mut() {
                        if matches!(recovery, RecoveryState::Waiting { branch, cid, deadline_us }
                            if *branch == row.branch && *cid == row.result.cid && row.accepted.key_us < *deadline_us)
                        {
                            *recovery = RecoveryState::Recovered(row.clone());
                        }
                    }
                }
            }
            Input::Round {
                round,
                report,
                replies,
            } => {
                let id = event.signer.ok_or("MISSING_SIGNER")?;
                if self.signers[id as usize].unsafe_probe_clock(event.tick()) {
                    self.mark_unknown(id, round.region, Some(round.number), step);
                    return Ok(());
                }
                let missing = self.signers[id as usize].regions[round.region.get() as usize]
                    .last_round
                    .as_ref()
                    .and_then(|old| old.number.checked_add(1))
                    .filter(|next| *next < round.number);
                if let Some(missing) = missing {
                    self.mark_unknown(id, round.region, Some(missing), step);
                }
                let region = &mut self.signers[id as usize].regions[round.region.get() as usize];
                let is_new = region
                    .last_round
                    .as_ref()
                    .is_none_or(|old| old.number < round.number);
                let previous = region.close(round.clone(), *report, event.tick())?;
                if is_new
                    && region.last_report == Some(*report)
                    && region.last_round.as_ref() == Some(round)
                {
                    step.probe_log.push(ProbeLog {
                        signer: id,
                        region: round.region,
                        round: Some(round.number),
                        responsive_count: Some(round.count()),
                        previous,
                        state: region.state,
                        close_us: Some(round.close_us),
                        delivery_late: event.tick() - round.close_us > probe::LOG_US,
                        replies: replies.clone(),
                    });
                }
            }
            #[cfg(test)]
            Input::ProbeGroup(group) => self.apply_probe_group(cfg, crypto, event, group, step)?,
            Input::ProbeUnavailable { region, round } => {
                let id = event.signer.ok_or("MISSING_SIGNER")?;
                self.mark_unknown(id, *region, *round, step);
            }
            Input::Delivery(row) => {
                let id = event.signer.ok_or("MISSING_SIGNER")? as usize;
                let history = self.signers[id]
                    .delivery
                    .entry(row.branch)
                    .or_default()
                    .entry(row.height)
                    .or_default();
                if !history.contains(row) {
                    history.push(row.clone());
                }
            }
            Input::Receipt {
                request_id,
                inclusion,
                finalized,
            } => {
                self.requests.include(*request_id, *inclusion, *finalized)?;
            }
            Input::Removed {
                request_id,
                block_hash,
            } => self.requests.removed(*request_id, *block_hash)?,
            Input::Resolution {
                request_id,
                at,
                applied,
            } => {
                if let Some(activation) = applied {
                    let proposal = self
                        .requests
                        .history
                        .get(request_id)
                        .ok_or("MISSING_REQUEST")?;
                    if proposal.payload.intent.target_beta.checked_add(1) != Some(activation.branch)
                        || activation.deadline_us < at.key_us
                    {
                        return Err("WRONG_APPLIED_DUTY");
                    }
                }
                let duplicate = self.requests.active != Some(*request_id);
                self.requests
                    .resolve(*request_id, at.clone(), applied.is_some())?;
                if let Some(activation) = applied
                    && !duplicate
                {
                    self.applied_branch_floor = self.applied_branch_floor.max(activation.branch);
                    for row in self.recovery.values_mut() {
                        if matches!(
                            row,
                            RecoveryState::Preparing { .. } | RecoveryState::Waiting { .. }
                        ) {
                            *row = RecoveryState::Replaced(at.clone());
                        }
                    }
                    self.recovery.insert(
                        *request_id,
                        match activation.cid {
                            Some(cid) => RecoveryState::Waiting {
                                branch: activation.branch,
                                cid,
                                deadline_us: activation.deadline_us,
                            },
                            None => RecoveryState::Preparing {
                                branch: activation.branch,
                                deadline_us: activation.deadline_us,
                            },
                        },
                    );
                }
            }
            Input::FinalizedConflict => {
                self.requests.stopped = true;
                return Err("FINALIZED_PREFIX_CONFLICT");
            }
            Input::Reload {
                complete_rounds: false,
            }
            | Input::StorageGap => {
                let storage_gap = matches!(event.input, Input::StorageGap);
                self.storage_gap |= storage_gap;
                for id in 0..3 {
                    for region in 0..3 {
                        self.mark_unknown(
                            id,
                            RegionId::new(region).expect("three regions"),
                            None,
                            step,
                        );
                    }
                    self.signers[id as usize].tips.clear();
                }
            }
            Input::StorageRestored => self.storage_gap = false,
            Input::Signed { request_id, proof } => {
                let crypto = crypto.ok_or("SHARED_SLOT_OWNS_FORCE_CONTROL")?;
                let signer = event.signer.ok_or("MISSING_SIGNER")?;
                let proposal = self.requests.active().ok_or("STALE_SIGNATURE")?;
                if *request_id != proposal.payload.request_id
                    || proof.signer != signer
                    || !self.sign_actions.contains(&(*request_id, signer))
                    || !crypto.verify_signature(proposal.payload, proof)
                {
                    return Err("INVALID_GOVERNANCE_SIGNATURE");
                }
            }
            Input::Prepared { request_id, tx } => {
                let crypto = crypto.ok_or("SHARED_SLOT_OWNS_FORCE_CONTROL")?;
                let proposal = self
                    .requests
                    .history
                    .get_mut(request_id)
                    .ok_or("MISSING_REQUEST")?;
                let [a, b] = tx.signers;
                let (Some(first), Some(second)) =
                    (proposal.signatures.get(&a), proposal.signatures.get(&b))
                else {
                    return Err("INVALID_PREPARED_SIGNATURES");
                };
                if !crypto.verify_prepared(proposal.payload, [first, second], tx) {
                    return Err("INVALID_PREPARED_TRANSACTION");
                }
                proposal.record_prepared(tx.clone())?;
            }
            Input::Reload {
                complete_rounds: true,
            }
            | Input::Poll
            | Input::SignDue { .. } => {}
        }
        Ok(())
    }

    #[cfg(test)]
    fn apply_probe_group(
        &mut self,
        cfg: &Config<'_>,
        crypto: Option<&dyn AuthorityCodec>,
        event: &Event,
        group: &ProbeGroup,
        step: &mut Step,
    ) -> Result<(), &'static str> {
        let id = event.signer.ok_or("MISSING_SIGNER")?;
        let signer = usize::from(id);
        let tick = event.tick();
        if tick != group.original_delivery_us {
            return Err("PROBE_GROUP_DELIVERY_TICK");
        }
        if !self.signers[signer]
            .view
            .as_ref()
            .and_then(|view| view.clock)
            .is_some_and(|clock| clock.usable(tick))
        {
            return Err("CLOCK_UNSAFE");
        }

        let mut staged = self.clone();
        let mut staged_step = step.clone();
        for member in &group.members {
            let round = &member.round;
            if !tick
                .checked_sub(round.close_us)
                .is_some_and(|age| age <= probe::FRESH_US)
            {
                return Err("PROBE_GROUP_REPORT_OUTSIDE_FRESHNESS");
            }
            let region = usize::from(round.region.get());
            let is_new = staged.signers[signer].regions[region]
                .last_round
                .as_ref()
                .is_none_or(|prior| prior.number < round.number);
            let log_start = staged_step.probe_log.len();
            let child = Event {
                envelope: member.envelope.clone(),
                signer: Some(id),
                input: Input::Round {
                    round: round.clone(),
                    report: member.report,
                    replies: member.replies.clone(),
                },
            };
            staged.apply(cfg, crypto, &child, &mut staged_step)?;
            let applied = &staged.signers[signer].regions[region];
            let closes = staged_step.probe_log[log_start..].iter().filter(|log| {
                log.signer == id
                    && log.region == round.region
                    && log.round == Some(round.number)
                    && log.responsive_count == Some(round.count())
                    && log.close_us == Some(round.close_us)
            });
            if !is_new
                || applied.last_round.as_ref() != Some(round)
                || applied.last_report != Some(member.report)
                || closes.count() != 1
            {
                return Err("PROBE_GROUP_REPORT_NOT_INSTALLED");
            }
        }
        *self = staged;
        *step = staged_step;
        Ok(())
    }

    fn invalidate_unsafe_probes(&mut self, tick: u64, step: &mut Step) {
        for id in 0..3 {
            if self.signers[id].unsafe_probe_clock(tick) {
                for region in 0..3 {
                    let state = &self.signers[id].regions[region];
                    if state.state != Reachability::Unknown {
                        let round = state.last_round.as_ref().map(|round| round.number);
                        self.mark_unknown(
                            id as u8,
                            RegionId::new(region as u8).expect("three regions"),
                            round,
                            step,
                        );
                    }
                }
            }
        }
    }

    fn mark_unknown(&mut self, signer: u8, region: RegionId, round: Option<u64>, step: &mut Step) {
        let state = &mut self.signers[signer as usize].regions[region.get() as usize];
        let previous = state.unavailable(round);
        if state.state != Reachability::Unknown {
            return;
        }
        step.probe_log.push(ProbeLog {
            signer,
            region,
            round,
            responsive_count: None,
            previous,
            state: Reachability::Unknown,
            close_us: None,
            delivery_late: false,
            replies: Vec::new(),
        });
    }

    fn expire_probes(&mut self, tick: u64, step: &mut Step) {
        for (id, signer) in self.signers.iter_mut().enumerate() {
            for (number, region) in signer.regions.iter_mut().enumerate() {
                if let Some(previous) = region.expire(tick) {
                    step.probe_log.push(ProbeLog {
                        signer: id as u8,
                        region: RegionId::new(number as u8).expect("three regions"),
                        round: region.last_round.as_ref().map(|round| round.number),
                        responsive_count: None,
                        previous: Some(previous),
                        state: Reachability::Unknown,
                        close_us: None,
                        delivery_late: false,
                        replies: Vec::new(),
                    });
                }
            }
        }
    }

    fn progress_recovery(&mut self) {
        for recovery in self.recovery.values_mut() {
            if let RecoveryState::Waiting {
                branch,
                deadline_us,
                ..
            }
            | RecoveryState::Preparing {
                branch,
                deadline_us,
            } = recovery
            {
                let complete = self
                    .signers
                    .iter()
                    .filter_map(|state| state.view.as_ref())
                    .filter(|view| view.observation.branch == *branch)
                    .find_map(|view| {
                        let pc = view.observation.replay_pc.as_ref()?;
                        let reached = if pc.key_us == *deadline_us {
                            // Same-key L1 controls precede both timers. A resolved
                            // SessionEnd comes from the reader's selected duty.
                            match (pc.kind, &pc.index) {
                                (ReplayKind::Expire, ReplayIndex::Height(height)) => {
                                    view.duty == Duty::Halt && *height == view.next_height
                                }
                                (ReplayKind::SessionEnd, ReplayIndex::Session(session)) => {
                                    session.beta == *branch && view.duty != Duty::Halt
                                }
                                (ReplayKind::Espresso, ReplayIndex::Espresso(_)) => true,
                                _ => false,
                            }
                        } else {
                            pc.key_us > *deadline_us
                        };
                        reached.then_some(pc)
                    });
                if let Some(pc) = complete {
                    *recovery = RecoveryState::BudgetExceeded(pc.clone());
                }
            }
        }
    }

    fn control(&mut self, crypto: &dyn AuthorityCodec, event: &Event, step: &mut Step) {
        if self.requests.stopped {
            step.reason = Some("FINALIZED_PREFIX_CONFLICT".into());
            return;
        }
        if let Some(proposal) = self.requests.active()
            && proposal.released
        {
            if proposal.stage == Stage::SubmittedUnknown
                && matches!(
                    event.input,
                    Input::Poll | Input::Reload { .. } | Input::Removed { .. }
                )
            {
                step.actions.push(Effect::Reconcile {
                    payload: proposal.payload,
                    tx: proposal.prepared.clone().expect("released transaction"),
                });
            }
            step.reason = Some("CONTROL_IN_FLIGHT".into());
            return;
        }

        let mut replaced = false;
        if let Some(proposal) = self.requests.active() {
            let intent = proposal.payload.intent;
            let proposer = proposal.proposer as usize;
            let supported = step
                .decisions
                .iter()
                .filter(|row| row.intent == Some(intent))
                .count();
            let changed = step.decisions[proposer]
                .intent
                .is_some_and(|current| current != intent)
                || proposal.signatures.keys().any(|id| {
                    step.decisions[*id as usize]
                        .intent
                        .is_some_and(|current| current != intent)
                });
            let lost = step.decisions[proposer].intent.is_none()
                || proposal
                    .signatures
                    .keys()
                    .any(|id| step.decisions[*id as usize].intent.is_none());
            let reason = if proposal.expired(event.tick()) {
                Some("PROPOSAL_EXPIRED")
            } else if changed {
                Some("PAYLOAD_CHANGED")
            } else if supported == 0 || lost || self.storage_gap {
                Some("PROPOSAL_GUARD_LOST")
            } else {
                None
            };
            if let Some(reason) = reason {
                self.requests
                    .abandon(reason)
                    .expect("known unreleased proposal");
                step.reason = Some(reason.into());
                replaced = true;
            }
        }
        if self.storage_gap {
            step.reason = Some("STORAGE_GAP".into());
            return;
        }

        if self.requests.active.is_none()
            && (!matches!(
                event.input,
                Input::SignDue { .. } | Input::Signed { .. } | Input::Prepared { .. }
            ) || replaced)
        {
            let mut preferred = None;
            for (id, decision) in step.decisions.iter().enumerate() {
                if let Some(intent) = decision.intent {
                    let count = step
                        .decisions
                        .iter()
                        .filter(|row| row.intent == Some(intent))
                        .count();
                    if preferred.is_none_or(|(_, _, best)| count > best) {
                        preferred = Some((id, intent, count));
                    }
                }
            }
            if let Some((id, intent, _)) = preferred {
                let (on_chain_id, on_chain_seq) = self
                    .signers
                    .iter()
                    .filter_map(|signer| signer.view.as_ref())
                    .fold((0, 0), |(id, seq), view| {
                        (id.max(view.on_chain_request), seq.max(view.on_chain_seq))
                    });
                if let Some(payload) = self.requests.next(intent, on_chain_id, on_chain_seq) {
                    match crypto.digest(payload) {
                        Ok(digest) => {
                            self.requests
                                .propose(payload, digest, event.tick(), id as u8);
                            step.actions.push(Effect::Propose {
                                payload,
                                digest,
                                signer: id as u8,
                            });
                        }
                        Err(reason) => step.reason = Some(reason.into()),
                    }
                } else {
                    step.reason = Some("GOVERNANCE_SEQUENCE_EXHAUSTED".into());
                }
            }
        }
        let Some(proposal) = self.requests.active_mut() else {
            return;
        };
        let payload = proposal.payload;
        let expected = Some(payload.intent);
        let supported = step
            .decisions
            .iter()
            .filter(|row| row.intent == expected)
            .count();
        match &event.input {
            Input::SignDue { request_id } if *request_id == payload.request_id => {
                let Some(signer) = event.signer else {
                    return;
                };
                if step.decisions[signer as usize].intent == expected
                    && self.sign_actions.insert((*request_id, signer))
                {
                    match crypto.sign(signer, payload) {
                        Ok(proof)
                            if proof.signer == signer
                                && crypto.verify_signature(payload, &proof) =>
                        {
                            match proposal.sign(proof.clone()) {
                                Ok(true) => step.actions.push(Effect::Sign { payload, proof }),
                                Ok(false) => {}
                                Err(reason) => step.reason = Some(reason.into()),
                            }
                        }
                        Ok(_) => step.reason = Some("INVALID_GOVERNANCE_SIGNATURE".into()),
                        Err(reason) => step.reason = Some(reason.into()),
                    }
                    if step.actions.is_empty() {
                        self.sign_actions.remove(&(*request_id, signer));
                    }
                }
            }
            Input::Signed { request_id, proof } if *request_id == payload.request_id => {
                if step.decisions[proof.signer as usize].intent == expected {
                    if let Err(reason) = proposal.sign(proof.clone()) {
                        step.reason = Some(reason.into());
                    }
                } else {
                    step.reason = Some("SIGNER_GUARD_LOST".into());
                }
            }
            Input::Prepared { request_id, tx } if *request_id == payload.request_id => {
                let [a, b] = tx.signers;
                if proposal.prepared.as_ref() == Some(tx)
                    && step.decisions[a as usize].intent == expected
                    && step.decisions[b as usize].intent == expected
                {
                    match proposal.release() {
                        Ok(()) => step.actions.push(Effect::Submit {
                            payload,
                            tx: tx.clone(),
                        }),
                        Err(reason) => step.reason = Some(reason.into()),
                    }
                } else {
                    step.reason = Some("BROADCAST_RECHECK_FAILED".into());
                }
            }
            _ => {}
        }
        if supported < THRESHOLD && step.reason.is_none() {
            step.reason = Some("NO_QUORUM".into());
        }
    }
}

fn check_ref(reference: &FileRef, bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.is_empty()
        || reference.path.is_empty()
        || reference.sha256 != poc_types::hex(&Sha256::digest(bytes))
    {
        return Err("GOVERNANCE_SNAPSHOT_FILE_REF");
    }
    Ok(())
}
