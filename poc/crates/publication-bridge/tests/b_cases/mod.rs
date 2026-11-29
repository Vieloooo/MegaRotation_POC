use super::*;
use poc_publication_bridge::*;
use poc_viewer_gfr::{
    FixtureL1Reader, InitInput, PlanError, PlanOutcome, PlanProvider, ReplayReads, ReplayServices,
    ReplayState, ReplayStatus, advance_global, init,
};
use sim_transport::Id;

mod transport;

const L1_SOURCE: &[u8] = b"h3-b/l1";
const B_PARAMETERS: GfrParameters = GfrParameters {
    expiry_us: 60_000_000,
    ..PARAMETERS
};
const RUN: Id = [1; 32];
const CONFIG: Id = [2; 32];
const RECEIPT: &[u8] = b"synthetic committed fixture";

struct SyntheticReceipt(Hash32);

impl DurableCommitPort for SyntheticReceipt {
    fn verify_commit(&self, candidate_hash: Hash32, receipt: &[u8]) -> Result<(), BridgeError> {
        if candidate_hash == self.0 && receipt == RECEIPT {
            Ok(())
        } else {
            Err(BridgeError::SourceMismatch)
        }
    }
}

struct OnePlan(Descriptor);

impl PlanProvider for OnePlan {
    fn resolve(&self, input: &PlanInput, _: &dyn PublicReferenceView) -> PlanOutcome {
        if *input == self.0.plan.input() {
            PlanOutcome::Ready(self.0.plan.clone())
        } else {
            PlanOutcome::None
        }
    }
    fn descriptor(&self, _: &PlanRecord, _: &Anchor) -> Result<Descriptor, PlanError> {
        Ok(self.0.clone())
    }
}

fn session_end(
    setup: &CheckedSetup,
    descriptor: &Descriptor,
    raw_parameters: GfrParameters,
) -> ReplayState {
    let mut l1 = FixtureL1Reader::new(L1_SOURCE.to_vec(), setup.l1().reader()).unwrap();
    let mut finalize = setup.l1().finalizer();
    for row in reg_a_l1_fixture().rows {
        let finalized = finalize.finalize(&row.header, row.finalized_at_us).unwrap();
        l1.deliver_header(&finalized, row.finalized_at_us).unwrap();
        l1.deliver_empty_control(&finalized, row.finalized_at_us)
            .unwrap();
    }
    let reader = watermark_reader(21_000_009);
    let reads = ReplayReads {
        espresso: &reader,
        l1: &l1,
    };
    let metadata = RegionalMetadata::new(setup.config(), &l1).unwrap();
    let plan = OnePlan(descriptor.clone());
    let services = ReplayServices {
        config: setup.config(),
        plan: &plan,
        metadata: &metadata,
        dep: setup.dep(),
        finality: None,
    };
    let initial = init(
        &InitInput::Genesis {
            config: setup.config().clone(),
            genesis: setup.genesis().clone(),
            parameters: raw_parameters,
            expected_verification: synthetic_profile(),
        },
        &reads,
        &services,
    )
    .unwrap()
    .state
    .unwrap();
    let position = ReplayPosition {
        key_us: 21_000_009,
        kind: ReplayKind::SessionEnd,
        index: ReplayIndex::Session(descriptor.plan.session.clone()),
    };
    let result = advance_global(&initial, &reads, &services, Some(&position));
    assert_eq!(result.status, ReplayStatus::Ready);
    assert_eq!(result.state.public_state().pc, Some(position));
    result.state
}

fn watermark_reader(theta: u64) -> ReaderState {
    let mut log =
        SimEspresso::new(SOURCE.to_vec(), TimestampPolicy::Fixed { theta_us: theta }).unwrap();
    log.propose(TickUs(0), false, vec![]).unwrap();
    let block = log.finalize(0, TickUs(0)).unwrap().clone();
    let mut reader = ReaderState::new(SOURCE.to_vec(), READER.to_vec()).unwrap();
    reader.receive_block(SOURCE, block, TickUs(0)).unwrap();
    reader
}

