// The RS01 runtime owns resume_suite/mod.rs. Compile the component as a leaf.
pub use poc_native_runtime::m1_smoke::resume_suite::{PortResult, api, config};
#[path = "../src/m1_smoke/resume_suite/upstream/mod.rs"]
mod upstream;

#[path = "rs02/fixture.rs"]
mod fixture;

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use api::{
    DeliveredBytes, Delivery, FileRef, PublisherStage, UpstreamInput, UpstreamOutput, UpstreamPort,
};
use config::EspressoMode;
use fixture::{Fixture, sha};
use serde_json::{Value, json};
use sim_espresso::{FinalizedBlock, decode_finalized};
use upstream::{Upstream, UpstreamConfig};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Archive(PathBuf);

impl Archive {
    fn new(name: &str) -> Self {
        let attempt = format!(
            "rs02-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::var_os("RS02_EVIDENCE_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(attempt);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn archive(&self, path: String, bytes: &[u8]) -> FileRef {
        fs::write(self.0.join(&path), bytes).unwrap();
        FileRef {
            path,
            sha256: sha(bytes),
        }
    }

    fn json(&self, reference: &FileRef) -> Value {
        serde_json::from_slice(&self.read(reference).unwrap()).unwrap()
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        if std::env::var_os("RS02_EVIDENCE_DIR").is_none() {
            fs::remove_dir_all(&self.0).unwrap();
        } else {
            println!("{}", self.0.display());
        }
    }
}

impl DeliveredBytes for Archive {
    fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
        Ok(fs::read(self.0.join(&reference.path))?)
    }
}

struct Run {
    service: Upstream,
    fixture: Fixture,
    archive: Archive,
    next_event: u64,
    wakes: BTreeSet<u64>,
    rows: Vec<FinalizedBlock>,
    observed: Vec<(u64, UpstreamOutput)>,
}

impl Run {
    fn new(name: &str) -> Self {
        let fixture = Fixture::new();
        let archive = Archive::new(name);
        fs::create_dir(archive.0.join("regional")).unwrap();
        let service = Upstream::create(
            &archive.0,
            UpstreamConfig {
                run_id: name.to_owned(),
                source_id: fixture::SOURCE.to_vec(),
                public_config: fixture.public_config().clone(),
                verification: fixture.profile.clone(),
                parameters: fixture::PARAMETERS,
                capacity: sim_espresso::LogCapacity::STANDARD,
                start_tick_us: 11_000_000,
                publisher_link_us: 10_000,
            },
        )
        .unwrap();
        Self {
            service,
            fixture,
            archive,
            next_event: 1,
            wakes: BTreeSet::from([11_000_000]),
            rows: Vec::new(),
            observed: Vec::new(),
        }
    }

    fn step(&mut self, tick: u64, input: UpstreamInput) -> Delivery {
        let at = Delivery {
            event_id: self.next_event,
            producer_seq: self.next_event,
            produced_tick_us: tick,
            delivered_tick_us: tick,
            causal_wave: 1,
        };
        self.next_event += 1;
        self.deliver(at, input);
        at
    }

    fn deliver(&mut self, at: Delivery, input: UpstreamInput) {
        let tick = at.delivered_tick_us;
        let result = self
            .service
            .port(&self.archive, &self.fixture.inputs(), &self.fixture.stops)
            .step(at, input);
        for output in result.unwrap() {
            match &output {
                UpstreamOutput::WakeAt(wake) => {
                    assert!(*wake >= tick);
                    self.wakes.insert(*wake);
                    continue;
                }
                UpstreamOutput::Finalized(block, reference) => {
                    assert_eq!(block.proposal.q, self.rows.len() as u64);
                    assert_eq!(block.finalized_at_us.0, tick);
                    let bytes = self.archive.read(reference).unwrap();
                    assert_eq!(sha(&bytes), reference.sha256);
                    let (source, decoded) = decode_finalized(&bytes).unwrap();
                    assert_eq!(source, fixture::SOURCE);
                    assert_eq!(decoded, *block);
                    self.rows.push(block.clone());
                }
                _ => (),
            }
            self.observed.push((tick, output));
        }
    }

