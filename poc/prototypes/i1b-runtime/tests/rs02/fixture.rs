//! Deterministic native 4-of-5 component fixture with explicit L1/DEP inputs.

use commonware_codec::{Copying, Decode, Encode};
use commonware_consensus::{
    simplex::{
        scheme::bls12381_multisig::Scheme,
        types::{Finalization, Finalize, Proposal},
    },
    types::{Epoch, Round, View},
};
use commonware_cryptography::{
    Signer,
    bls12381::primitives::{group::Private, ops, variant::MinSig},
    certificate::Verifier,
    ed25519::{PrivateKey, PublicKey},
    sha256::Digest,
};
use commonware_parallel::Sequential;
use commonware_utils::iter::NonEmpty;
use poc_authorization::{
    ActivePolicy, HistoricalPlan, POP_NAMESPACE, PlanOutcome, RegionalPolicy,
    StaticScheduleProvider, ValidatedRegistry,
};
use poc_core::{
    execution::apply,
    fixture::{CheckedSetup, DepProvider, check_setup, reg_a_l1_fixture},
    metadata::{MetadataProvider, RegionalMetadata},
};
use poc_publication_bridge::{
    BridgeInputs, BridgeResult, ContextVerifier, StopLedger, StopLedgerBinding,
};
use poc_types::domain::*;
use poc_viewer_gfr::{
    FixtureL1Reader, GfrParameters, VerificationBasis, VerificationProfile, VerifierBinding,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

const SEED: u64 = 42;
pub const SOURCE: &[u8] = b"rs02-native-component/espresso";
const L1_SOURCE: &[u8] = b"rs02-native-component/l1";
pub const PARAMETERS: GfrParameters = GfrParameters {
    announcement_us: 10_000_000,
    grace_us: 3_000_000,
    expiry_us: 12_000_000,
};

type Native = Scheme<PublicKey, MinSig>;

pub struct Fixture {
    plans: StaticScheduleProvider,
    genesis: ExecutionAnchor,
    restored: ExecutionAnchor,
    setup: CheckedSetup,
    l1: FixtureL1Reader,
    results: Vec<BridgeResult>,
    pub profile: VerificationProfile,
    pub stops: StopLedger,
}

struct Reference<'a>(&'a Anchor);

impl PublicReferenceView for Reference<'_> {
    fn reference(&self, reference: &BlockRef) -> InputStatus<Anchor> {
        assert_eq!(reference, &self.0.block);
        InputStatus::Ready(self.0.clone())
    }
}

