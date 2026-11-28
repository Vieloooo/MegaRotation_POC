#![allow(dead_code)]

use poc_native_runtime::m1_smoke::force_suite::types;

#[path = "../src/m1_smoke/force_suite/governance.rs"]
mod governance;
#[path = "../src/m1_smoke/force_suite/policy.rs"]
mod policy;
#[path = "../src/m1_smoke/force_suite/probe.rs"]
mod probe;
#[path = "../src/m1_smoke/force_suite/request.rs"]
mod request;

use commonware_codec::Encode;
use commonware_cryptography::{Signer, ed25519::PrivateKey};
use governance::{
    ActionRefs, AuthorityCodec, Config, Delivery, Duty, Effect, Event, Input, Observed,
    ProbeReport, State,
};
use poc_types::domain::{
    Anchor, BlockRef, Cid, Hash32, L1BlockRef, L1Position, Pid, PublicConfig, RegionId,
    RegistryEntry, RegistryRecord, ReplayIndex, ReplayKind, ReplayPosition,
};
use probe::{Reachability, ReplyResult};
use request::{Inclusion, Payload, PreparedTx, Signature, Stage};
use sha2::{Digest, Sha256};
use types::{
    ClockSample, DeliveredEvent, EspressoTip, EventPoint, FileRef, L1Tip, ProbeReply,
    SignerObservation, Snapshot, SnapshotComponents, SnapshotScope, SubmissionBudget, TraceOutcome,
};

const RUN: Hash32 = Hash32::new([42; 32]);
const PROFILE: Hash32 = Hash32::new([17; 32]);
const HEAD: Hash32 = Hash32::new([1; 32]);
const CID: Cid = Cid::new(Hash32::new([11; 32]));
const SECOND: u64 = 1_000_000;

fn reference(path: &str, bytes: &[u8]) -> FileRef {
    FileRef {
        path: path.into(),
        sha256: poc_types::hex(&Sha256::digest(bytes)),
    }
}

fn envelope(seq: u64, tick: u64, signer: Option<u8>, raw: FileRef) -> DeliveredEvent {
    DeliveredEvent {
        seq,
        run_id: poc_types::hex(RUN.as_bytes()),
        event_id: seq,
        source: "fixture".into(),
        source_seq: seq,
        produced_us: tick,
        delivered_us: tick,
        recipient: signer.map_or_else(|| "committee".into(), |id| format!("signer{id}")),
        kind: "fixture".into(),
        raw_ref: raw,
        outcome: TraceOutcome::Committed,
    }
}

fn config() -> PublicConfig {
    PublicConfig {
        chain_id: 31337,
        rule_version: 1,
        verifier_version: 1,
        registry_hash: HEAD,
        dep_fixture_hash: HEAD,
        l1_fixture_hash: HEAD,
        genesis_state_root: HEAD,
        genesis_native_hash: HEAD,
        genesis: Anchor {
            block: BlockRef {
                height: 0,
                origin: 0,
                block_id: HEAD,
            },
            timestamp_us: 10 * SECOND,
        },
        l2_slot_us: SECOND,
        l1_genesis_timestamp_us: 0,
        l1_block_us: 2 * SECOND,
        t_dep_us: 5 * SECOND,
        t_drift_us: 15 * SECOND,
        metadata_window_us: 1_000,
        byte_limit: 1024,
    }
}

fn params(public: &PublicConfig) -> Config<'_> {
    Config {
        public,
        expiry_us: 30 * SECOND,
        grace_us: 8 * SECOND,
    }
}

// The reducer's cryptographic boundary is exercised separately with real M3
// EIP-712 signatures in test_governance_port.py. These are deterministic fixtures.
struct FixtureAuthority;

