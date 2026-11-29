//! RESUME eligibility from one signer's released, verified inputs.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use poc_authorization::RegionalPolicy;
use poc_types::domain::{PublicConfig, RegistryRecord, ReplayIndex, ReplayKind};
use poc_viewer_gfr::compare_positions;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::{
    ClockSample, Profile,
    m1_smoke::{
        force_suite::{
            governance::{Duty, ProbeReport},
            policy::PolicyBasis,
            probe,
        },
        m5::{self, Heads, Solution},
        resume_suite::{
            PortResult,
            api::{
                DeliveredBytes, Delivery, DeliveryView, EspressoTip, FileRef, Hash32, L1BlockRef,
                PublisherPath, ReaderId, RegionId, ReplayPosition, SignerObservation,
                SubmissionBudget, TraceOutcome,
            },
        },
    },
};

#[path = "prefix.rs"]
pub(crate) mod prefix;

#[cfg(test)]
pub(crate) use prefix::DerivedPrefix;

const SECOND: u64 = 1_000_000;
const PROBE_FRESH_US: u64 = 2_300_000;
const ANNOUNCEMENT_US: u64 = 10 * SECOND;
const MIN_RESPONSES: u32 = 4;

pub(crate) struct Config<'a> {
    pub public: &'a PublicConfig,
    pub registry: &'a RegistryRecord,
    pub run_id: Hash32,
    pub config_hash: Hash32,
    pub probe_origin_us: u64,
    pub sequence_window_blocks: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClockMaterial {
    pub sample: ClockSample,
    pub received_us: u64,
}

impl ClockMaterial {
    fn age(&self, now_us: u64, theta_us: u64) -> Result<u64, &'static str> {
        let sample = &self.sample;
        let offset = i128::from(sample.node_time_at_as_of_us) - i128::from(sample.as_of_tick_us);
        if sample.as_of_tick_us > self.received_us
            || self.received_us > now_us
            || now_us >= sample.lease_end_tick_us
            || offset.unsigned_abs() > u128::from(m5::SKEW_US)
            || sample.uncertainty_us > m5::SKEW_US
        {
            return Err("CLOCK_UNSAFE");
        }
        let age = i128::from(now_us) + offset - i128::from(theta_us);
        let upper = age + i128::from(sample.uncertainty_us);
        if theta_us > now_us || age < 0 || upper > i128::from(SECOND) {
            return Err("ORDERING_STALE");
        }
        Ok(upper as u64)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TailMaterial {
    pub duty: Duty,
    pub pc: Option<ReplayPosition>,
    pub halted_at: Option<ReplayPosition>,
}

/// Hashes from an independently verified native execution prefix, in order
/// starting at the configured genesis. source_ref identifies that raw prefix.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativePrefix {
    pub version: u16,
    pub genesis_height: u64,
    pub hashes: Vec<Hash32>,
    pub source_ref: FileRef,
}

