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