impl AuthorityCodec for FixtureAuthority {
    fn digest(&self, payload: Payload) -> Result<Hash32, &'static str> {
        Ok(Hash32::new(
            Sha256::digest(serde_json::to_vec(&payload).unwrap()).into(),
        ))
    }
    fn sign(&self, signer: u8, payload: Payload) -> Result<Signature, &'static str> {
        Ok(Signature {
            signer,
            address: [signer + 1; 20],
            digest: self.digest(payload)?,
            bytes: vec![signer + 1; 65],
        })
    }
    fn verify_signature(&self, payload: Payload, proof: &Signature) -> bool {
        self.sign(proof.signer, payload).as_ref() == Ok(proof)
    }
    fn verify_prepared(
        &self,
        payload: Payload,
        signatures: [&Signature; 2],
        tx: &PreparedTx,
    ) -> bool {
        tx.digest == self.digest(payload).unwrap()
            && tx.hash == HEAD
            && tx.raw == [24]
            && tx.signers == signatures.map(|proof| proof.signer)
    }
}

fn step(
    state: &mut State,
    cfg: &Config<'_>,
    seq: u64,
    tick: u64,
    signer: Option<u8>,
    input: Input,
) -> governance::Step {
    state
        .step(
            cfg,
            &FixtureAuthority,
            Event::delivered(
                envelope(seq, tick, signer, reference("event", b"event")),
                signer,
                input,
            )
            .unwrap(),
        )
        .unwrap()
}

fn registry() -> RegistryRecord {
    RegistryRecord {
        entries: (0..15)
            .map(|id| RegistryEntry {
                pid: Pid::new(id).unwrap(),
                identity_key: PrivateKey::from_seed(303_000 + u64::from(id))
                    .public_key()
                    .encode()
                    .as_ref()
                    .try_into()
                    .unwrap(),
                vote_key: [0; 96],
                pop: [0; 48],
            })
            .collect(),
    }
}

fn probe_report(region: u8, round: u64, count: usize, last_delta: i64) -> ProbeReport {
    let region = RegionId::new(region).unwrap();
    let requests: Vec<_> = (0..5)
        .map(|i| {
            probe::challenge(
                RUN,
                PROFILE,
                Pid::new(region.get() * 5 + i).unwrap(),
                round,
                0,
            )
            .unwrap()
        })
        .collect();
    let replies = requests
        .iter()
        .take(count)
        .enumerate()
        .map(|(i, request)| ProbeReply {
            pid: request.pid,
            challenge_bytes: request.challenge_bytes.clone(),
            signature: probe::sign(
                &PrivateKey::from_seed(303_000 + u64::from(request.pid.get())),
                request,
            ),
            received_us: if i == 3 {
                request.close_us.checked_add_signed(last_delta).unwrap()
            } else {
                request.start_us
            },
        })
        .collect();
    ProbeReport {
        region,
        round,
        requests,
        replies,
    }
}

fn receive_probe(
    state: &mut State,
    cfg: &Config<'_>,
    seq: u64,
    tick: u64,
    signer: u8,
    report: &ProbeReport,
) -> governance::Step {
    let bytes = serde_json::to_vec(report).unwrap();
    let event = state.probe_event(
        envelope(seq, tick, Some(signer), reference("probe-round", &bytes)),
        signer,
        0,
        report.region,
        report.round,
        &registry(),
        &bytes,
    );
    state.step(cfg, &FixtureAuthority, event).unwrap()
}

fn observation(seq: u64, tick: u64, signer: u8, q: u64, theta_us: u64, lease_end: u64) -> Event {
    let (shared, resolved) = observation_parts(seq, tick, signer, q, theta_us, lease_end);
    Event::observation(shared, resolved).unwrap()
}

