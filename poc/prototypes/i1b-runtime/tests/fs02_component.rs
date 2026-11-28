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

#[path = "common/fs02_fixture.rs"]
mod fs02_fixture;

use fs02_fixture::{
    CID, FixtureAuthority, HEAD, PROFILE, RUN, SECOND, config, envelope, identity_key,
    identity_keys, params, probe_requests, reference, registry,
};
use governance::{
    ActionRefs, Activation, AuthorityCodec, Config, Delivery, Duty, Effect, Event, Input, Observed,
    Physical, ProbeReport, RecoveryState, State, Tip,
};
use poc_types::domain::{
    Cid, L1Position, RegionId, ReplayIndex, ReplayKind, ReplayPosition, ResultKey, SessionId,
};
use probe::{Reachability, ReplyResult};
use request::{Inclusion, Payload, PreparedTx, Stage};
use sha2::{Digest, Sha256};
use types::{
    EventPoint, FileRef, ProbeReply, SignerObservation, Snapshot, SnapshotComponents,
    SnapshotScope, SubmissionBudget, TraceOutcome,
};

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

fn probe_report(region: u8, round: u64, count: usize, last_delta: i64) -> ProbeReport {
    let region = RegionId::new(region).unwrap();
    let requests = probe_requests(region, round).unwrap();
    let replies = requests
        .iter()
        .take(count)
        .enumerate()
        .map(|(i, request)| ProbeReply {
            pid: request.pid,
            challenge_bytes: request.challenge_bytes.clone(),
            signature: probe::sign(&identity_key(request.pid), request),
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
        &registry(&identity_keys()),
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
    let (mut shared, mut resolved) = fs02_fixture::observation_parts(
        envelope(seq, tick, Some(signer), raw.clone()),
        signer,
        q,
        theta_us,
        lease_end,
        RegionId::new(0).unwrap(),
    );
    shared.submission_budget_ref = Some(raw.clone());
    resolved.budget = Some((
        raw.clone(),
        SubmissionBudget {
            as_of_tick_us: tick,
            broadcast_by_us: 15 * SECOND + 500_000,
            inclusion_min_s: 16,
            inclusion_max_s: 16,
            valid_until_us: 16 * SECOND,
            commitment_ref: raw,
        },
    ));
    (shared, resolved)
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

fn submit_force(state: &mut State, cfg: &Config<'_>) -> (PreparedTx, governance::Step) {
    let payload = eligible(state, cfg);
    for (seq, signer) in [(11, 0), (12, 1)] {
        let row = step(
            state,
            cfg,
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
        state,
        cfg,
        13,
        14_020_000,
        None,
        Input::Prepared {
            request_id: payload.request_id,
            tx: tx.clone(),
        },
    );
    assert!(matches!(&sent.actions[..], [Effect::Submit { tx: prepared, .. }] if prepared == &tx));
    (tx, sent)
}

#[test]
fn prepared_transaction_is_stable_across_unknown_and_reorg() {
    let public = config();
    let cfg = params(&public);
    let mut state = State::new(RUN, PROFILE);
    let (tx, sent) = submit_force(&mut state, &cfg);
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
fn finalized_force_resolution_at_expire_boundary() {
    let public = config();
    let l1 = L1Position {
        block: 16,
        tx: 0,
        log: 1,
    };
    // The finalized receipt determines activation, even when inclusion was later
    // than the prediction used by the original submission budget.
    let inclusion = Inclusion {
        hash: HEAD,
        block_hash: RUN,
        block: l1.block,
        tx: l1.tx,
        timestamp_s: 32,
        succeeded: true,
        control: Some(l1),
    };
    let force = ReplayPosition {
        key_us: 42 * SECOND,
        kind: ReplayKind::Force,
        index: ReplayIndex::L1(l1),
    };
    let cid = Cid::new(HEAD);
    let next = Duty::Next {
        cid,
        region: RegionId::new(1).unwrap(),
        h_min: 36,
        h_max: 45,
        assignment_key_us: force.key_us,
    };
    for expiry_us in [30 * SECOND + 1, 30 * SECOND, 30 * SECOND - 1] {
        let cfg = Config {
            expiry_us,
            ..params(&public)
        };
        let expire = ReplayPosition {
            key_us: 12 * SECOND + expiry_us,
            kind: ReplayKind::Expire,
            index: ReplayIndex::Height(2),
        };
        let mut state = State::new(RUN, PROFILE);
        submit_force(&mut state, &cfg);
        let payload = state.requests.active().unwrap().payload;
        let id = payload.request_id;
        let finalized = step(
            &mut state,
            &cfg,
            14,
            33 * SECOND,
            None,
            Input::Receipt {
                request_id: id,
                inclusion,
                finalized: true,
            },
        );
        assert_eq!(finalized.reason.as_deref(), Some("CONTROL_IN_FLIGHT"));
        assert_eq!(
            state.requests.history[&id].stage,
            Stage::Finalized(inclusion)
        );

        // These are public-reader fixture cuts. They carry the same G head and
        // no G append. The governance reducer consumes the supplied duty and pc.
        let tick = 44 * SECOND;
        let observe = |state: &mut State, seq, branch, at: &ReplayPosition, duty| {
            let (mut shared, mut resolved) =
                observation_parts(seq, tick, 0, 10, force.key_us + 2, tick + SECOND);
            shared.l1_verified.as_mut().unwrap().block.height = l1.block + 1;
            shared.l1_advertised = shared.l1_verified.clone();
            shared.replay_pc = Some(at.clone());
            shared.branch = branch;
            shared.cid = match duty {
                Duty::Next { cid, .. } => Some(cid),
                _ => None,
            };
            shared.g_head_ref = reference("unchanged-g-head", HEAD.as_bytes());
            resolved.duty = duty;
            resolved.on_chain_request = id;
            resolved.on_chain_seq = payload.control_seq;
            let row = state
                .step(
                    &cfg,
                    &FixtureAuthority,
                    Event::observation(shared, resolved).unwrap(),
                )
                .unwrap();
            let monitor = state.recovery.get(&id);
            println!(
                "cut={at:?} branch={branch} duty={duty:?} fixture_g={HEAD:?} monitor={monitor:?}"
            );
            assert!(!matches!(monitor, Some(RecoveryState::Recovered(_))));
            row.reason
        };
        let resolve = |state: &mut State, seq, applied| {
            step(
                state,
                &cfg,
                seq,
                tick,
                None,
                Input::Resolution {
                    request_id: id,
                    at: force.clone(),
                    applied,
                },
            )
        };
        let activation = Activation {
            branch: 1,
            cid: Some(cid),
            deadline_us: expire.key_us,
        };
        if expire.key_us < force.key_us {
            assert_eq!(
                observe(&mut state, 15, 0, &expire, Duty::Halt).as_deref(),
                Some("CONTROL_IN_FLIGHT")
            );
            let forged = resolve(&mut state, 16, Some(activation));
            assert_eq!(forged.reason.as_deref(), Some("WRONG_APPLIED_DUTY"));
            assert_eq!(state.requests.active, Some(id));
            assert_eq!(
                state.requests.history[&id].stage,
                Stage::Finalized(inclusion)
            );
            let noop = resolve(&mut state, 17, None);
            assert_eq!(noop.reason, None);
            assert_eq!(
                state.requests.history[&id].stage,
                Stage::Noop(force.clone())
            );
            assert!(state.recovery.get(&id).is_none());
            println!(
                "d={} at={force:?} stage={:?} active={:?} forged={:?}",
                expire.key_us,
                state.requests.history[&id].stage,
                state.requests.active,
                forged.reason
            );
        } else {
            let activated = resolve(&mut state, 15, Some(activation));
            assert_eq!(activated.reason, None, "at={force:?} expire={expire:?}");
            let assert_applied = |state: &State, monitor| {
                assert_eq!(
                    state.requests.history[&id].stage,
                    Stage::Applied(force.clone())
                );
                assert!(state.requests.active().is_none());
                assert_eq!(state.recovery[&id], monitor);
            };
            let waiting = RecoveryState::Waiting {
                branch: 1,
                cid,
                deadline_us: expire.key_us,
            };
            assert_applied(&state, waiting.clone());
            println!(
                "d={} at={force:?} stage={:?} active={:?} monitor={:?}",
                expire.key_us,
                state.requests.history[&id].stage,
                state.requests.active,
                state.recovery.get(&id)
            );
            assert_eq!(observe(&mut state, 16, 1, &force, next), None);
            assert_applied(&state, waiting);
            if expire.key_us == force.key_us {
                assert_eq!(observe(&mut state, 17, 1, &expire, Duty::Halt), None);
                assert_applied(&state, RecoveryState::BudgetExceeded(expire));
            }
        }
        assert!(state.requests.active().is_none());
    }
}

#[test]
fn recovery_monitor_preserves_session_end_later_pc_and_timely_first_g() {
    let public = config();
    let cfg = params(&public);
    let branch = 1;
    let deadline_us = 29 * SECOND;
    let waiting = RecoveryState::Waiting {
        branch,
        cid: CID,
        deadline_us,
    };
    let duty = |cid, h_min, h_max, assignment_key_us| Duty::Next {
        cid,
        region: RegionId::new(0).unwrap(),
        h_min,
        h_max,
        assignment_key_us,
    };
    let next = duty(CID, 1, 10, 10 * SECOND);
    let observe = |at: &ReplayPosition, observed_branch, observed_duty, physical| {
        let mut state = State::new(RUN, PROFILE);
        state.recovery.insert(1, waiting.clone());
        let tick = at.key_us + 1;
        let (mut shared, mut resolved) =
            observation_parts(1, tick, 0, 10, at.key_us, tick + SECOND);
        shared.replay_pc = Some(at.clone());
        shared.branch = observed_branch;
        shared.cid = match observed_duty {
            Duty::Next { cid, .. } => Some(cid),
            _ => None,
        };
        resolved.duty = observed_duty;
        resolved.physical = physical;
        let event = Event::observation(shared, resolved).unwrap();
        let row = state.step(&cfg, &FixtureAuthority, event).unwrap();
        assert_eq!(row.reason, None);
        state.recovery.remove(&1).unwrap()
    };

    // Invalid timer claims exercise the reducer's guard. The verified GFR
    // frontier normally delivers only the timer applicable at a given cut.
    for (height, observed_branch, observed_duty) in [
        (3, branch, Duty::Halt),
        (2, branch, next),
        (2, 0, Duty::Halt),
    ] {
        let invalid = ReplayPosition {
            key_us: deadline_us,
            kind: ReplayKind::Expire,
            index: ReplayIndex::Height(height),
        };
        assert_eq!(
            observe(&invalid, observed_branch, observed_duty, vec![]),
            waiting
        );
    }

    let session_end = ReplayPosition {
        key_us: deadline_us,
        kind: ReplayKind::SessionEnd,
        index: ReplayIndex::Session(SessionId { beta: branch, r: 0 }),
    };
    let successor = duty(Cid::new(HEAD), 11, 20, deadline_us);
    assert_eq!(
        observe(&session_end, branch, successor, vec![]),
        RecoveryState::BudgetExceeded(session_end.clone())
    );

    let espresso = |key_us| ReplayPosition {
        key_us,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(10),
    };
    for key in [deadline_us, deadline_us + 1] {
        let cut = espresso(key);
        assert_eq!(
            observe(&cut, branch, successor, vec![]),
            RecoveryState::BudgetExceeded(cut.clone())
        );
    }

    for key in [deadline_us - 1, deadline_us] {
        let accepted = espresso(key);
        let physical = Physical {
            branch,
            result: ResultKey {
                cid: CID,
                block_hash: HEAD,
            },
            native_hash: HEAD,
            available: Tip {
                q: 10,
                theta_us: key,
            },
            accepted: accepted.clone(),
            qualified_at_us: key,
        };
        let outcome = observe(&accepted, branch, next, vec![physical.clone()]);
        if key < deadline_us {
            assert_eq!(outcome, RecoveryState::Recovered(physical));
        } else {
            assert_eq!(outcome, RecoveryState::BudgetExceeded(accepted));
        }
    }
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
