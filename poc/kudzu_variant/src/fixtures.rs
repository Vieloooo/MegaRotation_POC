use super::*;
fn small() -> Config {
    Config {
        topology: "r2".into(),
        mode: "full".into(),
        bytes: 4096,
        blocks: 3,
        window: 3,
        seed: 42,
        pace_us: 10_000,
        grid_us: 10_000,
        exec_us: 250,
        mbps: 1000,
        timeout_us: 200_000,
        silent: 0,
        withhold: 0,
    }
}

#[test]
fn overlapping_offers_and_threshold_fallback() {
    for silent in [1, 2] {
        let c = Config { silent, ..small() };
        let t = simulate(c.clone());
        assert!(t.finished && t.resolved_ns.is_some());
        assert!(t.rows[1].issue.unwrap() < t.rows[0].complete[0].unwrap());
        for row in &t.rows {
            for i in 0..c.live() {
                assert!(row.pc[i].unwrap() <= row.ready[i].unwrap());
                assert!(row.ac[i].unwrap() <= row.ready[i].unwrap());
                assert!(row.ready[i].unwrap() <= row.complete[i].unwrap());
                assert_eq!(row.fast[i].is_some(), silent == 1);
                assert!(row.slow[i].is_some() && row.cover[i].is_some());
                assert!(row.tc[i].is_none());
            }
            assert!(row.cover[c.live()..].iter().all(Option::is_none));
        }
    }
}

#[test]
fn missing_ancestor_stops_descendants_but_all_timers_continue() {
    let c = Config {
        mode: "coded".into(),
        withhold: 1,
        blocks: 4,
        window: 2,
        ..small()
    };
    let t = simulate(c);
    assert!(t.finished && t.resolved_ns.is_some());
    assert!(t.rows[0].pc[0].is_some() && t.rows[0].ac[0].is_none());
    assert!(t.rows[1].pc[0].is_some() && t.rows[1].ac[0].is_some());
    assert!(t.rows[2].issue.is_none() && t.rows[3].issue.is_none());
    for row in &t.rows {
        assert!(row.cover.iter().all(Option::is_none));
        assert!(row.ready.iter().all(Option::is_none));
        assert!(row.tc.iter().all(Option::is_some));
    }
}

#[test]
fn serial_gate_and_execution_floor() {
    let c = Config {
        blocks: 2,
        window: 1,
        ..small()
    };
    let t = simulate(c.clone());
    assert!(t.finished);
    assert_eq!(t.rows[1].issue, t.rows[0].complete[0]);
    let t = simulate(Config {
        window: 2,
        exec_us: 30_000,
        ..c
    });
    assert_eq!(t.rows[1].issue, Some(30_000_000));
}