fn observation_parts(
    seq: u64,
    tick: u64,
    signer: u8,
    q: u64,
    theta_us: u64,
    lease_end: u64,
) -> (SignerObservation, Observed) {
    let raw = reference("public-observation", b"observation");
    let espresso = EspressoTip {
        q,
        theta_us,
        prefix_ref: raw.clone(),
    };
    let l1 = L1Tip {
        block: L1BlockRef {
            height: 6,
            hash: HEAD,
        },
        prefix_ref: raw.clone(),
    };
    let pc = ReplayPosition {
        key_us: theta_us,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(q),
    };
    (
        SignerObservation {
            signer_id: signer,
            delivered_event: envelope(seq, tick, Some(signer), raw.clone()),
            clock_sample_and_lease_ref: raw.clone(),
            l1_advertised: Some(l1.clone()),
            l1_verified: Some(l1),
            espresso_advertised: Some(espresso.clone()),
            espresso_verified: Some(espresso),
            replay_pc: Some(pc),
            tail_ref: raw.clone(),
            branch: 0,
            cid: Some(CID),
            g_head_ref: raw.clone(),
            gprime_head_ref: raw.clone(),
            d_head_ref: raw.clone(),
            q: Some(q),
            theta_us: Some(theta_us),
            x_begin_us: Some(11 * SECOND),
            x_progress_us: Some(11 * SECOND),
            probe_round_refs: Vec::new(),
            history_policy_ref: raw.clone(),
            submission_budget_ref: Some(raw.clone()),
            missing: Vec::new(),
        },
        Observed {
            duty: Duty::Next {
                cid: CID,
                region: RegionId::new(0).unwrap(),
                h_min: 1,
                h_max: 10,
                assignment_key_us: 0,
            },
            next_height: 2,
            history: Some((
                HEAD,
                policy::PolicyBasis {
                    authorized_mask: 7,
                    proposer_mask: 7,
                    active_mask: 7,
                    order: [0, 1, 2],
                    floor: 3,
                },
            )),
            on_chain_request: 0,
            on_chain_seq: 0,
            public_control_pending: false,
            resume_reason: false,
            clock: Some((
                ClockSample {
                    run_id: RUN.into_bytes(),
                    node: u32::from(signer),
                    incarnation: 1,
                    clock_domain: [0; 32],
                    rate_profile: [0; 32],
                    request_id: seq,
                    sequence: seq,
                    as_of_tick_us: tick,
                    node_time_at_as_of_us: tick as i64,
                    uncertainty_us: 0,
                    lease_end_tick_us: lease_end,
                },
                tick,
            )),
            budget: Some((
                raw.clone(),
                SubmissionBudget {
                    as_of_tick_us: tick,
                    broadcast_by_us: 15 * SECOND + 500_000,
                    inclusion_min_s: 16,
                    inclusion_max_s: 16,
                    valid_until_us: 16 * SECOND,
                    commitment_ref: raw,
                },
            )),
            physical: Vec::new(),
        },
    )
}

fn eligible(state: &mut State, cfg: &Config<'_>) -> Payload {
    let round = probe_report(1, 12, 4, 0);
    receive_probe(state, cfg, 1, 12_300_000, 0, &round);
    receive_probe(state, cfg, 2, 12_300_000, 1, &round);
    for (seq, tick) in [(3, 13_000_000), (5, 13_500_000), (7, 13_999_999)] {
        for signer in 0..2 {
            let input = observation(
                seq + u64::from(signer),
                tick,
                signer,
                seq,
                tick,
                17 * SECOND,
            );
            let outcome = state.step(cfg, &FixtureAuthority, input).unwrap();
            assert!(outcome.actions.is_empty());
        }
    }
    let a = state
        .step(
            cfg,
            &FixtureAuthority,
            observation(9, 14 * SECOND, 0, 9, 14 * SECOND, 17 * SECOND),
        )
        .unwrap();
    assert_eq!(a.reason.as_deref(), Some("NO_QUORUM"));
    let [Effect::Propose { payload, .. }] = a.actions.as_slice() else {
        panic!("{a:?}");
    };
    assert_eq!(payload.intent.enabled_mask, 2);
    state
        .step(
            cfg,
            &FixtureAuthority,
            observation(10, 14 * SECOND, 1, 9, 14 * SECOND, 17 * SECOND),
        )
        .unwrap();
    *payload
}