impl NativePrefix {
    fn head(&self, cfg: &Config<'_>) -> Option<(u64, Hash32)> {
        if self.version != 1
            || self.genesis_height != cfg.public.genesis.block.height
            || self.hashes.first().copied() != Some(cfg.public.genesis_native_hash)
        {
            return None;
        }
        let last = u64::try_from(self.hashes.len().checked_sub(1)?).ok()?;
        Some((self.genesis_height.checked_add(last)?, *self.hashes.last()?))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryMaterial {
    pub basis: PolicyBasis,
    pub pc: Option<ReplayPosition>,
    pub branch: u64,
    pub l1: L1BlockRef,
    pub on_chain_request: u64,
    pub on_chain_seq: u64,
    pub public_control_pending: bool,
    pub anchor_ready_refs: [Option<FileRef>; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum RecoveryReason {
    HashDivergence {
        height: u64,
        g_hash: Hash32,
        d_hash: Hash32,
        g_source: FileRef,
        d_source: FileRef,
    },
    HaltedDAdvanced {
        halted_at: ReplayPosition,
        frozen_height: u64,
        d_height: u64,
        g_source: FileRef,
        d_source: FileRef,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ResumeIntent {
    pub enabled_mask: u8,
    pub order: [u8; 3],
    pub signed_floor: u64,
    pub target_height: u64,
    pub signed_origin: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SortingObservation {
    tip: EspressoTip,
    delivery: Delivery,
    clock_ref: FileRef,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ReceivedPath {
    region: RegionId,
    publisher_id: String,
    endpoint_id: String,
    ready: bool,
    observed_tick_us: u64,
    received_tick_us: u64,
    evidence_ref: FileRef,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Services {
    d_prefix_ref: FileRef,
    d_height: u64,
    d_origin: L1BlockRef,
    inbox_cursor: Option<u64>,
    cursor_written_at: Option<poc_types::domain::L1Position>,
    pending_bound: Option<u64>,
    bound_through: Option<u64>,
    jobs_ref: Option<FileRef>,
    write_ready_ref: Option<FileRef>,
    batcher_ready_ref: Option<FileRef>,
    certifier_ready_ref: Option<FileRef>,
    da_ready_ref: Option<FileRef>,
    missing: Vec<String>,
}

impl Services {
    fn ready(&self) -> bool {
        self.write_ready_ref.is_some()
            && self.batcher_ready_ref.is_some()
            && self.certifier_ready_ref.is_some()
            && self.da_ready_ref.is_some()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ClosedRound {
    region: RegionId,
    number: u64,
    close_us: u64,
    distinct_replies: u32,
    raw_ref: FileRef,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct SignerState {
    observation: Option<SignerObservation>,
    clock: Option<ClockMaterial>,
    last_tip: Option<EspressoTip>,
    sorting: Vec<SortingObservation>,
    paths: Vec<ReceivedPath>,
    history: Option<HistoryMaterial>,
    rounds: Vec<ClosedRound>,
    reason: Option<RecoveryReason>,
    g_height: Option<u64>,
    halted: bool,
    budget: Option<SubmissionBudget>,
    services: Option<Services>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Decision<'a> {
    pub reason: Option<&'a RecoveryReason>,
    pub wait: Option<&'static str>,
    pub intent: Option<ResumeIntent>,
    pub(in crate::m1_smoke) solution: Option<Solution>,
    pub on_chain_request: u64,
    pub on_chain_seq: u64,
    pub region: Option<RegionId>,
    pub ordering_age_us: Option<u64>,
    pub tick_us: u64,
    pub sequence_window_blocks: u64,
    observation: Option<&'a SignerObservation>,
    sorting: &'a [SortingObservation],
    paths: &'a [ReceivedPath],
    rounds: &'a [ClosedRound],
    history: Option<&'a HistoryMaterial>,
    budget: Option<&'a SubmissionBudget>,
    services: Option<&'a Services>,
}

impl SignerState {
    pub(crate) fn replay_pc(&self) -> Option<&ReplayPosition> {
        let observation = self.observation.as_ref()?;
        (observation.delivered_event.outcome == TraceOutcome::Committed
            && observation.missing.is_empty())
        .then_some(observation.replay_pc.as_ref())
        .flatten()
    }

    pub(crate) fn observe(
        &mut self,
        cfg: &Config<'_>,
        at: Delivery,
        observation: SignerObservation,
        delivery: Option<&DeliveryView>,
        publisher_paths: Vec<PublisherPath>,
        bytes: &impl DeliveredBytes,
    ) -> PortResult<()> {
        let envelope = &observation.delivered_event;
        let signer = observation.signer_id;
        let reader = [ReaderId::Signer0, ReaderId::Signer1, ReaderId::Signer2]
            .get(usize::from(signer))
            .ok_or("INVALID_SIGNER_ID")?;
        if envelope.run_id != poc_types::hex(cfg.run_id.as_bytes())
            || envelope.recipient != format!("signer-{signer}")
            || at.event_id != envelope.event_id
            || at.producer_seq != envelope.source_seq
            || at.produced_tick_us != envelope.produced_us
            || at.delivered_tick_us != envelope.delivered_us
            || at.produced_tick_us > at.delivered_tick_us
        {
            return Err("WRONG_SIGNER_DELIVERY".into());
        }
        if envelope.outcome == TraceOutcome::Replay {
            return Ok(());
        }
        let now_us = at.delivered_tick_us;
        let clock =
            read::<ClockMaterial>(bytes, &observation.clock_sample_and_lease_ref).filter(|clock| {
                let sample = &clock.sample;
                let node = 100 + u32::from(signer);
                sample.run_id == *cfg.run_id.as_bytes()
                    && sample.node == node
                    && sample.incarnation != 0
                    && sample.sequence != 0
                    && sample.request_id != 0
                    && sample.clock_domain
                        == crate::hash_parts(
                            b"I1/clock-domain/v1",
                            &[
                                cfg.run_id.as_bytes(),
                                cfg.config_hash.as_bytes(),
                                &node.to_be_bytes(),
                            ],
                        )
                    && sample.rate_profile == Profile::rate_profile()
                    && clock.received_us <= now_us
            });
        if self
            .clock
            .as_ref()
            .zip(clock.as_ref())
            .is_some_and(|(previous, next)| next.received_us >= previous.sample.lease_end_tick_us)
        {
            // A new sample cannot retroactively cover a gap in the former lease.
            self.sorting.clear();
        }
        self.clock = clock;

        let l1 = observation.l1_verified.as_ref().filter(|tip| {
            observation.l1_advertised.as_ref().is_some_and(|adv| {
                adv.block == tip.block && adv.prefix_ref.sha256 == tip.prefix_ref.sha256
            }) && checked_bytes(bytes, &tip.prefix_ref).is_some()
        });
        let tip = observation.espresso_verified.as_ref().filter(|tip| {
            observation.espresso_advertised.as_ref().is_some_and(|adv| {
                adv.q == tip.q
                    && adv.theta_us == tip.theta_us
                    && adv.prefix_ref.sha256 == tip.prefix_ref.sha256
            }) && observation.q == Some(tip.q)
                && observation.theta_us == Some(tip.theta_us)
                && observation.replay_pc.as_ref().is_some_and(|pc| {
                    pc.kind == ReplayKind::Espresso
                        && pc.index == ReplayIndex::Espresso(tip.q)
                        && pc.key_us == tip.theta_us
                })
                && checked_bytes(bytes, &tip.prefix_ref).is_some()
        });
        let tail = read::<TailMaterial>(bytes, &observation.tail_ref).filter(|tail| {
            tail.pc == observation.replay_pc
                && match &tail.duty {
                    Duty::Next { cid, .. } => {
                        observation.cid == Some(*cid) && tail.halted_at.is_none()
                    }
                    Duty::Pending { .. } => observation.cid.is_none() && tail.halted_at.is_none(),
                    Duty::Halt => {
                        observation.cid.is_none()
                            && tail.halted_at.as_ref().zip(tail.pc.as_ref()).is_some_and(
                                |(halt, pc)| {
                                    compare_positions(halt, pc)
                                        .is_ok_and(|ord| ord != Ordering::Greater)
                                },
                            )
                    }
                }
        });
        self.observe_sorting(
            at,
            &observation,
            tip.filter(|_| l1.is_some() && tail.is_some() && observation.missing.is_empty()),
        );
        self.update_paths(now_us, publisher_paths, bytes);

        self.history = read::<HistoryMaterial>(bytes, &observation.history_policy_ref)
            .filter(|history| {
                history.pc == observation.replay_pc
                    && history.branch == observation.branch
                    && l1.is_some_and(|tip| history.l1 == tip.block)
            })
            .map(|mut history| {
                for reference in &mut history.anchor_ready_refs {
                    *reference = readable(bytes, reference.as_ref());
                }
                history
            });
        self.rounds = rounds(cfg, now_us, &observation.probe_round_refs, bytes).unwrap_or_default();
        self.budget = observation
            .submission_budget_ref
            .as_ref()
            .and_then(|reference| read::<SubmissionBudget>(bytes, reference))
            .filter(|budget| checked_bytes(bytes, &budget.commitment_ref).is_some());

        let view = delivery.filter(|view| {
            view.reader == *reader
                && l1.is_some_and(|l1| {
                    view.verified_l1.as_ref().is_some_and(|tip| {
                        tip.block == l1.block && tip.prefix_ref.sha256 == l1.prefix_ref.sha256
                    }) && view
                        .cursor_written_at
                        .is_none_or(|pos| pos.block <= l1.block.height)
                })
        });
        self.services = view.and_then(|view| {
            let d = view.d.as_ref()?;
            Some(Services {
                d_prefix_ref: d.prefix_ref.clone(),
                d_height: d.height,
                d_origin: d.origin,
                inbox_cursor: view.inbox_cursor,
                cursor_written_at: view.cursor_written_at,
                pending_bound: view.pending_advance_bound,
                bound_through: view.pending_bound_through_block,
                jobs_ref: readable(bytes, view.pending_jobs_ref.as_ref()),
                write_ready_ref: readable(bytes, view.l1_write_ready_ref.as_ref()),
                batcher_ready_ref: readable(bytes, view.batcher_ready_ref.as_ref()),
                certifier_ready_ref: readable(bytes, view.certifier_ready_ref.as_ref()),
                da_ready_ref: readable(bytes, view.da_ready_ref.as_ref()),
                missing: view.missing.clone(),
            })
        });

        self.reason = None;
        self.g_height = None;
        self.halted = false;
        if let (Some(tail), Some(_tip), Some(l1), Some(view)) = (tail, tip, l1, view)
            && observation.delivered_event.outcome == TraceOutcome::Committed
            && observation.missing.is_empty()
            && let Some(d_head) = view.d.as_ref()
            && observation.d_head_ref.sha256 == d_head.prefix_ref.sha256
            && let Some(g) = native_prefix(cfg, bytes, &observation.g_head_ref)
            && let Some((g_height, _)) = g.head(cfg)
            && let Some(d) = prefix::verified_hashes(cfg.public, *reader, l1, d_head, bytes)
        {
            self.g_height = Some(g_height);
            self.halted = tail.halted_at.is_some();
            self.reason = recovery_reason(
                &g,
                g_height,
                &d,
                d_head.height,
                &d_head.prefix_ref,
                tail.halted_at,
            );
        }
        self.observation = Some(observation);
        Ok(())
    }

    fn observe_sorting(
        &mut self,
        at: Delivery,
        observation: &SignerObservation,
        tip: Option<&EspressoTip>,
    ) {
        let now_us = at.delivered_tick_us;
        let fresh = |tip: &EspressoTip| {
            self.clock
                .as_ref()
                .is_some_and(|clock| clock.age(now_us, tip.theta_us).is_ok())
        };
        if self.sorting.last().is_some_and(|prior| !fresh(&prior.tip)) {
            self.sorting.clear();
        }
        let Some(tip) = tip else {
            self.sorting.clear();
            return;
        };
        let step = self.last_tip.as_ref().map(|prior| {
            (
                tip.q.cmp(&prior.q),
                tip.theta_us.cmp(&prior.theta_us),
                tip.prefix_ref.sha256 == prior.prefix_ref.sha256,
            )
        });
        match step {
            None | Some((Ordering::Greater, Ordering::Greater, false)) => {
                self.last_tip = Some(tip.clone());
            }
            Some((Ordering::Equal, Ordering::Equal, true)) => {
                if observation.delivered_event.outcome != TraceOutcome::Committed || !fresh(tip) {
                    self.sorting.clear();
                }
                return;
            }
            Some((Ordering::Greater, Ordering::Equal, false)) => {
                // A frozen watermark is evidence of a break, not the first
                // point of the next three-observation sequence.
                self.last_tip = Some(tip.clone());
                self.sorting.clear();
                return;
            }
            _ => {
                self.sorting.clear();
                return;
            }
        }
        if observation.delivered_event.outcome != TraceOutcome::Committed || !fresh(tip) {
            self.sorting.clear();
            return;
        }
        if self.sorting.len() == 3 {
            self.sorting.remove(0);
        }
        self.sorting.push(SortingObservation {
            tip: tip.clone(),
            delivery: at,
            clock_ref: observation.clock_sample_and_lease_ref.clone(),
        });
    }

    fn update_paths(
        &mut self,
        now_us: u64,
        paths: Vec<PublisherPath>,
        bytes: &impl DeliveredBytes,
    ) {
        for path in paths {
            if path.observed_tick_us > now_us
                || path.publisher_id.is_empty()
                || path.endpoint_id.is_empty()
            {
                continue;
            }
            let latest = ReceivedPath {
                region: path.region,
                publisher_id: path.publisher_id,
                endpoint_id: path.endpoint_id,
                ready: path.ready && checked_bytes(bytes, &path.evidence_ref).is_some(),
                observed_tick_us: path.observed_tick_us,
                received_tick_us: now_us,
                evidence_ref: path.evidence_ref,
            };
            match self.paths.iter_mut().find(|old| {
                old.region == latest.region
                    && old.publisher_id == latest.publisher_id
                    && old.endpoint_id == latest.endpoint_id
            }) {
                Some(old) if old.observed_tick_us > latest.observed_tick_us => {}
                Some(old) if old.observed_tick_us == latest.observed_tick_us && !old.ready => {}
                Some(old) => *old = latest,
                None => self.paths.push(latest),
            }
        }
    }

    pub(crate) fn decide(
        &mut self,
        cfg: &Config<'_>,
        now_us: u64,
        send_in_us: u64,
    ) -> Decision<'_> {
        let age = self.clock.as_ref().ok_or("CLOCK_UNSAFE").and_then(|clock| {
            let tip = self.last_tip.as_ref().ok_or("ORDERING_PREFIX_INCOMPLETE")?;
            clock.age(now_us, tip.theta_us)
        });
        if age.is_err() {
            self.sorting.clear();
        }
        let mut decision = Decision {
            reason: self.reason.as_ref(),
            wait: None,
            intent: None,
            solution: None,
            on_chain_request: self.history.as_ref().map_or(0, |row| row.on_chain_request),
            on_chain_seq: self.history.as_ref().map_or(0, |row| row.on_chain_seq),
            region: None,
            ordering_age_us: age.ok(),
            tick_us: now_us,
            sequence_window_blocks: cfg.sequence_window_blocks,
            observation: self.observation.as_ref(),
            sorting: &self.sorting,
            paths: &self.paths,
            rounds: &self.rounds,
            history: self.history.as_ref(),
            budget: self.budget.as_ref(),
            services: self.services.as_ref(),
        };
        decision.wait = self
            .eligible(cfg, now_us, send_in_us, age, &mut decision)
            .err();
        decision
    }

    fn eligible(
        &self,
        cfg: &Config<'_>,
        now_us: u64,
        send_in_us: u64,
        age: Result<u64, &'static str>,
        decision: &mut Decision<'_>,
    ) -> Result<(), &'static str> {
        if self.g_height.is_none() {
            return Err("VERIFIED_PREFIX_INCOMPLETE");
        }
        self.reason.as_ref().ok_or("NO_RESUME_REASON")?;
        age?;
        if self.sorting.len() != 3 {
            return Err("ORDERING_NOT_ADVANCING");
        }
        let observation = self.observation.as_ref().ok_or("INPUTS_NOT_READY")?;
        if !observation.missing.is_empty()
            || observation.delivered_event.outcome != TraceOutcome::Committed
        {
            return Err("INPUTS_NOT_READY");
        }
        let history = self.history.as_ref().ok_or("AUTHORIZATION_UNRESOLVED")?;
        if history.public_control_pending {
            return Err("CONTROL_IN_FLIGHT");
        }
        let service = self.services.as_ref().ok_or("DELIVERY_INPUTS_NOT_READY")?;
        if !service.ready() {
            return Err("DELIVERY_PATH_NOT_READY");
        }
        let online = self.rounds.iter().fold(0u8, |mask, round| {
            if round.distinct_replies >= MIN_RESPONSES
                && now_us
                    .checked_sub(round.close_us)
                    .is_some_and(|age| age <= PROBE_FRESH_US)
            {
                mask | (1 << round.region.get())
            } else {
                mask
            }
        });
        let basis = history.basis;
        let [a, b, c] = basis.order;
        RegionalPolicy::from_parts([basis.active_mask, a, b, c], basis.floor)
            .map_err(|_| "AUTHORIZATION_UNRESOLVED")?;
        if (basis.authorized_mask | basis.proposer_mask) & !7 != 0 {
            return Err("AUTHORIZATION_UNRESOLVED");
        }
        let mask = basis.authorized_mask & basis.proposer_mask & online;
        let policy = RegionalPolicy::from_parts([mask, a, b, c], basis.floor)
            .map_err(|_| "AUTHORIZATION_UNRESOLVED")?;
        let region = policy
            .select(None)
            .map_err(|_| "AUTHORIZATION_UNRESOLVED")?
            .ok_or("NO_TARGET_REGION")?;
        decision.region = Some(region);
        if history.anchor_ready_refs[usize::from(region.get())].is_none() {
            return Err("ANCHOR_PATH_NOT_READY");
        }
        if !self
            .paths
            .iter()
            .any(|path| path.region == region && path.ready)
        {
            return Err("PUBLISHER_PATH_NOT_READY");
        }

        let inbox = service.inbox_cursor.ok_or("INBOX_CURSOR_MISSING")?;
        let pending_batch_through = service
            .pending_bound
            .filter(|_| service.jobs_ref.is_some())
            .ok_or("BATCH_BOUND_UNKNOWN")?;
        if !service.missing.is_empty() {
            return Err("DELIVERY_INPUTS_NOT_READY");
        }
        let budget = self.budget.as_ref().ok_or("SUBMISSION_BUDGET_MISSING")?;
        let release_us = now_us.checked_add(send_in_us).ok_or("WINDOW_BUDGET")?;
        let min_us = budget
            .inclusion_min_s
            .checked_mul(SECOND)
            .ok_or("WINDOW_BUDGET")?;
        let max_us = budget
            .inclusion_max_s
            .checked_mul(SECOND)
            .ok_or("WINDOW_BUDGET")?;
        if budget.as_of_tick_us > now_us
            || release_us >= budget.valid_until_us
            || release_us > budget.broadcast_by_us
            || release_us > min_us
        {
            return Err("WINDOW_BUDGET");
        }
        let signed_origin = min_us
            .checked_sub(cfg.public.l1_genesis_timestamp_us)
            .and_then(|delta| delta.checked_div(cfg.public.l1_block_us))
            .filter(|height| *height > history.l1.height)
            .ok_or("WINDOW_BUDGET")?;
        let solution = m5::solve_with_window(
            cfg.public,
            ANNOUNCEMENT_US,
            Heads {
                g: self.g_height.ok_or("VERIFIED_PREFIX_INCOMPLETE")?,
                halted: self.halted,
                d: service.d_height,
                origin: service.d_origin.height,
                inbox,
                pending_batch_through,
            },
            min_us,
            max_us,
            cfg.sequence_window_blocks,
        )
        .ok_or("WINDOW_BUDGET")?;
        if service
            .bound_through
            .is_none_or(|bound| bound < solution.b_hi)
        {
            return Err("BATCH_BOUND_UNKNOWN");
        }
        decision.solution = Some(solution);
        decision.intent = Some(ResumeIntent {
            enabled_mask: mask,
            order: basis.order,
            signed_floor: basis.floor,
            target_height: solution.target.ok_or("NO_TARGET_HEIGHT")?,
            signed_origin,
        });
        Ok(())
    }
}

fn checked_bytes(bytes: &impl DeliveredBytes, reference: &FileRef) -> Option<Vec<u8>> {
    if reference.path.is_empty() {
        return None;
    }
    let raw = bytes.read(reference).ok()?;
    (!raw.is_empty() && reference.sha256 == poc_types::hex(&Sha256::digest(&raw))).then_some(raw)
}

fn read<T: DeserializeOwned>(bytes: &impl DeliveredBytes, reference: &FileRef) -> Option<T> {
    serde_json::from_slice(&checked_bytes(bytes, reference)?).ok()
}

fn readable(bytes: &impl DeliveredBytes, reference: Option<&FileRef>) -> Option<FileRef> {
    let reference = reference?;
    checked_bytes(bytes, reference)?;
    Some(reference.clone())
}

fn native_prefix(
    cfg: &Config<'_>,
    bytes: &impl DeliveredBytes,
    reference: &FileRef,
) -> Option<NativePrefix> {
    let prefix = read::<NativePrefix>(bytes, reference)?;
    prefix.head(cfg)?;
    checked_bytes(bytes, &prefix.source_ref)?;
    Some(prefix)
}

fn recovery_reason(
    g: &NativePrefix,
    g_height: u64,
    d: &[Hash32],
    d_height: u64,
    d_source: &FileRef,
    halted_at: Option<ReplayPosition>,
) -> Option<RecoveryReason> {
    if let Some((index, (&g_hash, &d_hash))) = g
        .hashes
        .iter()
        .zip(d)
        .enumerate()
        .find(|(_, (a, b))| a != b)
    {
        let height = g.genesis_height.checked_add(u64::try_from(index).ok()?)?;
        return Some(RecoveryReason::HashDivergence {
            height,
            g_hash,
            d_hash,
            g_source: g.source_ref.clone(),
            d_source: d_source.clone(),
        });
    }
    (d_height > g_height).then_some(RecoveryReason::HaltedDAdvanced {
        halted_at: halted_at?,
        frozen_height: g_height,
        d_height,
        g_source: g.source_ref.clone(),
        d_source: d_source.clone(),
    })
}

fn rounds(
    cfg: &Config<'_>,
    now_us: u64,
    references: &[FileRef],
    bytes: &impl DeliveredBytes,
) -> Option<Vec<ClosedRound>> {
    let mut newest = BTreeMap::<RegionId, ClosedRound>::new();
    for reference in references {
        let report = read::<ProbeReport>(bytes, reference)?;
        let (round, _) = probe::verify_round(
            cfg.run_id,
            cfg.config_hash,
            cfg.probe_origin_us,
            report.region,
            report.round,
            cfg.registry,
            &report.requests,
            &report.replies,
        )
        .ok()?;
        if round.close_us > now_us {
            return None;
        }
        if let Some(previous) = newest.get(&round.region) {
            if previous.number == round.number && previous.raw_ref.sha256 != reference.sha256 {
                return None;
            }
            if previous.number >= round.number {
                continue;
            }
        }
        newest.insert(
            round.region,
            ClosedRound {
                region: round.region,
                number: round.number,
                close_us: round.close_us,
                distinct_replies: round.count(),
                raw_ref: reference.clone(),
            },
        );
    }
    Some(newest.into_values().collect())
}
