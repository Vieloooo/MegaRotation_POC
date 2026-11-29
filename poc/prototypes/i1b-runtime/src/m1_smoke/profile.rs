use crate::{Error, Id, Result, hash_parts, native_config::NativeScheme};
use commonware_codec::{Copying, Decode, Encode};
use commonware_consensus::simplex::types::Finalization;
use commonware_cryptography::{
    Signer,
    bls12381::primitives::{
        group::{G2, Private},
        ops,
        variant::MinSig,
    },
    certificate::Verifier,
    ed25519,
    sha256::Digest,
};
use commonware_parallel::Sequential;
use poc_authorization::{HistoricalPlan, POP_NAMESPACE, PlanOutcome, StaticScheduleProvider, ValidatedRegistry};
use poc_core::{
    execution::{ExecutionError, apply_with_byte_limit},
    fixture::{DepProvider, CheckedSetup, check_setup, reg_a_l1_fixture},
    merge::merge,
    metadata::{MetadataProvider as _, RegionalMetadata, l2_timestamp_us},
};
use poc_types::domain::*;
use poc_viewer_gfr::{FixtureL1Reader, GfrParameters, VerificationBasis};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) const SEED: u64 = 42;
pub(crate) const SECOND: u64 = 1_000_000;
pub(crate) const START_US: u64 = 10_800_000;
pub(crate) const GRACE_US: u64 = 3 * SECOND;
pub(crate) const EXPIRY_US: u64 = 8 * SECOND;
pub(crate) const SOURCE: &[u8] = b"M1/healthy/espresso/v1";
pub(crate) const L1_SOURCE: &[u8] = b"M1/healthy/l1/v1";
pub(crate) const VIEW_MAX: u64 = 128;
pub(crate) const REFRESH_US: u64 = 80_000;
pub(crate) const CLOCK_TRANSIT_US: u64 = 250;
pub(crate) const LINK_US: u64 = 4_000;
pub(crate) const WORK_US: u64 = 5_000;
pub(crate) const LEASE_US: u64 = 180_000;
pub(crate) const STARTUP_SKEW_US: u64 = 3_000;
pub(crate) const CUT_US: u64 = 33 * SECOND;

pub(crate) fn parameters() -> GfrParameters {
    GfrParameters {
        announcement_us: 10 * SECOND,
        grace_us: GRACE_US,
        expiry_us: EXPIRY_US,
    }
}

fn keypair(pid: Pid) -> (Private, G2) {
    let mut rng = ChaCha20Rng::seed_from_u64(303_100 + u64::from(pid.get()));
    ops::keypair::<_, MinSig>(&mut rng)
}

