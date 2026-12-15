//! One fixed lease. All time fields in the trace are virtual nanoseconds.
#[cfg(test)]
mod fixtures;
mod protocol;
mod slot;
mod wire;

use serde::{Deserialize, Serialize};
use simplex_variant::{crypto, network, payload};
use std::sync::{Arc, Mutex};

const N: usize = 15;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    topology: String,
    mode: String,
    bytes: usize,
    blocks: usize,
    window: usize,
    seed: u64,
    pace_us: u64,
    grid_us: u64,
    exec_us: u64,
    mbps: u64,
    timeout_us: u64,
    silent: usize,
    withhold: usize,
}
impl Config {
    fn check(&self) {
        assert!(matches!(self.topology.as_str(), "r1" | "r2"));
        assert!(matches!(self.mode.as_str(), "full" | "coded"));
        assert!((1..=1_000_000).contains(&self.bytes));
        assert!((1..=1000).contains(&self.blocks));
        assert!((1..=self.blocks).contains(&self.window));
        assert!(self.withhold <= self.blocks && self.silent <= 4);
        assert!((1..=100_000).contains(&self.mbps));
        assert!((1..=60_000_000).contains(&self.timeout_us));
        assert!(
            self.pace_us <= 1_000_000
                && (1..=10_000).contains(&self.grid_us)
                && self.exec_us <= 1_000_000
        );
    }
    fn deadline(&self, i: usize) -> u64 {
        (self.timeout_us + (i as u64 - 1) * self.pace_us) * 1000
    }
    fn split(&self) -> bool {
        self.topology == "r2"
    }
    fn coded(&self) -> bool {
        self.mode == "coded"
    }
    fn live(&self) -> usize {
        N - self.silent
    }
}
type Times = [Option<u64>; N];
#[derive(Default, Serialize)]
struct Row {
    index: usize,
    issue: Option<u64>,
    pc: Times,
    ac: Times,
    ready: Times,
    complete: Times,
    fast: Times,
    slow: Times,
    tc: Times,
    cover: Times,
}
#[derive(Serialize)]
struct Report {
    config: Config,
    finished: bool,
    elapsed_ns: u64,
    observed_until_ns: u64,
    resolved_ns: Option<u64>,
    wire_bytes: u64,
    leader_bytes: u64,
    control_bytes: u64,
    rows: Vec<Row>,
    #[serde(skip)]
    done: usize,
}
fn simulate(cfg: Config) -> Report {
    cfg.check();
    let mut namespace = b"OK-1/one-lease/v1/".to_vec();
    // Workload faults and observability settings never change the vote namespace.
    namespace.extend((cfg.blocks as u64).to_be_bytes());
    namespace.extend((cfg.bytes as u64).to_be_bytes());
    namespace.extend(cfg.grid_us.to_be_bytes());
    namespace.extend(cfg.pace_us.to_be_bytes());
    namespace.extend(cfg.timeout_us.to_be_bytes());
    namespace.push(cfg.coded() as u8);
    let cid = payload::hash(&namespace);
    let trace = Arc::new(Mutex::new(Report {
        config: cfg.clone(),
        finished: false,
        elapsed_ns: 0,
        observed_until_ns: 0,
        resolved_ns: None,
        wire_bytes: 0,
        leader_bytes: 0,
        control_bytes: 0,
        rows: (1..=cfg.blocks)
            .map(|index| Row {
                index,
                ..Row::default()
            })
            .collect(),
        done: 0,
    }));
    let machines = crypto::committee(&namespace)
        .into_iter()
        .enumerate()
        .map(|(id, key)| protocol::Node::new(id, key, cid, cfg.clone(), trace.clone()))
        .collect();
    let cutoff = cfg.deadline(cfg.blocks) + 5_000_000_000;
    // Observe through a fixed horizon even after all fast decisions.
    assert!(!network::run(
        machines,
        cfg.split(),
        cfg.seed,
        cfg.mbps,
        cutoff
    ));
    let mut report = Arc::into_inner(trace).unwrap().into_inner().unwrap();
    report.observed_until_ns = cutoff;
    report.finished = report.done == cfg.live();
    // A cut may be available before a direct decision. Track the time at
    // which every active observer has Complete or TC on all attempts.
    report.resolved_ns = report
        .rows
        .iter()
        .flat_map(|row| {
            (0..cfg.live()).map(move |i| [row.complete[i], row.tc[i]].into_iter().flatten().min())
        })
        .try_fold(0, |t, cell| cell.map(|s| s.max(t)));
    if !report.finished {
        report.elapsed_ns = cutoff;
    }
    report
}
fn main() {
    let input = std::env::args()
        .nth(1)
        .expect("one JSON config, see README.md");
    let cfg: Config = serde_json::from_str(&input).expect("valid OK-1 config");
    println!("{}", serde_json::to_string(&simulate(cfg)).unwrap());
}
