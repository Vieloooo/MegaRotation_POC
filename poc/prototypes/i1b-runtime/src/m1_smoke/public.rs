use super::{M1Result, check, checked, profile::*, worker::durable_file};
use super::resume_suite::api::{HistoricalCut, ReaderId};
use poc_authorization::HistoricalPlan;
use poc_core::{fixture::{CheckedSetup, DepProvider}, metadata::RegionalMetadata};
use poc_publication_bridge::{
    AttemptCustody, BridgeError, BridgeInputs, BridgeResult, BridgeStateCodec, ContextVerifier,
    CustodyBinding, CustodyOperation, DurableCommitPort, NativePublicationVerifier, RecordDelivery,
    ScheduledMessage, StopLedger, StopLedgerBinding, SubmissionVerifier,
};
use poc_publisher::{ConfirmOutcome, Publisher, StoreBinding, Submission};
use poc_types::domain::*;
use poc_viewer_gfr::{
    self as gfr, FixtureL1Reader, GlobalSource, InitInput, L1ControlReader, ReplayReads, ReplayServices,
    GfrParameters, ReplayResult, ReplayState, ReplayStatus, Tail, VerificationProfile, VerifierBinding,
};
use serde_json::{Value, json};
use sim_espresso::{
    DeliveryError, FinalizedBlock, FinalizedLogReader, LogCapacity, LogError, LogMessage, ReaderState,
    SimEspresso, TickUs, TimestampPolicy,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const READER: &[u8] = b"M1/gfr-independent-reader";
const OWNER: &[u8] = b"M1/durable-public-service";
const PUBLISHER: &[u8] = b"M1/healthy/publisher";

#[derive(Debug)]
pub(super) struct EspressoCapacityExceeded {
    capacity: LogCapacity,
    owner: String,
}

impl std::fmt::Display for EspressoCapacityExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Espresso log Capacity in {}: {}",
            self.owner,
            super::force_suite::config::ordering_resources(self.capacity)
        )
    }
}

impl std::error::Error for EspressoCapacityExceeded {}

pub(super) fn receive_ordering(
    reader: &mut ReaderState,
    block: FinalizedBlock,
    tick: u64,
) -> M1Result<()> {
    let delivered = reader.receive_block(SOURCE, block, TickUs(tick));
    if delivered == Err(DeliveryError::Capacity) && reader.capacity() == LogCapacity::LONG {
        return Err(Box::new(EspressoCapacityExceeded {
            capacity: reader.capacity(),
            owner: String::from_utf8_lossy(reader.reader_id()).into_owned(),
        }));
    }
    checked(delivered)
}

pub(crate) struct Public {
    root: PathBuf,
    pub inputs: PublicInputs,
    pub finality: NativeFinality,
    setup: CheckedSetup,
    l1: FixtureL1Reader,
    anvil_l1: Option<super::l1::Reader>,
    reader: ReaderState,
    espresso: SimEspresso,
    pub replay: ReplayState,
    verification: VerificationProfile,
    store_binding: StoreBinding,
    custody: AttemptCustody,
    stops: StopLedger,
    pub next_q: u64,
    next_commit: u64,
    parameters: GfrParameters,
    auto: bool,
}

pub(crate) struct Submitted {
    pub q: u64,
    pub result: BridgeResult,
    pub submission: Submission<ResultKey>,
    pub dispatch_ref: Vec<u8>,
}

/// Independently delivered public inputs for one named reader.
pub(super) struct DeliveryPublicReader {
    name: String,
    l1: super::l1::Reader,
    espresso: ReaderState,
    replay: Option<ReplayState>,
    coverage: L1Position,
    withheld_dep: BTreeSet<u64>,
}

struct NamedDep<'a> {
    underlying: &'a dyn DepProvider,
    withheld: &'a BTreeSet<u64>,
}

impl DepProvider for NamedDep<'_> {
    fn config_ref(&self) -> ConfigRef { self.underlying.config_ref() }

    fn at(&self, metadata: &Metadata) -> InputStatus<Vec<Vec<u8>>> {
        if self.withheld.contains(&metadata.height) {
            InputStatus::Wait(InputMissing::Dep(metadata.height))
        } else {
            self.underlying.at(metadata)
        }
    }
}

pub(super) struct DeliveryPublicCommit {
    pub state: ReplayState,
    pub coverage: L1Position,
    pub first_new_row: usize,
}

struct ControlledPublic {
    run_id: crate::Id,
    grace_us: u64,
    capacity: LogCapacity,
    resume_expiry_us: Option<u64>,
}

impl DeliveryPublicReader {
    #[cfg(test)]
    pub fn new(name: &str, genesis: &ReplayState) -> M1Result<Self> {
        Self::with_capacity(name, genesis, LogCapacity::STANDARD)
    }

    pub fn with_capacity(name: &str, genesis: &ReplayState, capacity: LogCapacity) -> M1Result<Self> {
        Self::with_reader(name, genesis, capacity, super::l1::Reader::suite())
    }

    pub fn for_resume(name: &str, genesis: &ReplayState, capacity: LogCapacity) -> M1Result<Self> {
        Self::with_reader(name, genesis, capacity, super::l1::Reader::resume_suite())
    }

    fn with_reader(
        name: &str, genesis: &ReplayState, capacity: LogCapacity, l1: super::l1::Reader,
    ) -> M1Result<Self> {
        Ok(Self {
            name: name.into(),
            l1,
            espresso: checked(ReaderState::with_capacity(SOURCE.to_vec(), name.as_bytes().to_vec(), capacity))?,
            replay: Some(genesis.clone()),
            withheld_dep: BTreeSet::new(),
            // Genesis is the initial complete prefix, before any L1 receipt.
            coverage: L1Position {
                block: 0,
                tx: 0,
                log: 0,
            },
        })
    }

    pub fn receive_l1(
        &mut self,
        block: &batch_services::accepted_view::FinalizedBlock,
        public: &PublicInputs,
    ) -> M1Result<()> {
        check(
            block.reader() == self.name,
            "Force batch reader received another reader's sealed block",
        )?;
        self.receive_verified_block(block.verified_block(), block.height(), public)
    }