pub(crate) fn fixture_key(pid: Pid) -> Private {
    keypair(pid).0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PublicInputs {
    pub config: PublicConfig,
    pub registry: RegistryRecord,
    pub genesis: ExecutionAnchor,
    pub dep: DepFixture,
    pub l1: L1Fixture,
}

impl PublicInputs {
    pub fn fixture() -> Result<Self> {
        let mut entries = Vec::new();
        for i in 0..15 {
            let pid = Pid::new(i).unwrap();
            let identity = ed25519::PrivateKey::from_seed(303_000 + u64::from(i));
            let (private, public) = keypair(pid);
            let pop = ops::sign_proof_of_possession::<MinSig>(&private, POP_NAMESPACE);
            entries.push(RegistryEntry {
                pid,
                identity_key: identity.public_key().encode().as_ref().try_into().unwrap(),
                vote_key: public.encode().as_ref().try_into().unwrap(),
                pop: pop.encode().as_ref().try_into().unwrap(),
            });
        }
        let registry = RegistryRecord { entries };
        let dep = DepFixture {
            first_height: 1,
            rows: (1..=40)
                .map(|amount| vec![Credit { to: 2, amount }])
                .collect(),
        };
        let l1 = reg_a_l1_fixture();
        let anchor = Anchor {
            block: BlockRef {
                height: 0,
                origin: 3,
                block_id: Hash32::new([0x21; 32]),
            },
            timestamp_us: 10 * SECOND,
        };
        let genesis = ExecutionAnchor {
            state: ExecutionState {
                metadata: anchor.metadata(),
                accounts: BTreeMap::from([(
                    1,
                    Account {
                        nonce: 0,
                        balance: 100,
                    },
                )]),
            },
            anchor,
            native_hash: Hash32::new([0x42; 32]),
        };
        let config = PublicConfig {
            chain_id: 7,
            rule_version: 1,
            verifier_version: 1,
            registry_hash: registry.digest().map_err(domain)?,
            dep_fixture_hash: dep.digest().map_err(domain)?,
            l1_fixture_hash: l1.digest().map_err(domain)?,
            genesis: genesis.anchor.clone(),
            genesis_state_root: genesis.state.root().map_err(domain)?,
            genesis_native_hash: genesis.native_hash,
            l2_slot_us: SECOND,
            l1_genesis_timestamp_us: 0,
            l1_block_us: 2 * SECOND,
            t_dep_us: 5 * SECOND,
            t_drift_us: 15 * SECOND,
            metadata_window_us: 200_000,
            byte_limit: 65_536,
        };
        Ok(Self {
            config,
            registry,
            genesis,
            dep,
            l1,
        })
    }

    pub fn setup(&self) -> Result<CheckedSetup> {
        check_setup(
            &self.config,
            &self.genesis,
            self.dep.clone(),
            self.l1.clone(),
        )
        .map_err(|_| Error("invalid M1 execution fixture"))
    }

    pub fn plans(&self) -> Result<StaticScheduleProvider> {
        let registry = ValidatedRegistry::load(self.registry.clone())
            .map_err(|_| Error("invalid M1 registry/PoP"))?;
        StaticScheduleProvider::new(self.config.clone(), registry)
            .map_err(|_| Error("invalid M1 plan configuration"))
    }

    pub fn deliver_l1(
        &self,
        setup: &CheckedSetup,
        local: &mut FixtureL1Reader,
        now: u64,
    ) -> Result<()> {
        let mut finalizer = setup.l1().finalizer();
        for row in self
            .l1
            .rows
            .iter()
            .take_while(|row| row.finalized_at_us <= now)
        {
            let row = finalizer
                .finalize(&row.header, row.finalized_at_us)
                .map_err(|_| Error("invalid M1 L1 fixture row"))?;
            local
                .deliver_header(&row, now)
                .map_err(|_| Error("M1 L1 header delivery"))?;
            local
                .deliver_empty_control(&row, now)
                .map_err(|_| Error("M1 L1 empty control delivery"))?;
        }
        Ok(())
    }
}

pub(crate) fn domain(_: DomainError) -> Error {
    Error("invalid M1 canonical domain object")
}

pub(crate) fn namespace(descriptor: &Descriptor) -> Id {
    hash_parts(
        b"PoC/RegionalBFT/Simplex/v1",
        &[
            descriptor.plan.config_ref.as_bytes(),
            descriptor.cid.as_bytes(),
            &1u64.to_be_bytes(),
            &1u16.to_be_bytes(),
            &1u16.to_be_bytes(),
        ],
    )
}

#[derive(Clone)]
pub(crate) struct NativeFinality(pub StaticScheduleProvider);

impl VerificationBasis for NativeFinality {
    fn require(&self, descriptor: &Descriptor, block: &PhysicalBlock) -> InputStatus<()> {
        let window = &descriptor.plan.window;
        if self.0.validate_descriptor(descriptor).is_ok()
            && self.0.config().rule_version == 1
            && self.0.config().verifier_version == 1
            && (window.h_min..=window.h_max).contains(&block.metadata.height)
            && block.validate().is_ok()
        {
            InputStatus::Ready(())
        } else {
            InputStatus::Reject(InputError::InvalidSource)
        }
    }
}
impl FinalVerifier for NativeFinality {
    fn check(&self, descriptor: &Descriptor, block: &PhysicalBlock, proof: &[u8]) -> bool {
        if !matches!(self.require(descriptor, block), InputStatus::Ready(()))
            || proof.is_empty()
            || proof.len() > 32_768
        {
            return false;
        }
        let namespace = namespace(descriptor);
        let verifier = NativeScheme::verifier(
            &namespace,
            self.0
                .registry()
                .participants(descriptor.plan.region)
                .clone(),
        );
        let Ok(finalized) = Finalization::<NativeScheme, Digest>::decode_cfg(
            Copying(proof),
            &verifier.certificate_codec_config(),
        ) else {
            return false;
        };
        let proposal = &finalized.proposal;
        finalized.encode().as_ref() == proof
            && proposal.round.epoch().get() == 1
            && (1..=VIEW_MAX).contains(&proposal.round.view().get())
            && proposal.parent < proposal.round.view()
            && block
                .digest()
                .is_ok_and(|hash| hash.as_bytes() == &proposal.payload.0)
            && finalized.verify(
                &mut ChaCha20Rng::from_seed(namespace),
                &verifier,
                &Sequential,
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AnchorStep {
    pub descriptor: Descriptor,
    pub chain: Vec<PhysicalBlock>,
    pub final_proof: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_basis: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Install {
    pub descriptor: Descriptor,
    pub execution: ExecutionAnchor,
    pub history: Vec<AnchorStep>,
    pub prepared_at_us: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projected_l1_lag_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_basis: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_cut: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_cut_digest: Option<Hash32>,
}

pub(crate) struct ReadyMaterial {
    pub descriptor: Descriptor,
    pub execution: ExecutionAnchor,
    setup: CheckedSetup,
    l1: FixtureL1Reader,
    inputs: PublicInputs,
    projected_l1_lag_us: u64,
}

impl ReadyMaterial {
    pub fn prepare(inputs: PublicInputs, install: &Install, pid: Pid) -> Result<Self> {
        Self::prepare_with_history(inputs, install, pid, false)
    }

    /// The controlled worker verifies each physical contribution and its
    /// execution from the verified genesis or the selected RESUME cut.
    pub fn prepare_with_history(inputs: PublicInputs, install: &Install, pid: Pid, suite: bool) -> Result<Self> {
        let setup = inputs.setup()?;
        let schedules = inputs.plans()?;
        let finality = NativeFinality(schedules.clone());
        let mut l1 = FixtureL1Reader::new(L1_SOURCE.to_vec(), setup.l1().reader())
            .map_err(|_| Error("M1 regional L1 reader"))?;
        let projected_l1_lag_us = install.projected_l1_lag_us.unwrap_or(0);
        inputs.deliver_l1(&setup, &mut l1, install.prepared_at_us.saturating_sub(projected_l1_lag_us))?;
        let metadata = RegionalMetadata::new(&inputs.config, &l1).map_err(domain)?;
        let basis = install.plan_basis.as_deref().map(HistoricalPlan::decode)
            .transpose().map_err(|_| Error("malformed historical Plan basis"))?;
        let mut anchor = inputs.genesis.clone();
        let resume = install.descriptor.plan.cause == BoundaryCause::Resume;
        if resume || (suite && install.resume_cut.is_some()) {
            let cut_bytes=install.resume_cut.as_ref().ok_or(Error("missing RESUME cut"))?;
            let cut=super::m4::project_cut(cut_bytes).map_err(|_|Error("malformed RESUME cut"))?;
            let lineage = install.history.first();
            let lineage_basis = match lineage {
                Some(step) => step.plan_basis.as_deref().map(HistoricalPlan::decode)
                    .transpose().map_err(|_| Error("malformed RESUME lineage Plan basis"))?,
                None => basis,
            };
            let historical = lineage_basis.ok_or(Error("missing RESUME Plan basis"))?;
            let first = lineage.map_or(&install.descriptor, |step| &step.descriptor);
            if Some(cut.digest)!=install.resume_cut_digest || cut.genesis != inputs.genesis || cut.config_ref!=install.descriptor.plan.config_ref
                || historical.active.force!=cut.position || historical.height!=cut.target.anchor.block.origin
                || first.anchor != cut.target.anchor || (resume && !install.history.is_empty())
                || cut.target.anchor.block.block_id != derived_anchor_id(cut.target.anchor.block.height, cut.target.native_hash) {
                return Err(Error("contradictory RESUME anchor source"));
            }
            // Independently replay the positioned prefix against the fixed local execution inputs.
            for row in &cut.blocks {
                let dep=match setup.dep().at(&row.state.metadata) {
                    InputStatus::Ready(dep)=>dep,
                    _=>return Err(Error("RESUME missing deposits")),
                };
                let applied=poc_core::execution::apply_with_byte_limit(&anchor.state,&row.state.metadata,&dep,
                    &row.virtual_block.transactions,inputs.config.byte_limit as usize)
                    .map_err(|_|Error("RESUME derived execution"))?;
                if applied.state!=row.state || applied.kept!=row.native_block.kept
                    || row.native_block.parent!=anchor.native_hash || row.virtual_block.pre_state_root!=anchor.state.root().map_err(domain)?
                    || dep!=row.virtual_block.dep {
                    return Err(Error("RESUME invalid derived state"));
                }
                anchor.state=applied.state;
                anchor.native_hash=row.native_hash;
            }
            if anchor.state!=cut.target.state || anchor.native_hash!=cut.target.native_hash {
                return Err(Error("RESUME wrong target state"));
            }
            anchor=cut.target;
        } else if install.resume_cut.is_some() || install.resume_cut_digest.is_some() {
            return Err(Error("RESUME cut on regional Install"));
        }
        let mut prior_initial = anchor.anchor.clone();
        let mut references = vec![anchor.anchor.clone()];
        for (r, step) in install.history.iter().enumerate() {
            let tip = step.chain.last().ok_or(Error("M1 empty anchor history"))?;
            let prior_plan = if suite {
                let reference = references.iter().find(|reference| reference.block == step.descriptor.plan.reference_block)
                    .ok_or(Error("missing verified G1 historical reference"))?;
                match step.plan_basis.as_deref() {
                    Some(basis) => schedules.validate_historical_plan(&step.descriptor.plan, &Reference(reference),
                        &HistoricalPlan::decode(basis).map_err(|_| Error("invalid prior G1 plan basis"))?),
                    None => schedules.validate_plan(&step.descriptor.plan, &Reference(reference)),
                }
            } else {
                schedules.validate_plan(&step.descriptor.plan, &Reference(&prior_initial))
            };
            if step.descriptor.anchor != anchor.anchor
                || (!suite && step.descriptor.plan.session
                    != (SessionId {
                        beta: 0,
                        r: r as u64,
                    }))
                || (tip.metadata.height != step.descriptor.plan.window.h_max
                    && !((suite || basis.is_some() && r + 1 == install.history.len())
                        && step.descriptor.plan.window.h_min <= tip.metadata.height
                        && tip.metadata.height < step.descriptor.plan.window.h_max))
                || !matches!(prior_plan, PlanOutcome::Ready(_))
                || !finality.check(&step.descriptor, tip, &step.final_proof)
            {
                return Err(Error("M1 anchor history proof/plan mismatch"));
            }
            let InputStatus::Ready(output) = merge(
                &anchor,
                &step.chain,
                &step.descriptor.plan.window,
                &metadata,
                setup.dep(),
                &inputs.config,
            ) else {
                return Err(Error("M1 anchor history cannot execute"));
            };
            let last = output
                .blocks
                .last()
                .ok_or(Error("M1 anchor history has no tip"))?;
            prior_initial = anchor.anchor;
            anchor = ExecutionAnchor {
                anchor: Anchor {
                    block: BlockRef {
                        block_id: tip.digest().map_err(domain)?,
                        height: tip.metadata.height,
                        origin: tip.metadata.origin,
                    },
                    timestamp_us: tip.metadata.timestamp_us,
                },
                native_hash: last.native_hash,
                state: last.state.clone(),
            };
            references.push(anchor.anchor.clone());
        }
        let descriptor = &install.descriptor;
        let force = descriptor.plan.cause == BoundaryCause::Force;
        let resume = descriptor.plan.cause == BoundaryCause::Resume;
        let expected_session = if resume {
            SessionId { beta:1,r:0 }
        } else if force {
            // This profile switches from the old branch after the regular
            // predecessor completed. The selected old duty has no G contribution.
            SessionId { beta: 1, r: install.history.len() as u64 }
        } else {
            SessionId { beta: 0, r: install.history.len() as u64 }
        };
        let reference = if force || resume { &anchor.anchor } else if suite {
            references.iter().find(|reference| reference.block == descriptor.plan.reference_block)
                .ok_or(Error("missing verified G1 successor reference"))?
        } else { &prior_initial };
        let validated_plan = match basis {
            Some(basis) => schedules.validate_historical_plan(&descriptor.plan, &Reference(reference), &basis),
            None => schedules.validate_plan(&descriptor.plan, &Reference(reference)),
        };
        if anchor != install.execution
            || descriptor.anchor != anchor.anchor
            || (!suite && descriptor.plan.session != expected_session)
            || descriptor.plan.region != pid.region()
            || schedules.validate_descriptor(descriptor).is_err()
            || !matches!(validated_plan, PlanOutcome::Ready(_))
        {
            return Err(Error("M1 exact anchor preparation failed"));
        }
        Ok(Self {
            descriptor: descriptor.clone(),
            execution: anchor,
            setup,
            l1,
            inputs,
            projected_l1_lag_us,
        })
    }

    pub fn refresh(&mut self, tick: u64) -> Result<()> {
        self.inputs.deliver_l1(&self.setup, &mut self.l1, tick.saturating_sub(self.projected_l1_lag_us))
    }

    pub fn metadata_window_us(&self) -> i64 {
        i64::try_from(self.inputs.config.metadata_window_us).expect("M1 metadata window")
    }

    pub fn timestamp(&self, height: u64) -> Result<u64> {
        l2_timestamp_us(&self.inputs.config, height).map_err(domain)
    }

    pub fn slot(&self, local_us: i64) -> Option<u64> {
        let config = &self.inputs.config;
        let elapsed = u64::try_from(local_us)
            .ok()?
            .checked_sub(config.genesis.timestamp_us)?;
        config
            .genesis
            .block
            .height
            .checked_add(elapsed.checked_div(config.l2_slot_us)?)
    }

    pub fn execution(&self, chain: &[PhysicalBlock]) -> InputStatus<ExecutionState> {
        let metadata = RegionalMetadata::new(&self.inputs.config, &self.l1)
            .expect("checked M1 metadata configuration");
        match merge(
            &self.execution,
            chain,
            &self.descriptor.plan.window,
            &metadata,
            self.setup.dep(),
            &self.inputs.config,
        ) {
            InputStatus::Ready(merged) => InputStatus::Ready(
                merged
                    .blocks
                    .last()
                    .map_or_else(|| self.execution.state.clone(), |tip| tip.state.clone()),
            ),
            InputStatus::Wait(wait) => InputStatus::Wait(wait),
            InputStatus::Reject(error) => InputStatus::Reject(error),
        }
    }

    pub fn build(
        &self,
        chain: &[PhysicalBlock],
        parent: Hash32,
        height: u64,
    ) -> InputStatus<PhysicalBlock> {
        let window = &self.descriptor.plan.window;
        let anchor = &self.execution.anchor;
        if !(window.h_min..=window.h_max).contains(&height)
            || height
                .checked_sub(anchor.block.height)
                .is_none_or(|span| span == 0 || span > MAX_FIXTURE_ROWS as u64)
        {
            return InputStatus::Reject(InputError::Conflict);
        }
        let expected_parent = match chain.last().map(PhysicalBlock::digest).transpose() {
            Ok(Some(digest)) => digest,
            Ok(None) => anchor.block.block_id,
            Err(error) => return InputStatus::Reject(InputError::Malformed(error)),
        };
        if parent != expected_parent {
            return InputStatus::Reject(InputError::Conflict);
        }
        let mut state = match self.execution(chain) {
            InputStatus::Ready(state) => state,
            InputStatus::Wait(wait) => return InputStatus::Wait(wait),
            InputStatus::Reject(error) => return InputStatus::Reject(error),
        };
        if state.metadata.height >= height {
            return InputStatus::Reject(InputError::Conflict);
        }
        let config = &self.inputs.config;
        let metadata =
            RegionalMetadata::new(config, &self.l1).expect("checked M1 metadata configuration");
        // Execute the gap locally using the descriptor's anchor for every
        // metadata lookup. Only the final physical body leaves the builder.
        let mut next = state.metadata.height + 1;
        let (metadata, after_dep) = loop {
            let actual = match metadata.at(anchor, next) {
                InputStatus::Ready(value) => value,
                InputStatus::Wait(wait) => return InputStatus::Wait(wait),
                InputStatus::Reject(error) => return InputStatus::Reject(error),
            };
            if actual.height != next
                || self.timestamp(next) != Ok(actual.timestamp_us)
                || !actual
                    .origin
                    .checked_sub(state.metadata.origin)
                    .is_some_and(|delta| delta <= 1)
            {
                return InputStatus::Reject(InputError::Conflict);
            }
            let dep = match self.setup.dep().at(&actual) {
                InputStatus::Ready(value) => value,
                InputStatus::Wait(wait) => return InputStatus::Wait(wait),
                InputStatus::Reject(error) => return InputStatus::Reject(error),
            };
            let applied =
                match apply_with_byte_limit(&state, &actual, &dep, &[], config.byte_limit as usize)
                {
                    Ok(value) => value,
                    Err(ExecutionError::Malformed(error)) => {
                        return InputStatus::Reject(InputError::Malformed(error));
                    }
                    Err(ExecutionError::CreditOverflow { .. }) => {
                        return InputStatus::Reject(InputError::Malformed(DomainError::Overflow));
                    }
                };
            if next == height {
                break (actual, applied.state);
            }
            state = applied.state;
            next += 1;
        };
        let Some(sender) = after_dep.accounts.get(&1) else {
            return InputStatus::Reject(InputError::InvalidSource);
        };
        let amount = 1 + (SEED + height) % 3;
        let transaction = Transfer {
            from: 1,
            to: 2,
            nonce: sender.nonce,
            amount,
        }
        .encode_raw();
        InputStatus::Ready(PhysicalBlock {
            parent,
            metadata,
            pre_state_root: state.root().expect("checked parent state"),
            transactions: vec![transaction],
        })
    }
}

pub(crate) struct Reference<'a>(pub &'a Anchor);
impl PublicReferenceView for Reference<'_> {
    fn reference(&self, reference: &BlockRef) -> InputStatus<Anchor> {
        if &self.0.block == reference {
            InputStatus::Ready(self.0.clone())
        } else {
            InputStatus::Reject(InputError::InvalidSource)
        }
    }
}

#[cfg(test)]
pub(crate) mod g4_test_support {
    use super::*;
    use crate::native_config::Resolved;
    use commonware_consensus::{
        simplex::types::{Finalize, Proposal},
        types::{Epoch, Round, View},
    };
    use commonware_utils::iter::NonEmpty;

    pub(crate) fn final_for(
        config: &Resolved,
        block: &PhysicalBlock,
        view: u64,
    ) -> Finalization<NativeScheme, Digest> {
        // Real certificate encoding and four fixture keys. The caller controls
        // arrival order in the component test.
        let proposal = Proposal::new(
            Round::new(Epoch::new(1), View::new(view)),
            View::new(view - 1),
            Digest(block.digest().unwrap().into_bytes()),
        );
        let region = config.m1_region.unwrap();
        let mut signers = (0..4).map(|member| {
            let pid = Pid::new(region * 5 + member).unwrap();
            config.signer(u32::from(member), fixture_key(pid)).unwrap()
        });
        let first = signers.next().unwrap();
        let votes = NonEmpty::new(
            Finalize::sign(&first, proposal.clone()).unwrap(),
            signers.map(|signer| Finalize::sign(&signer, proposal.clone()).unwrap()),
        );
        Finalization::from_owned_finalizes(&first, votes, &Sequential).unwrap()
    }

    pub(crate) fn late_material() -> (PublicInputs, Resolved, ReadyMaterial) {
        let inputs = PublicInputs::fixture().unwrap();
        let plans = inputs.plans().unwrap();
        let genesis = &inputs.genesis.anchor;
        let descriptor = |cause, r, source_region, window, anchor: &Anchor| {
            let PlanOutcome::Ready(plan) = plans.resolve(
                &PlanInput {
                    cause,
                    session: SessionId { beta: 0, r },
                    source_region,
                    window,
                    reference_block: genesis.block.clone(),
                },
                &Reference(genesis),
            ) else {
                panic!("fixture plan is not ready");
            };
            plans.descriptor(&plan, anchor).unwrap()
        };
        let a = descriptor(
            BoundaryCause::Genesis,
            0,
            None,
            Window {
                h_min: 1,
                h_max: 10,
            },
            genesis,
        );
        let first = ReadyMaterial::prepare(
            inputs.clone(),
            &Install {
                descriptor: a.clone(),
                execution: inputs.genesis.clone(),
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
        let h1 = build_at(&first, &[], 1);
        let metadata = RegionalMetadata::new(&inputs.config, &first.l1).unwrap();
        let InputStatus::Ready(expansion) = merge(
            &inputs.genesis,
            std::slice::from_ref(&h1),
            &a.plan.window,
            &metadata,
            first.setup.dep(),
            &inputs.config,
        ) else {
            panic!("fixture h1 did not execute");
        };
        let final_proof = final_for(&Resolved::normal(&plans, &a).unwrap(), &h1, 1)
            .encode()
            .to_vec();
        let anchor = Anchor {
            block: BlockRef {
                block_id: h1.digest().unwrap(),
                height: 1,
                origin: h1.metadata.origin,
            },
            timestamp_us: h1.metadata.timestamp_us,
        };
        let b = descriptor(
            BoundaryCause::Handoff,
            1,
            Some(a.plan.region),
            Window {
                h_min: 11,
                h_max: 20,
            },
            &anchor,
        );
        let config = Resolved::normal(&plans, &b).unwrap();
        let material = ReadyMaterial::prepare_with_history(
            inputs.clone(),
            &Install {
                descriptor: b,
                execution: ExecutionAnchor {
                    anchor,
                    native_hash: expansion.blocks[0].native_hash,
                    state: expansion.blocks[0].state.clone(),
                },
                history: vec![AnchorStep {
                    descriptor: a,
                    chain: vec![h1],
                    final_proof,
                    plan_basis: None,
                }],
                prepared_at_us: 24 * SECOND,
                projected_l1_lag_us: None,
                plan_basis: None,
                resume_cut: None,
                resume_cut_digest: None,
            },
            Pid::new(5).unwrap(),
            true,
        )
        .unwrap();
        (inputs, config, material)
    }

    pub(crate) fn build_at(
        material: &ReadyMaterial,
        chain: &[PhysicalBlock],
        height: u64,
    ) -> PhysicalBlock {
        let parent = chain
            .last()
            .map_or(material.execution.anchor.block.block_id, |block| {
                block.digest().unwrap()
            });
        match material.build(chain, parent, height) {
            InputStatus::Ready(body) => body,
            other => panic!("fixture block {height} is not ready: {other:?}"),
        }
    }

    #[test]
    fn g4_sparse_build_executes_ordered_dep_and_validates_roots() {
        let (inputs, _, mut material) = late_material();
        material.refresh(28 * SECOND).unwrap();
        assert_eq!(material.slot(24_500_000), Some(14));
        let first = build_at(&material, &[], 14);
        let second = build_at(&material, std::slice::from_ref(&first), 17);
        assert_eq!(first.parent, material.execution.anchor.block.block_id);
        assert_eq!(second.parent, first.digest().unwrap());
        let chain = [first, second];
        let metadata = RegionalMetadata::new(&inputs.config, &material.l1).unwrap();
        let InputStatus::Ready(expansion) = merge(
            &material.execution,
            &chain,
            &material.descriptor.plan.window,
            &metadata,
            material.setup.dep(),
            &inputs.config,
        ) else {
            panic!("sparse chain failed independent Merge");
        };
        let mut state = material.execution.state.clone();
        let mut native_parent = material.execution.native_hash;
        for (height, row) in (2..=17).zip(&expansion.blocks) {
            let InputStatus::Ready(actual) = metadata.at(&material.execution.anchor, height) else {
                panic!("fixture metadata missing");
            };
            let dep = vec![
                Attributes {
                    metadata: actual.clone(),
                }
                .encode_raw(),
                Credit {
                    to: 2,
                    amount: height,
                }
                .encode_raw(),
            ];
            let body = chain.iter().find(|body| body.metadata.height == height);
            let ordinary = body.map_or(&[][..], |body| body.transactions.as_slice());
            let pre_root = state.root().unwrap();
            if let Some(body) = body {
                assert_eq!(body.pre_state_root, pre_root);
            }
            let applied = apply_with_byte_limit(
                &state,
                &actual,
                &dep,
                ordinary,
                inputs.config.byte_limit as usize,
            )
            .unwrap();
            let expected = NativeBlock {
                parent: native_parent,
                metadata: actual,
                dep,
                kept: applied.kept,
                post_state_root: applied.state.root().unwrap(),
            };
            assert_eq!(row.virtual_block.pre_state_root, pre_root);
            assert_eq!(row.native_block, expected);
            assert_eq!(row.state, applied.state);
            assert_eq!(row.physical_digest, body.map(|body| body.digest().unwrap()));
            assert_eq!(row.native_hash, expected.digest().unwrap());
            state = applied.state;
            native_parent = row.native_hash;
        }
        assert_eq!(expansion.blocks.len(), 16);
        assert!(matches!(
            material.build(&chain[..1], Hash32::new([7; 32]), 17),
            InputStatus::Reject(InputError::Conflict)
        ));

        let mut wrong = chain.clone();
        wrong[1].pre_state_root = Hash32::new([8; 32]);
        assert!(matches!(material.execution(&wrong), InputStatus::Reject(_)));

        // Alter one pinned deposit input while reusing the first physical
        // subject. Setup refuses the wrong corpus; the subject must also
        // fail execution even in a separately bound corpus.
        let mut other = inputs;
        other.dep.rows[14][0].amount += 1;
        assert!(other.setup().is_err());
        other.config.dep_fixture_hash = other.dep.digest().unwrap();
        material.setup = other.setup().unwrap();
        material.inputs = other;
        assert!(matches!(material.execution(&chain), InputStatus::Reject(_)));
    }
}

#[cfg(test)]
mod force_handoff_test {
    use super::*;
    use crate::m1_smoke::worker::Launch;
    use poc_viewer_gfr::{
        self as gfr, InitInput, ReplayReads, ReplayServices, ReplayStatus, Tail,
        VerificationProfile, VerifierBinding,
    };
    use sim_espresso::{ReaderState, TickUs};
    use std::{fs, path::PathBuf};

    #[test]
    #[ignore = "requires the original worker-5 Install and archived finalized Espresso prefix"]
    fn force_suite_saved_public_handoff() {
        let launch_path = std::env::var_os("FORCE_G1_ORIGINAL_INSTALL").expect("original worker-5 Install");
        let espresso_dir = PathBuf::from(std::env::var_os("FORCE_G1_ORIGINAL_ESPRESSO").expect("archived Espresso prefix"));
        let launch: Launch = serde_json::from_slice(&fs::read(launch_path).unwrap()).unwrap();
        let Launch { inputs, install: worker_b, .. } = launch;
        let setup = inputs.setup().unwrap();
        let finality = NativeFinality(inputs.plans().unwrap());
        let config = &inputs.config;
        // This counterfactual uses the archived actual h1 proof/bytes and an
        // explicitly modeled complete L1 prefix containing no controls.
        let mut l1 = FixtureL1Reader::new(L1_SOURCE.to_vec(), setup.l1().reader()).unwrap();
        inputs.deliver_l1(&setup, &mut l1, 46 * SECOND).unwrap();
        let mut espresso = ReaderState::new(SOURCE.to_vec(), b"g1-saved-handoff-test".to_vec()).unwrap();
        let mut paths = fs::read_dir(espresso_dir).unwrap().map(|entry| entry.unwrap().path()).collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let (source, block) = sim_espresso::decode_finalized(&fs::read(path).unwrap()).unwrap();
            let tick = TickUs(block.finalized_at_us.0);
            espresso.receive_block(&source, block, tick).unwrap();
        }
        let metadata = RegionalMetadata::new(config, &l1).unwrap();
        let parameters = GfrParameters { announcement_us: 10 * SECOND, grace_us: 8 * SECOND, expiry_us: 30 * SECOND };
        let verification = VerificationProfile::Native { protocol_version: 1, verifier_version: 1,
            source_revision: "archived-native-force-handoff".into() };
        let reads = ReplayReads { espresso: &espresso, l1: &l1 };
        let services = ReplayServices { config, plan: &finality.0, metadata: &metadata, dep: setup.dep(),
            finality: Some(VerifierBinding { verifier: &finality, basis: &finality, profile: verification.clone() }) };
        let init = gfr::init(&InitInput::Genesis { config: config.clone(), genesis: inputs.genesis.clone(), parameters,
            expected_verification: verification }, &reads, &services).unwrap().state.unwrap();
        let cutoff = |descriptor: &Descriptor| ReplayPosition {
            key_us: l2_timestamp_us(config, descriptor.plan.window.h_max + 1).unwrap() + parameters.grace_us,
            kind: ReplayKind::SessionEnd,
            index: ReplayIndex::Session(descriptor.plan.session.clone()),
        };
        let Tail::Next(a) = &init.public_state().tail else { panic!("missing A") };
        let after_a = gfr::advance_global(&init, &reads, &services, Some(&cutoff(a)));
        assert_eq!(after_a.status, ReplayStatus::Ready);
        let Tail::Next(b) = &after_a.state.public_state().tail else { panic!("missing B") };
        assert_eq!(b, &worker_b.descriptor);
        assert_eq!(after_a.state.public_state().entries.len(), 1);
        assert_eq!(b.plan.session, SessionId { beta:0, r:1 });
        assert_eq!(b.plan.window, Window { h_min:11, h_max:20 });
        let after_b = gfr::advance_global(&after_a.state, &reads, &services, Some(&cutoff(b)));
        assert_eq!(after_b.status, ReplayStatus::Ready);
        let Tail::Next(c) = &after_b.state.public_state().tail else { panic!("missing C") };
        assert_eq!(c.plan.session, SessionId { beta:0, r:2 });
        assert_eq!(c.plan.window, Window { h_min:21, h_max:30 });
        assert_eq!(c.anchor, b.anchor);
        assert_eq!(c.anchor.block.height, 1);
        assert_eq!(after_b.state.public_state().entries, after_a.state.public_state().entries);
        assert!(after_b.events.iter().any(|event| matches!(&event.body,
            LifecycleBody::SessionClosed { session, .. } if session == &b.plan.session)));
        assert_eq!(worker_b.history.len(), 1);
        ReadyMaterial::prepare_with_history(inputs.clone(), &worker_b, Pid::new(5).unwrap(), true).unwrap();
        let worker_c = Install { descriptor: c.clone(), prepared_at_us: cutoff(b).key_us + 1_000, ..worker_b };
        ReadyMaterial::prepare_with_history(inputs, &worker_c, Pid::new(10).unwrap(), true).unwrap();
        eprintln!("B [11,20] r1 with actual h1; zero-contribution B -> C [21,30] r2 on the same h1, one real AnchorStep");
    }
}
