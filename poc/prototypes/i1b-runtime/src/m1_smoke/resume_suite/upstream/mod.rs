//! Controlled RESUME ordering and the single shared Publisher service.

mod evidence;
mod pre_propose;

use pre_propose::{CandidateKey, Gate, GateState, Offer};
pub use pre_propose::{
    OrderingCandidate, OrderingDecision, OrderingFinalization, OrderingRoute, OrderingStep,
};

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::Path,
};

use poc_publication_bridge::{
    BridgeInputs, BridgeResult, BridgeStateCodec, NativePublicationVerifier, StopLedger,
};
use poc_publisher::{
    ConfirmOutcome, Phase, PublicStop, Publisher, PublisherError, StoreBinding, Submission,
    WatermarkOutcome,
};
use poc_types::domain::{Canonical, CanonicalObject, PublicConfig};
use poc_viewer_gfr::{
    CompletenessOutcome, GfrParameters, VerificationProfile, public_completeness,
};
use serde_json::{Value, json};
use sim_espresso::{
    FinalizedLogReader, LogCapacity, LogMessage, PublicTimeUs, ReaderState, SimEspresso, TickUs,
    TimestampPolicy,
};

use super::{
    PortResult,
    api::{
        DeliveredBytes, Delivery, EspressoPosition, FileRef, PublicComplete, PublisherPath,
        PublisherProgress, PublisherStage, RegionalResult, ResultKey, UpstreamInput,
        UpstreamOutput, UpstreamPort, VERSION,
    },
    config::EspressoMode,
};
use evidence::{Evidence, digest};

const PUBLISHER_ID: &str = "resume-suite-v1/publisher/shared";
const ENDPOINT_ID: &str = "resume-suite-v1/espresso/publisher-submit";
const PUBLISHER_READER: &[u8] = b"resume-suite-v1/publisher/espresso-reader";
const HEARTBEAT_US: u64 = 250_000;
const FINALIZE_US: u64 = 1_000;
const PROBE_CODEC: u32 = u32::MAX;
const PROBE_REFRESH_US: u64 = 1_000_000;

type Queue<'a> = Publisher<NativePublicationVerifier<'a>, BridgeStateCodec>;

pub struct UpstreamConfig {
    pub run_id: String,
    pub source_id: Vec<u8>,
    pub public_config: PublicConfig,
    pub verification: VerificationProfile,
    pub parameters: GfrParameters,
    pub capacity: LogCapacity,
    pub start_tick_us: u64,
    /// Minimum transport delay from durable queue to submission.
    pub publisher_link_us: u64,
    /// Time before retained results may drain after ordering resumes.
    /// An opening shorter than this delay can still carry independent heartbeats.
    pub resume_backlog_delay_us: u64,
}

pub struct Upstream {
    config: UpstreamConfig,
    evidence: Evidence,
    binding: StoreBinding,
    espresso: SimEspresso,
    publisher_reader: ReaderState,
    mode: EspressoMode,
    publisher_running: bool,
    generation: u64,
    next_heartbeat: u64,
    drain_after: u64,
    last_theta: Option<PublicTimeUs>,
    last_tick: u64,
    pending: VecDeque<Proposal>,
    receipts: VecDeque<Confirmation>,
    tasks: BTreeMap<ResultKey, Task>,
    ingress: VecDeque<(RegionalResult, BridgeResult)>,
    path_ready: Option<bool>,
    probe_pending: bool,
    next_probe: Option<u64>,
    committed: BTreeMap<u64, Committed>,
    missing_refs: BTreeSet<u64>,
    poisoned: bool,
    gate: GateState,
}

struct Proposal {
    q: u64,
    due: u64,
    publication: Option<InFlight>,
    offer: Option<Offer>,
}

struct InFlight {
    height: u64,
    result: BridgeResult,
    attempt: Submission<ResultKey>,
    endpoint_ref: FileRef,
}

struct Confirmation {
    inflight: InFlight,
    q: u64,
    finalized_ref: FileRef,
    complete_ref: FileRef,
}

struct Task {
    input: RegionalResult,
    due: Option<u64>,
    verifying: bool,
}

struct Committed {
    logical_delivery: (u64, u64),
    input: Value,
    outputs: Vec<UpstreamOutput>,
    finalized: Vec<OrderingFinalization>,
}

/// A Hub delivery borrows the upstream role's verified public inputs.
/// Neither the regional references nor the GFR closure ledger come from other
/// readers' undelivered state.
pub struct Port<'a, 'public> {
    service: &'a mut Upstream,
    bytes: &'a dyn DeliveredBytes,
    inputs: &'a BridgeInputs<'public>,
    stops: &'a StopLedger,
}