    fn receive_verified_block(
        &mut self,
        verified: &Value,
        height: u64,
        public: &PublicInputs,
    ) -> M1Result<()> {
        let header = self.l1.receive(verified, public)?;
        check(
            header.height == height,
            "Force public reader block height disagrees with the gateway",
        )?;
        if let Some(event) = verified["events"]
            .as_array()
            .and_then(|events| events.last())
        {
            let row = &event["position"];
            let index = |key: &str| {
                row[key]
                    .as_u64()
                    .ok_or_else(|| super::problem(format!("missing verified L1 {key}")))
            };
            let last = L1Position {
                block: index("block")?,
                tx: index("tx")?,
                log: index("log")?,
            };
            check(
                last.block == header.height && last >= self.coverage,
                "Force batch reader position regression",
            )?;
            self.coverage = last;
        }
        Ok(())
    }

    pub fn receive_espresso(&mut self, row: FinalizedBlock, tick_us: u64) -> M1Result<()> {
        receive_ordering(&mut self.espresso, row, tick_us)
    }

    pub fn attach_resume_cut(
        &mut self, reader: ReaderId, cut: &HistoricalCut, bytes: Vec<u8>, receipt: &Value,
        inputs: &PublicInputs,
    ) -> M1Result<bool> {
        check(super::resume_suite::runtime::l1_reader_name(reader) == self.name,
            "RESUME cut delivered to the wrong public reader")?;
        self.l1.attach_resume_cut(reader, cut, bytes, receipt, inputs)
    }

    pub fn advance(&mut self, public: &Public) -> M1Result<Vec<DeliveryPublicCommit>> {
        self.advance_with_status(public).map(|(_, commits)| commits)
    }

    pub fn state(&self) -> &gfr::PublicReplayState {
        self.replay().public_state()
    }

    pub fn replay(&self) -> &ReplayState {
        self.replay.as_ref().expect("active named public replay")
    }

    pub fn recovery_slot(&mut self) -> &mut Option<ReplayState> {
        &mut self.replay
    }

    pub fn is_stopped(&self) -> bool {
        self.replay.is_none()
    }

    pub fn recovery_context<T>(
        &self,
        public: &Public,
        use_inputs: impl FnOnce(&ReplayReads<'_>, &ReplayServices<'_>) -> M1Result<T>,
    ) -> M1Result<T> {
        let dep = NamedDep { underlying:public.setup.dep(), withheld:&self.withheld_dep };
        public.with_replay_inputs(&self.espresso, &self.l1, &dep, use_inputs)
    }

    pub fn withhold_dep(&mut self, height: u64, withheld: bool) {
        if withheld { self.withheld_dep.insert(height); } else { self.withheld_dep.remove(&height); }
    }

    pub fn ordering_tip(&self) -> Option<(u64, u64)> {
        self.espresso.tip().map(|(q, theta)| (q, theta.0))
    }

    pub fn l1_coverage(&self) -> Option<L1BlockRef> {
        self.l1.finalized_tip()
    }

    pub fn plan_resume_position(&self, public: &Public) -> M1Result<(ReplayStatus, Option<ReplayState>)> {
        let dep = NamedDep { underlying:public.setup.dep(), withheld:&self.withheld_dep };
        public.next_resume_position(self.replay(), &self.espresso, &self.l1, &dep)
    }

    pub fn commit_resume_position(&mut self, next: ReplayState) {
        self.replay = Some(next);
    }

    pub fn advance_with_status(
        &mut self,
        public: &Public,
    ) -> M1Result<(Option<ReplayStatus>, Vec<DeliveryPublicCommit>)> {
        let Some((q, theta)) = self.espresso.tip() else {
            return Ok((None, Vec::new()));
        };
        let bound = ReplayPosition {
            key_us: theta.0,
            kind: ReplayKind::Espresso,
            index: ReplayIndex::Espresso(q),
        };
        let result = public.advance_reader(self.replay(), &self.espresso, &self.l1, &bound)?;
        check(
            matches!(
                result.status,
                ReplayStatus::Ready | ReplayStatus::Wait { .. }
            ),
            format!("{} public replay: {:?}", self.name, result.status),
        )?;
        let mut commits = Vec::with_capacity(result.added_records.len());
        for record in &result.added_records {
            let first_new_row = self.state().entries.len();
            let commit =
                public.advance_reader(self.replay(), &self.espresso, &self.l1, &record.position)?;
            check(
                commit.status == ReplayStatus::Ready
                    && commit.state.public_state().pc.as_ref() == Some(&record.position)
                    && commit.added_records.as_slice() == [record.clone()],
                "Force batch reader missed exact committed replay position",
            )?;
            self.commit_resume_position(commit.state);
            commits.push(DeliveryPublicCommit {
                state: self.replay().clone(),
                coverage: self.coverage,
                first_new_row,
            });
        }
        check(
            self.replay() == &result.state,
            "Force batch reader exact positions disagree with its complete replay",
        )?;
        Ok((Some(result.status), commits))
    }
}

struct DurableReceipt(PathBuf, Vec<u8>);
impl DurableCommitPort for DurableReceipt {
    fn verify_commit(&self, candidate_hash: Hash32, receipt: &[u8]) -> Result<(), BridgeError> {
        let bytes = fs::read(&self.0).map_err(|_| BridgeError::SourceMismatch)?;
        if receipt != candidate_hash.as_bytes()
            || bytes != self.1
            || bytes.get(..32) != Some(candidate_hash.as_bytes())
        {
            return Err(BridgeError::SourceMismatch);
        }
        Ok(())
    }
}

struct ExactSubmission<'a>(&'a Submission<ResultKey>);
impl SubmissionVerifier for ExactSubmission<'_> {
    fn verify_submission(
        &self,
        source_id: &[u8],
        submission: &Submission<ResultKey>,
    ) -> Result<(), BridgeError> {
        if source_id != SOURCE || submission != self.0 {
            return Err(BridgeError::SourceMismatch);
        }
        Ok(())
    }
}

