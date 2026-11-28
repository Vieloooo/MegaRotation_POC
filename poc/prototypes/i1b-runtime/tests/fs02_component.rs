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
    Event::observation(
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
            budget: Some(SubmissionBudget {
                as_of_tick_us: tick,
                broadcast_by_us: 15 * SECOND + 500_000,
                inclusion_min_s: 16,
                inclusion_max_s: 16,
                valid_until_us: 16 * SECOND,
                commitment_ref: raw,
            }),
            physical: Vec::new(),
        },
    )
    .unwrap()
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