fn binding(setup: &CheckedSetup) -> StopLedgerBinding {
    StopLedgerBinding {
        config: setup.config().clone(),
        expected: synthetic_profile(),
        parameters: B_PARAMETERS,
        espresso_source: SOURCE.to_vec(),
        l1_source: L1_SOURCE.to_vec(),
        publisher_reader: READER.to_vec(),
        owner_reference: b"synthetic owner".to_vec(),
    }
}

#[test]
fn committed_session_close_and_receipt_bound_restore() {
    let (setup, _, result) = fixture();
    let replay = session_end(&setup, &result.descriptor, B_PARAMETERS);
    let record = RecordDelivery::from_replay(&replay, 0).unwrap();
    assert_eq!(record.event_ids().len(), 1);
    let other_parameters = GfrParameters {
        announcement_us: B_PARAMETERS.announcement_us + 1,
        ..B_PARAMETERS
    };
    let reconfigured = session_end(&setup, &result.descriptor, other_parameters);
    let other = RecordDelivery::from_replay(&reconfigured, 0).unwrap();
    assert_eq!(record.id(), other.id());
    assert_ne!(record.parameters(), other.parameters());
    let bridge_result = BridgeResult::new(result.clone()).unwrap();
    let mut ledger = StopLedger::new(binding(&setup)).unwrap();
    let plan = ledger.plan_record(&record).unwrap();
    let owner = SyntheticReceipt(plan.candidate_hash());
    let snapshot = plan.candidate_bytes().to_vec();
    let stale = ledger.plan_record(&record).unwrap();
    assert!(ledger.permit_dispatch(&bridge_result).unwrap());
    assert!(
        ledger
            .confirm(stale, b"fabricated receipt", &owner)
            .is_err()
    );
    ledger.confirm(plan, RECEIPT, &owner).unwrap();
    assert!(!ledger.permit_dispatch(&bridge_result).unwrap());
    assert!(ledger.plan_record(&other).is_err());
    assert_eq!(
        ledger.plan_record(&record).unwrap().candidate_bytes(),
        snapshot
    );
    let restored = StopLedger::restore(binding(&setup), &snapshot, RECEIPT, &owner).unwrap();
    assert_eq!(
        restored.public_stop(&bridge_result).unwrap(),
        ledger.public_stop(&bridge_result).unwrap()
    );
    assert!(
        StopLedger::restore(
            StopLedgerBinding {
                parameters: other_parameters,
                ..binding(&setup)
            },
            &snapshot,
            RECEIPT,
            &owner
        )
        .is_err()
    );
    let mut forged = snapshot;
    *forged.last_mut().unwrap() ^= 1;
    assert!(StopLedger::restore(binding(&setup), &forged, RECEIPT, &owner).is_err());
    let mut forged = result;
    forged.descriptor.plan.session.r += 1;
    let forged = BridgeResult::new(forged).unwrap();
    assert_eq!(forged.key(), bridge_result.key());
    assert!(ledger.public_stop(&forged).is_err());
}