struct Context<'a> {
    replay: &'a ReplayState,
    finality: &'a NativeFinality,
}
impl ContextVerifier for Context<'_> {
    fn verify_context(
        &self,
        config: &PublicConfig,
        result: &RegionalResult,
    ) -> InputStatus<ExecutionAnchor> {
        let descriptor = &result.descriptor;
        let public = self.replay.public_state();
        let session = &descriptor.plan.session;
        let known = public.selected.get(&(session.beta, session.r));
        let reference = match descriptor.plan.cause {
            BoundaryCause::Genesis => &config.genesis,
            BoundaryCause::Handoff if session.r > 0 => {
                match public.selected.get(&(session.beta, session.r - 1)) {
                    Some(prior) => &prior.anchor,
                    None => return InputStatus::Reject(InputError::InvalidSource),
                }
            }
            BoundaryCause::Force | BoundaryCause::Resume => &descriptor.anchor,
            _ => return InputStatus::Reject(InputError::InvalidSource),
        };
        let checked_plan = match public.plan_bases.get(&descriptor.cid) {
            Some(basis) => self.finality.0.validate_historical_plan(&descriptor.plan, &Reference(reference), basis),
            None => self.finality.0.validate_plan(&descriptor.plan, &Reference(reference)),
        };
        if known != Some(descriptor) || !matches!(checked_plan, poc_authorization::PlanOutcome::Ready(_))
        {
            return InputStatus::Reject(InputError::InvalidSource);
        }
        let Some((anchor, source)) = public_anchor(self.replay, descriptor) else {
            return InputStatus::Reject(InputError::InvalidSource);
        };
        if result.anchor_evidence.source != source
            || result.anchor_evidence.source_objects.as_slice()
                != [anchor
                    .encode_checked()
                    .expect("committed GFR anchor encoding")]
        {
            return InputStatus::Reject(InputError::InvalidSource);
        }
        InputStatus::Ready(anchor)
    }
}

fn public_anchor(
    state: &ReplayState,
    descriptor: &Descriptor,
) -> Option<(ExecutionAnchor, AnchorEvidenceSource)> {
    let view = state.public_state();
    if descriptor.anchor == view.genesis.anchor {
        return Some((
            view.genesis.clone(),
            AnchorEvidenceSource::Genesis(descriptor.plan.config_ref),
        ));
    }
    if let Some((at,basis))=view.resumes.iter().rev().find(|(_,basis)|basis.target.anchor==descriptor.anchor) {
        return Some((basis.target.clone(),AnchorEvidenceSource::Resume(*at)));
    }
    let entry = view.entries.iter().find(|entry| {
        entry.block.state.metadata == descriptor.anchor.metadata()
            && entry.block.physical_digest == Some(descriptor.anchor.block.block_id)
    })?;
    let GlobalSource::Regional(key) = entry.source else {return None};
    Some((
        ExecutionAnchor {
            anchor: descriptor.anchor.clone(),
            state: entry.block.state.clone(),
            native_hash: entry.block.native_hash,
        },
        AnchorEvidenceSource::Regional(key),
    ))
}

impl Public {
    #[cfg(test)]
    pub fn new(root: &Path, force: bool, auto: bool) -> M1Result<Self> {
        Self::new_mode(root, force, auto, false, false)
    }

    pub fn new_mode(root:&Path, force:bool,auto:bool,resume:bool,m5:bool) -> M1Result<Self> {
        Self::with_inputs(root, PublicInputs::fixture()?, force, auto, resume, m5, None)
    }

    pub fn new_suite(root: &Path, bound: &super::force_suite::config::RunInput) -> M1Result<Self> {
        Self::with_inputs(root, bound.inputs.clone(), true, true, false, false,
            Some(ControlledPublic {
                run_id: bound.run_id, grace_us: bound.scenario.grace_us,
                capacity: bound.ordering_capacity(), resume_expiry_us: None,
            }))
    }

    pub fn new_resume(
        root: &Path, inputs: PublicInputs, run_id: crate::Id, grace_us: u64, expiry_us: u64, capacity: LogCapacity,
    ) -> M1Result<Self> {
        Self::with_inputs(root, inputs, true, true, false, false, Some(ControlledPublic {
            run_id, grace_us, capacity, resume_expiry_us: Some(expiry_us),
        }))
    }

    fn with_inputs(root: &Path, mut inputs: PublicInputs, force: bool, auto: bool, resume: bool, m5: bool, suite: Option<ControlledPublic>) -> M1Result<Self> {
        if resume {inputs.config.chain_id=31337;}
        if m5 {
            inputs.dep.rows.extend((41..=50).map(|amount| vec![Credit { to: 2, amount }]));
            inputs.config.dep_fixture_hash = inputs.dep.digest()?;
        }
        let setup = inputs.setup()?;
        let finality = NativeFinality(inputs.plans()?);
        let config = &inputs.config;
        let mut l1 = checked(FixtureL1Reader::new(
            L1_SOURCE.to_vec(),
            setup.l1().reader(),
        ))?;
        inputs.deliver_l1(&setup, &mut l1, START_US)?;
        let capacity = suite.as_ref().map_or(LogCapacity::STANDARD, |suite| suite.capacity);
        let resume_expiry = suite.as_ref().and_then(|suite| suite.resume_expiry_us);
        let reader_id = if resume_expiry.is_some() {
            super::resume_suite::upstream::Upstream::publisher_reader_id()
        } else {
            READER
        };
        let reader = checked(ReaderState::with_capacity(SOURCE.to_vec(), reader_id.to_vec(), capacity))?;
        let espresso = checked(SimEspresso::with_capacity(
            SOURCE.to_vec(),
            TimestampPolicy::Offset {
                offset_us: 0,
                quantum_us: 1,
            },
            capacity,
        ))?;
        let verification = VerificationProfile::Native {
            protocol_version: 1,
            verifier_version: 1,
            source_revision: std::env::var("M1_CANDIDATE")
                .unwrap_or_else(|_| "commonware-2026.10.0".into()),
        };
        let mut parameters = parameters();
        if auto || resume {
            parameters.expiry_us = 30 * SECOND;
        }
        if m5 { parameters.expiry_us = super::m5::EXPIRY_US; }
        if let Some(suite) = &suite { parameters.grace_us = suite.grace_us; }
        if let Some(expiry_us) = resume_expiry { parameters.expiry_us = expiry_us; }
        let anvil_l1 = force.then(|| if resume_expiry.is_some() { super::l1::Reader::resume_suite() }
            else if suite.is_some() { super::l1::Reader::suite() } else if resume {super::l1::Reader::resumable()} else if auto { super::l1::Reader::regional() } else { super::l1::Reader::default() });
        let reader_l1: &dyn L1ControlReader = match &anvil_l1 {
            Some(reader) => reader,
            None => &l1,
        };
        let metadata = RegionalMetadata::new(config, reader_l1)?;
        let init = checked(gfr::init(
            &InitInput::Genesis {
                config: config.clone(),
                genesis: inputs.genesis.clone(),
                parameters: parameters,
                expected_verification: verification.clone(),
            },
            &ReplayReads {
                espresso: &reader,
                l1: reader_l1,
            },
            &ReplayServices {
                config,
                plan: &finality.0,
                metadata: &metadata,
                dep: setup.dep(),
                finality: Some(VerifierBinding {
                    verifier: &finality,
                    basis: &finality,
                    profile: verification.clone(),
                }),
            },
        ))?;
        let replay = init
            .state
            .ok_or_else(|| super::problem(format!("M1 genesis {:?}", init.status)))?;
        let initial = initial_descriptor(&replay)?;
        let native = crate::native_config::Resolved::normal(&finality.0, initial)?;
        let store_binding = StoreBinding {
            namespace: PUBLISHER.to_vec(),
            configuration: config.reference()?.encode(),
            source_id: SOURCE.to_vec(),
            reader_id: READER.to_vec(),
        };
        let publisher = checked(NativePublicationVerifier::new(
            config.clone(),
            verification.clone(),
            parameters,
            SOURCE.to_vec(),
        ))?;
        Publisher::create_with_capacity(
            root.join("publisher"),
            store_binding.clone(),
            publisher,
            BridgeStateCodec,
            capacity,
        )?;
        let custody = AttemptCustody::with_capacity(CustodyBinding {
            run: suite.map_or(native.run_id, |suite| suite.run_id),
            config: native.config_hash,
            source_id: SOURCE.to_vec(),
            owner_reference: OWNER.to_vec(),
        }, capacity)?;
        let stops = StopLedger::with_capacity(StopLedgerBinding {
            config: config.clone(),
            expected: verification.clone(),
            parameters: parameters,
            espresso_source: SOURCE.to_vec(),
            l1_source: reader_l1.source_id().to_vec(),
            publisher_reader: reader_id.to_vec(),
            owner_reference: OWNER.to_vec(),
        }, capacity)?;
        for (name, bytes) in [
            ("config.bin", config.encode_checked()?),
            ("registry.bin", inputs.registry.encode_checked()?),
            ("genesis.bin", inputs.genesis.encode_checked()?),
            ("dep.bin", inputs.dep.encode_checked()?),
            ("l1.bin", inputs.l1.encode_checked()?),
        ] {
            durable_file(&root.join(name), &bytes)?;
        }
        fs::create_dir(root.join("espresso"))?;
        fs::create_dir(root.join("service-commits"))?;
        Ok(Self {
            root: root.to_owned(),
            inputs,
            finality,
            setup,
            l1,
            anvil_l1,
            reader,
            espresso,
            replay,
            verification,
            store_binding,
            custody,
            stops,
            next_q: 0,
            next_commit: 0,
            parameters,
            auto: auto || resume,
        })
    }