#[test]
fn authentic_rounds_obey_inclusive_cutoff_and_reachability() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    for (seq, round, responses, last_delta, state_expected) in [
        (1, 1, 4, 0, Reachability::Online),
        (2, 2, 4, 1, Reachability::Suspect),
        (3, 3, 3, 0, Reachability::Unreachable),
        (4, 4, 4, 0, Reachability::Online),
    ] {
        let mut report = probe_report(1, round, responses, last_delta);
        report.replies.push(report.replies[0].clone());
        let row = receive_probe(&mut state, &cfg, seq, round * SECOND + 300_000, 0, &report);
        assert_eq!(row.probe_log[0].state, state_expected);
        assert_eq!(
            row.probe_log[0].replies.last(),
            Some(&ReplyResult::DuplicateIdentity)
        );
    }
    assert!(
        step(&mut state, &cfg, 5, 6_600_000, None, Input::Poll)
            .probe_log
            .is_empty()
    );
    let expired = step(&mut state, &cfg, 6, 6_600_001, None, Input::Poll);
    assert_eq!(expired.probe_log[0].state, Reachability::Unknown);
}

#[test]
fn prepared_transaction_is_stable_across_unknown_and_reorg() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let payload = eligible(&mut state, &cfg);
    for (seq, signer) in [(11, 0), (12, 1)] {
        let row = step(
            &mut state,
            &cfg,
            seq,
            14_010_000,
            Some(signer),
            Input::SignDue {
                request_id: payload.request_id,
            },
        );
        assert!(matches!(&row.actions[..], [Effect::Sign { .. }]));
    }
    let tx = PreparedTx {
        nonce: 1,
        sender: [9; 20],
        digest: FixtureAuthority.digest(payload).unwrap(),
        hash: HEAD,
        raw: vec![24],
        signers: [0, 1],
    };
    let sent = step(
        &mut state,
        &cfg,
        13,
        14_020_000,
        None,
        Input::Prepared {
            request_id: payload.request_id,
            tx: tx.clone(),
        },
    );
    assert!(matches!(&sent.actions[..], [Effect::Submit { tx: prepared, .. }] if prepared == &tx));
    let unknown = step(
        &mut state,
        &cfg,
        14,
        15_020_000,
        None,
        Input::Reload {
            complete_rounds: false,
        },
    );
    assert!(matches!(&unknown.actions[..], [Effect::Reconcile { tx: raw, .. }] if raw == &tx));
    assert_eq!(sent.actions[0].action_id(), unknown.actions[0].action_id());

    let original = Inclusion {
        hash: HEAD,
        block_hash: RUN,
        block: 8,
        tx: 0,
        timestamp_s: 16,
        succeeded: true,
        control: Some(L1Position {
            block: 8,
            tx: 0,
            log: 0,
        }),
    };
    step(
        &mut state,
        &cfg,
        15,
        16 * SECOND,
        None,
        Input::Receipt {
            request_id: 1,
            inclusion: original,
            finalized: false,
        },
    );
    let removed = step(
        &mut state,
        &cfg,
        16,
        17 * SECOND,
        None,
        Input::Removed {
            request_id: 1,
            block_hash: RUN,
        },
    );
    assert!(matches!(&removed.actions[..], [Effect::Reconcile { tx: raw, .. }] if raw == &tx));
    let new = Inclusion {
        block_hash: PROFILE,
        timestamp_s: 18,
        block: 9,
        control: Some(L1Position {
            block: 9,
            tx: 0,
            log: 0,
        }),
        ..original
    };
    step(
        &mut state,
        &cfg,
        17,
        19 * SECOND,
        None,
        Input::Receipt {
            request_id: 1,
            inclusion: new,
            finalized: true,
        },
    );
    assert!(
        matches!(state.requests.active().unwrap().stage, Stage::Finalized(saved) if saved.act_us() == Some(28 * SECOND))
    );
    step(
        &mut state,
        &cfg,
        18,
        20 * SECOND,
        None,
        Input::Removed {
            request_id: 1,
            block_hash: PROFILE,
        },
    );
    assert!(state.requests.stopped);
}

