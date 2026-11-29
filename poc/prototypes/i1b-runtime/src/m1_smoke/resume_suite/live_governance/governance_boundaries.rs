//! Restricted fixtures that drive the production Committee with named events.

use super::*;
use crate::m1_smoke::resume_suite::api::L1EnqueueReceipt;

const T: u64 = 63_511_000;

#[derive(Default)]
struct Variation {
    offset: i64,
    uncertainty: u64,
    lease_until: Option<u64>,
    report: Option<(u8, u64, usize)>,
    retain_reports: bool,
    budget: Option<(u64, u64)>,
    path: Option<(u8, bool)>,
}

fn read<T: serde::de::DeserializeOwned>(root: &Path, reference: &FileRef) -> T {
    let raw = fs::read(root.join(&reference.path)).unwrap();
    assert_eq!(poc_types::hex(&Sha256::digest(&raw)), reference.sha256);
    serde_json::from_slice(&raw).unwrap()
}

fn archive(f: &Fixture<'_>, label: &str, value: Value) {
    durable_file(
        &f.started.join(format!("rs02-{label}.json")),
        &serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
}

fn decisions(f: &Fixture<'_>, rows: &[GovernanceOutput], kind: &str, signer: usize) -> Value {
    rows.iter()
        .find_map(|row| {
            let GovernanceOutput::Evidence(reference) = row else {
                return None;
            };
            let raw: Value = read(&f.started, reference);
            (raw["kind"] == kind && raw["signer"] == signer).then(|| raw["decision"].clone())
        })
        .unwrap_or_else(|| panic!("missing durable {kind} for signer {signer}"))
}

fn read_view(
    f: &Fixture<'_>,
    signer: usize,
    observation: &SignerObservation,
    raw: &Value,
) -> DeliveryView {
    let services = &raw["services"];
    let reader = [ReaderId::Signer0, ReaderId::Signer1, ReaderId::Signer2][signer];
    let prefix: DerivedPrefix = read(&f.started, &observation.d_head_ref);
    let (native_hash, post_state_root) = prefix.rows.last().map_or_else(
        || {
            let genesis = prefix.genesis.as_ref().unwrap();
            (genesis.native_hash, genesis.state.root().unwrap())
        },
        |row| (row.native_hash, row.native_block.post_state_root),
    );
    let file =
        |name: &str| -> Option<FileRef> { serde_json::from_value(services[name].clone()).unwrap() };
    DeliveryView {
        reader,
        verified_l1: observation.l1_verified.clone(),
        d: Some(ChainTip {
            height: services["d_height"].as_u64().unwrap(),
            native_hash,
            origin: serde_json::from_value(services["d_origin"].clone()).unwrap(),
            prefix_ref: observation.d_head_ref.clone(),
            post_state_root,
        }),
        inbox_cursor: services["inbox_cursor"].as_u64(),
        cursor_written_at: serde_json::from_value(services["cursor_written_at"].clone()).unwrap(),
        pending_advance_bound: services["pending_bound"].as_u64(),
        pending_bound_through_block: services["bound_through"].as_u64(),
        pending_jobs_ref: file("jobs_ref"),
        l1_write_ready_ref: file("write_ready_ref"),
        batcher_ready_ref: file("batcher_ready_ref"),
        certifier_ready_ref: file("certifier_ready_ref"),
        da_ready_ref: file("da_ready_ref"),
        missing: serde_json::from_value(services["missing"].clone()).unwrap(),
    }
}

fn auth_report(f: &Fixture<'_>, region: RegionId, round: u64, count: usize) -> ProbeReport {
    let requests = (0..5)
        .map(|member| {
            let pid = Pid::new(region.get() * 5 + member).unwrap();
            probe::challenge(
                f.port.config.run_id,
                f.port.config.config_hash,
                pid,
                round,
                0,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let replies = requests
        .iter()
        .take(count)
        .map(|request| ProbeReply {
            pid: request.pid,
            challenge_bytes: request.challenge_bytes.clone(),
            signature: probe::sign(
                &PrivateKey::from_seed(303_000 + u64::from(request.pid.get())),
                request,
            ),
            received_us: request.close_us,
        })
        .collect();
    ProbeReport {
        region,
        round,
        requests,
        replies,
    }
}

/// Construct and persist a new input from this signer's previously staged
/// references. No Committee state is patched to create a decision.
fn delivery(
    f: &mut Fixture<'_>,
    signer: usize,
    tick: u64,
    q: u64,
    theta: u64,
    variant: Variation,
) -> (Delivery, GovernanceInput) {
    let raw = serde_json::to_value(&f.port.state.signers[signer]).unwrap();
    let mut obs: SignerObservation = serde_json::from_value(raw["observation"].clone()).unwrap();
    let mut view = read_view(f, signer, &obs, &raw);
    let at = f.at(theta, tick);
    let report = variant
        .report
        .map(|(region, round, count)| auth_report(f, RegionId::new(region).unwrap(), round, count));
    let mut clock: ClockMaterial = read(&f.started, &obs.clock_sample_and_lease_ref);
    clock.received_us = tick;
    clock.sample.as_of_tick_us = tick - 250;
    clock.sample.node_time_at_as_of_us = (tick - 250) as i64 + variant.offset;
    clock.sample.uncertainty_us = variant.uncertainty;
    clock.sample.sequence = at.event_id;
    clock.sample.request_id = at.event_id;
    clock.sample.lease_end_tick_us = variant.lease_until.unwrap_or(tick + 180_000);
    let mut tail: TailMaterial = read(&f.started, &obs.tail_ref);
    let mut history: HistoryMaterial = read(&f.started, &obs.history_policy_ref);
    let mut budget: SubmissionBudget =
        read(&f.started, obs.submission_budget_ref.as_ref().unwrap());
    budget.as_of_tick_us = tick;
    if let Some((min, max)) = variant.budget {
        budget.inclusion_min_s = min;
        budget.inclusion_max_s = max;
        budget.valid_until_us = 66 * SEC;
        budget.broadcast_by_us = 66 * SEC - 1;
        view.pending_bound_through_block = Some(max / 2);
    }
    let pc = Some(ReplayPosition {
        key_us: theta,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(q),
    });
    tail.pc = pc.clone();
    history.pc = pc.clone();
    let host = &mut f.port.host;
    let updated_tip = EspressoTip {
        q,
        theta_us: theta,
        prefix_ref: host.publish(signer, "boundary-ordering", json!({"q":q,"theta_us":theta})),
    };
    // Keep the byte identity of an already delivered q throughout redelivery.
    let updated_tip = obs
        .espresso_verified
        .filter(|old| old.q == q && old.theta_us == theta)
        .unwrap_or(updated_tip);
    obs.delivered_event.seq = at.event_id;
    obs.delivered_event.event_id = at.event_id;
    obs.delivered_event.source_seq = at.producer_seq;
    obs.delivered_event.produced_us = theta;
    obs.delivered_event.delivered_us = tick;
    obs.delivered_event.raw_ref = host.publish(
        signer,
        "boundary-observation",
        json!({
            "delivery":at, "signer":signer, "q":q, "theta_us":theta, "offset_us":variant.offset,
        }),
    );
    obs.clock_sample_and_lease_ref = host.publish(signer, "boundary-clock", clock);
    obs.espresso_advertised = Some(updated_tip.clone());
    obs.espresso_verified = Some(updated_tip);
    obs.q = Some(q);
    obs.theta_us = Some(theta);
    obs.replay_pc = pc;
    obs.tail_ref = host.publish(signer, "boundary-tail", tail);
    obs.submission_budget_ref = Some(host.publish(signer, "boundary-budget", budget));
    if let Some(report) = report {
        let reference = host.publish(signer, "boundary-probes", report);
        if !variant.retain_reports {
            obs.probe_round_refs.clear();
        }
        obs.probe_round_refs.push(reference);
    }
    let paths = variant
        .path
        .map(|(target, ready)| {
            let reference = host.publish(
                signer,
                "boundary-path",
                json!({"region":target,"ready":ready,"tick_us":tick}),
            );
            history.anchor_ready_refs[usize::from(target)] = ready.then_some(reference.clone());
            PublisherPath {
                region: RegionId::new(target).unwrap(),
                publisher_id: "shared-publisher".into(),
                endpoint_id: "fixture-outlet".into(),
                ready,
                observed_tick_us: tick,
                evidence_ref: reference,
            }
        })
        .into_iter()
        .collect();
    obs.history_policy_ref = host.publish(signer, "boundary-history", history);
    let input = GovernanceInput::Signer {
        observation: Box::new(obs),
        delivery: Some(Box::new(view)),
        publisher_paths: paths,
    };
    (at, input)
}

fn emit(
    f: &mut Fixture<'_>,
    signer: usize,
    tick: u64,
    q: u64,
    theta: u64,
    variant: Variation,
) -> Vec<GovernanceOutput> {
    let (at, input) = delivery(f, signer, tick, q, theta, variant);
    f.call(at, input)
}

fn two_ready(f: &mut Fixture<'_>, facts: Facts) {
    for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
        f.pair(q, theta, facts);
    }
}

#[test]
fn rs02_boundary_t02_frozen_g_exact_height_relation() {
    let public = PublicInputs::fixture().unwrap();
    for (name, d, why) in [
        ("lag", 0, None),
        ("equal", 1, None),
        ("one-over", 2, Some("HALTED_D_ADVANCED")),
    ] {
        let mut f = Fixture::new(&public, &format!("rs02-t02-{name}"), 28);
        let facts = Facts {
            d,
            ..Facts::halted(64)
        };
        two_ready(&mut f, facts);
        // Record a real repeated-tip input and consume its durable RS04 decision.
        let rows = f.install_snapshot(
            1,
            FixtureObservation {
                q: 3,
                theta: 63_500_000,
                facts,
                sampled_at: T + 1,
            },
        );
        let decision = decisions(&f, &rows, "signer_decision", 1);
        assert_eq!(decision["reason"]["kind"].as_str(), why);
        if why.is_some() {
            let tx = f.check_release(T, 68);
            assert_eq!(decision["reason"]["d_height"], 2);
            archive(
                &f,
                "assertions",
                json!({"d":d,"frozen_g":1,"original_tx":tx.tx_hash}),
            );
        } else {
            assert_eq!(decision["wait"], "NO_RESUME_REASON");
            no_submit(&f.poll(T + 20_000));
            assert!(f.port.state.requests.history.is_empty());
            archive(
                &f,
                "assertions",
                json!({"d":d,"frozen_g":1,"signed":0,"releases":0}),
            );
        }
    }
}

#[test]
fn rs02_boundary_t03_each_reader_unsafe_clock_and_age_edges() {
    let public = PublicInputs::fixture().unwrap();
    for signer in 0..3 {
        for (name, q_theta, change, want) in [
            (
                "negative-local-age",
                T - 999,
                Variation {
                    offset: -1_000,
                    ..Variation::default()
                },
                "ORDERING_STALE",
            ),
            (
                "one-second-plus-one",
                T - 999_001,
                Variation {
                    uncertainty: 1_000,
                    ..Variation::default()
                },
                "ORDERING_STALE",
            ),
            (
                "lease-end",
                T - 1_000,
                Variation {
                    lease_until: Some(T),
                    ..Variation::default()
                },
                "CLOCK_UNSAFE",
            ),
        ] {
            let mut f = Fixture::new(&public, &format!("rs02-t03-{name}-s{signer}"), 28);
            let facts = Facts {
                publisher: None,
                ..Facts::halted(64)
            };
            f.install_snapshot(
                signer,
                FixtureObservation {
                    q: 1,
                    theta: if name == "one-second-plus-one" {
                        62_500_000
                    } else {
                        63_490_000
                    },
                    facts,
                    sampled_at: if name == "one-second-plus-one" {
                        62_500_250
                    } else {
                        63_491_000
                    },
                },
            );
            let rows = emit(&mut f, signer, T, 2, q_theta, change);
            let decision = decisions(&f, &rows, "signer_decision", signer);
            assert_eq!(decision["wait"], want);
            assert_eq!(decision["sorting"], json!([]));
            no_submit(&f.poll(T));
            assert!(f.port.state.requests.history.is_empty());
        }
    }
}

#[test]
fn rs02_boundary_t04_ttl_no_candidate_and_checked_solver() {
    let public = PublicInputs::fixture().unwrap();
    for (name, tick, count, wait) in [
        ("ttl-equal", 63_600_000, 4, None),
        ("ttl-plus-one", 63_600_001, 4, Some("NO_TARGET_REGION")),
        ("no-candidate", 63_600_000, 0, Some("NO_TARGET_REGION")),
    ] {
        let mut f = Fixture::new(&public, &format!("rs02-t04-{name}"), 28);
        let facts = Facts {
            publisher: None,
            ..Facts::halted(64)
        };
        f.install_snapshot(
            0,
            FixtureObservation {
                q: 0,
                theta: 61_400_000,
                facts,
                sampled_at: 61_401_000,
            },
        );
        for (q, theta) in [(1, 63_450_000), (2, 63_500_000), (3, 63_550_000)] {
            no_submit(&emit(
                &mut f,
                0,
                theta + 1_000,
                q,
                theta,
                Variation {
                    report: Some((2, 61, count)),
                    ..Variation::default()
                },
            ));
        }
        let rows = emit(
            &mut f,
            0,
            tick,
            3,
            63_550_000,
            Variation {
                report: Some((2, 61, count)),
                path: Some((2, true)),
                ..Variation::default()
            },
        );
        let decision = decisions(&f, &rows, "signer_decision", 0);
        assert_eq!(decision["wait"].as_str(), wait);
        assert_eq!(decision["rounds"][0]["close_us"], 61_300_000);
        if wait.is_none() {
            assert_eq!(decision["intent"]["target_height"], 68);
        }
        no_submit(&f.poll(tick));
    }

    for (name, facts, expected) in [
        (
            "reversed",
            Facts {
                max: 62,
                ..Facts::halted(64)
            },
            Some("WINDOW_BUDGET"),
        ),
        (
            "off-slot",
            Facts {
                max: 65,
                ..Facts::halted(64)
            },
            Some("WINDOW_BUDGET"),
        ),
        (
            "time-overflow",
            Facts {
                max: u64::MAX,
                ..Facts::halted(64)
            },
            Some("WINDOW_BUDGET"),
        ),
        (
            "height-overflow",
            Facts {
                pending: Some(u64::MAX),
                ..Facts::halted(64)
            },
            Some("WINDOW_BUDGET"),
        ),
        (
            "strict-h-guard",
            Facts {
                pending: Some(65),
                ..Facts::halted(64)
            },
            Some("NO_TARGET_HEIGHT"),
        ),
        (
            "inclusive-time",
            Facts {
                pending: Some(64),
                ..Facts::halted(64)
            },
            None,
        ),
    ] {
        let mut f = Fixture::new(&public, &format!("rs02-t04-{name}"), 28);
        two_ready(&mut f, facts);
        let rows = f.install_snapshot(
            1,
            FixtureObservation {
                q: 3,
                theta: 63_500_000,
                facts,
                sampled_at: T + 1,
            },
        );
        let decision = decisions(&f, &rows, "signer_decision", 1);
        assert_eq!(decision["wait"].as_str(), expected);
        if name == "strict-h-guard" || name == "inclusive-time" {
            let solution = &decision["solution"];
            assert_eq!(
                solution["h_guard"],
                if expected.is_none() { 67 } else { 68 }
            );
            assert_eq!(solution["lower_time_us"], 78_000_000);
            assert_eq!(solution["upper_time_us"], 78_000_000);
            assert_eq!(solution["upper_height"], 68);
        }
        if expected.is_none() {
            f.check_release(T, 68);
        } else {
            no_submit(&f.poll(T + 20_000));
            assert!(f.port.state.requests.history.is_empty());
        }
    }
}

fn successor(f: &mut Fixture<'_>, selected: u8) -> TxIntent {
    let previous_q = f
        .port
        .state
        .signers
        .iter()
        .take(2)
        .map(|signer| {
            serde_json::to_value(signer).unwrap()["observation"]["q"]
                .as_u64()
                .unwrap()
        })
        .max()
        .unwrap();
    for (index, theta) in [65_450_000, 65_475_000, 65_500_000].into_iter().enumerate() {
        let q = previous_q + 1 + index as u64;
        for signer in 0..2 {
            no_submit(&emit(
                f,
                signer,
                theta + 1_000 + signer as u64 * 10_000,
                q,
                theta,
                Variation {
                    report: Some((selected, 65, 4)),
                    budget: Some((66, 68)),
                    path: Some((selected, true)),
                    ..Variation::default()
                },
            ));
        }
    }
    no_submit(&f.poll(65_511_000));
    f.check_release(65_511_000, 70)
}

fn attest_control(f: &mut Fixture<'_>, tx: &TxIntent, block: u64) {
    let identity = L1BlockRef {
        height: block,
        hash: Hash32::new([block as u8; 32]),
    };
    let source = f.port.host.publish(
        0,
        "boundary-fixture-receipt",
        json!({"layer":"component_receipt","block":identity,"hash":tx.tx_hash,"nonce":tx.nonce}),
    );
    let at = f.at(f.port.state.last_tick, f.port.state.last_tick);
    no_submit(&f.call(
        at,
        GovernanceInput::EnqueueReceipt(L1EnqueueReceipt {
            queue_seq: 1,
            tx_hash: tx.tx_hash,
            status: crate::m1_smoke::force_suite::types::L1EnqueueStatus::Queued,
        }),
    ));
    for (tick, stage) in [
        (block * 2 * SEC, L1Stage::Included),
        (block * 2 * SEC + 1_500_000, L1Stage::Finalized),
    ] {
        let at = f.at(tick, tick);
        no_submit(&f.call(
            at,
            GovernanceInput::Transaction(L1Transaction {
                lane: L1Lane::Governance,
                tx_hash: tx.tx_hash,
                nonce: tx.nonce,
                block: identity,
                timestamp_s: block * 2,
                transaction_index: 0,
                successful: true,
                stage,
                receipt_ref: source.clone(),
            }),
        ));
    }
    assert!(matches!(
        f.port.state.requests.active().unwrap().stage,
        Stage::Finalized(_)
    ));
}

#[test]
fn rs02_boundary_t05_two_signatures_rechecked_before_send_and_new_request() {
    let public = PublicInputs::fixture().unwrap();
    for stale in [true, false] {
        let label = if stale {
            "watermark"
        } else {
            "candidate-change"
        };
        let mut f = Fixture::new(&public, &format!("rs02-t05-{label}"), 28);
        let eligible = if stale { T } else { 63_581_000 };
        if stale {
            for (q, theta) in [(1, 62_026_000), (2, 62_276_000), (3, 62_526_000)] {
                f.pair(
                    q,
                    theta,
                    Facts {
                        publisher: None,
                        ..Facts::halted(64)
                    },
                );
            }
            f.refresh_before(T);
            no_submit(&emit(
                &mut f,
                0,
                T,
                4,
                63_500_000,
                Variation {
                    report: Some((2, 63, 4)),
                    path: Some((2, true)),
                    ..Variation::default()
                },
            ));
            no_submit(&emit(
                &mut f,
                1,
                T,
                3,
                62_526_000,
                Variation {
                    report: Some((2, 63, 4)),
                    path: Some((2, true)),
                    ..Variation::default()
                },
            ));
            no_submit(&f.poll(T));
        } else {
            let facts = Facts {
                publisher: None,
                ..Facts::halted(64)
            };
            for signer in 0..2 {
                f.install_snapshot(
                    signer,
                    FixtureObservation {
                        q: 0,
                        theta: 61_400_000,
                        facts,
                        sampled_at: 61_401_000,
                    },
                );
            }
            for (q, theta) in [(1, 63_450_000), (2, 63_500_000), (3, 63_550_000)] {
                for signer in 0..2 {
                    no_submit(&emit(
                        &mut f,
                        signer,
                        theta + 1_000 + signer as u64 * 10_000,
                        q,
                        theta,
                        Variation {
                            report: Some((2, if signer == 0 { 63 } else { 61 }, 4)),
                            ..Variation::default()
                        },
                    ));
                }
            }
            for signer in 0..2 {
                no_submit(&emit(
                    &mut f,
                    signer,
                    eligible,
                    3,
                    63_550_000,
                    Variation {
                        path: Some((2, true)),
                        ..Variation::default()
                    },
                ));
            }
            no_submit(&f.poll(eligible));
        }
        no_submit(&f.poll(eligible + SIGN_US));
        let old = f.port.state.requests.active().unwrap().clone();
        assert_eq!(old.signatures.len(), 2);
        assert!(matches!(old.stage, Stage::Signed));
        if !stale {
            no_submit(&emit(
                &mut f,
                1,
                eligible + 14_000,
                3,
                63_550_000,
                Variation {
                    report: Some((1, 63, 4)),
                    retain_reports: true,
                    path: Some((1, true)),
                    ..Variation::default()
                },
            ));
        }
        let rows = f.poll(eligible + SIGN_US + BROADCAST_US);
        no_submit(&rows);
        let s0 = decisions(&f, &rows, "broadcast_recheck", 0);
        let s1 = decisions(&f, &rows, "broadcast_recheck", 1);
        assert_eq!(s0["intent"]["enabled_mask"], 4);
        if stale {
            assert_eq!(s1["wait"], "ORDERING_STALE");
        } else {
            assert_eq!(s1["intent"]["enabled_mask"], 2);
            assert_eq!(s1["region"], 1);
        }
        let failed = &f.port.state.requests.history[&old.payload.request_id];
        assert_eq!(failed.signatures, old.signatures);
        assert!(matches!(&failed.stage,Stage::Abandoned(reason) if reason=="SEND_GUARD_LOST"));
        assert!(failed.prepared.is_none() && !failed.released && f.port.state.outbox.is_none());

        let tx = successor(&mut f, if stale { 2 } else { 1 });
        let new = f.port.state.requests.active().unwrap().clone();
        assert!(
            new.payload.request_id > old.payload.request_id
                && new.payload.control_seq > old.payload.control_seq
        );
        assert_ne!(new.digest, old.digest);
        assert_eq!(new.signatures.len(), 2);
        attest_control(&mut f, &tx, 33);
        archive(
            &f,
            "assertions",
            json!({
                "abandoned":{"id":old.payload.request_id,"seq":old.payload.control_seq,"digest":old.digest},
                "successor":{"id":new.payload.request_id,"seq":new.payload.control_seq,"digest":new.digest,
                    "hash":tx.tx_hash,"nonce":tx.nonce,"raw_ref":tx.raw_tx_ref},
                "layer":"component"
            }),
        );
    }
}

#[test]
fn rs02_boundary_t04_duplicate_member_and_conflicting_resume_digest() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "rs02-t04-request-guard", 28);
    for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
        no_submit(&f.observe(0, theta + 1_000, q, theta, Facts::halted(64)));
    }
    no_submit(&f.poll(63_511_000));
    let live = f.port.state.requests.active().unwrap();
    let mut request = live.clone();
    let valid = request.signatures[&0].clone();
    assert_eq!(request.sign(valid.clone()), Ok(false));
    let other = ControlRequest {
        control_seq: live.payload.control_seq + 1,
        ..live.payload
    };
    let other_digest = Hash32::new(
        fixed(
            &f.port
                .host
                .authority(json!({"op":"digest","request":other}))
                .unwrap(),
        )
        .unwrap(),
    );
    let wrong = f.port.sign(1, other, other_digest).unwrap();
    assert_eq!(request.sign(wrong.clone()), Err("WRONG_SIGNATURE_SUBJECT"));
    let mut duplicate_address = valid.clone();
    duplicate_address.signer = 1;
    assert_eq!(
        request.sign(duplicate_address.clone()),
        Err("DUPLICATE_GOVERNANCE_MEMBER")
    );
    assert_eq!(request.signatures.len(), 1);
    assert_eq!(request.stage, Stage::Proposed);
    assert!(f.port.state.outbox.is_none());
    archive(
        &f,
        "request-guard",
        json!({"proposal":request,"wrong_digest_proof":wrong,
        "duplicate_candidate":duplicate_address,"original_forwarded":0,
        "replay":"Ok(false)","wrong_digest":"WRONG_SIGNATURE_SUBJECT","duplicate_address":"DUPLICATE_GOVERNANCE_MEMBER"}),
    );
}