    pub fn public_l1(&self) -> &dyn L1ControlReader {
        public_l1(&self.anvil_l1, &self.l1)
    }

    pub fn deliver_anvil(&mut self, block: &Value) -> M1Result<L1Header> {
        self.anvil_l1.as_mut().ok_or_else(|| super::problem("Anvil reader missing"))?
            .receive(block, &self.inputs)
    }

    pub fn deliver_resume_ordering(&mut self, row: FinalizedBlock, tick_us: u64) -> M1Result<()> {
        receive_ordering(&mut self.reader, row, tick_us)
    }

    pub fn resume_upstream_config(&self, run_id: String, publisher_link_us: u64) -> super::resume_suite::upstream::UpstreamConfig {
        super::resume_suite::upstream::UpstreamConfig {
            run_id,
            source_id: SOURCE.to_vec(),
            public_config: self.inputs.config.clone(),
            verification: self.verification.clone(),
            parameters: self.parameters,
            capacity: self.ordering_capacity(),
            start_tick_us: 10 * SECOND,
            publisher_link_us,
            resume_backlog_delay_us: 0,
        }
    }

    pub fn resume_bridge<T>(
        &self, l1: &dyn L1ControlReader,
        step: impl FnOnce(&BridgeInputs<'_>, &StopLedger) -> M1Result<T>,
    ) -> M1Result<T> {
        let context = Context { replay: &self.replay, finality: &self.finality };
        step(&BridgeInputs {
            finality: Some(VerifierBinding {
                verifier: &self.finality, basis: &self.finality, profile: self.verification.clone(),
            }),
            context: &context,
            l1,
            dep: self.setup.dep(),
        }, &self.stops)
    }

    pub fn attach_resume_cut(&mut self, cut: &HistoricalCut, bytes: Vec<u8>, receipt: &Value) -> M1Result<bool> {
        self.anvil_l1.as_mut().ok_or_else(|| super::problem("Anvil reader missing"))?
            .attach_resume_cut(ReaderId::GfrA, cut, bytes, receipt, &self.inputs)
    }

    pub fn ensure_worker_l1_projection(&self, now: u64) -> M1Result<Option<u64>> {
        let Some(real) = &self.anvil_l1 else {
            return Ok(None);
        };
        let cutoff = now.saturating_sub(super::l1::WORKER_VISIBILITY_LAG_US);
        let exposed = self.inputs.l1.rows.iter()
            .take_while(|row| row.finalized_at_us <= cutoff)
            .last();
        let Some(row) = exposed else { return Ok(None); };
        check(
            matches!(real.header(row.header.height), InputStatus::Ready(header)
                if header.timestamp_s == row.header.timestamp_s),
            "worker metadata projection would expose an undelivered Anvil header",
        )?;
        Ok(Some(row.header.height))
    }

    pub fn install(
        &self,
        descriptor: Descriptor,
        history: Vec<AnchorStep>,
        now: u64,
    ) -> M1Result<Install> {
        self.install_using_history(descriptor, history, now, false)
    }

    pub fn install_resume_lineage(
        &self, descriptor: Descriptor, history: Vec<AnchorStep>, now: u64,
    ) -> M1Result<Install> {
        self.install_using_history(descriptor, history, now, true)
    }

    fn install_using_history(
        &self, descriptor: Descriptor, history: Vec<AnchorStep>, now: u64, resume_lineage: bool,
    ) -> M1Result<Install> {
        self.ensure_worker_l1_projection(now)?;
        let (execution, source) = public_anchor(&self.replay, &descriptor)
            .ok_or_else(|| super::problem("Missing GFR execution anchor"))?;
        let plan_basis = self.replay.public_state().plan_bases.get(&descriptor.cid).copied()
            .map(|basis| {
                check(matches!(self.public_l1().header(basis.height),
                    InputStatus::Ready(header) if header.hash == basis.block_hash),
                    "Install historical header commitment disagrees with real L1")?;
                Ok::<_, Box<dyn std::error::Error>>(basis.encode())
            }).transpose()?;
        if resume_lineage {
            for step in &history {
                if let Some(bytes) = &step.plan_basis {
                    let basis = checked(HistoricalPlan::decode(bytes))?;
                    check(
                        matches!(self.public_l1().header(basis.height), InputStatus::Ready(header)
                            if header.hash == basis.block_hash)
                            && matches!(self.public_l1().controls_at(basis.active.force.block), InputStatus::Ready(controls)
                                if controls.iter().any(|control| control.position == basis.active.force
                                    && control.control_seq == basis.active.control_seq)),
                        "RESUME lineage Plan basis disagrees with finalized L1 history",
                    )?;
                }
            }
        }
        let source = if resume_lineage && let Some(first) = history.first() {
            public_anchor(&self.replay, &first.descriptor)
                .ok_or_else(|| super::problem("missing selected lineage anchor"))?.1
        } else { source };
        let (resume_cut,resume_cut_digest)=match source {
            AnchorEvidenceSource::Resume(position)=>{
                let bytes=self.anvil_l1.as_ref().and_then(|reader|reader.cut_bytes(position))
                    .ok_or_else(||super::problem("missing verified install cut"))?.to_vec();
                let digest=self.replay.public_state().resumes.get(&position)
                    .ok_or_else(||super::problem("missing selected resume"))?.digest;
                (Some(bytes),Some(digest))
            }
            _=>(None,None),
        };
        Ok(Install {
            descriptor,
            execution,
            history: if resume_cut.is_some() && !resume_lineage {Vec::new()} else {history},
            resume_cut,
            resume_cut_digest,
            prepared_at_us: now,
            plan_basis,
            projected_l1_lag_us: self.anvil_l1.as_ref().map(|_| super::l1::WORKER_VISIBILITY_LAG_US),
        })
    }

    pub fn result(
        &self,
        descriptor: Descriptor,
        chain: Vec<PhysicalBlock>,
        final_proof: Vec<u8>,
    ) -> M1Result<BridgeResult> {
        let block = chain
            .last()
            .ok_or_else(|| super::problem("empty delivered chain"))?
            .clone();
        let (anchor, source) = public_anchor(&self.replay, &descriptor)
            .ok_or_else(|| super::problem("missing Publisher anchor"))?;
        checked(BridgeResult::new(RegionalResult {
            descriptor,
            block,
            chain,
            final_proof,
            anchor_evidence: AnchorEvidence {
                source,
                source_objects: vec![anchor.encode_checked()?],
            },
        }))
    }

    fn persist(
        root: &Path,
        sequence: &mut u64,
        label: &str,
        hash: Hash32,
        bytes: &[u8],
    ) -> M1Result<DurableReceipt> {
        *sequence += 1;
        let path = root
            .join("service-commits")
            .join(format!("{sequence:04}-{label}.bin"));
        let bytes = [hash.as_bytes().as_slice(), bytes].concat();
        durable_file(&path, &bytes)?;
        Ok(DurableReceipt(path, bytes))
    }

    pub fn ordering_capacity(&self) -> LogCapacity {
        self.espresso.capacity()
    }

    fn next_proposal(&self, tick: u64, messages: &[LogMessage]) -> M1Result<u64> {
        let q = self
            .espresso
            .check_proposal(TickUs(tick), messages)
            .map_err(|error| -> Box<dyn std::error::Error> {
                if error == LogError::Capacity && self.ordering_capacity() == LogCapacity::LONG {
                    Box::new(EspressoCapacityExceeded {
                        capacity: self.ordering_capacity(),
                        owner: "writer".into(),
                    })
                } else {
                    super::problem(format!("{error:?}"))
                }
            })?;
        check(q == self.next_q, "Espresso proposal sequence mismatch")?;
        Ok(q)
    }

    fn open_publisher<'inputs>(
        &self,
    ) -> M1Result<Publisher<NativePublicationVerifier<'inputs>, BridgeStateCodec>> {
        Ok(Publisher::open_with_capacity(
            self.root.join("publisher"),
            self.store_binding.clone(),
            NativePublicationVerifier::new(
                self.inputs.config.clone(), self.verification.clone(), self.parameters, SOURCE.to_vec(),
            )?,
            BridgeStateCodec,
            self.ordering_capacity(),
        )?)
    }

    pub fn propose(&mut self, result: BridgeResult, tick: u64) -> M1Result<Submitted> {
        check(
            checked(self.stops.permit_dispatch(&result))?,
            "closed public scope cannot dispatch",
        )?;
        if self.anvil_l1.is_none() {
            self.inputs.deliver_l1(&self.setup, &mut self.l1, tick)?;
        }
        let mut publisher = self.open_publisher()?;
        let context = Context {
            replay: &self.replay,
            finality: &self.finality,
        };
        let key = result.key();
        let inputs = BridgeInputs {
            finality: Some(VerifierBinding {
                verifier: &self.finality,
                basis: &self.finality,
                profile: self.verification.clone(),
            }),
            context: &context,
            l1: public_l1(&self.anvil_l1, &self.l1),
            dep: self.setup.dep(),
        };
        publisher.offer(result.clone(), &inputs)?;
        let submission = publisher.prepare_attempt(&key, TickUs(tick))?;
        let q = self.next_proposal(tick, submission.exact_payload.as_ref())?;
        let plan = self.custody.plan_admit(submission.clone(), &ExactSubmission(&submission))?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(
            &self.root,
            &mut self.next_commit,
            "admit",
            hash,
            plan.candidate_bytes(),
        )?;
        checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
        let dispatch_ref = hash.as_bytes().to_vec();
        let intent = Hash32::new(crate::hash_parts(
            b"PoC/M1/public-propose/v1",
            &[&q.to_be_bytes(), &dispatch_ref],
        ));
        let schedule = (0..submission.exact_payload.len())
            .map(|index| ScheduledMessage {
                stable_id: submission.stable_id.clone(),
                ordinal: index as u32,
                repeat: false,
            })
            .collect::<Vec<_>>();
        let plan = self.custody.plan_propose(intent, q, &schedule)?;
        let CustodyOperation::Propose { messages, .. } = plan.operation() else {
            return Err(super::problem("missing fresh custody propose"));
        };
        let messages = messages.clone();
        check(
            messages.as_slice() == submission.exact_payload.as_ref(),
            "proposal changed Publisher bytes",
        )?;
        publisher.mark_dispatched(&submission.stable_id, dispatch_ref.clone())?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(
            &self.root,
            &mut self.next_commit,
            "propose",
            hash,
            plan.candidate_bytes(),
        )?;
        checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
        let proposal = checked(self.espresso.propose(TickUs(tick), true, messages))?;
        check(proposal.q == q, "Espresso proposal sequence mismatch")?;
        self.next_q += 1;
        Ok(Submitted {
            q,
            result,
            submission,
            dispatch_ref,
        })
    }

    pub fn espresso_tip(&self) -> Option<(u64, sim_espresso::PublicTimeUs)> {
        self.reader.tip()
    }

    pub fn finalized_row(&self, q: u64) -> M1Result<FinalizedBlock> {
        self.espresso.finalized(q).cloned().ok_or_else(|| super::problem("missing finalized Espresso row"))
    }

    pub fn espresso_idle(&self) -> bool {
        self.next_q == self.reader.tip().map_or(0, |(q, _)| q + 1)
    }

    pub fn heartbeat(&mut self, tick: u64, theta: Option<u64>) -> M1Result<u64> {
        self.heartbeat_live(tick, theta, true)
    }

    pub fn heartbeat_live(&mut self, tick: u64, theta: Option<u64>, live: bool) -> M1Result<u64> {
        if let Some(theta) = theta {
            self.espresso.set_policy(TimestampPolicy::Fixed { theta_us: theta });
        }
        let result = (|| {
            let q = self.next_proposal(tick, &[])?;
            let intent = Hash32::new(crate::hash_parts(b"PoC/M3/Espresso heartbeat/v1", &[&q.to_be_bytes()]));
            let plan = self.custody.plan_propose(intent, q, &[])?;
            let hash = plan.candidate_hash();
            let receipt = Self::persist(&self.root, &mut self.next_commit, "propose", hash, plan.candidate_bytes())?;
            checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
            let proposal = checked(self.espresso.propose(TickUs(tick), live, Vec::new()))?;
            check(proposal.q == q, "Espresso heartbeat q mismatch")?;
            self.next_q += 1;
            Ok(q)
        })();
        if theta.is_some() {
            self.espresso.set_policy(TimestampPolicy::Offset { offset_us: 0, quantum_us: 1 });
        }
        result
    }

    pub fn finalize_heartbeat(&mut self, q: u64, tick: u64) -> M1Result<FinalizedBlock> {
        self.finalize_row(q, tick).map(|(block, _)| block)
    }

    fn finalize_row(&mut self, q: u64, tick: u64) -> M1Result<(FinalizedBlock, Hash32)> {
        let block = checked(self.espresso.preview_finalize(q, TickUs(tick)))?;
        let plan = self.custody.plan_finalize(&block)?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(&self.root, &mut self.next_commit, "finalize", hash, plan.candidate_bytes())?;
        checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
        check(checked(self.espresso.finalize(q, TickUs(tick)))? == &block, "Espresso finalization changed after preflight")?;
        let bytes = checked(sim_espresso::encode_finalized(SOURCE, &block))?;
        durable_file(&self.root.join("espresso").join(format!("{q:04}.bin")), &bytes)?;
        receive_ordering(&mut self.reader, block.clone(), tick)?;
        Ok((block, hash))
    }

    pub fn advance_reader(
        &self,
        state: &ReplayState,
        reader: &ReaderState,
        l1: &dyn L1ControlReader,
        through: &ReplayPosition,
    ) -> M1Result<ReplayResult> {
        self.advance_reader_with_dep(state, reader, l1, self.setup.dep(), through)
    }

    fn advance_reader_with_dep(&self, state:&ReplayState, reader:&ReaderState, l1:&dyn L1ControlReader,
        dep:&dyn DepProvider, through:&ReplayPosition) -> M1Result<ReplayResult> {
        let replay = self.with_replay_inputs(reader, l1, dep, |reads, services|
            Ok(gfr::advance_global(state, reads, services, Some(through))))?;
        if let ReplayStatus::Reject(error @ gfr::GfrError::ReplayCapacity { .. }) = &replay.status {
            return Err(Box::new(error.clone()));
        }
        Ok(replay)
    }

    fn with_replay_inputs<T>(
        &self,
        reader: &ReaderState,
        l1: &dyn L1ControlReader,
        dep: &dyn DepProvider,
        use_inputs: impl FnOnce(&ReplayReads<'_>, &ReplayServices<'_>) -> M1Result<T>,
    ) -> M1Result<T> {
        let metadata = RegionalMetadata::new(&self.inputs.config, l1)?;
        use_inputs(
            &ReplayReads { espresso: reader, l1 },
            &ReplayServices {
                config: &self.inputs.config,
                plan: &self.finality.0,
                metadata: &metadata,
                dep,
                finality: Some(VerifierBinding {
                    verifier: &self.finality,
                    basis: &self.finality,
                    profile: self.verification.clone(),
                }),
            },
        )
    }

    pub fn finalize(&mut self, submitted: Submitted, tick: u64) -> M1Result<Value> {
        let (block, hash) = self.finalize_row(submitted.q, tick)?;
        if self.anvil_l1.is_none() {
            self.inputs.deliver_l1(&self.setup, &mut self.l1, tick)?;
        }
        let mut publisher = self.open_publisher()?;
        publisher.mark_service_acknowledged(
            &submitted.submission.stable_id,
            &submitted.dispatch_ref,
            &block.proposal.messages,
            hash.as_bytes().to_vec(),
        )?;
        let context = Context {
            replay: &self.replay,
            finality: &self.finality,
        };
        let inputs = BridgeInputs {
            finality: Some(VerifierBinding {
                verifier: &self.finality,
                basis: &self.finality,
                profile: self.verification.clone(),
            }),
            context: &context,
            l1: public_l1(&self.anvil_l1, &self.l1),
            dep: self.setup.dep(),
        };
        let key = submitted.result.key();
        let prefix = checked(self.reader.require_prefix_through(submitted.q))?;
        let status = publisher.confirm_recorded(&key, &prefix, &inputs)?;
        let ConfirmOutcome::Recorded { receipt, .. } = status else {
            return Err(super::problem(format!(
                "M1 Publisher not Recorded: {status:?}"
            )));
        };
        Ok(
            json!({"q": submitted.q, "q_avail": receipt.complete_through_q,
            "message_index": receipt.publication_position.message_index,
            "theta_us": block.proposal.theta_us.0, "cid": key.cid, "physical_id": key.block_hash,
            "height": submitted.result.result().block.metadata.height,
            "proposal_tick_us": block.proposal.proposed_at_us.0,
            "service_receipt": hash, "dispatch_ref": submitted.dispatch_ref}),
        )
    }

    pub fn coverage_probe(&self, through: &ReplayPosition) -> M1Result<ReplayResult> {
        self.advance_reader(&self.replay, &self.reader, self.public_l1(), through)
    }

    pub fn advance(&mut self) -> M1Result<(usize, Vec<(u64, RecordDelivery)>)> {
        let Some((q, _)) = self.reader.tip() else {
            check(self.auto, "no finalized Espresso rows")?;
            return Ok((self.replay.public_state().entries.len(), Vec::new()));
        };
        let prefix = checked(self.reader.require_prefix_through(q))?;
        let row = prefix
            .read(q)
            .ok_or_else(|| super::problem("missing Espresso replay bound"))?;
        let bound = ReplayPosition {
            key_us: row.proposal.theta_us.0,
            kind: ReplayKind::Espresso,
            index: ReplayIndex::Espresso(q),
        };
        let old_entries = self.replay.public_state().entries.len();
        let old_records = self.replay.public_state().records.len();
        let result = self.advance_reader(&self.replay, &self.reader, self.public_l1(), &bound)?;
        check(
            result.status == ReplayStatus::Ready || (self.auto && matches!(result.status, ReplayStatus::Wait { .. })),
            format!("M1 replay failed: {:?}", result.status),
        )?;
        let next = result.state;
        let mut records: Vec<(u64, RecordDelivery)> = Vec::new();
        for index in old_records..next.public_state().records.len() {
            let committed = (|| -> M1Result<RecordDelivery> {
                let record = RecordDelivery::from_replay(&next, index)?;
                let plan = self.stops.plan_record(&record)?;
                let hash = plan.candidate_hash();
                let receipt = Self::persist(
                    &self.root,
                    &mut self.next_commit,
                    "stop-record",
                    hash,
                    plan.candidate_bytes(),
                )?;
                self.stops.confirm(plan, hash.as_bytes(), &receipt)?;
                Ok(record)
            })();
            match committed {
                Ok(record) => records.push((index as u64, record)),
                Err(error) => {
                    if let Some((_, last)) = records.last() {
                        let through = &last.record().position;
                        let prefix = self.advance_reader(&self.replay, &self.reader, self.public_l1(), through)?;
                        check(prefix.state.public_state().pc.as_ref() == Some(through),
                            "confirmed StopLedger prefix could not be replayed")?;
                        self.replay = prefix.state;
                    }
                    return Err(error);
                }
            }
        }
        self.replay = next;
        Ok((old_entries, records))
    }

    pub fn plan_resume_position(&self) -> M1Result<(ReplayStatus, Option<ReplayState>)> {
        self.next_resume_position(&self.replay, &self.reader, self.public_l1(), self.setup.dep())
    }

    /// Plan a single transaction without moving the reader's public prefix.
    fn next_resume_position(
        &self, replay: &ReplayState, reader: &ReaderState, l1: &dyn L1ControlReader, dep:&dyn DepProvider,
    ) -> M1Result<(ReplayStatus, Option<ReplayState>)> {
        let Some((q, theta)) = reader.tip() else {
            return Ok((ReplayStatus::Ready, None));
        };
        let bound = ReplayPosition {
            key_us: theta.0, kind: ReplayKind::Espresso, index: ReplayIndex::Espresso(q),
        };
        let pending = self.advance_reader_with_dep(replay, reader, l1, dep, &bound)?;
        check(matches!(pending.status, ReplayStatus::Ready | ReplayStatus::Wait { .. }),
            format!("RESUME public replay failed: {:?}", pending.status))?;
        let Some(first) = pending.added_records.first() else {
            return Ok((pending.status, None));
        };
        let next = self.advance_reader_with_dep(replay, reader, l1, dep, &first.position)?;
        check(next.status == ReplayStatus::Ready && next.added_records.as_slice() == [first.clone()]
            && next.state.public_state().pc.as_ref() == Some(&first.position),
            "RESUME public reader missed its first committed position")?;
        Ok((ReplayStatus::Ready, Some(next.state)))
    }

    pub fn commit_resume_position(&mut self, next: ReplayState, record: &RecordDelivery) -> M1Result<()> {
        let plan = self.stops.plan_record(record)?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(
            &self.root, &mut self.next_commit, "stop-record", hash, plan.candidate_bytes(),
        )?;
        self.stops.confirm(plan, hash.as_bytes(), &receipt)?;
        self.replay = next;
        Ok(())
    }
}