#[test]
fn expired_proposal_replay_preserves_audit_without_releasing_stale_signature() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let payload = eligible(&mut state, &cfg);
    let event = Event::delivered(
        envelope(11, 14_010_000, Some(0), reference("sign", b"sign")),
        Some(0),
        Input::SignDue {
            request_id: payload.request_id,
        },
    )
    .unwrap();
    let signed = state.step(&cfg, &FixtureAuthority, event.clone()).unwrap();
    assert!(matches!(&signed.actions[..], [Effect::Sign { .. }]));
    step(&mut state, &cfg, 12, 15 * SECOND, None, Input::Poll);
    assert!(matches!(
        state.requests.history[&1].stage,
        Stage::Abandoned(_)
    ));
    let replay = state
        .reduce(
            &cfg,
            &FixtureAuthority,
            event,
            |_, _| -> Result<ActionRefs, _> {
                panic!("expired action cannot be archived for release");
            },
        )
        .unwrap();
    assert_eq!(replay.decision_log, signed);
    assert!(replay.pending_actions.is_empty());
}

#[test]
fn checkpoint_round_trips_governance_and_rejects_conflicting_cut() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let _ = eligible(&mut state, &cfg);
    let position = ReplayPosition {
        key_us: 11 * SECOND,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(1),
    };
    let row = step(
        &mut state,
        &cfg,
        11,
        14_010_000,
        Some(0),
        Input::Delivery(Delivery {
            branch: 0,
            gpos: position,
            height: 1,
            native_hash: HEAD,
            evidence: PROFILE,
        }),
    );
    let mut trace = serde_json::to_vec(&row.event).unwrap();
    trace.push(b'\n');
    let through = EventPoint {
        seq: 11,
        tick_us: row.tick_us,
        event_sha256: poc_types::hex(&Sha256::digest(&trace)),
    };
    let checkpoint = state.checkpoint(&through, &trace).unwrap();
    let snapshot = Snapshot {
        version: 1,
        scope: SnapshotScope::GovernanceReplay,
        run_id: poc_types::hex(RUN.as_bytes()),
        config_hash: poc_types::hex(PROFILE.as_bytes()),
        through,
        components: SnapshotComponents {
            governance: reference("governance", &checkpoint),
            region_journals: reference("regions", b"regions"),
            public_readers: reference("public", b"public"),
            hub: None,
            l1: None,
            delivery_readers: None,
        },
    };
    let open = |reference: &FileRef| -> Result<Vec<u8>, &'static str> {
        Ok(match reference.path.as_str() {
            "governance" => checkpoint.clone(),
            "regions" => b"regions".to_vec(),
            "public" => b"public".to_vec(),
            _ => return Err("MISSING_REF"),
        })
    };
    let mut restored = State::restore(&snapshot, RUN, PROFILE, &trace, open).unwrap();
    let a = step(&mut state, &cfg, 12, 15_010_000, None, Input::Poll);
    let b = step(&mut restored, &cfg, 12, 15_010_000, None, Input::Poll);
    assert_eq!(a, b);
    assert_eq!(state, restored);
    assert!(State::restore(&snapshot, RUN, PROFILE, &trace[..trace.len() - 1], open).is_err());
}