impl Upstream {
    pub fn create(root: &Path, config: UpstreamConfig) -> PortResult<Self> {
        if config.publisher_link_us == 0 {
            return Err(problem("the Publisher link delay must be positive"));
        }
        let espresso = checked(SimEspresso::with_capacity(
            config.source_id.clone(),
            live_policy(),
            config.capacity,
        ))?;
        let publisher_reader = checked(ReaderState::with_capacity(
            config.source_id.clone(),
            PUBLISHER_READER.to_vec(),
            config.capacity,
        ))?;
        let binding = StoreBinding {
            namespace: PUBLISHER_ID.as_bytes().to_vec(),
            configuration: config.public_config.reference()?.encode(),
            source_id: config.source_id.clone(),
            reader_id: PUBLISHER_READER.to_vec(),
        };
        let evidence = Evidence::create(root.to_path_buf())?;
        let initial = Publisher::create_with_capacity(
            evidence.publisher_dir(),
            binding.clone(),
            verifier(&config)?,
            BridgeStateCodec,
            config.capacity,
        )?;
        evidence.json("events", "publisher-initial", &json!({
            "schema_version": VERSION, "run_id": config.run_id, "publisher_id": PUBLISHER_ID,
            "endpoint_id": ENDPOINT_ID, "kind": "queue_created", "store_generation": initial.generation(),
        }))?;
        Ok(Self {
            next_heartbeat: grid_at_or_after(config.start_tick_us)?,
            last_tick: config.start_tick_us,
            config,
            evidence,
            binding,
            espresso,
            publisher_reader,
            mode: EspressoMode::Running,
            publisher_running: true,
            generation: 0,
            drain_after: 0,
            last_theta: None,
            pending: VecDeque::new(),
            receipts: VecDeque::new(),
            tasks: BTreeMap::new(),
            ingress: VecDeque::new(),
            path_ready: None,
            probe_pending: true,
            next_probe: None,
            committed: BTreeMap::new(),
            missing_refs: BTreeSet::new(),
            poisoned: false,
            gate: GateState::default(),
        })
    }

    pub fn port<'a, 'public>(
        &'a mut self,
        bytes: &'a dyn DeliveredBytes,
        inputs: &'a BridgeInputs<'public>,
        stops: &'a StopLedger,
    ) -> Port<'a, 'public> {
        Port {
            service: self,
            bytes,
            inputs,
            stops,
        }
    }