pub(crate) fn initial_descriptor(state: &ReplayState) -> M1Result<&Descriptor> {
    match &state.public_state().tail {
        Tail::Next(descriptor) => Ok(descriptor),
        other => Err(super::problem(format!(
            "M1 missing selected descriptor: {other:?}"
        ))),
    }
}

fn public_l1<'a>(
    anvil: &'a Option<super::l1::Reader>,
    fixture: &'a FixtureL1Reader,
) -> &'a dyn L1ControlReader {
    match anvil {
        Some(reader) => reader,
        None => fixture,
    }
}

#[cfg(test)]
mod g3_tests {
    use super::*;
    use crate::native_config::Resolved;
    use commonware_codec::Encode;
    use commonware_consensus::{
        simplex::types::{Finalization, Finalize, Proposal},
        types::{Epoch, Round, View},
    };
    use commonware_cryptography::sha256::Digest;
    use commonware_parallel::Sequential;
    use commonware_utils::iter::NonEmpty;
    use poc_publication_bridge::publication_messages;

    fn fixture_final_h1(public: &Public) -> Vec<sim_espresso::LogMessage> {
        let descriptor = initial_descriptor(&public.replay).unwrap().clone();
        let material = ReadyMaterial::prepare(
            public.inputs.clone(),
            &Install {
                descriptor: descriptor.clone(),
                execution: public.inputs.genesis.clone(),
                history: vec![],
                prepared_at_us: 13 * SECOND,
                projected_l1_lag_us: None,
                plan_basis: None,
                resume_cut: None,
                resume_cut_digest: None,
            },
            Pid::new(0).unwrap(),
        )
        .unwrap();
        let InputStatus::Ready(block) = material.build(&[], descriptor.anchor.block.block_id, 1)
        else {
            panic!("missing fixture h1")
        };
        let proposal = Proposal::new(
            Round::new(Epoch::new(1), View::new(1)),
            View::new(0),
            Digest(*block.digest().unwrap().as_bytes()),
        );
        let native = Resolved::normal(&public.finality.0, &descriptor).unwrap();
        let mut signers = (0..4).map(|member| {
            native
                .signer(u32::from(member), fixture_key(Pid::new(member).unwrap()))
                .unwrap()
        });
        let first = signers.next().unwrap();
        let votes = NonEmpty::new(
            Finalize::sign(&first, proposal.clone()).unwrap(),
            signers.map(|signer| Finalize::sign(&signer, proposal.clone()).unwrap()),
        );
        let proof = Finalization::from_owned_finalizes(&first, votes, &Sequential)
            .unwrap()
            .encode()
            .to_vec();
        let result = public.result(descriptor, vec![block], proof).unwrap();
        publication_messages(&result, SOURCE).unwrap()
    }