#[test]
fn rs02_boundary_x06_released_resume_retains_r2_policy_when_reachability_drops() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "rs02-x06-released-policy", 28);
    two_ready(&mut f, Facts::halted(64));
    let tx = f.check_release(T, 68);
    let old = f.port.state.requests.active().unwrap().clone();
    let ControlIntent::Resume(old_intent) = old.payload.intent else {
        panic!("missing Resume")
    };
    assert_eq!(old_intent.enabled_mask, 4);
    for (q, theta) in [(4, 64_310_000), (5, 64_340_000), (6, 64_370_000)] {
        for signer in 0..2 {
            let rows = emit(
                &mut f,
                signer,
                theta + 1_000 + signer as u64 * 10_000,
                q,
                theta,
                Variation {
                    report: Some((2, 64, 3)),
                    ..Variation::default()
                },
            );
            let decision = decisions(&f, &rows, "signer_decision", signer);
            assert_eq!(decision["rounds"][0]["distinct_replies"], 3);
            if q == 6 {
                assert_eq!(decision["wait"], "NO_TARGET_REGION");
            }
        }
    }
    let reconcile = f.poll(64_381_000);
    no_submit(&reconcile);
    assert!(
        reconcile
            .iter()
            .any(|r| matches!(r, GovernanceOutput::Reconcile(tx0)
        if tx0.tx_hash==tx.tx_hash && tx0.nonce==tx.nonce && tx0.raw_tx_ref==tx.raw_tx_ref))
    );
    assert_eq!(f.port.state.requests.active().unwrap(), &old);
    attest_control(&mut f, &tx, 33);
    let final_before = f.port.state.requests.active().unwrap().clone();
    assert_eq!(final_before.payload, old.payload);
    assert_eq!(final_before.digest, old.digest);
    assert_eq!(f.port.state.requests.history.len(), 1);
    archive(
        &f,
        "assertions",
        json!({"scope":"released_request_reducer","old":old,
        "finalized":final_before,"original_hash":tx.tx_hash,"raw_ref":tx.raw_tx_ref,
        "question":"policy and outbox only; native Final and public cutoff require separate evidence"}),
    );
}

