use super::*;
use serde_json::Value;

fn sample() -> Node {
    let cfg = Config {
        blocks: 3,
        ..Config::default()
    };
    let mut keys = crypto::committee(&cfg.cid());
    Node::new(cfg, 0, keys.remove(0), Default::default())
}

fn run(args: &str) -> Value {
    let mut c = Config::parse(args.split_whitespace().map(str::to_string)).unwrap();
    c.cutoff_ms = 600;
    let d = simulate(c);
    assert!(d["complete"].as_bool().unwrap(), "{d}");
    assert_eq!(d["invalid"], 0);
    d
}

#[test]
fn qualified_parent_and_late_ancestor_release() {
    let mut t = sample();
    t.cfg.ac_delay_us = 1234;
    let mut leaves = vec![];
    // Earlier NC was obtained, but its qualifying AC is missing.
    for v in 1..=3 {
        let leaf = [v as u8; 32];
        leaves.push(leaf);
        let h = Header {
            v,
            parent: v - 1,
            ph: t.rounds[&(v - 1)].id,
            k: v,
            p: 1,
            index: v,
            bytes: t.cfg.bytes,
            leaf,
            root: payload::root(&leaves),
            data: ZERO,
            coded: false,
            append: payload::consistency(&leaves, v as usize - 1),
            opening: payload::inclusion(&leaves, v as usize - 1),
        };
        let id = h.digest(t.domain);
        t.trace.lock().unwrap().proposed(&h, id, 3, v);
        let r = Round {
            header: Some(h),
            id,
            available: v != 1,
            valid: true,
            notarized: true,
            ..Round::default()
        };
        t.rounds.insert(v, r);
    }
    t.arm();
    assert_eq!(t.debt(3), (3, 3 * t.cfg.bytes as u64, 1));
    assert!(!t.allowed(3));
    t.cfg.window = 3;
    assert!(t.allowed(3));
    t.cfg.byte_limit = 2 * t.cfg.bytes as u64;
    assert!(!t.allowed(3));
    t.progress(1);
    assert_eq!(t.cursor, 1);
    assert!(!t.rounds[&3].qualified);
    assert!(!t.log.signed.contains_key(&(3, FINAL)));
    t.set_available(1);
    t.progress(1);
    assert!(t.rounds[&3].qualified);
    assert_eq!(t.cursor, 4);
    for i in 0..11 {
        t.rounds.get_mut(&3).unwrap().votes[(FINAL - NOTAR) as usize].add(i, b"checked");
    }
    t.progress(3);
    assert_eq!(t.decided, 3);
    assert_eq!(t.trace.lock().unwrap().views[&1].fc_view, Some(3));
    t.decide(1);
    assert_eq!(t.decided, 3);
}

#[test]
fn certificates_count_distinct_signers_on_each_subject() {
    let mut set = Votes::default();
    for i in 0..10 {
        assert!(set.add(i, b"already verified"));
    }
    assert!(!set.add(0, b"repeated"));
    assert!(!set.has(Q));
    assert!(set.add(10, b"verified"));
    assert!(set.has(Q));
    let mut t = sample();
    t.step(0, Input::Start);
    t.step(0, Input::Timer(timer(1, BUILD)));
    let r = t.rounds.get_mut(&1).unwrap();
    r.header.as_mut().unwrap().coded = true;
    let stores = &mut r.votes[(STORE - NOTAR) as usize];
    for i in 0..9 {
        stores.add(i, b"verified");
    }
    assert!(!r.stored());
    for i in 0..4 {
        r.votes[(LINK - NOTAR) as usize].add(i, b"verified");
    }
    assert!(!r.stored());
    r.votes[(LINK - NOTAR) as usize].add(4, b"verified");
    assert!(r.stored());
    r.votes[(STORE - NOTAR) as usize].signatures.remove(&0);
    assert!(!r.stored());
}

#[test]
fn retry_never_truncates_longest_vote_or_double_signs() {
    let mut log = Journal::default();
    let (a, b, c, z) = ([1; 32], [2; 32], [3; 32], [4; 32]);
    assert!(log.extend_lock(&[a, b, c]));
    log.record(3, NOTAR, c);
    assert!(log.permits(1, DUMMY));
    log.record(1, DUMMY, ZERO);
    let mut restored = log.clone();
    assert!(!restored.permits(1, FINAL));
    assert!(!restored.permits(2, NOTAR));
    assert!(restored.permits(2, FINAL));
    restored.record(2, FINAL, b);
    assert!(!restored.permits(2, DUMMY));
    assert!(restored.extend_lock(&[a]));
    assert!(!restored.extend_lock(&[a, z]));
    assert!(restored.extend_lock(&[a, b, c]));
    assert!(restored.extend_lock(&[a, b, c, z]));
}

