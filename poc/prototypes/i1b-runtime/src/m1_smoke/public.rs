use super::{M1Result, check, checked, profile::*, worker::durable_file};
use poc_core::{fixture::CheckedSetup, metadata::RegionalMetadata};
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
use sim_espresso::{FinalizedBlock, FinalizedLogReader, ReaderState, SimEspresso, TickUs, TimestampPolicy};
use std::{
    fs,
    path::{Path, PathBuf},
};

const READER: &[u8] = b"M1/gfr-independent-reader";
const OWNER: &[u8] = b"M1/durable-public-service";
const PUBLISHER: &[u8] = b"M1/healthy/publisher";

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

/// Independently delivered public inputs for a named batch service.
pub(super) struct DeliveryPublicReader {
    name: String,
    l1: super::l1::Reader,
    espresso: ReaderState,
    replay: ReplayState,
    coverage: L1Position,
}

pub(super) struct DeliveryPublicCommit {
    pub state: ReplayState,
    pub coverage: L1Position,
    pub first_new_row: usize,
}

impl DeliveryPublicReader {
    pub fn new(name: &str, genesis: &ReplayState) -> M1Result<Self> {
        Ok(Self {
            name: name.into(),
            l1: super::l1::Reader::suite(),
            espresso: checked(ReaderState::new(SOURCE.to_vec(), name.as_bytes().to_vec()))?,
            replay: genesis.clone(),
            // Genesis is the initial complete prefix, before any L1 receipt.
            coverage: L1Position { block: 0, tx: 0, log: 0 },
        })
    }

    pub fn receive_l1(
        &mut self,
        block: &batch_services::accepted_view::FinalizedBlock,
        public: &PublicInputs,
    ) -> M1Result<()> {
        check(block.reader() == self.name, "Force batch reader received another reader's sealed block")?;
        let verified = block.verified_block();
        let header = self.l1.receive(verified, public)?;
        check(header.height == block.height(), "Force batch reader block height disagrees with the gateway")?;
        if let Some(event) = verified["events"].as_array().and_then(|events| events.last()) {
            let row = &event["position"];
            let index = |key: &str| row[key].as_u64().ok_or_else(|| super::problem(format!("missing verified L1 {key}")));
            let last = L1Position { block: index("block")?, tx: index("tx")?, log: index("log")? };
            check(last.block == header.height && last >= self.coverage, "Force batch reader position regression")?;
            self.coverage = last;
        }
        Ok(())
    }

    pub fn receive_espresso(&mut self, row: FinalizedBlock, tick_us: u64) -> M1Result<()> {
        checked(self.espresso.receive_block(SOURCE, row, TickUs(tick_us)))?;
        Ok(())
    }