/// Each sign operation goes to that member's own actual codec process.
/// Delivery is gated separately by the test event queue.
struct MemberProcesses {
    root: PathBuf,
    main: FixtureHost,
    workers: [Option<FixtureHost>; 3],
}

impl MemberProcesses {
    fn start(root: &Path, config: Hash32, domain: AuthorityDomain, generation: u64) -> Self {
        fs::create_dir_all(root).unwrap();
        let authority = hex(&domain.authority);
        let workers = std::array::from_fn(|member| {
            Some(FixtureHost::start(
                &root.join(format!("member-{member}-g{generation}")),
                config,
                &authority,
            ))
        });
        let main = FixtureHost::start(root, config, &authority);
        let pids: [u32; 3] =
            std::array::from_fn(|member| workers[member].as_ref().unwrap().child.id());
        durable_file(
            &root.join(format!("process-start-g{generation}.json")),
            &serde_json::to_vec(&json!({
                "main": main.child.id(), "members": pids, "generation": generation,
            }))
            .unwrap(),
        )
        .unwrap();
        Self {
            root: root.into(),
            main,
            workers,
        }
    }

    fn stop(&mut self, member: usize, round: u64) {
        let mut worker = self.workers[member].take().unwrap();
        let pid = worker.child.id();
        worker.child.kill().unwrap();
        let status = worker.child.wait().unwrap();
        assert!(!status.success());
        durable_file(
            &self
                .root
                .join(format!("member-{member}-exit-g{round}.json")),
            &serde_json::to_vec(
                &json!({"member":member,"pid":pid,"status":status.to_string(),"generation":round}),
            )
            .unwrap(),
        )
        .unwrap();
    }