#[test]
fn expired_timers_survive_late_callbacks_and_expiry_wins_ties() {
    for late in 0..=1 {
        let mut t = sample();
        t.step(0, Input::Start);
        t.step(1, Input::Timer(timer(1, BUILD)));
        assert_eq!(t.issued, 1);
        t.rounds.get_mut(&1).unwrap().notarized = true;
        t.step(t.deadline + late, Input::Timer(timer(1, RELEASE_AC)));
        assert!(t.log.signed.contains_key(&(1, DUMMY)));
        assert!(!t.log.signed.contains_key(&(1, FINAL)));
    }
}
#[test]
fn unrecoverable_parent_prevents_implicit_finality_and_retries_same_positions() {
    let d = run("--blocks 4 --mode os-full --timeout-us 40000 --withhold-view 1 --window 2");
    let lost = d["displaced"].as_array().unwrap();
    assert_eq!(lost.len(), 2);
    assert!(lost[0]["nc_ns"].is_number());
    assert!(lost[0]["ac_ns"].is_null());
    assert!(lost[1]["ac_ns"].is_number());
    assert!(lost.iter().all(|r| r["final_ns"].is_null()));
    assert_eq!(d["rows"][0]["view"], 3);
    assert_eq!(d["rows"][0]["parent_view"], 0);
    assert!(d["dummy_ns"]["2"].is_number());
}
#[test]
fn prestore_tail_and_early_headers() {
    let d = run("--blocks 3 --mode os-coded --tail 1 --lease 3 --window 2 --ac-delay-us 18000");
    let r = &d["rows"];
    assert!(r[0]["nc_ns"].as_u64() < r[0]["ac_ns"].as_u64());
    assert!(r[1]["proposal_ns"].as_u64() >= r[0]["ac_ns"].as_u64());
    assert_eq!(r[2]["charge"], 0);
    assert!(r[2]["prestore_ns"].is_number());
    assert!(r[2]["ac_ns"].as_u64() <= r[2]["proposal_ns"].as_u64());
}
#[test]
fn repeatable_virtual_times_and_no_hidden_full_body() {
    let args = "--mode os-full --blocks 3 --window 2 --ac-delay-us 18000";
    let a = run(args);
    assert_eq!(a, run(args));
    assert!(a["rows"][1]["proposal_ns"].as_u64() < a["rows"][0]["ac_ns"].as_u64());
    assert!(a["rows"][0]["body_by_node_ns"][14].is_null());
    assert!(a["rows"][0]["decision_by_node_ns"][14].is_number());
}

#[test]
fn lookahead_is_opt_in_and_domain_separated() {
    let config = |s: &str| Config::parse(s.split_whitespace().map(str::to_string));
    for args in [
        "--lookahead 0",
        "--lookahead 3",
        "--mode full --lookahead 2",
        "--mode coded --lookahead 2",
    ] {
        assert!(config(args).is_err());
    }
    let one = config("--lookahead 1").unwrap();
    assert_eq!(one.cid(), Config::default().cid());
    assert!(
        serde_json::to_value(&one)
            .unwrap()
            .get("lookahead")
            .is_none()
    );
    let two = config("--lookahead 2").unwrap();
    assert_ne!(one.cid(), two.cid());
    let a = crypto::committee(&one.cid());
    let b = crypto::committee(&two.cid());
    let sig = a[1].sign(Kind::Dummy, 1, 0, ZERO);
    assert!(!b[0].verify(1, Kind::Dummy, 1, 0, ZERO, &sig));
}