    pub fn advance(&mut self, public: &Public) -> M1Result<Vec<DeliveryPublicCommit>> {
        let Some((q, theta)) = self.espresso.tip() else { return Ok(Vec::new()) };
        let bound = ReplayPosition { key_us: theta.0, kind: ReplayKind::Espresso, index: ReplayIndex::Espresso(q) };
        let result = public.advance_reader(&self.replay, &self.espresso, &self.l1, &bound)?;
        check(matches!(result.status, ReplayStatus::Ready | ReplayStatus::Wait { .. }),
            format!("{} public replay: {:?}", self.name, result.status))?;
        let mut commits = Vec::with_capacity(result.added_records.len());
        for record in &result.added_records {
            let first_new_row = self.replay.public_state().entries.len();
            let commit = public.advance_reader(&self.replay, &self.espresso, &self.l1, &record.position)?;
            check(commit.status == ReplayStatus::Ready && commit.state.public_state().pc.as_ref() == Some(&record.position)
                && commit.added_records.as_slice() == [record.clone()], "Force batch reader missed exact committed replay position")?;
            self.replay = commit.state;
            commits.push(DeliveryPublicCommit { state: self.replay.clone(), coverage: self.coverage, first_new_row });
        }
        check(self.replay == result.state, "Force batch reader exact positions disagree with its complete replay")?;
        Ok(commits)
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
            Some((bound.run_id, bound.scenario.grace_us)))
    }

    fn with_inputs(root: &Path, mut inputs: PublicInputs, force: bool, auto: bool, resume: bool, m5: bool, suite: Option<(crate::Id, u64)>) -> M1Result<Self> {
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
        let reader = checked(ReaderState::new(SOURCE.to_vec(), READER.to_vec()))?;
        let espresso = checked(SimEspresso::new(
            SOURCE.to_vec(),
            TimestampPolicy::Offset {
                offset_us: 0,
                quantum_us: 1,
            },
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
        if let Some((_, grace_us)) = suite { parameters.grace_us = grace_us; }
        let anvil_l1 = force.then(|| if suite.is_some() { super::l1::Reader::suite() } else if resume {super::l1::Reader::resumable()} else if auto { super::l1::Reader::regional() } else { super::l1::Reader::default() });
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
        checked(Publisher::create(
            root.join("publisher"),
            store_binding.clone(),
            publisher,
            BridgeStateCodec,
        ))?;
        let custody = checked(AttemptCustody::new(CustodyBinding {
            run: suite.map_or(native.run_id, |(run_id, _)| run_id),
            config: native.config_hash,
            source_id: SOURCE.to_vec(),
            owner_reference: OWNER.to_vec(),
        }))?;
        let stops = checked(StopLedger::new(StopLedgerBinding {
            config: config.clone(),
            expected: verification.clone(),
            parameters: parameters,
            espresso_source: SOURCE.to_vec(),
            l1_source: reader_l1.source_id().to_vec(),
            publisher_reader: READER.to_vec(),
            owner_reference: OWNER.to_vec(),
        }))?;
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
            history: if resume_cut.is_some(){Vec::new()} else {history},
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

    pub fn propose(&mut self, result: BridgeResult, tick: u64) -> M1Result<Submitted> {
        check(
            checked(self.stops.permit_dispatch(&result))?,
            "closed public scope cannot dispatch",
        )?;
        if self.anvil_l1.is_none() {
            self.inputs.deliver_l1(&self.setup, &mut self.l1, tick)?;
        }
        let mut publisher = checked(Publisher::open(
            self.root.join("publisher"),
            self.store_binding.clone(),
            checked(NativePublicationVerifier::new(
                self.inputs.config.clone(),
                self.verification.clone(),
                self.parameters,
                SOURCE.to_vec(),
            ))?,
            BridgeStateCodec,
        ))?;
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
        checked(publisher.offer(result.clone(), &inputs))?;
        let submission = checked(publisher.prepare_attempt(&key, TickUs(tick)))?;
        let plan = checked(
            self.custody
                .plan_admit(submission.clone(), &ExactSubmission(&submission)),
        )?;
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
        checked(publisher.mark_dispatched(&submission.stable_id, dispatch_ref.clone()))?;
        let q = self.next_q;
        self.next_q += 1;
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
        let plan = checked(self.custody.plan_propose(intent, q, &schedule))?;
        let CustodyOperation::Propose { messages, .. } = plan.operation() else {
            return Err(super::problem("missing fresh custody propose"));
        };
        let messages = messages.clone();
        check(
            messages.as_slice() == submission.exact_payload.as_ref(),
            "proposal changed Publisher bytes",
        )?;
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
        let q = self.next_q;
        self.next_q += 1;
        let intent = Hash32::new(crate::hash_parts(b"PoC/M3/Espresso heartbeat/v1", &[&q.to_be_bytes()]));
        let plan = checked(self.custody.plan_propose(intent, q, &[]))?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(&self.root, &mut self.next_commit, "propose", hash, plan.candidate_bytes())?;
        checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
        if let Some(theta) = theta {
            self.espresso.set_policy(TimestampPolicy::Fixed { theta_us: theta });
        }
        let proposal = self.espresso.propose(TickUs(tick), live, Vec::new()).map(|block| block.q);
        if theta.is_some() {
            self.espresso.set_policy(TimestampPolicy::Offset { offset_us: 0, quantum_us: 1 });
        }
        check(checked(proposal)? == q, "Espresso heartbeat q mismatch")?;
        Ok(q)
    }

    pub fn finalize_heartbeat(&mut self, q: u64, tick: u64) -> M1Result<FinalizedBlock> {
        self.finalize_row(q, tick).map(|(block, _)| block)
    }

    fn finalize_row(&mut self, q: u64, tick: u64) -> M1Result<(FinalizedBlock, Hash32)> {
        let block = checked(self.espresso.finalize(q, TickUs(tick)))?.clone();
        let plan = checked(self.custody.plan_finalize(&block))?;
        let hash = plan.candidate_hash();
        let receipt = Self::persist(&self.root, &mut self.next_commit, "finalize", hash, plan.candidate_bytes())?;
        checked(self.custody.confirm(plan, hash.as_bytes(), &receipt))?;
        let bytes = checked(sim_espresso::encode_finalized(SOURCE, &block))?;
        durable_file(&self.root.join("espresso").join(format!("{q:04}.bin")), &bytes)?;
        checked(self.reader.receive_block(SOURCE, block.clone(), TickUs(tick)))?;
        Ok((block, hash))
    }

    pub fn advance_reader(
        &self,
        state: &ReplayState,
        reader: &ReaderState,
        l1: &dyn L1ControlReader,
        through: &ReplayPosition,
    ) -> M1Result<ReplayResult> {
        let metadata = RegionalMetadata::new(&self.inputs.config, l1)?;
        Ok(gfr::advance_global(state,
            &ReplayReads { espresso: reader, l1 },
            &ReplayServices {
                config: &self.inputs.config,
                plan: &self.finality.0,
                metadata: &metadata,
                dep: self.setup.dep(),
                finality: Some(VerifierBinding {
                    verifier: &self.finality,
                    basis: &self.finality,
                    profile: self.verification.clone(),
                }),
            },
            Some(through),
        ))
    }

    pub fn finalize(&mut self, submitted: Submitted, tick: u64) -> M1Result<Value> {
        let (block, hash) = self.finalize_row(submitted.q, tick)?;
        if self.anvil_l1.is_none() {
            self.inputs.deliver_l1(&self.setup, &mut self.l1, tick)?;
        }
        let mut publisher = checked(Publisher::open(
            self.root.join("publisher"),
            self.store_binding.clone(),
            checked(NativePublicationVerifier::new(
                self.inputs.config.clone(),
                self.verification.clone(),
                self.parameters,
                SOURCE.to_vec(),
            ))?,
            BridgeStateCodec,
        ))?;
        checked(publisher.mark_service_acknowledged(
            &submitted.submission.stable_id,
            &submitted.dispatch_ref,
            &block.proposal.messages,
            hash.as_bytes().to_vec(),
        ))?;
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
        let status = checked(publisher.confirm_recorded(&key, &prefix, &inputs))?;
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
        self.replay = result.state;
        let mut records = Vec::new();
        for index in old_records..self.replay.public_state().records.len() {
            let record = checked(RecordDelivery::from_replay(&self.replay, index))?;
            let plan = checked(self.stops.plan_record(&record))?;
            let hash = plan.candidate_hash();
            let receipt = Self::persist(
                &self.root,
                &mut self.next_commit,
                "stop-record",
                hash,
                plan.candidate_bytes(),
            )?;
            checked(self.stops.confirm(plan, hash.as_bytes(), &receipt))?;
            records.push((index as u64, record));
        }
        Ok((old_entries, records))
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