    fn receive(&mut self, fixture: &Fixture<'_>, signer: usize) {
        assert!(self.workers[signer].is_some());
        for path in &fixture.port.host.visible[signer] {
            let rel = path.strip_prefix(&fixture.started).unwrap();
            let destination = self.root.join(rel);
            if !destination.exists() {
                fs::copy(path, &destination).unwrap();
            }
            self.main.visible[signer].insert(destination);
        }
    }
}

impl Host for MemberProcesses {
    fn read_signer(&self, signer: u8, reference: &FileRef) -> PortResult<Vec<u8>> {
        self.main.read_signer(signer, reference)
    }
    fn authority(&mut self, command: Value) -> PortResult<Value> {
        if command["op"] != "sign" {
            return self.main.authority(command);
        }
        let member = command["signer"].as_u64().unwrap() as usize;
        let worker = self.workers[member]
            .as_mut()
            .ok_or_else(|| problem("sign dispatched to a stopped member"))?;
        let result = worker.authority(command.clone())?;
        let request = command["request"]["request_id"].as_u64().unwrap();
        let tag = format!("signer-call-{member}-{request}.json");
        durable_file(
            &self.root.join(tag),
            &serde_json::to_vec(&json!({
                "signer":member,"pid":worker.child.id(),"command":command,"observation":result
            }))?,
        )?;
        Ok(result)
    }
    fn force_assessment(
        &self,
        signer: u8,
        tick_us: u64,
        send_in_us: u64,
    ) -> PortResult<Option<ForceAssessment>> {
        self.main.force_assessment(signer, tick_us, send_in_us)
    }
    fn nonce(&self) -> PortResult<Option<u64>> {
        self.main.nonce()
    }
    fn control_position(
        &self,
        tx: &L1Transaction,
        request: ControlRequest,
    ) -> PortResult<Option<L1Position>> {
        self.main.control_position(tx, request)
    }
    fn control_replay(&self, reference: &FileRef) -> PortResult<ControlReplay> {
        self.main.control_replay(reference)
    }
}