impl Fixture {
    pub fn new() -> Self {
        let mut voting_keys = Vec::<Private>::new();
        let entries = (0u8..15)
            .map(|member| {
                let mut rng = ChaCha20Rng::seed_from_u64(303_100 + u64::from(member));
                let (private, public) = ops::keypair::<_, MinSig>(&mut rng);
                let pop = ops::sign_proof_of_possession::<MinSig>(&private, POP_NAMESPACE);
                voting_keys.push(private);
                RegistryEntry {
                    pid: Pid::new(member).unwrap(),
                    identity_key: PrivateKey::from_seed(303_000 + u64::from(member))
                        .public_key()
                        .encode()
                        .as_ref()
                        .try_into()
                        .unwrap(),
                    vote_key: public.encode().as_ref().try_into().unwrap(),
                    pop: pop.encode().as_ref().try_into().unwrap(),
                }
            })
            .collect();
        let registry = ValidatedRegistry::load(RegistryRecord { entries }).unwrap();
        let anchor = Anchor {
            block: BlockRef {
                height: 0,
                origin: 3,
                block_id: Hash32::new([0x21; 32]),
            },
            timestamp_us: 10_000_000,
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
            native_hash: Hash32::new([0x42; 32]),
            anchor,
        };
        let mut l1_fixture = reg_a_l1_fixture();
        for height in 31..=45 {
            let parent_hash = l1_fixture.rows.last().unwrap().header.hash;
            let timestamp_s = 2 * height;
            l1_fixture.rows.push(L1FixtureRow {
                header: L1Header {
                    height,
                    hash: Hash32::new([0x40 + height as u8; 32]),
                    parent_hash,
                    timestamp_s,
                },
                finalized_at_us: timestamp_s * 1_000_000 + 1_500_000,
                empty_control_commitment: empty_control_commitment(),
            });
        }
        let dep = DepFixture {
            first_height: 1,
            rows: vec![vec![]; 78],
        };
        let config = PublicConfig {
            chain_id: 31337,
            rule_version: 1,
            verifier_version: 1,
            registry_hash: registry.digest(),
            dep_fixture_hash: dep.digest().unwrap(),
            l1_fixture_hash: l1_fixture.digest().unwrap(),
            genesis: genesis.anchor.clone(),
            genesis_state_root: genesis.state.root().unwrap(),
            genesis_native_hash: genesis.native_hash,
            l2_slot_us: 1_000_000,
            l1_genesis_timestamp_us: 0,
            l1_block_us: 2_000_000,
            t_dep_us: 5_000_000,
            t_drift_us: 15_000_000,
            metadata_window_us: 200_000,
            byte_limit: 65_536,
        };
        let setup = check_setup(&config, &genesis, dep, l1_fixture.clone()).unwrap();
        let mut l1 = FixtureL1Reader::new(L1_SOURCE.to_vec(), setup.l1().reader()).unwrap();
        let mut finalizer = setup.l1().finalizer();
        for row in l1_fixture.rows {
            let tick = row.finalized_at_us;
            let finalized = finalizer.finalize(&row.header, tick).unwrap();
            l1.deliver_header(&finalized, tick).unwrap();
            l1.deliver_empty_control(&finalized, tick).unwrap();
        }
        let plans = StaticScheduleProvider::new(config.clone(), registry).unwrap();
        let input = PlanInput {
            cause: BoundaryCause::Genesis,
            session: SessionId { beta: 0, r: 0 },
            source_region: None,
            window: Window {
                h_min: 1,
                h_max: 10,
            },
            reference_block: genesis.anchor.block.clone(),
        };
        let PlanOutcome::Ready(plan) = plans.resolve(&input, &Reference(&genesis.anchor)) else {
            panic!("native fixture genesis plan");
        };
        let descriptor = plans.descriptor(&plan, &genesis.anchor).unwrap();
        let genesis_signers = signers(&plans, &descriptor, &voting_keys);
        let metadata = RegionalMetadata::new(&config, &l1).unwrap();
        let mut state = genesis.state.clone();
        let mut parent = genesis.anchor.block.block_id;
        let mut chain = Vec::new();
        let mut results = Vec::new();
        for height in 1..=4 {
            let InputStatus::Ready(meta) = metadata.at(&genesis.anchor, height) else {
                panic!("fixture metadata");
            };
            let InputStatus::Ready(dep) = setup.dep().at(&meta) else {
                panic!("fixture DEP");
            };
            let transaction = Transfer {
                from: 1,
                to: 2,
                nonce: state.accounts[&1].nonce,
                amount: 1 + (SEED + height) % 3,
            }
            .encode_raw();
            let block = PhysicalBlock {
                parent,
                metadata: meta,
                pre_state_root: state.root().unwrap(),
                transactions: vec![transaction],
            };
            state = apply(&state, &block.metadata, &dep, &block.transactions)
                .unwrap()
                .state;
            parent = block.digest().unwrap();
            let proof = final_proof(&genesis_signers, parent, height);
            chain.push(block.clone());
            results.push(
                BridgeResult::new(RegionalResult {
                    descriptor: descriptor.clone(),
                    block,
                    chain: chain.clone(),
                    final_proof: proof,
                    anchor_evidence: AnchorEvidence {
                        source: AnchorEvidenceSource::Genesis(config.reference().unwrap()),
                        source_objects: vec![genesis.encode_checked().unwrap()],
                    },
                })
                .unwrap(),
            );
        }
        // The component fixture supplies the already verified execution anchor.
        // Actual CursorSet/cut verification remains in the integrated driver.
        let anchor = Anchor {
            block: BlockRef {
                height: 68,
                origin: 32,
                block_id: Hash32::new([0x68; 32]),
            },
            timestamp_us: 78_000_000,
        };
        let first = &chain[0];
        let InputStatus::Ready(dep) = setup.dep().at(&first.metadata) else {
            panic!("h1 fixture DEP");
        };
        let mut restored_state = apply(&genesis.state, &first.metadata, &dep, &first.transactions)
            .unwrap()
            .state;
        restored_state.metadata = anchor.metadata();
        let restored = ExecutionAnchor {
            anchor,
            state: restored_state,
            native_hash: Hash32::new([0x69; 32]),
        };
        let position = L1Position {
            block: 32,
            tx: 0,
            log: 1,
        };
        let InputStatus::Ready(header) = l1.header(32) else {
            panic!("fixture b32");
        };
        let historical = HistoricalPlan {
            active: ActivePolicy {
                policy: RegionalPolicy::from_parts([4, 0, 1, 2], 32).unwrap(),
                force: position,
                control_seq: 1,
                floor: 32,
            },
            height: 32,
            block_hash: header.hash,
        };
        let input = PlanInput {
            cause: BoundaryCause::Resume,
            session: SessionId { beta: 1, r: 0 },
            source_region: None,
            window: Window {
                h_min: 69,
                h_max: 78,
            },
            reference_block: restored.anchor.block.clone(),
        };
        let PlanOutcome::Ready(plan) =
            plans.resolve_historical(&input, &Reference(&restored.anchor), &historical)
        else {
            panic!("fixture recovered R2 plan");
        };
        assert_eq!(plan.region.get(), 2);
        let descriptor = plans.descriptor(&plan, &restored.anchor).unwrap();
        let InputStatus::Ready(meta) = metadata.at(&restored.anchor, 69) else {
            panic!("fixture h69 metadata");
        };
        assert_eq!(meta.origin, 33);
        let nonce = restored.state.accounts[&1].nonce;
        let block = PhysicalBlock {
            parent: restored.anchor.block.block_id,
            metadata: meta,
            pre_state_root: restored.state.root().unwrap(),
            transactions: vec![
                Transfer {
                    from: 1,
                    to: 2,
                    nonce,
                    amount: 2,
                }
                .encode_raw(),
            ],
        };
        let resumed_signers = signers(&plans, &descriptor, &voting_keys);
        let proof = final_proof(&resumed_signers, block.digest().unwrap(), 1);
        results.push(
            BridgeResult::new(RegionalResult {
                descriptor,
                chain: vec![block.clone()],
                block,
                final_proof: proof,
                anchor_evidence: AnchorEvidence {
                    source: AnchorEvidenceSource::Resume(position),
                    source_objects: vec![restored.encode_checked().unwrap()],
                },
            })
            .unwrap(),
        );
        let profile = VerificationProfile::Native {
            protocol_version: 1,
            verifier_version: 1,
            source_revision: "commonware-2026.10.0".into(),
        };
        let stops = StopLedger::new(StopLedgerBinding {
            config,
            expected: profile.clone(),
            parameters: PARAMETERS,
            espresso_source: SOURCE.to_vec(),
            l1_source: L1_SOURCE.to_vec(),
            publisher_reader: super::upstream::Upstream::publisher_reader_id().to_vec(),
            owner_reference: b"rs02-fixture".to_vec(),
        })
        .unwrap();
        Self {
            plans,
            genesis,
            restored,
            setup,
            l1,
            results,
            profile,
            stops,
        }
    }