    pub fn publisher_reader_id() -> &'static [u8] {
        PUBLISHER_READER
    }

    fn open<'public>(&self) -> PortResult<Queue<'public>> {
        Ok(Publisher::open_with_capacity(
            self.evidence.publisher_dir(),
            self.binding.clone(),
            verifier(&self.config)?,
            BridgeStateCodec,
            self.config.capacity,
        )?)
    }

    fn event(&self, at: Delivery, label: &str, data: Value) -> PortResult<FileRef> {
        self.evidence.json(
            "events",
            &format!("{:016}-{label}", at.event_id),
            &json!({
                "schema_version": VERSION, "run_id": self.config.run_id, "delivery": at,
                "publisher_id": PUBLISHER_ID, "endpoint_id": ENDPOINT_ID,
                "service_generation": self.generation, "kind": label, "detail": data,
            }),
        )
    }

    fn ordering_mode(
        &mut self,
        at: Delivery,
        mode: EspressoMode,
    ) -> PortResult<Vec<UpstreamOutput>> {
        if mode == self.mode {
            return Ok(Vec::new());
        }
        let tick = at.delivered_tick_us;
        self.event(at, "ordering-mode", json!({"previous": self.mode, "mode": mode, "last_proposed_theta_us": self.last_theta.map(|theta| theta.0)}))?;
        self.mode = mode;
        self.espresso.set_policy(match mode {
            EspressoMode::FreezeTheta => TimestampPolicy::Fixed {
                theta_us: self.last_theta.map_or(0, |theta| theta.0),
            },
            _ => live_policy(),
        });
        if mode == EspressoMode::Running {
            self.drain_after = add(tick, self.config.resume_backlog_delay_us)?;
        }
        if self.next_heartbeat < tick {
            self.next_heartbeat = grid_at_or_after(tick)?;
        }
        self.probe_pending = true;
        Ok(vec![UpstreamOutput::WakeAt(tick)])
    }

    fn publisher_running(
        &mut self,
        at: Delivery,
        running: bool,
    ) -> PortResult<Vec<UpstreamOutput>> {
        if self.publisher_running == running {
            return Ok(Vec::new());
        }
        let queue = self.open()?;
        if running {
            self.generation = add(self.generation, 1)?;
        }
        let tasks = queue
            .tasks()
            .map(|task| {
                json!({
                    "key": task.key, "height": task.result.result().block.metadata.height,
                    "task_number": task.task_number, "phase": phase_name(task.phase()),
                    "attempt_count": task.attempts.len(),
                    "result_sha256": digest(&task.result.encode_store()),
                })
            })
            .collect::<Vec<_>>();
        self.event(
            at,
            if running {
                "queue-reopened"
            } else {
                "queue-suspended"
            },
            json!({
                "kind": "controlled_service_lifecycle", "queue": "raw/upstream/publisher",
                "store_generation": queue.generation(), "tasks": tasks,
            }),
        )?;
        self.publisher_running = running;
        self.probe_pending = true;
        Ok(vec![UpstreamOutput::WakeAt(at.delivered_tick_us)])
    }

    fn regional(
        &mut self,
        at: Delivery,
        input: RegionalResult,
        bytes: &dyn DeliveredBytes,
        inputs: &BridgeInputs<'_>,
        stops: &StopLedger,
    ) -> PortResult<Vec<UpstreamOutput>> {
        // Resolve all references now, while this delivery's material is authorized.
        // The source refs themselves remain the durable inbox identity during a stop.
        let mut outputs = Vec::new();
        let Some(result) = self.resolve(at, &input, bytes, &mut outputs)? else {
            return Ok(outputs);
        };
        self.missing_refs.remove(&at.event_id);
        if !self.publisher_running {
            self.event(at, "held-in-ingress", regional_json(&input))?;
            if !self.ingress.iter().any(|(prior, _)| {
                prior.key == input.key && prior.ancestry_ref.sha256 == input.ancestry_ref.sha256
            }) {
                self.ingress.push_back((input, result));
            }
            return Ok(outputs);
        }
        let mut queue = self.open()?;
        self.offer(at, input, result, &mut queue, inputs, stops, &mut outputs)?;
        Ok(outputs)
    }

    fn resolve(
        &mut self,
        at: Delivery,
        input: &RegionalResult,
        bytes: &dyn DeliveredBytes,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<Option<BridgeResult>> {
        let read = |reference: &FileRef| -> PortResult<Vec<u8>> {
            let data = bytes.read(reference)?;
            if digest(&data) != reference.sha256 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "material SHA-256 mismatch",
                )
                .into());
            }
            Ok(data)
        };
        let decoded = (|| {
            let proof = read(&input.final_ref)?;
            let body = read(&input.body_ref)?;
            let ancestry = read(&input.ancestry_ref)?;
            let ack = read(&input.ack_ref)?;
            let result = BridgeResult::decode_store(&ancestry)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            let material = result.result();
            if result.key() != input.key
                || material.block.metadata.height != input.height
                || material.final_proof != proof
                || material.block.encode_checked()? != body
                || ack.is_empty()
                || !material
                    .descriptor
                    .plan
                    .committee
                    .iter()
                    .any(|member| member.pid == input.delivered_by)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "regional delivery binding mismatch",
                )
                .into());
            }
            Ok::<_, Box<dyn std::error::Error>>(result)
        })();
        match decoded {
            Ok(result) => Ok(Some(result)),
            Err(error) => {
                let rejected = error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::InvalidData);
                let first_wait = !rejected && self.missing_refs.insert(at.event_id);
                if rejected || first_wait {
                    let raw_ref = self.event(
                        at,
                        if rejected {
                            "invalid-regional"
                        } else {
                            "missing-regional"
                        },
                        json!({"regional": regional_json(input), "reason": error.to_string()}),
                    )?;
                    if rejected {
                        self.missing_refs.remove(&at.event_id);
                        outputs.push(progress(
                            input.key,
                            input.height,
                            PublisherStage::Rejected,
                            None,
                            None,
                            raw_ref,
                        ));
                    }
                }
                Ok(None)
            }
        }
    }

    fn offer<'public>(
        &mut self,
        at: Delivery,
        input: RegionalResult,
        result: BridgeResult,
        queue: &mut Queue<'public>,
        inputs: &BridgeInputs<'public>,
        stops: &StopLedger,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<()> {
        let key = result.key();
        let before = queue.task(&key).map(|task| task.phase());
        if before.is_some_and(|phase| phase != Phase::Verifying) {
            self.event(
                at,
                &format!("duplicate-regional-{}", input.ancestry_ref.sha256),
                regional_json(&input),
            )?;
            return Ok(());
        }
        let outcome = match queue.offer(result.clone(), inputs) {
            Ok(outcome) => outcome,
            Err(PublisherError::Rejected(reason)) => {
                let reference = self.event(
                    at,
                    &format!("rejected-regional-{}", input.ancestry_ref.sha256),
                    json!({
                        "regional": regional_json(&input), "reason": reason.code,
                        "basis_hex": poc_types::hex(&reason.reference),
                    }),
                )?;
                outputs.push(progress(
                    key,
                    input.height,
                    PublisherStage::Rejected,
                    None,
                    None,
                    reference,
                ));
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        self.tasks.insert(
            key,
            Task {
                input,
                due: None,
                verifying: outcome.phase == Phase::Verifying,
            },
        );
        if self.apply_stop(at, queue, stops, key, outputs)? {
            return Ok(());
        }
        self.offer_progress(at, queue, key, outputs)
    }

    fn offer_progress(
        &mut self,
        at: Delivery,
        queue: &Queue<'_>,
        key: ResultKey,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<()> {
        let task = queue.task(&key).expect("just offered");
        let tracked = self.tasks.get_mut(&key).expect("tracked task");
        if task.phase() == Phase::Queued {
            let due = add(at.delivered_tick_us, self.config.publisher_link_us)?;
            tracked.due = Some(due);
            tracked.verifying = false;
            let input = tracked.input.clone();
            let raw_ref = self.event(
                at,
                &format!("queued-{}", task.task_number),
                json!({
                    "regional": regional_json(&input), "queue": "raw/upstream/publisher",
                    "store_generation": queue.generation(), "task_number": task.task_number,
                    "phase": "queued", "attempt_count": task.attempts.len(),
                    "validation_basis_hex": task.validation_basis.as_deref().map(poc_types::hex),
                }),
            )?;
            outputs.push(progress(
                key,
                input.height,
                PublisherStage::Queued,
                None,
                None,
                raw_ref,
            ));
            outputs.push(UpstreamOutput::WakeAt(due));
        } else {
            let input = tracked.input.clone();
            self.event(
                at,
                &format!(
                    "verification-wait-{}-{}",
                    task.task_number, input.ancestry_ref.sha256
                ),
                json!({
                    "regional": regional_json(&input), "store_generation": queue.generation(),
                    "missing": task.missing.iter().map(|reason| json!({
                        "code": reason.code, "basis_hex": poc_types::hex(&reason.reference),
                    })).collect::<Vec<_>>(),
                }),
            )?;
        }
        Ok(())
    }

    fn apply_stop(
        &mut self,
        at: Delivery,
        queue: &mut Queue<'_>,
        stops: &StopLedger,
        key: ResultKey,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<bool> {
        let task = queue.task(&key).expect("tracked task");
        if task.stop_reason.is_some() {
            return Ok(true);
        }
        let number = task.task_number;
        let height = task.result.result().block.metadata.height;
        if let Some(decision) = stops.public_stop(&task.result)? {
            queue.apply_public_stop(decision)?;
        } else if let Some((q, _)) = self.publisher_reader.tip() {
            let prefix = checked(self.publisher_reader.require_prefix_through(q))?;
            if queue.apply_watermark(&key, &prefix)? != WatermarkOutcome::Applied {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
        let task = queue.task(&key).expect("durably stopped");
        let basis = match task.stop_reason.as_ref().expect("known stop") {
            PublicStop::Lifecycle {
                reason,
                public_basis,
            } => json!({
                "reason": format!("{reason:?}"), "public_basis_hex": poc_types::hex(public_basis),
            }),
            PublicStop::Deadline { q, theta, deadline } => json!({
                "reason": "session_deadline", "q": q, "theta_us": theta.0, "deadline_us": deadline.0,
            }),
        };
        let tracked = self.tasks.get_mut(&key).expect("tracked stopped task");
        tracked.verifying = false;
        tracked.due = None;
        let raw_ref = self.event(at, &format!("public-stop-{number}"), json!({
            "key": key, "height": height, "task_number": number, "phase": "stopped",
            "store_generation": queue.generation(), "attempt_count": task.attempts.len(), "basis": basis,
        }))?;
        outputs.push(progress(
            key,
            height,
            PublisherStage::Rejected,
            None,
            None,
            raw_ref,
        ));
        Ok(true)
    }

    fn poll(
        &mut self,
        at: Delivery,
        inputs: &BridgeInputs<'_>,
        stops: &StopLedger,
        mut gate: Option<&mut Gate<'_>>,
        finalized: &mut Vec<OrderingFinalization>,
    ) -> PortResult<Vec<UpstreamOutput>> {
        let tick = at.delivered_tick_us;
        let mut outputs = Vec::new();
        if self.mode != EspressoMode::StopFinalized {
            while self
                .pending
                .front()
                .is_some_and(|proposal| proposal.due <= tick)
            {
                self.finalize(at, inputs, &mut outputs, finalized)?;
            }
        }

        let dispatch_at = self.dispatch_at();
        let probe_due = self.probe_pending || self.next_probe.is_some_and(|next| tick >= next);
        let active = self.publisher_running
            && (probe_due
                || !self.ingress.is_empty()
                || !self.receipts.is_empty()
                || dispatch_at.is_some_and(|due| due <= tick)
                || self.tasks.values().any(|task| task.verifying));
        if active {
            let mut queue = self.open()?;
            while let Some((input, result)) = self.ingress.pop_front() {
                self.offer(at, input, result, &mut queue, inputs, stops, &mut outputs)?;
            }
            while let Some(receipt) = self.receipts.pop_front() {
                self.record(at, &mut queue, inputs, receipt, &mut outputs)?;
            }
            if let Some(route) = gate.as_deref_mut() {
                self.drain_ordering_holds(at, Some(&mut queue), stops, &mut outputs, route)?;
            }
            let mut ordered_keys = queue
                .tasks()
                .map(|task| (task.task_number, task.key))
                .collect::<Vec<_>>();
            ordered_keys.sort_unstable();
            for (_, key) in ordered_keys {
                if self.tasks[&key].verifying {
                    let result = queue.task(&key).expect("tracked result").result.clone();
                    match queue.offer(result, inputs) {
                        Ok(outcome) if outcome.phase == Phase::Queued => {
                            self.offer_progress(at, &queue, key, &mut outputs)?;
                        }
                        Ok(_) => (),
                        Err(PublisherError::Rejected(reason)) => {
                            let task = self.tasks.get_mut(&key).expect("tracked rejected result");
                            task.verifying = false;
                            let height = task.input.height;
                            let raw_ref = self.event(at, &format!("verification-rejected-{}", queue.task(&key).expect("tracked result").task_number), json!({
                                "key": key, "height": height, "code": reason.code, "basis_hex": poc_types::hex(&reason.reference),
                            }))?;
                            outputs.push(progress(
                                key,
                                height,
                                PublisherStage::Rejected,
                                None,
                                None,
                                raw_ref,
                            ));
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                if self.tasks[&key]
                    .due
                    .is_some_and(|due| due.max(self.drain_after) <= tick)
                    && self.mode == EspressoMode::Running
                    && !self
                        .gate
                        .holds
                        .contains_key(&CandidateKey::Publication(key))
                    && !self.apply_stop(at, &mut queue, stops, key, &mut outputs)?
                {
                    let offer = if let Some(route) = gate.as_deref_mut() {
                        let task = queue.task(&key).expect("queued task");
                        let messages = task.verified_payload.as_ref().expect("verified payload");
                        let offer = self.offer_ordering(
                            at,
                            CandidateKey::Publication(key),
                            &format!("ordering-offer-task-{}", task.task_number),
                            json!({"key":key,"task_number":task.task_number,
                                "regional":regional_json(&self.tasks[&key].input)}),
                            messages,
                            route,
                        )?;
                        let Some(offer) = offer else {
                            continue;
                        };
                        Some(offer)
                    } else {
                        None
                    };
                    self.submit(at, &mut queue, key, &mut outputs, offer)?;
                }
            }
            if probe_due {
                self.probe(at, Some(queue.generation()), &mut outputs)?;
            }
        } else {
            if let Some(route) = gate.as_deref_mut() {
                self.drain_ordering_holds(at, None, stops, &mut outputs, route)?;
            }
            if probe_due {
                self.probe(at, None, &mut outputs)?;
            }
        }

        if self.mode != EspressoMode::StopFinalized && tick >= self.next_heartbeat {
            let live = self.mode == EspressoMode::Running;
            if let Some(route) = gate {
                let scheduled = self.next_heartbeat;
                if let Some(offer) = self.offer_ordering(
                    at,
                    CandidateKey::Heartbeat(scheduled),
                    &format!("ordering-offer-heartbeat-{scheduled}"),
                    json!({"scheduled_tick_us":scheduled}),
                    &[],
                    route,
                )? {
                    self.propose(at, live, Vec::new(), None, Some(offer))?;
                }
            } else {
                self.propose(at, live, Vec::new(), None, None)?;
            }
            self.next_heartbeat = grid_at_or_after(add(tick, 1)?)?;
        }
        let ordering_wakes = (self.mode != EspressoMode::StopFinalized).then(|| {
            self.pending.front().map_or(self.next_heartbeat, |pending| {
                pending.due.min(self.next_heartbeat)
            })
        });
        if let Some(wake) = ordering_wakes
            .into_iter()
            .chain(self.dispatch_at())
            .chain(self.held_heartbeat_wake())
            .chain(self.next_probe)
            .min()
        {
            outputs.push(UpstreamOutput::WakeAt(wake));
        }
        Ok(outputs)
    }

    fn dispatch_at(&self) -> Option<u64> {
        if self.mode != EspressoMode::Running || !self.publisher_running {
            return None;
        }
        self.tasks
            .iter()
            .filter_map(|(&key, task)| {
                let due = task.due?.max(self.drain_after);
                Some(
                    self.gate
                        .holds
                        .get(&CandidateKey::Publication(key))
                        .map_or(due, |held| due.max(held.until)),
                )
            })
            .min()
    }

    fn held_heartbeat_wake(&self) -> Option<u64> {
        (self.mode != EspressoMode::StopFinalized)
            .then(|| {
                self.gate
                    .holds
                    .iter()
                    .filter_map(|(key, hold)| {
                        matches!(key, CandidateKey::Heartbeat(_)).then_some(hold.until)
                    })
                    .min()
            })
            .flatten()
    }

    fn drain_ordering_holds(
        &mut self,
        at: Delivery,
        mut queue: Option<&mut Queue<'_>>,
        stops: &StopLedger,
        outputs: &mut Vec<UpstreamOutput>,
        gate: &mut Gate<'_>,
    ) -> PortResult<()> {
        if self.mode == EspressoMode::StopFinalized {
            return Ok(());
        }
        let tick = at.delivered_tick_us;
        for key in self.gate.due(tick) {
            match key {
                CandidateKey::Heartbeat(_) => {
                    if let Some(offer) = self.reoffer_ordering(at, key, gate)? {
                        self.propose(
                            at,
                            self.mode == EspressoMode::Running,
                            Vec::new(),
                            None,
                            Some(offer),
                        )?;
                    }
                }
                CandidateKey::Publication(result)
                    if self.mode == EspressoMode::Running && tick >= self.drain_after =>
                {
                    let Some(queue) = queue.as_deref_mut() else {
                        continue;
                    };
                    let Some(offer) = self.reoffer_ordering(at, key, gate)? else {
                        continue;
                    };
                    // Boundary sees the retained object even if the actual
                    // public cutoff now retires it without an attempt or q.
                    if !self.apply_stop(at, queue, stops, result, outputs)? {
                        self.submit(at, queue, result, outputs, Some(offer))?;
                    }
                }
                CandidateKey::Publication(_) => {}
            }
        }
        Ok(())
    }

    fn submit(
        &mut self,
        at: Delivery,
        queue: &mut Queue<'_>,
        key: ResultKey,
        outputs: &mut Vec<UpstreamOutput>,
        offer: Option<Offer>,
    ) -> PortResult<()> {
        let task = queue.task(&key).expect("tracked task");
        let result = task.result.clone();
        let height = task.result.result().block.metadata.height;
        // Preflight before allocating a durable attempt, and submit its exact payload.
        let messages = task.verified_payload.clone().expect("queued payload");
        if let Some(offer) = &offer {
            offer.verify(&messages)?;
        }
        self.check_endpoint(at.delivered_tick_us, &messages)?;
        let attempt = queue.prepare_attempt(&key, TickUs(at.delivered_tick_us))?;
        let (q, endpoint_ref) = self.admit_endpoint(at, &attempt.exact_payload,
            &format!("{}-{}", attempt.stable_id.task_number, attempt.stable_id.attempt_number),
            json!({
                "kind": "submission", "key": key, "height": height,
                "task_number": attempt.stable_id.task_number, "attempt": attempt.stable_id.attempt_number,
            }),
        )?;
        queue.mark_dispatched(&attempt.stable_id, dispatch_id(&endpoint_ref))?;
        let number = attempt.stable_id.attempt_number;
        let raw_ref = self.event(
            at,
            &format!("submitted-{q}"),
            json!({
                "key": key, "height": height, "q": q, "phase": "submitted",
                "task_number": attempt.stable_id.task_number, "attempt": number,
                "store_generation": queue.generation(), "endpoint_ref": endpoint_ref,
            }),
        )?;
        self.propose(
            at,
            true,
            attempt.exact_payload.to_vec(),
            Some(InFlight {
                height,
                result,
                attempt,
                endpoint_ref,
            }),
            offer,
        )?;
        self.tasks.get_mut(&key).expect("submitted task").due = None;
        outputs.push(progress(
            key,
            height,
            PublisherStage::Submitted,
            Some(number),
            None,
            raw_ref,
        ));
        Ok(())
    }

    fn check_endpoint(&self, tick: u64, messages: &[LogMessage]) -> PortResult<u64> {
        if self.mode != EspressoMode::Running || !self.publisher_running {
            return Err(problem(
                "the shared Publisher endpoint cannot admit publication",
            ));
        }
        checked(self.espresso.check_proposal(TickUs(tick), messages))
    }

    fn admit_endpoint(
        &self,
        at: Delivery,
        messages: &[LogMessage],
        name: &str,
        basis: Value,
    ) -> PortResult<(u64, FileRef)> {
        let q = self.check_endpoint(at.delivered_tick_us, messages)?;
        let receipt = self.evidence.json(
            "endpoint",
            &format!("{:016}-{name}", at.event_id),
            &json!({
                "schema_version": VERSION, "run_id": self.config.run_id,
                "publisher_id": PUBLISHER_ID, "endpoint_id": ENDPOINT_ID,
                "service_generation": self.generation, "delivery": at, "basis": basis,
                "admissible_q": q, "messages": messages.iter().map(|message| json!({
                    "codec": message.codec, "bytes_hex": poc_types::hex(&message.bytes),
                })).collect::<Vec<_>>(),
            }),
        )?;
        Ok((q, receipt))
    }

    fn probe(
        &mut self,
        at: Delivery,
        queue_generation: Option<u64>,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<()> {
        self.probe_pending = false;
        let endpoint_online = queue_generation.is_some() && self.mode == EspressoMode::Running;
        let tick = at.delivered_tick_us;
        let ready = endpoint_online && tick >= self.drain_after;
        self.next_probe = if ready {
            Some(add(tick, PROBE_REFRESH_US)?)
        } else if endpoint_online {
            Some(self.drain_after)
        } else {
            None
        };
        if !ready && self.path_ready == Some(false) {
            return Ok(());
        }
        for raw_region in 0..3 {
            let region = super::api::RegionId::new(raw_region)?;
            let probe = json!({
                "kind": "publisher_submit_path_probe", "region": region,
                "queue_generation": queue_generation, "service_generation": self.generation,
                "observed_tick_us": at.delivered_tick_us, "probe_event_id": at.event_id,
            });
            let endpoint_ref = if ready {
                let challenge = serde_json::to_vec(&probe)?;
                let (_, reference) = self.admit_endpoint(
                    at,
                    &[LogMessage {
                        codec: PROBE_CODEC,
                        bytes: challenge,
                    }],
                    &format!("probe-r{raw_region}"),
                    probe.clone(),
                )?;
                Some(reference)
            } else {
                None
            };
            let evidence_ref = self.event(
                at,
                &format!("publisher-path-r{raw_region}"),
                json!({
                    "region": region, "ready": ready, "probe": probe, "endpoint_ref": endpoint_ref,
                    "result": if ready { "probe_accepted" } else { "path_unavailable" },
                }),
            )?;
            outputs.push(UpstreamOutput::Path(PublisherPath {
                region,
                publisher_id: PUBLISHER_ID.to_owned(),
                endpoint_id: ENDPOINT_ID.to_owned(),
                ready,
                observed_tick_us: at.delivered_tick_us,
                evidence_ref,
            }));
        }
        self.path_ready = Some(ready);
        Ok(())
    }

    fn propose(
        &mut self,
        at: Delivery,
        live: bool,
        messages: Vec<LogMessage>,
        publication: Option<InFlight>,
        offer: Option<Offer>,
    ) -> PortResult<()> {
        if let Some(offer) = &offer {
            offer.verify(&messages)?;
        }
        let tick = at.delivered_tick_us;
        let due = add(tick, FINALIZE_US)?;
        let row = checked(self.espresso.propose(TickUs(tick), live, messages))?;
        self.last_theta = Some(row.theta_us);
        self.pending.push_back(Proposal {
            q: row.q,
            due,
            publication,
            offer,
        });
        Ok(())
    }

    fn finalize(
        &mut self,
        at: Delivery,
        inputs: &BridgeInputs<'_>,
        outputs: &mut Vec<UpstreamOutput>,
        finalized: &mut Vec<OrderingFinalization>,
    ) -> PortResult<()> {
        let pending = self.pending.pop_front().expect("proposal ready");
        let tick = TickUs(at.delivered_tick_us);
        let row = checked(self.espresso.preview_finalize(pending.q, tick))?;
        let bytes = checked(sim_espresso::encode_finalized(&self.config.source_id, &row))?;
        let finalized_ref =
            self.evidence
                .write("espresso", &format!("q{:08}.pelg", pending.q), &bytes)?;
        if checked(self.espresso.finalize(pending.q, tick))? != &row {
            return Err(problem("Espresso finalization disagrees with its preview"));
        }
        checked(
            self.publisher_reader
                .receive_block(&self.config.source_id, row.clone(), tick),
        )?;
        if let Some(offer) = pending.offer {
            finalized.push(self.link_ordering_finalization(at, offer, &row, &finalized_ref)?);
        }
        outputs.push(UpstreamOutput::Finalized(row, finalized_ref.clone()));

        if let Some(inflight) = pending.publication {
            let key = inflight.result.key();
            let prefix = checked(self.publisher_reader.require_prefix_through(pending.q))?;
            let complete = public_completeness(
                &prefix,
                pending.q,
                &self.config.public_config,
                &self.config.verification,
                &inflight.result.result().descriptor,
                key.block_hash,
                inputs.finality.as_ref(),
            );
            let CompletenessOutcome::Complete(complete) = complete else {
                return Err(problem(format!(
                    "verified submission failed public completeness: {complete:?}"
                )));
            };
            let first_position = std::iter::once(complete.publication_position)
                .chain(
                    complete
                        .body_locations
                        .iter()
                        .filter_map(|(_, locations)| locations.first().copied()),
                )
                .max_by_key(|position| (position.q, position.message_index))
                .expect("valid proof position");
            if first_position.q != complete.first_complete_q {
                return Err(problem(
                    "first complete coordinate disagrees with completeness q",
                ));
            }
            let first = prefix
                .read(first_position.q)
                .expect("verified first complete row");
            let theta_us = first.proposal.theta_us.0;
            let complete_ref = self.event(at, &format!("complete-{}", pending.q), json!({
                "key": key, "height": inflight.height, "first_complete_q": first_position.q,
                "first_complete_message_index": first_position.message_index, "theta_us": theta_us,
                "proof_position": position_json(complete.publication_position),
                "body_positions": complete.body_locations.iter().map(|(digest, locations)| json!({
                    "block_hash": digest, "locations": locations.iter().copied().map(position_json).collect::<Vec<_>>()
                })).collect::<Vec<_>>(),
                "valid_proof_locations": complete.valid_proof_locations.iter().copied().map(position_json).collect::<Vec<_>>(),
                "proposal_tick_us": first.proposal.proposed_at_us.0, "finalized_tick_us": first.finalized_at_us.0,
                "finalized_ref": finalized_ref, "endpoint_ref": inflight.endpoint_ref,
            }))?;
            outputs.push(UpstreamOutput::Complete(PublicComplete {
                key,
                first_complete: first_position,
                theta_us,
                provenance_ref: complete_ref.clone(),
            }));
            self.receipts.push_back(Confirmation {
                inflight,
                q: pending.q,
                finalized_ref,
                complete_ref,
            });
        }
        Ok(())
    }

    fn record<'public>(
        &self,
        at: Delivery,
        queue: &mut Queue<'public>,
        inputs: &BridgeInputs<'public>,
        confirmation: Confirmation,
        outputs: &mut Vec<UpstreamOutput>,
    ) -> PortResult<()> {
        let Confirmation {
            inflight,
            q,
            finalized_ref,
            complete_ref,
        } = confirmation;
        let prefix = checked(self.publisher_reader.require_prefix_through(q))?;
        let row = prefix.read(q).expect("finalized receipt row");
        queue.mark_service_acknowledged(
            &inflight.attempt.stable_id,
            &dispatch_id(&inflight.endpoint_ref),
            &row.proposal.messages,
            dispatch_id(&finalized_ref),
        )?;
        let key = inflight.result.key();
        let ConfirmOutcome::Recorded { receipt, .. } =
            queue.confirm_recorded(&key, &prefix, inputs)?
        else {
            return Err(problem(
                "finalized receipt did not record the Publisher task",
            ));
        };
        let number = inflight.attempt.stable_id.attempt_number;
        let raw_ref = self.event(at, &format!("recorded-{q}"), json!({
            "key": key, "height": inflight.height, "phase": "recorded", "attempt": number,
            "task_number": inflight.attempt.stable_id.task_number, "store_generation": queue.generation(),
            "proof_position": position_json(receipt.publication_position), "verified_through_q": receipt.complete_through_q,
            "verification_basis_hex": poc_types::hex(&receipt.verification_basis),
            "finalized_ref": finalized_ref, "complete_ref": complete_ref,
        }))?;
        outputs.push(progress(
            key,
            inflight.height,
            PublisherStage::Recorded,
            Some(number),
            Some(receipt.publication_position),
            raw_ref,
        ));
        Ok(())
    }
}

impl Port<'_, '_> {
    pub fn step_with_ordering_gate(
        &mut self,
        at: Delivery,
        input: UpstreamInput,
        mut gate: impl FnMut(OrderingCandidate) -> PortResult<OrderingDecision>,
    ) -> PortResult<OrderingStep> {
        self.run_step(at, input, Some(&mut gate))
    }

    fn run_step(
        &mut self,
        at: Delivery,
        input: UpstreamInput,
        gate: Option<&mut Gate<'_>>,
    ) -> PortResult<OrderingStep> {
        let service = &mut self.service;
        if service.poisoned {
            return Err(problem(
                "upstream attempt requires recovery after an incomplete commit",
            ));
        }
        if service.gate.enabled && gate.is_none() {
            return Err(problem(
                "gated upstream requires its original proposal router",
            ));
        }
        service.gate.enabled |= gate.is_some();
        if at.produced_tick_us > at.delivered_tick_us {
            return Err(problem("upstream input arrived before production"));
        }
        let logical_delivery = (at.producer_seq, at.produced_tick_us);
        let identity = input_json(&input);
        if let Some(previous) = service.committed.get(&at.event_id) {
            if previous.logical_delivery != logical_delivery || previous.input != identity {
                return Err(problem("conflicting upstream delivery identity"));
            }
            if !service.missing_refs.contains(&at.event_id) {
                return Ok(OrderingStep {
                    outputs: previous.outputs.iter().map(copy_output).collect(),
                    finalized: previous.finalized.clone(),
                });
            }
        }
        if at.delivered_tick_us < service.last_tick {
            return Err(problem("upstream input tick regressed"));
        }
        let mut finalized = Vec::new();
        let result = match input {
            UpstreamInput::Regional(input) => {
                service.regional(at, input, self.bytes, self.inputs, self.stops)
            }
            UpstreamInput::OrderingMode(mode) => service.ordering_mode(at, mode),
            UpstreamInput::PublisherRunning(running) => service.publisher_running(at, running),
            UpstreamInput::Poll => service.poll(at, self.inputs, self.stops, gate, &mut finalized),
        };
        match result {
            Ok(outputs) => {
                service.last_tick = at.delivered_tick_us;
                service.committed.insert(
                    at.event_id,
                    Committed {
                        logical_delivery,
                        input: identity,
                        outputs: outputs.iter().map(copy_output).collect(),
                        finalized: finalized.clone(),
                    },
                );
                Ok(OrderingStep { outputs, finalized })
            }
            Err(error) => {
                service.poisoned = true;
                Err(error)
            }
        }
    }
}

impl UpstreamPort for Port<'_, '_> {
    fn step(&mut self, at: Delivery, input: UpstreamInput) -> PortResult<Vec<UpstreamOutput>> {
        self.run_step(at, input, None).map(|step| step.outputs)
    }
}

fn verifier<'a>(config: &UpstreamConfig) -> PortResult<NativePublicationVerifier<'a>> {
    Ok(NativePublicationVerifier::new(
        config.public_config.clone(),
        config.verification.clone(),
        config.parameters,
        config.source_id.clone(),
    )?)
}

fn progress(
    key: ResultKey,
    height: u64,
    stage: PublisherStage,
    attempt: Option<u64>,
    position: Option<EspressoPosition>,
    raw_ref: FileRef,
) -> UpstreamOutput {
    UpstreamOutput::Publication(PublisherProgress {
        key,
        height,
        stage,
        attempt,
        position,
        raw_ref,
    })
}

fn input_json(input: &UpstreamInput) -> Value {
    match input {
        UpstreamInput::Regional(result) => regional_json(result),
        UpstreamInput::OrderingMode(mode) => json!({"mode": mode}),
        UpstreamInput::PublisherRunning(running) => json!({"running": running}),
        UpstreamInput::Poll => json!("poll"),
    }
}

fn regional_json(result: &RegionalResult) -> Value {
    json!({
        "key": result.key, "height": result.height, "delivered_by": result.delivered_by,
        "final_ref": result.final_ref, "body_ref": result.body_ref, "ancestry_ref": result.ancestry_ref,
        "ack_ref": result.ack_ref,
    })
}

fn copy_output(output: &UpstreamOutput) -> UpstreamOutput {
    match output {
        UpstreamOutput::Publication(progress) => UpstreamOutput::Publication(progress.clone()),
        UpstreamOutput::Finalized(block, reference) => {
            UpstreamOutput::Finalized(block.clone(), reference.clone())
        }
        UpstreamOutput::Complete(complete) => UpstreamOutput::Complete(complete.clone()),
        UpstreamOutput::Path(path) => UpstreamOutput::Path(path.clone()),
        UpstreamOutput::WakeAt(tick) => UpstreamOutput::WakeAt(*tick),
    }
}

fn position_json(position: EspressoPosition) -> Value {
    json!({"q": position.q, "message_index": position.message_index})
}

fn dispatch_id(reference: &FileRef) -> Vec<u8> {
    reference.sha256.as_bytes().to_vec()
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Verifying => "verifying",
        Phase::Queued => "queued",
        Phase::Submitted => "submitted",
        Phase::Recorded => "recorded",
        Phase::Stopped => "stopped",
    }
}

fn grid_at_or_after(tick: u64) -> PortResult<u64> {
    let remainder = tick % HEARTBEAT_US;
    if remainder == 0 {
        Ok(tick)
    } else {
        add(tick, HEARTBEAT_US - remainder)
    }
}

fn add(lhs: u64, rhs: u64) -> PortResult<u64> {
    lhs.checked_add(rhs)
        .ok_or_else(|| problem("upstream tick overflow"))
}

fn live_policy() -> TimestampPolicy {
    TimestampPolicy::Offset {
        offset_us: 0,
        quantum_us: 1,
    }
}

fn problem(message: impl Into<String>) -> Box<dyn std::error::Error> {
    io::Error::other(message.into()).into()
}

fn checked<T>(result: Result<T, impl std::fmt::Debug>) -> PortResult<T> {
    result.map_err(|failure| problem(format!("{failure:?}")))
}