    fn advance(&mut self, through: u64) {
        while self.wakes.first().is_some_and(|tick| *tick <= through) {
            let tick = self.wakes.pop_first().unwrap();
            self.step(tick, UpstreamInput::Poll);
        }
    }

    fn regional_input(&self, height: usize) -> api::RegionalResult {
        let item = self.fixture.result(height);
        let result = item.result();
        let path = |suffix: &str| format!("regional/{height}-{suffix}.bin");
        api::RegionalResult {
            key: item.key(),
            height: result.block.metadata.height,
            delivered_by: api::Pid::new(0).unwrap(),
            ancestry_ref: self.archive.archive(path("result"), &item.encode_store()),
            final_ref: self.archive.archive(path("final"), &result.final_proof),
            body_ref: self.archive.archive(path("body"), &fixture::body(item)),
            // Component input fixture. The integrated harness supplies a committed native Ack.
            ack_ref: self.archive.archive(
                path("ack-fixture"),
                b"RS02 component regional release fixture",
            ),
        }
    }

    fn result(&mut self, tick: u64, height: usize) {
        self.advance(tick - 1);
        self.step(tick, UpstreamInput::Regional(self.regional_input(height)));
    }

    fn order(&mut self, tick: u64, mode: EspressoMode) {
        self.advance(tick - 1);
        self.step(tick, UpstreamInput::OrderingMode(mode));
    }

    fn publisher(&mut self, tick: u64, running: bool) {
        self.advance(tick - 1);
        self.step(tick, UpstreamInput::PublisherRunning(running));
    }

    fn stages(&self, height: u64) -> Vec<(u64, PublisherStage)> {
        self.observed
            .iter()
            .filter_map(|(tick, output)| match output {
                UpstreamOutput::Publication(row) if row.height == height => {
                    Some((*tick, row.stage))
                }
                _ => None,
            })
            .collect()
    }

    fn completion_keys(&self, height: usize) -> Vec<u64> {
        let key = self.fixture.result(height).key();
        self.observed
            .iter()
            .filter_map(|(_, output)| match output {
                UpstreamOutput::Complete(complete) if complete.key == key => {
                    Some(complete.theta_us)
                }
                _ => None,
            })
            .collect()
    }

    fn first_watermark(&self, threshold: u64) -> u64 {
        self.rows
            .iter()
            .find(|row| row.proposal.theta_us.0 >= threshold)
            .unwrap()
            .finalized_at_us
            .0
    }