#[test]
fn strict_budget_and_administration_checks() {
    let public = config();
    let timely = policy::budget(&public, 2, 24, 30 * SECOND, 8 * SECOND).unwrap();
    assert_eq!(timely.completion_max_us, 40_750_000);
    assert!(timely.timely());
    assert!(
        !policy::RecoveryBudget {
            earliest_missing_expiry_us: 40_750_000,
            ..timely
        }
        .timely()
    );
    assert!(
        !policy::budget(&public, 2, 26, 30 * SECOND, 8 * SECOND)
            .unwrap()
            .timely()
    );
    let basis = policy::PolicyBasis {
        authorized_mask: 3,
        proposer_mask: 7,
        active_mask: 2,
        order: [0, 1, 2],
        floor: 3,
    };
    let b = RegionId::new(1).unwrap();
    let (recovery, first) = policy::candidates(basis, 7, Some(b), Some(b)).unwrap();
    assert_eq!(recovery.enabled_mask, 1);
    assert_eq!(first, RegionId::new(0).ok());
    let (pending, first) = policy::candidates(basis, 7, None, Some(b)).unwrap();
    assert_eq!(pending.enabled_mask, 3);
    assert_eq!(first, RegionId::new(0).ok());
}

#[test]
fn signing_requires_delivered_budget_reference() {
    let public = config();
    let cfg = params(&public);
    for budget_ref in [None, Some(reference("unrelated-budget", b"different"))] {
        let mut state = State::new(RUN, PROFILE);
        let reports = probe_report(1, 12, 4, 0);
        receive_probe(&mut state, &cfg, 1, 12_300_000, 0, &reports);
        for (seq, theta) in [(2, 13_000_000), (3, 13_500_000), (4, 14_000_000)] {
            let (mut shared, resolved) = observation_parts(seq, theta, 0, seq, theta, 17 * SECOND);
            shared.submission_budget_ref = budget_ref.clone();
            let attempt = state
                .step(
                    &cfg,
                    &FixtureAuthority,
                    Event::observation(shared, resolved).unwrap(),
                )
                .unwrap();
            assert!(attempt.actions.is_empty());
            if theta == 14_000_000 {
                assert_eq!(attempt.decisions[0].reason, "BUDGET_INPUT_MISSING");
            }
        }
    }
}

#[test]
fn unsafe_probe_clock_breaks_failure_sequence() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let first = probe_report(1, 12, 3, 0);
    assert_eq!(
        receive_probe(&mut state, &cfg, 1, 12_300_000, 0, &first).probe_log[0].state,
        Reachability::Suspect
    );
    let observed = observation(2, 12_350_000, 0, 2, 12_350_000, 12_400_000);
    state.step(&cfg, &FixtureAuthority, observed).unwrap();
    let unsafe_tick = step(&mut state, &cfg, 3, 12_400_000, None, Input::Poll);
    assert_eq!(unsafe_tick.probe_log[0].state, Reachability::Unknown);
    assert_eq!(unsafe_tick.decisions[0].reason, "CLOCK_UNSAFE");
    let missed = probe_report(1, 13, 3, 0);
    assert_eq!(
        receive_probe(&mut state, &cfg, 4, 13_300_000, 0, &missed).probe_log[0].state,
        Reachability::Unknown
    );
    state
        .step(
            &cfg,
            &FixtureAuthority,
            observation(5, 13_350_000, 0, 3, 13_350_000, 17 * SECOND),
        )
        .unwrap();
    let resumed = probe_report(1, 14, 3, 0);
    let outcome = receive_probe(&mut state, &cfg, 6, 14_300_000, 0, &resumed);
    assert!(
        outcome
            .probe_log
            .iter()
            .any(|row| row.state == Reachability::Suspect)
    );
    assert!(
        outcome
            .probe_log
            .iter()
            .all(|row| row.state != Reachability::Unreachable)
    );
}

#[test]
fn prepared_bytes_survive_guard_loss_without_first_broadcast() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let payload = eligible(&mut state, &cfg);
    for (seq, signer) in [(11, 0), (12, 1)] {
        step(
            &mut state,
            &cfg,
            seq,
            14_010_000,
            Some(signer),
            Input::SignDue {
                request_id: payload.request_id,
            },
        );
    }
    let tx = PreparedTx {
        nonce: 1,
        sender: [9; 20],
        digest: FixtureAuthority.digest(payload).unwrap(),
        hash: HEAD,
        raw: vec![24],
        signers: [0, 1],
    };
    let expired = step(
        &mut state,
        &cfg,
        13,
        15 * SECOND,
        None,
        Input::Prepared {
            request_id: 1,
            tx: tx.clone(),
        },
    );
    assert!(expired.actions.is_empty());
    assert_eq!(expired.reason.as_deref(), Some("PROPOSAL_EXPIRED"));
    let row = &state.requests.history[&1];
    assert_eq!(row.prepared, Some(tx));
    assert!(matches!(row.stage, Stage::Abandoned(_)));
    assert!(!row.released);
}