#[test]
fn verified_watermark_and_one_in_flight_attempt_across_two_finalized_blocks() {
    let (setup, l1, result) = fixture();
    let context = SyntheticContext(setup.genesis().clone());
    let finality = SyntheticFinality {
        expected: &result,
        calls: Cell::new(0),
    };
    let basis = Basis(InputStatus::Ready(()));
    let inputs = BridgeInputs {
        finality: Some(VerifierBinding {
            verifier: &finality,
            basis: &basis,
            profile: synthetic_profile(),
        }),
        context: &context,
        l1: &l1,
        dep: setup.dep(),
    };
    let store_path = std::env::var_os("H3_B_TEST_ARTIFACT_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join(format!("h3-b-test-publisher-{}", std::process::id()));
    let bridge = BridgeResult::new(result.clone()).unwrap();
    let key = bridge.key();
    let mut publisher = Publisher::create(
        &store_path,
        StoreBinding {
            namespace: b"h3-b/publisher".to_vec(),
            configuration: setup.config().reference().unwrap().encode(),
            source_id: SOURCE.to_vec(),
            reader_id: READER.to_vec(),
        },
        NativePublicationVerifier::new(
            setup.config().clone(),
            synthetic_profile(),
            B_PARAMETERS,
            SOURCE.to_vec(),
        )
        .unwrap(),
        BridgeStateCodec,
    )
    .unwrap();
    publisher.offer(bridge.clone(), &inputs).unwrap();
    let mut ledger = StopLedger::new(binding(&setup)).unwrap();
    assert!(ledger.permit_dispatch(&bridge).unwrap());
    let attempt = publisher.prepare_attempt(&key, TickUs(1)).unwrap();
    let mut custody = AttemptCustody::new(CustodyBinding {
        run: RUN,
        config: CONFIG,
        source_id: SOURCE.to_vec(),
        owner_reference: b"synthetic owner".to_vec(),
    })
    .unwrap();
    let plan = custody
        .plan_admit(attempt.clone(), &KnownSubmission(attempt.clone()))
        .unwrap();
    let owner = SyntheticReceipt(plan.candidate_hash());
    custody.confirm(plan, RECEIPT, &owner).unwrap();
    let early = watermark_reader(21_000_008);
    let on_time = watermark_reader(21_000_009);
    assert!(
        ledger
            .plan_watermark(&publisher, &key, &early.require_prefix_through(0).unwrap())
            .unwrap()
            .is_none()
    );
    let plan = ledger
        .plan_watermark(
            &publisher,
            &key,
            &on_time.require_prefix_through(0).unwrap(),
        )
        .unwrap()
        .unwrap();
    let owner = SyntheticReceipt(plan.candidate_hash());
    assert!(ledger.permit_dispatch(&bridge).unwrap());
    ledger.confirm(plan, RECEIPT, &owner).unwrap();
    assert!(!ledger.permit_dispatch(&bridge).unwrap());
    assert_eq!(
        ledger.deadline_watermark(&bridge).unwrap(),
        Some((0, PublicTimeUs(21_000_009), PublicTimeUs(21_000_009)))
    );
    let other = StopLedger::new(StopLedgerBinding {
        parameters: GfrParameters {
            grace_us: 10,
            ..B_PARAMETERS
        },
        ..binding(&setup)
    })
    .unwrap();
    assert!(
        other
            .plan_watermark(
                &publisher,
                &key,
                &on_time.require_prefix_through(0).unwrap()
            )
            .is_err()
    );

    // The already admitted attempt continues through source finalization, while
    // its retained identity and full payload do not change.
    assert_eq!(
        custody
            .plan_admit(attempt.clone(), &KnownSubmission(attempt.clone()))
            .unwrap()
            .operation(),
        &CustodyOperation::AlreadyCommitted
    );
    let mut log = SimEspresso::new(
        SOURCE.to_vec(),
        TimestampPolicy::Fixed {
            theta_us: 21_000_009,
        },
    )
    .unwrap();
    let mut reader = ReaderState::new(SOURCE.to_vec(), READER.to_vec()).unwrap();
    log.propose(TickUs(0), false, vec![]).unwrap();
    reader
        .receive_block(
            SOURCE,
            log.finalize(0, TickUs(0)).unwrap().clone(),
            TickUs(0),
        )
        .unwrap();
    for (q, ordinal) in [(1, 1), (2, 0)] {
        let id = Hash32::new([q as u8; 32]);
        let selected = [ScheduledMessage {
            stable_id: attempt.stable_id.clone(),
            ordinal,
            repeat: false,
        }];
        let plan = custody.plan_propose(id, q, &selected).unwrap();
        let CustodyOperation::Propose { messages, .. } = plan.operation() else {
            panic!("first proposal plan")
        };
        let tick = TickUs(q);
        log.propose(tick, false, messages.clone()).unwrap();
        let owner = SyntheticReceipt(plan.candidate_hash());
        custody.confirm(plan, RECEIPT, &owner).unwrap();
        assert_eq!(
            custody.plan_propose(id, q, &selected).unwrap().operation(),
            &CustodyOperation::AlreadyCommitted
        );
        let block = log.finalize(q, tick).unwrap().clone();
        let plan = custody.plan_finalize(&block).unwrap();
        let owner = SyntheticReceipt(plan.candidate_hash());
        custody.confirm(plan, RECEIPT, &owner).unwrap();
        reader.receive_block(SOURCE, block, tick).unwrap();
    }
    let before = reader.require_prefix_through(1).unwrap();
    assert_eq!(
        publisher.confirm_recorded(&key, &before, &inputs).unwrap(),
        ConfirmOutcome::NotYetPublic
    );
    let after = reader.require_prefix_through(2).unwrap();
    let ConfirmOutcome::Recorded { receipt, .. } =
        publisher.confirm_recorded(&key, &after, &inputs).unwrap()
    else {
        panic!("complete public record")
    };
    assert_eq!(receipt.publication_position.q, 1);
    assert_eq!(receipt.complete_through_q, 2);
    if std::env::var_os("H3_B_TEST_ARTIFACT_DIR").is_none() {
        drop(publisher);
        std::fs::remove_dir_all(store_path).unwrap();
    }
}

struct KnownSubmission(poc_publisher::Submission<ResultKey>);
impl SubmissionVerifier for KnownSubmission {
    fn verify_submission(
        &self,
        source: &[u8],
        submission: &poc_publisher::Submission<ResultKey>,
    ) -> Result<(), BridgeError> {
        if source == SOURCE && *submission == self.0 {
            Ok(())
        } else {
            Err(BridgeError::SourceMismatch)
        }
    }
}


#[test]
fn final_capacity_gfr_high_prefix_and_stop_restore() {
    use sim_espresso::LogCapacity;
    use std::io::Write as _;
    let (setup, _, result) = fixture();
    let mut l1 = FixtureL1Reader::new(L1_SOURCE.to_vec(), setup.l1().reader()).unwrap();
    let mut finalizer = setup.l1().finalizer();
    let header = &reg_a_l1_fixture().rows[0];
    let genesis = finalizer
        .finalize(&header.header, header.finalized_at_us)
        .unwrap();
    l1.deliver_header(&genesis, header.finalized_at_us).unwrap();
    l1.deliver_empty_control(&genesis, header.finalized_at_us)
        .unwrap();
    let metadata = RegionalMetadata::new(setup.config(), &l1).unwrap();
    let plan = OnePlan(result.descriptor);
    let services = ReplayServices {
        config: setup.config(),
        plan: &plan,
        metadata: &metadata,
        dep: setup.dep(),
        finality: None,
    };
    let capacity = LogCapacity::LONG;
    let mut log = SimEspresso::with_capacity(
        SOURCE.to_vec(),
        TimestampPolicy::Fixed { theta_us: 0 },
        capacity,
    )
    .unwrap();
    let mut reader =
        ReaderState::with_capacity(SOURCE.to_vec(), READER.to_vec(), capacity).unwrap();
    let mut missing = None;
    for q in 0..=8_193 {
        log.propose(TickUs(q), false, vec![]).unwrap();
        let row = log.finalize(q, TickUs(q)).unwrap().clone();
        if q == 4_095 {
            missing = Some(row);
        } else {
            reader.receive_block(SOURCE, row, TickUs(q)).unwrap();
        }
    }
    let bound = |q| ReplayPosition {
        key_us: 0,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(q),
    };
    let input = InitInput::Genesis {
        config: setup.config().clone(),
        genesis: setup.genesis().clone(),
        parameters: B_PARAMETERS,
        expected_verification: synthetic_profile(),
    };
    let reads = ReplayReads {
        espresso: &reader,
        l1: &l1,
    };
    let initial = init(&input, &reads, &services).unwrap().state.unwrap();
    let wait = advance_global(&initial, &reads, &services, Some(&bound(4_096)));
    assert!(matches!(wait.status, ReplayStatus::Wait { .. }));
    assert_eq!(wait.state.public_state().pc, Some(bound(4_094)));
    reader
        .receive_block(SOURCE, missing.unwrap(), TickUs(9_000))
        .unwrap();
    let reads = ReplayReads {
        espresso: &reader,
        l1: &l1,
    };
    let replayed = advance_global(&wait.state, &reads, &services, Some(&bound(4_096)));
    assert_eq!(replayed.status, ReplayStatus::Ready);
    assert_eq!(replayed.state.public_state().pc, Some(bound(4_096)));
    assert_eq!(replayed.state.checkpoint().cuts.espresso.len(), 4_097);
    let restored = init(
        &InitInput::Checkpoint(replayed.state.checkpoint()),
        &reads,
        &services,
    )
    .unwrap()
    .state
    .unwrap();
    assert_eq!(restored, replayed.state);
    let continued = advance_global(&restored, &reads, &services, Some(&bound(8_193)));
    assert_eq!(continued.status, ReplayStatus::Ready);
    assert_eq!(continued.state.public_state().records.len(), 8_194);
    assert_eq!(continued.state.public_state().pc, Some(bound(8_193)));

    let mut short = StopLedger::new(binding(&setup)).unwrap();
    let mut long = StopLedger::with_capacity(binding(&setup), capacity).unwrap();
    for index in 0..4_096 {
        let record = RecordDelivery::from_replay(&restored, index).unwrap();
        let plan = long.plan_record(&record).unwrap();
        let prior = short.plan_record(&record).unwrap();
        assert_eq!(prior.candidate_hash(), plan.candidate_hash());
        let hash = prior.candidate_hash();
        short
            .confirm(prior, RECEIPT, &SyntheticReceipt(hash))
            .unwrap();
        let hash = plan.candidate_hash();
        long.confirm(plan, RECEIPT, &SyntheticReceipt(hash))
            .unwrap();
    }
    let record = RecordDelivery::from_replay(&restored, 4_096).unwrap();
    assert!(matches!(
        short.plan_record(&record),
        Err(BridgeError::Capacity)
    ));
    let plan = long.plan_record(&record).unwrap();
    struct FileOwner {
        path: std::path::PathBuf,
        snapshot: Vec<u8>,
    }
    impl DurableCommitPort for FileOwner {
        fn verify_commit(&self, hash: Hash32, receipt: &[u8]) -> Result<(), BridgeError> {
            let bytes = std::fs::read(&self.path).map_err(|_| BridgeError::SourceMismatch)?;
            if receipt != self.path.as_os_str().as_encoded_bytes()
                || bytes.get(..32) != Some(hash.as_bytes().as_slice())
                || bytes.get(32..) != Some(self.snapshot.as_slice())
            {
                return Err(BridgeError::SourceMismatch);
            }
            Ok(())
        }
    }
    let snapshot = plan.candidate_bytes().to_vec();
    let path = std::env::temp_dir().join(format!("long-stop-receipt-{}", std::process::id()));
    let owner = FileOwner {
        path: path.clone(),
        snapshot: snapshot.clone(),
    };
    let mut file = std::fs::File::options()
        .create_new(true)
        .write(true)
        .open(&path)
        .unwrap();
    file.write_all(plan.candidate_hash().as_bytes()).unwrap();
    file.write_all(&snapshot).unwrap();
    file.sync_all().unwrap();
    drop(file);
    let receipt = path.as_os_str().as_encoded_bytes();
    assert!(
        StopLedger::restore_with_capacity(binding(&setup), &snapshot, b"other", &owner, capacity)
            .is_err()
    );
    long.confirm(plan, receipt, &owner).unwrap();
    assert!(matches!(
        StopLedger::restore(binding(&setup), &snapshot, receipt, &owner),
        Err(BridgeError::Capacity)
    ));
    let original = std::fs::read(&path).unwrap();
    let replace_durable = |bytes: &[u8]| {
        let mut file = std::fs::File::options()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        file.sync_all().unwrap();
    };
    let mut tampered = original.clone();
    tampered[32] ^= 1;
    replace_durable(&tampered);
    assert!(matches!(
        StopLedger::restore_with_capacity(binding(&setup), &snapshot, receipt, &owner, capacity),
        Err(BridgeError::SourceMismatch)
    ));
    replace_durable(&original);
    let recovered =
        StopLedger::restore_with_capacity(binding(&setup), &snapshot, receipt, &owner, capacity)
            .unwrap();
    assert_eq!(
        recovered.plan_record(&record).unwrap().candidate_bytes(),
        snapshot
    );
    let next = RecordDelivery::from_replay(&continued.state, 4_097).unwrap();
    assert_eq!(
        recovered.plan_record(&next).unwrap().candidate_hash(),
        long.plan_record(&next).unwrap().candidate_hash()
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn final_capacity_custody_retains_all_attempts_beyond_old_bytes() {
    use sim_espresso::LogCapacity;
    let (_, _, mut result) = fixture();
    result.final_proof = vec![7; 32_000];
    let result = BridgeResult::new(result).unwrap();
    // Structural custody fixture. The known-submission port attests these exact
    // bytes here; production cryptographic verification is covered separately.
    let payload: std::sync::Arc<[sim_espresso::LogMessage]> =
        publication_messages(&result, SOURCE).unwrap().into();
    let binding = CustodyBinding {
        run: RUN,
        config: CONFIG,
        source_id: SOURCE.to_vec(),
        owner_reference: b"capacity fixture".to_vec(),
    };
    let mut standard = AttemptCustody::new(binding.clone()).unwrap();
    let mut long = AttemptCustody::with_capacity(binding, LogCapacity::LONG).unwrap();
    let mut old_full = false;
    let mut log = SimEspresso::new(
        SOURCE.to_vec(),
        TimestampPolicy::Offset {
            offset_us: 0,
            quantum_us: 1,
        },
    )
    .unwrap();
    for q in 0..36u64 {
        let id = poc_publisher::AttemptId {
            namespace: b"fixture-publisher".to_vec(),
            task_number: 1,
            attempt_number: q + 1,
        };
        let submission = poc_publisher::Submission {
            key: result.key(),
            stable_id: id.clone(),
            exact_payload: payload.clone(),
            created_tick: TickUs(q),
        };
        let known = KnownSubmission(submission.clone());
        let selection = (0..payload.len())
            .map(|ordinal| ScheduledMessage {
                stable_id: id.clone(),
                ordinal: ordinal as u32,
                repeat: false,
            })
            .collect::<Vec<_>>();
        let intent = Hash32::new([q as u8; 32]);
        assert_eq!(log.propose(TickUs(q), true, payload.to_vec()).unwrap().q, q);
        let finalized = log.finalize(q, TickUs(q)).unwrap().clone();
        let admit = long.plan_admit(submission.clone(), &known).unwrap();
        let admitted = admit.candidate_hash();
        long.confirm(admit, RECEIPT, &SyntheticReceipt(admitted))
            .unwrap();
        let proposal = long.plan_propose(intent, q, &selection).unwrap();
        let proposed = proposal.candidate_hash();
        long.confirm(proposal, RECEIPT, &SyntheticReceipt(proposed))
            .unwrap();
        let finalization = long.plan_finalize(&finalized).unwrap();
        let finalized_hash = finalization.candidate_hash();
        if !old_full {
            let committed = (|| -> Result<(), BridgeError> {
                let admit = standard.plan_admit(submission, &known)?;
                assert_eq!(admitted, admit.candidate_hash());
                standard.confirm(admit, RECEIPT, &SyntheticReceipt(admitted))?;
                let proposal = standard.plan_propose(intent, q, &selection)?;
                assert_eq!(proposed, proposal.candidate_hash());
                standard.confirm(proposal, RECEIPT, &SyntheticReceipt(proposed))?;
                let finalize = standard.plan_finalize(&finalized)?;
                assert_eq!(finalized_hash, finalize.candidate_hash());
                standard.confirm(finalize, RECEIPT, &SyntheticReceipt(finalized_hash))
            })();
            match committed {
                Ok(()) => {}
                Err(BridgeError::Capacity) => old_full = true,
                Err(error) => panic!("unexpected custody rejection: {error:?}"),
            }
        }
        if q == 35 {
            assert!(finalization.candidate_bytes().len() > 1024 * 1024);
        }
        long.confirm(finalization, RECEIPT, &SyntheticReceipt(finalized_hash))
            .unwrap();
        assert!(matches!(
            long.plan_finalize(&finalized).unwrap().operation(),
            CustodyOperation::AlreadyCommitted
        ));
    }
    assert!(old_full);
}