    pub fn result(&self, height: usize) -> &BridgeResult {
        self.results
            .iter()
            .find(|result| result.result().block.metadata.height == height as u64)
            .expect("fixture result height")
    }

    pub fn public_config(&self) -> &PublicConfig {
        self.plans.config()
    }

    pub fn inputs(&self) -> BridgeInputs<'_> {
        BridgeInputs {
            finality: Some(VerifierBinding {
                verifier: self,
                basis: self,
                profile: self.profile.clone(),
            }),
            context: self,
            l1: &self.l1,
            dep: self.setup.dep(),
        }
    }
}

impl ContextVerifier for Fixture {
    fn verify_context(
        &self,
        config: &PublicConfig,
        result: &RegionalResult,
    ) -> InputStatus<ExecutionAnchor> {
        if config == self.public_config() {
            for anchor in [&self.genesis, &self.restored] {
                if result.descriptor.anchor == anchor.anchor
                    && result.anchor_evidence.source_objects == [anchor.encode_checked().unwrap()]
                {
                    return InputStatus::Ready(anchor.clone());
                }
            }
        }
        InputStatus::Reject(InputError::Conflict)
    }
}

impl VerificationBasis for Fixture {
    fn require(&self, descriptor: &Descriptor, block: &PhysicalBlock) -> InputStatus<()> {
        if self.plans.validate_descriptor(descriptor).is_ok() && block.validate().is_ok() {
            InputStatus::Ready(())
        } else {
            InputStatus::Reject(InputError::Conflict)
        }
    }
}