#[test]
fn an_old_sign_event_redelivered_after_expiry_cannot_release() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let payload = eligible(&mut state, &cfg);
    let first = envelope(11, 14_010_000, Some(0), reference("sign", b"sign"));
    let input = Input::SignDue {
        request_id: payload.request_id,
    };
    let signed = state
        .step(
            &cfg,
            &FixtureAuthority,
            Event::delivered(first.clone(), Some(0), input.clone()).unwrap(),
        )
        .unwrap();
    assert!(matches!(&signed.actions[..], [Effect::Sign { .. }]));
    let mut reissued = first;
    reissued.seq = 12;
    reissued.delivered_us = 15 * SECOND;
    reissued.outcome = TraceOutcome::Replay;
    let replay = state
        .reduce(
            &cfg,
            &FixtureAuthority,
            Event::delivered(reissued, Some(0), input).unwrap(),
            |_, _| panic!("expired signature cannot be released by replay"),
        )
        .unwrap();
    assert_eq!(replay.decision_log, signed);
    assert!(replay.pending_actions.is_empty());
}

#[test]
fn pending_recovery_and_halt_use_public_duty() {
    let public = config();
    let cfg = params(&public);
    let r0 = RegionId::new(0).unwrap();
    for (duty, reachable, expected, mask) in [
        (
            Duty::Pending {
                no_eligible_plan: true,
                source: Some(r0),
            },
            true,
            "NO_ELIGIBLE_PLAN_RECOVERY",
            Some(1),
        ),
        (
            Duty::Pending {
                no_eligible_plan: true,
                source: None,
            },
            true,
            "NO_ELIGIBLE_PLAN_RECOVERY",
            Some(1),
        ),
        (
            Duty::Pending {
                no_eligible_plan: false,
                source: Some(r0),
            },
            true,
            "NO_ELIGIBLE_BOUNDARY",
            None,
        ),
        (
            Duty::Pending {
                no_eligible_plan: true,
                source: None,
            },
            false,
            "NO_TARGET",
            None,
        ),
        (Duty::Halt, true, "HALT", None),
    ] {
        let mut state = State::new(RUN, PROFILE);
        if reachable {
            receive_probe(
                &mut state,
                &cfg,
                1,
                12_300_000,
                0,
                &probe_report(0, 12, 4, 0),
            );
        }
        for (seq, theta) in [(2, 12_400_000), (3, 12_500_000), (4, 12_600_000)] {
            let (mut shared, mut resolved) =
                observation_parts(seq, theta, 0, seq, theta, 17 * SECOND);
            shared.cid = None;
            resolved.duty = duty;
            let row = state
                .step(
                    &cfg,
                    &FixtureAuthority,
                    Event::observation(shared, resolved).unwrap(),
                )
                .unwrap();
            if seq == 4 {
                assert_eq!(row.decisions[0].reason, expected);
                assert_eq!(
                    row.actions.first().map(|effect| match effect {
                        Effect::Propose { payload, .. } => payload.intent.enabled_mask,
                        _ => panic!("unexpected {effect:?}"),
                    }),
                    mask
                );
            }
        }
    }
}