    fn fixture_block(header: &L1Header) -> Value {
        let events = if header.height == 8 {
            json!([{"event":"force","branch":0,"seq":1,"act":header.timestamp_s+10,
            "position":{"block":8,"tx":0,"log":0},"policy":{"enabled_mask":4,"order":[0,1,2],"l1_floor":3}}])
        } else {
            json!([])
        };
        json!({"number":header.height,"hash":format!("0x{}",poc_types::hex(header.hash.as_bytes())),
            "timestamp":header.timestamp_s,"header_and_transactions":{"parentHash":format!("0x{}",poc_types::hex(header.parent_hash.as_bytes()))},
            "events":events})
    }

    #[test]
    fn g3_slow_reader_waits_for_original_l1_then_matches_same_force_position() {
        // Normalized fixture L1 input and a real four-signature Commonware
        // Final. This exercises the same reader/replay path without an
        // Anvil run or constructing a synthetic sealed FinalizedBlock.
        let root = std::env::temp_dir().join(format!("poc-g3-readers-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let public = Public::with_inputs(
            &root,
            PublicInputs::fixture().unwrap(),
            true,
            true,
            false,
            false,
            Some(ControlledPublic { run_id: [1; 32], grace_us: 3 * SECOND, capacity: LogCapacity::STANDARD, resume_expiry_us: None }),
        )
        .unwrap();
        let mut healthy = DeliveryPublicReader::new("batcher", &public.replay).unwrap();
        let mut slow = DeliveryPublicReader::new("slow-gfr-control", &public.replay).unwrap();
        for row in public.inputs.l1.rows.iter().take(10) {
            let header = &row.header;
            let block = fixture_block(header);
            healthy
                .receive_verified_block(&block, header.height, &public.inputs)
                .unwrap();
            if header.height < 8 {
                slow.receive_verified_block(&block, header.height, &public.inputs)
                    .unwrap();
            }
        }
        let mut ordering = SimEspresso::new(
            SOURCE.to_vec(),
            TimestampPolicy::Offset {
                offset_us: 0,
                quantum_us: 1,
            },
        )
        .unwrap();
        ordering
            .propose(TickUs(11 * SECOND + 1_000), true, fixture_final_h1(&public))
            .unwrap();
        let first = ordering
            .finalize(0, TickUs(11 * SECOND + 2_000))
            .unwrap()
            .clone();
        ordering.propose(TickUs(26 * SECOND), true, vec![]).unwrap();
        let through = ordering
            .finalize(1, TickUs(26 * SECOND + 1_000))
            .unwrap()
            .clone();
        for reader in [&mut healthy, &mut slow] {
            reader
                .receive_espresso(first.clone(), first.finalized_at_us.0)
                .unwrap();
            reader
                .receive_espresso(through.clone(), through.finalized_at_us.0)
                .unwrap();
        }
        let (ready, healthy_commits) = healthy.advance_with_status(&public).unwrap();
        assert_eq!(ready, Some(ReplayStatus::Ready));
        let (wait, _) = slow.advance_with_status(&public).unwrap();
        let Some(ReplayStatus::Wait {
            next_position,
            missing,
        }) = wait
        else {
            panic!("missing b8 did not WAIT")
        };
        assert!(missing.iter().any(|entry| matches!(
            entry,
            gfr::Missing::L1ControlCoverage { through_height: 8 }
                | gfr::Missing::L1Header { height: 8 }
        )));
        assert_eq!(slow.state().branch, 0);
        assert_eq!(slow.state().entries.len(), 1);
        let before = slow.state().pc.clone();
        let later = fixture_block(&public.inputs.l1.rows[9].header);
        assert!(
            slow.receive_verified_block(&later, 9, &public.inputs)
                .is_err()
        );
        assert_eq!(slow.state().pc, before);
        assert!(slow.advance_with_status(&public).unwrap().1.is_empty());

        let original = fixture_block(&public.inputs.l1.rows[8].header);
        slow.receive_verified_block(&original, 8, &public.inputs)
            .unwrap();
        slow.receive_verified_block(&later, 9, &public.inputs)
            .unwrap();
        let (ready, slow_commits) = slow.advance_with_status(&public).unwrap();
        assert_eq!(ready, Some(ReplayStatus::Ready));
        let force = ReplayPosition {
            key_us: 26 * SECOND,
            kind: ReplayKind::Force,
            index: ReplayIndex::L1(L1Position {
                block: 8,
                tx: 0,
                log: 0,
            }),
        };
        let at_force = |commits: Vec<DeliveryPublicCommit>| {
            let matched = commits
                .into_iter()
                .filter(|commit| commit.state.public_state().pc.as_ref() == Some(&force))
                .collect::<Vec<_>>();
            assert_eq!(matched.len(), 1);
            matched.into_iter().next().unwrap().state
        };
        let healthy_force = at_force(healthy_commits);
        let slow_force = at_force(slow_commits);
        let h = healthy_force.public_state();
        let s = slow_force.public_state();
        assert_eq!(h.branch, 1);
        assert_eq!(h.l1_floor, s.l1_floor);
        assert_eq!(h.policies, s.policies);
        assert_eq!(h.plan_bases, s.plan_bases);
        assert_eq!(h.entries, s.entries);
        assert_eq!(h.tail, s.tail);
        let Tail::Next(assigned) = &s.tail else {
            panic!("missing Force successor")
        };
        assert_eq!(assigned.anchor.block.height, 1);
        assert_eq!(s.entries.len(), 1);
        slow.receive_espresso(through.clone(), through.finalized_at_us.0)
            .unwrap();
        assert!(slow.advance_with_status(&public).unwrap().1.is_empty());
        eprintln!(
            "fixture WAIT pc={before:?}, next={next_position:?}, missing={missing:?}; same original b8 Force once at {force:?}"
        );
    }
}