#[test]
fn preview_waits_for_local_nc_and_retains_its_offer() {
    let cfg = Config {
        lookahead: 2,
        blocks: 3,
        window: 3,
        ..Config::default()
    };
    let mut keys = crypto::committee(&cfg.cid());
    let mut t = Node::new(cfg, 0, keys.remove(0), Default::default());
    t.step(0, Input::Start);
    t.step(0, Input::Timer(timer(1, BUILD)));
    assert!(t.candidate().is_none()); // H1 has not executed.
    t.step(MS / 4, Input::Timer(timer(1, EXECUTE)));
    let deadline = t.deadline;
    t.cfg.byte_limit = t.cfg.bytes as u64;
    assert!(t.candidate().is_none());
    t.cfg.byte_limit *= 3;
    t.cfg.window = 1;
    assert!(t.candidate().is_none());
    t.cfg.window = 3;
    t.step(10 * MS, Input::Timer(timer(2, BUILD)));
    assert_eq!(t.issued, 2);
    let offered = t.path(2);
    assert_eq!(t.log.longest, offered[..1]);
    assert_eq!(t.log.offered, offered);
    let mut recovered = t.log.clone();
    assert!(Journal::retain_prefix(
        &mut recovered.offered,
        &offered[..1]
    ));
    assert!(!Journal::retain_prefix(
        &mut recovered.offered,
        &[offered[0], ZERO]
    ));
    let id = t.rounds[&1].id;
    let vote = |i: usize| {
        Input::Receive(
            i,
            frame(NOTAR, 1, id, &keys[i - 1].sign(Kind::Notar, 1, 0, id)),
        )
    };
    for i in 1..=9 {
        t.step(14 * MS, vote(i));
    }
    t.step(14 * MS, vote(9)); // 10 distinct including the leader
    assert!(!t.rounds[&1].notarized);
    assert!(!t.rounds[&2].executing);
    assert!(!t.log.signed.contains_key(&(2, NOTAR)));
    assert!(!t.log.signed.contains_key(&(2, STORE)));
    assert!(t.candidate().is_none());
    // The 11th distinct vote alone wakes the buffered proposal.
    t.step(15 * MS, vote(10));
    assert!(t.rounds[&1].notarized);
    assert!(t.rounds[&2].executing);
    assert_eq!(t.trace.lock().unwrap().views[&2].vote[0], Some(15 * MS));
    assert_eq!(t.rounds[&2].received, 10 * MS);
    assert_eq!(t.deadline, deadline);
    assert_eq!(t.log.longest, offered);
    assert!(t.candidate().is_none()); // H2 still executing
    t.step(15 * MS + MS / 4, Input::Timer(timer(2, EXECUTE)));
    assert_eq!(t.candidate().unwrap().0, 3);
}

#[test]
fn split_lease_overlaps_headers_but_never_notarize_votes() {
    let args = "--topology r2 --mode os-coded --blocks 5 --window 2";
    let base = run(args);
    assert_eq!(base, run(&format!("{args} --lookahead 1")));
    let input = format!("{args} --lookahead 2");
    let preview = run(&input);
    assert_eq!(preview, run(&input));
    let rows = preview["rows"].as_array().unwrap();
    assert!(rows[1]["proposal_ns"].as_u64().unwrap() < rows[0]["nc_ns"].as_u64().unwrap());
    for pair in rows.windows(2) {
        let (p, c) = (&pair[0], &pair[1]);
        assert!(p["leader_executed_ns"].as_u64().unwrap() <= c["proposal_ns"].as_u64().unwrap());
        for i in 0..N {
            let nc = p["nc_by_node_ns"][i].as_u64().unwrap();
            assert!(c["vote_by_node_ns"][i].as_u64().unwrap() >= nc);
        }
    }
}

#[test]
fn withheld_preview_retries_after_both_dummies() {
    let d = run(
        "--mode os-full --topology r2 --blocks 4 --timeout-us 60000 --withhold-view 1 --lookahead 2 --window 2",
    );
    let lost = d["displaced"].as_array().unwrap();
    assert_eq!(lost.len(), 2);
    assert!(lost[1]["proposal_ns"].as_u64().unwrap() < lost[0]["nc_ns"].as_u64().unwrap());
    assert!(lost[0]["ac_ns"].is_null() && lost[1]["ac_ns"].is_number());
    for (i, r) in lost.iter().enumerate() {
        assert!(
            r["decision_by_node_ns"]
                .as_array()
                .unwrap()
                .iter()
                .all(Value::is_null)
        );
        assert_eq!(r["leaf"], d["rows"][i]["leaf"]);
        assert!(
            d["dummy_ns"][(i + 1).to_string()].as_u64().unwrap()
                <= d["rows"][0]["proposal_ns"].as_u64().unwrap()
        );
    }
    assert_eq!(d["rows"][0]["view"], 3);
    assert_eq!(d["rows"][0]["parent_view"], 0);
}