impl FinalVerifier for Fixture {
    fn check(&self, descriptor: &Descriptor, block: &PhysicalBlock, proof: &[u8]) -> bool {
        let region = descriptor.plan.region;
        let namespace = namespace(descriptor);
        let verifier = Native::verifier(
            &namespace,
            self.plans.registry().participants(region).clone(),
        );
        let Ok(finalized) = Finalization::<Native, Digest>::decode_cfg(
            Copying(proof),
            &verifier.certificate_codec_config(),
        ) else {
            return false;
        };
        finalized.encode().as_ref() == proof
            && block.digest().unwrap().as_bytes() == &finalized.proposal.payload.0
            && finalized.proposal.round.epoch().get() == 1
            && finalized.verify(
                &mut ChaCha20Rng::from_seed(namespace),
                &verifier,
                &Sequential,
            )
    }
}

fn signers(
    plans: &StaticScheduleProvider,
    descriptor: &Descriptor,
    keys: &[Private],
) -> Vec<Native> {
    let region = descriptor.plan.region;
    let namespace = namespace(descriptor);
    let participants = plans.registry().participants(region);
    let offset = usize::from(region.get()) * 5;
    keys[offset..offset + 4]
        .iter()
        .map(|key| Native::signer(&namespace, participants.clone(), key.clone()).unwrap())
        .collect()
}

fn final_proof(signers: &[Native], digest: Hash32, view: u64) -> Vec<u8> {
    let proposal = Proposal::new(
        Round::new(Epoch::new(1), View::new(view)),
        View::new(view - 1),
        Digest(*digest.as_bytes()),
    );
    let votes = NonEmpty::new(
        Finalize::sign(&signers[0], proposal.clone()).unwrap(),
        signers[1..]
            .iter()
            .map(|signer| Finalize::sign(signer, proposal.clone()).unwrap()),
    );
    Finalization::from_owned_finalizes(&signers[0], votes, &Sequential)
        .unwrap()
        .encode()
        .to_vec()
}

fn namespace(descriptor: &Descriptor) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in [
        b"PoC/RegionalBFT/Simplex/v1".as_slice(),
        descriptor.plan.config_ref.as_bytes(),
        descriptor.cid.as_bytes(),
        &1u64.to_be_bytes(),
        &1u16.to_be_bytes(),
        &1u16.to_be_bytes(),
    ] {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

pub fn body(result: &BridgeResult) -> Vec<u8> {
    result.result().block.encode_checked().unwrap()
}

pub fn sha(data: &[u8]) -> String {
    poc_types::hex(&Sha256::digest(data))
}