#[test]
fn ordering_requires_three_distinct_fresh_points_and_live_lease() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    receive_probe(
        &mut state,
        &cfg,
        1,
        13_300_000,
        0,
        &probe_report(1, 13, 4, 0),
    );
    for (seq, q, theta, delivery, expected) in [
        (2, 1, 14_000_000, 14_000_000, "ORDERING_NOT_ADVANCING"),
        (3, 2, 14_200_000, 14_200_000, "ORDERING_NOT_ADVANCING"),
        (4, 2, 14_200_000, 14_210_000, "ORDERING_NOT_ADVANCING"),
        (5, 3, 14_200_000, 14_220_000, "ORDERING_NOT_ADVANCING"),
        (6, 4, 14_300_000, 14_300_000, "ORDERING_NOT_ADVANCING"),
        (7, 5, 14_400_000, 14_400_000, "STALL_ELIGIBLE"),
    ] {
        let row = state
            .step(
                &cfg,
                &FixtureAuthority,
                observation(seq, delivery, 0, q, theta, 15_400_002),
            )
            .unwrap();
        assert_eq!(row.decisions[0].reason, expected);
    }
    let boundary = step(&mut state, &cfg, 8, 15_400_000, None, Input::Poll);
    assert_eq!(boundary.decisions[0].reason, "STALL_ELIGIBLE");
    let stale = step(&mut state, &cfg, 9, 15_400_001, None, Input::Poll);
    assert_eq!(stale.decisions[0].reason, "ORDERING_STALE");
    let lease_end = step(&mut state, &cfg, 10, 15_400_002, None, Input::Poll);
    assert_eq!(lease_end.decisions[0].reason, "CLOCK_UNSAFE");

    let mut future = State::new(RUN, PROFILE);
    let row = future
        .step(
            &cfg,
            &FixtureAuthority,
            observation(1, 13_999_999, 0, 1, 14_000_000, 16 * SECOND),
        )
        .unwrap();
    assert_eq!(row.decisions[0].reason, "ORDERING_STALE");
}

#[test]
fn mask_expansion_replaces_proposal_and_post_send_contraction_keeps_original() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let original = eligible(&mut state, &cfg);
    let c = probe_report(2, 13, 4, 0);
    let change = receive_probe(&mut state, &cfg, 11, 14_100_000, 0, &c);
    assert_eq!(change.reason.as_deref(), Some("PAYLOAD_CHANGED"));
    let [
        Effect::Propose {
            payload: expanded, ..
        },
    ] = change.actions.as_slice()
    else {
        panic!("{change:?}")
    };
    assert_eq!(expanded.intent.enabled_mask, 6);
    assert!(
        expanded.request_id > original.request_id && expanded.control_seq > original.control_seq
    );
    receive_probe(&mut state, &cfg, 12, 14_100_000, 1, &c);
    for (seq, signer) in [(13, 0), (14, 1)] {
        step(
            &mut state,
            &cfg,
            seq,
            14_110_000,
            Some(signer),
            Input::SignDue {
                request_id: expanded.request_id,
            },
        );
    }
    let tx = PreparedTx {
        nonce: 1,
        sender: [9; 20],
        digest: FixtureAuthority.digest(*expanded).unwrap(),
        hash: HEAD,
        raw: vec![24],
        signers: [0, 1],
    };
    let sent = step(
        &mut state,
        &cfg,
        15,
        14_120_000,
        None,
        Input::Prepared {
            request_id: expanded.request_id,
            tx: tx.clone(),
        },
    );
    assert!(matches!(&sent.actions[..], [Effect::Submit { .. }]));
    for (seq, signer) in [(16, 0), (17, 1)] {
        step(
            &mut state,
            &cfg,
            seq,
            14_130_000,
            Some(signer),
            Input::ProbeUnavailable {
                region: RegionId::new(2).unwrap(),
                round: None,
            },
        );
    }
    let retry = step(&mut state, &cfg, 18, 14_140_000, None, Input::Poll);
    assert!(
        matches!(&retry.actions[..], [Effect::Reconcile { tx: raw, payload }] if raw == &tx && payload == expanded)
    );
    assert_eq!(state.requests.history.len(), 2);
}