fn member_call(
    root: &Path,
    reducer: &mut Committee<'_, MemberProcesses>,
    at: Delivery,
    input: GovernanceInput,
) -> Vec<GovernanceOutput> {
    let rows = reducer.step(at, input).unwrap();
    let kept = rows.iter().map(|row| match row {
        GovernanceOutput::Evidence(reference) => json!({"evidence":reference}),
        GovernanceOutput::Submit(tx) | GovernanceOutput::Reconcile(tx) => json!({
            "kind": if matches!(row,GovernanceOutput::Submit(_)) { "submit" } else { "reconcile" },
            "id":tx.action_id,"hash":tx.tx_hash,"nonce":tx.nonce,"raw_ref":tx.raw_tx_ref,"request_ref":tx.request_or_job_ref,
        }),
        GovernanceOutput::WakeAt(tick) => json!({"wake":tick}),
        GovernanceOutput::Probe(row) => json!({"probe": row}),
    }).collect::<Vec<_>>();
    durable_file(
        &root.join(format!("result-{:05}.json", at.event_id)),
        &serde_json::to_vec(&json!({"delivery":at,"outputs":kept})).unwrap(),
    )
    .unwrap();
    rows
}

#[test]
fn rs02_boundary_x04_signer_process_exit_and_single_request_reopen() {
    let public = PublicInputs::fixture().unwrap();
    for alive in [1usize, 2] {
        let mut f = Fixture::new(&public, &format!("rs02-x04-{alive}-alive/inputs"), 28);
        for signer in 0..3 {
            f.install_snapshot(
                signer,
                FixtureObservation {
                    q: 0,
                    theta: 62_900_000,
                    sampled_at: 62_911_000,
                    facts: Facts::halted(64),
                },
            );
        }
        let scope = f.started.parent().unwrap().join("committee");
        let config = || Config {
            public: &public.config,
            registry: &public.registry,
            run_id: Hash32::new([42; 32]),
            config_hash: f_config(),
            probe_origin_us: 0,
            sequence_window_blocks: 28,
        };
        let domain = f.port.binding.domain;
        let mut actors = MemberProcesses::start(&scope, config().config_hash, domain, 1);
        for stopped in alive..3 {
            actors.stop(stopped, 1);
        }
        let mut reducer = Committee::open(config(), domain, actors, &scope).unwrap();
        for (q, theta) in [(1, 63_400_000), (2, 63_450_000), (3, 63_500_000)] {
            for signer in 0..alive {
                let (at, input) = delivery(
                    &mut f,
                    signer,
                    theta + 1_000 + signer as u64 * 10_000,
                    q,
                    theta,
                    Variation {
                        report: Some((2, 63, 4)),
                        path: Some((2, true)),
                        ..Variation::default()
                    },
                );
                reducer.host.receive(&f, signer);
                no_submit(&member_call(&scope, &mut reducer, at, input));
            }
        }
        for t in [T, T + SIGN_US] {
            let at = f.at(t, t);
            no_submit(&member_call(
                &scope,
                &mut reducer,
                at,
                GovernanceInput::Poll,
            ));
        }
        let prior = reducer.state.requests.active().unwrap().clone();
        assert_eq!(prior.signatures.len(), alive);
        if alive == 1 {
            for t in [T + 20_000, 64_000_000, 64_600_000] {
                let at = f.at(t, t);
                no_submit(&member_call(
                    &scope,
                    &mut reducer,
                    at,
                    GovernanceInput::Poll,
                ));
            }
            assert!(reducer.state.outbox.is_none());
            assert!(
                reducer
                    .state
                    .requests
                    .history
                    .values()
                    .all(|p| !p.released && p.finalized.is_none())
            );
            durable_file(&scope.join("observation-closed.json"),&serde_json::to_vec(&json!({
                "stopped_members":[1,2],"last_tick_us":reducer.state.last_tick,"state":reducer.state,
                "submit_events":0,"scope":"component"
            })).unwrap()).unwrap();
        } else {
            let first = f.at(T + 20_000, T + 20_000);
            let first_rows = member_call(&scope, &mut reducer, first, GovernanceInput::Poll);
            let tx = first_rows
                .into_iter()
                .find_map(|row| match row {
                    GovernanceOutput::Submit(tx) => Some(tx),
                    _ => None,
                })
                .expect("two live member processes release one request");
            let before = reducer.state.requests.active().unwrap().clone();
            assert_eq!(
                before.signatures.keys().copied().collect::<Vec<_>>(),
                [0, 1]
            );
            for member in 0..2 {
                reducer.host.stop(member, 1);
            }
            drop(reducer);
            let mut actors = MemberProcesses::start(&scope, config().config_hash, domain, 2);
            actors.stop(2, 2);
            let mut restarted = Committee::open(config(), domain, actors, &scope).unwrap();
            assert_eq!(restarted.state.requests.active().unwrap(), &before);
            let at = f.at(T + 120_000, T + 120_000);
            let rows = member_call(&scope, &mut restarted, at, GovernanceInput::Poll);
            no_submit(&rows);
            assert!(
                rows.iter()
                    .any(|row| matches!(row,GovernanceOutput::Reconcile(known)
                if known.action_id==tx.action_id && known.tx_hash==tx.tx_hash
                    && known.nonce==tx.nonce && known.raw_tx_ref==tx.raw_tx_ref))
            );
            durable_file(&scope.join("reopen-identity.json"),&serde_json::to_vec(&json!({
                "request":prior.payload,"digest":prior.digest,"hash":tx.tx_hash,
                "nonce":tx.nonce,"bytes_ref":tx.raw_tx_ref,"stopped_member":2,"scope":"component"
            })).unwrap()).unwrap();
        }
    }
}