    fn publish_h1(&mut self) {
        self.result(11_062_000, 1);
        self.advance(11_073_000);
        assert_eq!(self.completion_keys(1), [11_072_000]);
    }
}

#[test]
fn e2_stopped_and_frozen_vs_p1_stopped_publisher() {
    for (label, mode) in [
        ("e2-stopped", EspressoMode::StopFinalized),
        ("e2-frozen", EspressoMode::FreezeTheta),
    ] {
        let mut run = Run::new(label);
        run.publish_h1();
        let old_count = run.rows.len();
        run.order(11_250_000, mode);
        run.result(12_060_000, 2);
        run.advance(24_001_000);
        assert!(run.rows.last().unwrap().proposal.theta_us.0 < 24_000_000);
        assert_eq!(run.stages(2), [(12_060_000, PublisherStage::Queued)]);
        if mode == EspressoMode::FreezeTheta {
            assert!(run.rows.len() > old_count);
            assert!(
                run.rows[old_count..]
                    .iter()
                    .all(|row| row.proposal.theta_us.0 == 11_072_000
                        && row.proposal.messages.is_empty()
                        && !row.proposal.live_at_proposal)
            );
        } else {
            assert_eq!(run.rows.len(), old_count);
        }
        run.order(24_500_000, EspressoMode::Running);
        run.advance(24_515_000);
        assert_eq!(run.first_watermark(24_000_000), 24_501_000);
        assert!(run.completion_keys(2).is_empty());
    }

    let mut run = Run::new("p1");
    run.publish_h1();
    run.result(12_060_000, 2);
    assert_eq!(run.stages(2), [(12_060_000, PublisherStage::Queued)]);
    let snapshot = run.archive.0.join("raw/upstream/publisher/state.snapshot");
    let before = fs::read(&snapshot).unwrap();
    run.publisher(12_060_000, false);
    run.advance(24_001_000);
    assert_eq!(run.first_watermark(24_000_000), 24_001_000);
    assert_eq!(run.stages(2), [(12_060_000, PublisherStage::Queued)]);
    assert_eq!(fs::read(snapshot).unwrap(), before);
    assert!(run.completion_keys(2).is_empty());
    run.publisher(30_000_000, true);
    run.advance(30_001_000);
    assert_eq!(
        run.stages(2),
        [
            (12_060_000, PublisherStage::Queued),
            (30_000_000, PublisherStage::Rejected)
        ]
    );

    let path = run
        .observed
        .iter()
        .find_map(|(tick, output)| match output {
            UpstreamOutput::Path(path)
                if *tick == 30_000_000 && path.region.get() == 2 && path.ready =>
            {
                Some(path)
            }
            _ => None,
        })
        .unwrap();
    let evidence = run.archive.json(&path.evidence_ref);
    let endpoint_ref: FileRef =
        serde_json::from_value(evidence["detail"]["endpoint_ref"].clone()).unwrap();
    assert_eq!(
        run.archive.json(&endpoint_ref)["endpoint_id"],
        path.endpoint_id
    );
    assert_eq!(evidence["detail"]["result"], "probe_accepted");
    assert!(
        run.rows
            .iter()
            .filter(|row| row.proposal.proposed_at_us.0 == 30_000_000)
            .all(|row| row.proposal.messages.is_empty())
    );
    fs::write(
        run.archive.0.join("assertions.json"),
        serde_json::to_vec(&json!({
            "e2_first_theta_ge_24_finalized_tick_us": 24_501_000,
            "p1_first_theta_ge_24_finalized_tick_us": run.first_watermark(24_000_000),
            "p1_shared_queue_reopened": path.observed_tick_us,
            "p1_target_region_path": path.evidence_ref,
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn regional_reference_wait_retries_the_same_delivery() {
    let mut run = Run::new("regional-retry");
    run.publish_h1();
    run.advance(12_059_999);
    let input = run.regional_input(2);
    let proof = run.archive.0.join(&input.final_ref.path);
    let held = proof.with_extension("held");
    fs::rename(&proof, &held).unwrap();
    let at = run.step(12_060_000, UpstreamInput::Regional(input.clone()));
    assert!(run.stages(2).is_empty());
    run.deliver(at, UpstreamInput::Regional(input.clone()));
    fs::rename(held, proof).unwrap();
    run.deliver(
        Delivery {
            delivered_tick_us: 12_061_000,
            ..at
        },
        UpstreamInput::Regional(input),
    );
    run.advance(12_090_000);
    assert_eq!(
        run.stages(2),
        [
            (12_061_000, PublisherStage::Queued),
            (12_071_000, PublisherStage::Submitted),
            (12_072_000, PublisherStage::Recorded),
        ]
    );
}

#[test]
fn reopens_with_two_distinct_duplicate_ingress_keys() {
    let mut run = Run::new("duplicate-ingress");
    run.publish_h1();
    run.result(12_060_000, 2);
    run.advance(12_080_000);
    run.publisher(12_100_000, false);
    run.result(12_101_000, 1);
    run.result(12_102_000, 2);
    run.publisher(12_104_000, true);
    run.advance(12_130_000);
    assert_eq!(run.stages(1).len(), 3);
    assert_eq!(run.stages(2).len(), 3);
    assert_eq!(run.completion_keys(1), [11_072_000]);
    assert_eq!(run.completion_keys(2), [12_070_000]);
}