fn f_config() -> Hash32 {
    Hash32::new(
        decode_fixed(
            "0x20708d5ceb552500266afed4fe7bbd0da5162ac91c95b3d718a893b71613b3ee",
            "existing RESUME fixture configuration",
        )
        .unwrap(),
    )
}

#[test]
#[ignore = "uses the sealed R2 h69 proof and PELG from the RS02 component archive"]
fn rs02_boundary_x06_native_final_subject_from_archive() {
    use crate::{
        m1_smoke::profile::{fixture_key, namespace},
        native_config::NativeScheme,
    };
    use commonware_codec::{Copying, Decode};
    use commonware_consensus::simplex::types::{Finalization, Finalize};
    use commonware_cryptography::{certificate::Verifier, sha256::Digest as NativeDigest};
    use commonware_parallel::Sequential;
    use commonware_utils::iter::NonEmpty;
    use rand_chacha::ChaCha20Rng;
    use rand_core::SeedableRng;

    let public = PublicInputs::fixture().unwrap();
    let f = Fixture::new(&public, "rs02-x06-native-original", 28);
    let root =
        PathBuf::from(std::env::var_os("RS02_R2_ORIGINAL").expect("original R2 archive path"));
    let raw = fs::read(root.join("regional/69-result.bin")).unwrap();
    let bridge = poc_publication_bridge::BridgeResult::decode_store(&raw).unwrap();
    let result = bridge.result();
    let region = result.descriptor.plan.region;
    assert_eq!(region.get(), 2);
    assert_eq!(result.block.metadata.height, 69);
    let plans = public.plans().unwrap();
    let participants = plans.registry().participants(region);
    let ns = namespace(&result.descriptor);
    let verifier = NativeScheme::verifier(&ns, participants.clone());
    let proof = Finalization::<NativeScheme, NativeDigest>::decode_cfg(
        Copying(&result.final_proof),
        &verifier.certificate_codec_config(),
    )
    .unwrap();
    assert!(proof.verify(&mut ChaCha20Rng::from_seed(ns), &verifier, &Sequential));
    let mut signers = (10..13).map(|pid| {
        NativeScheme::signer(
            &ns,
            participants.clone(),
            fixture_key(Pid::new(pid).unwrap()),
        )
        .unwrap()
    });
    let first = signers.next().unwrap();
    let votes = NonEmpty::new(
        Finalize::sign(&first, proof.proposal.clone()).unwrap(),
        signers.map(|actor| Finalize::sign(&actor, proof.proposal.clone()).unwrap()),
    );
    let three = Finalization::from_owned_finalizes(&first, votes, &Sequential);
    let accepted = three
        .as_ref()
        .is_ok_and(|proof| proof.verify(&mut ChaCha20Rng::from_seed(ns), &verifier, &Sequential));
    assert!(!accepted);

    let pelg = fs::read(root.join("raw/upstream/espresso/q00000275.pelg")).unwrap();
    let (source, row) = sim_espresso::decode_finalized(&pelg).unwrap();
    assert_eq!(
        row.proposal.messages,
        poc_publication_bridge::publication_messages(&bridge, &source).unwrap()
    );
    assert_eq!(row.finalized_at_us.0, 79_280_000);
    archive(
        &f,
        "native-threshold",
        json!({
            "original_candidate":"40b9f96b820248492f7f86049e670a8fdd65077e",
            "original_root":root,"bridge_sha256":poc_types::hex(&Sha256::digest(&raw)),
            "pelg_sha256":poc_types::hex(&Sha256::digest(&pelg)),
            "result_key":bridge.key(),"height":69,"region":2,"three_verified":accepted,
            "three_assembly":match three { Ok(_) => "assembled but rejected".to_owned(), Err(error)=>format!("{error:?}") },
            "original_four_verified":true,"q":row.proposal.q,"theta_us":row.proposal.theta_us.0,
            "scope":"one archived native subject, not a Hub participation fault",
        }),
    );
}
