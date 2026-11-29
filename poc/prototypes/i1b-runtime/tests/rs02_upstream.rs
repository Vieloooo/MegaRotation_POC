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
use upstream::{
    OrderingCandidate, OrderingDecision, OrderingFinalization, OrderingRoute, Upstream,
    UpstreamConfig,
};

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
    gate: Option<GateFixture>,
    ordering_links: Vec<OrderingFinalization>,
}

struct GateFixture {
    windows: Vec<(u64, u64)>,
    sustained_from: u64,
    selected: BTreeSet<u64>,
    next_id: u64,
    offers: Vec<(OrderingCandidate, OrderingDecision)>,
}

impl GateFixture {
    fn new(windows: Vec<(u64, u64)>, sustained_from: u64) -> Self {
        Self {
            windows,
            sustained_from,
            selected: BTreeSet::new(),
            next_id: 1_000_000,
            offers: Vec::new(),
        }
    }

    fn route(&mut self, candidate: OrderingCandidate) -> OrderingDecision {
        let at = candidate.offered_at;
        let original = candidate.origin.unwrap_or_else(|| {
            self.next_id += 1;
            Delivery {
                event_id: self.next_id,
                producer_seq: self.next_id,
                ..at
            }
        });
        let route = match self
            .windows
            .iter()
            .find(|&&(start, end)| (start..end).contains(&at.delivered_tick_us))
        {
            Some(&(start, _)) if candidate.empty_heartbeat && self.selected.insert(start) => {
                OrderingRoute::Pass
            }
            Some(_) => OrderingRoute::HoldUntil(self.sustained_from),
            None => OrderingRoute::Pass,
        };
        let decision = OrderingDecision {
            origin: original,
            route,
        };
        self.offers.push((candidate, decision));
        decision
    }
}

impl Run {
    fn new(name: &str) -> Self {
        Self::with_drain(name, 20_000)
    }

    fn with_drain(name: &str, resume_backlog_delay_us: u64) -> Self {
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
                resume_backlog_delay_us,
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
            gate: None,
            ordering_links: Vec::new(),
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
        let bridge_inputs = self.fixture.inputs();
        let mut port = self
            .service
            .port(&self.archive, &bridge_inputs, &self.fixture.stops);
        let outputs = match &mut self.gate {
            Some(gate) => {
                let gated = port
                    .step_with_ordering_gate(at, input, |offer| Ok(gate.route(offer)))
                    .unwrap();
                for link in &gated.finalized {
                    let (row, reference) = gated
                        .outputs
                        .iter()
                        .find_map(|output| match output {
                            UpstreamOutput::Finalized(row, raw_ref) if row.proposal.q == link.q => {
                                Some((row, raw_ref))
                            }
                            _ => None,
                        })
                        .unwrap();
                    assert_eq!(&link.raw_ref, reference);
                    assert_eq!(link.theta_us, row.proposal.theta_us.0);
                    assert_eq!(link.message_count, row.proposal.messages.len());
                    assert!(gate.offers.iter().any(|(candidate, decision)| {
                        candidate.raw_ref == link.offer_ref
                            && decision.origin == link.origin
                            && decision.route == OrderingRoute::Pass
                    }));
                }
                self.ordering_links.extend(gated.finalized);
                gated.outputs
            }
            None => port.step(at, input).unwrap(),
        };
        for output in outputs {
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
            delivered_by: result.descriptor.plan.committee[0].pid,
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

#[test]
fn e1_and_e3a_publish_each_retained_result_once_at_the_release_key() {
    for (name, rounds, mode) in [
        ("e1", 1, EspressoMode::StopFinalized),
        ("e1-frozen", 1, EspressoMode::FreezeTheta),
        ("e3a", 3, EspressoMode::StopFinalized),
    ] {
        let mut run = Run::new(name);
        run.publish_h1();
        let windows = [
            (11_250_000, 12_060_000, 13_000_000),
            (13_100_000, 13_200_000, 14_500_000),
            (14_600_000, 14_700_000, 16_000_000),
        ];
        for (index, &(stop, regional, release)) in windows.iter().take(rounds).enumerate() {
            let height = index + 2;
            run.order(stop, mode);
            run.result(regional, height);
            run.advance(release - 1);
            assert!(run.completion_keys(height).is_empty());
            if mode == EspressoMode::FreezeTheta {
                assert!(
                    run.rows
                        .iter()
                        .filter(|row| row.finalized_at_us.0 >= stop)
                        .all(|row| row.proposal.messages.is_empty()
                            && row.proposal.theta_us.0 == 11_072_000)
                );
            }
            assert_eq!(
                run.stages(height as u64),
                [(regional, PublisherStage::Queued)]
            );
            run.order(release, EspressoMode::Running);
            run.advance(release + 21_000);
            assert_eq!(run.completion_keys(height), [release + 20_000]);
            run.result(release + 30_000, height);
            run.advance(release + 40_000);
            assert_eq!(
                run.stages(height as u64),
                [
                    (regional, PublisherStage::Queued),
                    (release + 20_000, PublisherStage::Submitted),
                    (release + 21_000, PublisherStage::Recorded),
                ]
            );
        }
    }
}

#[test]
fn e3b_short_openings_only_finalize_isolated_heartbeats() {
    let mut run = Run::with_drain("e3b", 100_000);
    run.publish_h1();
    run.order(11_250_000, EspressoMode::StopFinalized);
    run.result(12_060_000, 2);
    let releases = [
        13_000_000, 16_000_000, 24_500_000, 63_500_000, 65_000_000, 66_500_000,
    ];
    let old_count = run.rows.len();
    for tick in releases {
        run.order(tick, EspressoMode::Running);
        run.order(tick + 100_000, EspressoMode::StopFinalized);
    }
    assert_eq!(
        run.rows[old_count..]
            .iter()
            .map(|row| {
                assert!(row.proposal.messages.is_empty());
                (row.proposal.theta_us.0, row.finalized_at_us.0)
            })
            .collect::<Vec<_>>(),
        releases.map(|tick| (tick, tick + 1_000))
    );
    assert_eq!(run.first_watermark(24_000_000), 24_501_000);
    assert!(run.completion_keys(2).is_empty());

    run.order(68_000_000, EspressoMode::Running);
    run.advance(68_511_000);
    let signer_delay = [0, 10_000];
    let mut readers = signer_delay.map(|delay| {
        sim_espresso::ReaderState::new(
            fixture::SOURCE.to_vec(),
            format!("signer-{delay}").into_bytes(),
        )
        .unwrap()
    });
    let mut observations = [Vec::new(), Vec::new()];
    for row in &run.rows {
        for (id, reader) in readers.iter_mut().enumerate() {
            let tick = row.finalized_at_us.0 + signer_delay[id];
            reader
                .receive_block(fixture::SOURCE, row.clone(), sim_espresso::TickUs(tick))
                .unwrap();
            if row.proposal.theta_us.0 >= 68_000_000 {
                let (q, theta) = sim_espresso::FinalizedLogReader::tip(reader).unwrap();
                observations[id]
                    .push(json!({"q": q, "theta_us": theta.0, "received_tick_us": tick}));
            }
        }
    }
    for reader in &observations {
        assert_eq!(
            reader
                .iter()
                .map(|value| value["theta_us"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [68_000_000, 68_250_000, 68_500_000]
        );
    }
    assert_eq!(observations[1][2]["received_tick_us"], 68_511_000);
    fs::write(
        run.archive.0.join("reader-observations.json"),
        serde_json::to_vec(&observations).unwrap(),
    )
    .unwrap();
}

#[test]
fn stop_retains_the_original_position_and_key_of_an_existing_proposal() {
    let mut run = Run::new("inflight-ordering");
    run.publish_h1();
    run.result(12_060_000, 2);
    run.order(12_070_500, EspressoMode::StopFinalized);
    let original_q = run.rows.last().unwrap().proposal.q + 1;
    assert_eq!(run.stages(2).last().unwrap().1, PublisherStage::Submitted);
    run.advance(24_500_000);
    assert!(run.completion_keys(2).is_empty());
    run.order(24_750_000, EspressoMode::Running);
    run.advance(24_751_000);
    let published = &run.rows[original_q as usize];
    assert_eq!(published.proposal.q, original_q);
    assert_eq!(published.proposal.theta_us.0, 12_070_000);
    assert_eq!(published.proposal.proposed_at_us.0, 12_070_000);
    assert_eq!(published.finalized_at_us.0, 24_750_000);
    assert!(!published.proposal.messages.is_empty());
    assert_eq!(run.completion_keys(2), [12_070_000]);
}

#[test]
fn ordering_finalizes_while_publisher_is_stopped_and_queue_reconciles_after_reopen() {
    let mut run = Run::new("inflight-publisher");
    run.publish_h1();
    run.result(12_060_000, 2);
    run.publisher(12_070_500, false);
    run.advance(12_071_000);
    assert_eq!(run.completion_keys(2), [12_070_000]);
    assert_eq!(run.stages(2).last().unwrap().1, PublisherStage::Submitted);
    run.publisher(12_100_000, true);
    run.advance(12_110_000);
    assert_eq!(
        run.stages(2).last().copied(),
        Some((12_100_000, PublisherStage::Recorded))
    );
    assert_eq!(run.completion_keys(2), [12_070_000]);
}

#[test]
fn p1_recovers_path_before_h69_and_keeps_individual_signer_delivery() {
    let mut run = Run::new("p1-signer-path-h69");
    run.publish_h1();
    run.result(12_060_000, 2);
    run.publisher(12_060_000, false);
    run.publisher(30_000_000, true);
    run.advance(65_610_000);
    assert!(run.completion_keys(69).is_empty());
    let paths = run
        .observed
        .iter()
        .filter_map(|(_, output)| match output {
            UpstreamOutput::Path(path) if path.region.get() == 2 => Some(path.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let withdrawn = paths.iter().find(|path| !path.ready).unwrap();
    assert_eq!(withdrawn.observed_tick_us, 12_060_000);
    let first_ready = paths
        .iter()
        .find(|path| path.ready && path.observed_tick_us >= 30_000_000)
        .unwrap();
    let rechecked = paths
        .iter()
        .rev()
        .find(|path| path.ready && path.observed_tick_us <= 65_610_000)
        .unwrap();
    assert_eq!(first_ready.observed_tick_us, 30_000_000);
    assert_eq!(rechecked.observed_tick_us, 65_000_000);
    assert_ne!(first_ready.evidence_ref, rechecked.evidence_ref);
    let mut delivered = [None, None, None];
    let mut ingress = Vec::new();
    for (reader, tick, evidence) in [
        (0, 12_060_000, withdrawn),
        (0, 30_000_000, first_ready),
        (0, 65_000_000, rechecked),
        (1, 65_610_000, rechecked),
    ] {
        assert!(tick >= evidence.observed_tick_us);
        assert_eq!(
            sha(&run.archive.read(&evidence.evidence_ref).unwrap()),
            evidence.evidence_ref.sha256
        );
        delivered[reader] = evidence.ready.then_some(tick);
        ingress.push(json!({
            "recipient": format!("signer-{reader}"), "region": evidence.region, "publisher_id": evidence.publisher_id,
            "endpoint_id": evidence.endpoint_id, "ready": evidence.ready,
            "produced_tick_us": evidence.observed_tick_us,
            "delivered_tick_us": tick, "raw_ref": evidence.evidence_ref,
        }));
    }
    let eligible_before = ingress
        .iter()
        .filter(|row| {
            row["ready"] == true && row["delivered_tick_us"].as_u64().unwrap() <= 63_511_000
        })
        .map(|row| row["recipient"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(eligible_before, BTreeSet::from(["signer-0"]));
    assert_eq!(delivered.iter().filter(|tick| tick.is_some()).count(), 2);

    run.result(79_269_000, 69);
    run.advance(79_280_000);
    assert_eq!(run.completion_keys(69), [79_279_000]);
    assert_eq!(
        run.stages(69),
        [
            (79_269_000, PublisherStage::Queued),
            (79_279_000, PublisherStage::Submitted),
            (79_280_000, PublisherStage::Recorded),
        ]
    );
    let submitted = run
        .observed
        .iter()
        .find_map(|(_, output)| match output {
            UpstreamOutput::Publication(progress)
                if progress.height == 69 && progress.stage == PublisherStage::Submitted =>
            {
                Some(&progress.raw_ref)
            }
            _ => None,
        })
        .unwrap();
    let submission = run.archive.json(submitted);
    let endpoint_ref: FileRef =
        serde_json::from_value(submission["detail"]["endpoint_ref"].clone()).unwrap();
    let endpoint = run.archive.json(&endpoint_ref);
    assert_eq!(endpoint["publisher_id"], first_ready.publisher_id);
    assert_eq!(endpoint["endpoint_id"], first_ready.endpoint_id);
    assert_eq!(endpoint["service_generation"], 1);
    let h69 = run.fixture.result(69);
    let expected = poc_publication_bridge::publication_messages(h69, fixture::SOURCE).unwrap();
    let published = run
        .rows
        .iter()
        .find(|row| row.finalized_at_us.0 == 79_280_000)
        .unwrap();
    assert_eq!(published.proposal.messages, expected);
    let proof = run.archive.json(&first_ready.evidence_ref);
    assert_eq!(proof["service_generation"], endpoint["service_generation"]);
    fs::write(run.archive.0.join("publisher-path-delivery.json"), serde_json::to_vec(&json!({
        "layer": "component-reader-fixture", "deliveries": ingress, "h69_submission_ref": submitted,
        "h69_q": published.proposal.q, "h69_theta_us": published.proposal.theta_us.0,
        "h69_finalized_tick_us": published.finalized_at_us.0,
    })).unwrap()).unwrap();
}

#[test]
fn rs02_e3b_pre_proposal_holds_real_work_and_links_each_window() {
    let mut run = Run::with_drain("e3b-pre-propose", 0);
    let openings = [
        13_000_000, 16_000_000, 24_500_000, 63_500_000, 65_000_000, 66_500_000,
    ];
    run.gate = Some(GateFixture::new(
        openings
            .iter()
            .map(|&tick| (tick, tick + 100_000))
            .collect(),
        68_000_000,
    ));
    run.publish_h1();
    run.order(11_250_000, EspressoMode::StopFinalized);
    run.result(12_060_000, 2);
    let before = run.rows.len();
    for tick in openings {
        run.order(tick, EspressoMode::Running);
        run.order(tick + 100_000, EspressoMode::StopFinalized);
    }
    assert_eq!(run.stages(2), [(12_060_000, PublisherStage::Queued)]);
    assert_eq!(
        run.rows[before..]
            .iter()
            .map(|row| {
                assert!(row.proposal.messages.is_empty());
                (row.proposal.theta_us.0, row.finalized_at_us.0)
            })
            .collect::<Vec<_>>(),
        openings.map(|tick| (tick, tick + 1_000))
    );
    run.order(68_000_000, EspressoMode::Running);
    run.advance(68_501_000);
    assert_eq!(
        run.stages(2),
        [
            (12_060_000, PublisherStage::Queued),
            (68_000_000, PublisherStage::Rejected)
        ]
    );
    let gate = run.gate.as_ref().unwrap();
    let blocked = gate
        .offers
        .iter()
        .find(|(_, decision)| decision.route == OrderingRoute::HoldUntil(68_000_000))
        .unwrap();
    let retained = gate
        .offers
        .iter()
        .find(|(candidate, _)| candidate.origin == Some(blocked.1.origin))
        .unwrap();
    assert_eq!(blocked.0.raw_ref, retained.0.raw_ref);
    assert_eq!(retained.1.route, OrderingRoute::Pass);
    assert!(
        !run.ordering_links
            .iter()
            .any(|link| link.origin == blocked.1.origin)
    );
    let hit_links = run
        .ordering_links
        .iter()
        .filter(|link| openings.contains(&link.theta_us))
        .collect::<Vec<_>>();
    assert_eq!(hit_links.len(), openings.len());
    fs::write(
        run.archive.0.join("pre-propose-outcome.json"),
        serde_json::to_vec(&json!({
            "scope": "component window routing",
            "expected_windows": openings,
            "finalized_hits": hit_links,
            "released_then_retired": {"origin": blocked.1.origin, "offer_ref": retained.0.raw_ref},
            "misses": []
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
fn rs02_ordering_gate_retains_publication_order_and_replays_committed_links() {
    let mut run = Run::with_drain("ordering-gate-fifo", 0);
    run.gate = Some(GateFixture::new(vec![(14_500_000, 14_600_000)], 15_000_000));
    run.publish_h1();
    run.order(11_250_000, EspressoMode::StopFinalized);
    run.result(12_060_000, 2);
    run.result(13_060_000, 3);
    run.order(14_500_000, EspressoMode::Running);
    run.advance(14_550_000);
    assert_eq!(run.stages(2).len(), 1);
    assert_eq!(run.stages(3).len(), 1);
    run.advance(15_000_000);
    let at = run.step(15_001_000, UpstreamInput::Poll);
    let keys = [run.fixture.result(2).key(), run.fixture.result(3).key()];
    let rows = run
        .observed
        .iter()
        .filter_map(|(tick, output)| match output {
            UpstreamOutput::Complete(value) if *tick == 15_001_000 => Some(value.key),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(rows, keys);
    let links = run.ordering_links.clone();
    let replay = run
        .service
        .port(&run.archive, &run.fixture.inputs(), &run.fixture.stops)
        .step_with_ordering_gate(at, UpstreamInput::Poll, |_| {
            panic!("committed Poll minted an offer again")
        })
        .unwrap();
    let q_released = run
        .rows
        .iter()
        .filter(|row| row.finalized_at_us.0 == at.delivered_tick_us)
        .map(|row| row.proposal.q)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        replay.finalized,
        links
            .into_iter()
            .filter(|link| q_released.contains(&link.q))
            .collect::<Vec<_>>()
    );
}

#[test]
fn rs02_ordering_gate_never_replaces_an_in_flight_proposal() {
    let mut run = Run::with_drain("ordering-gate-inflight", 0);
    run.gate = Some(GateFixture::new(vec![(13_000_000, 13_100_000)], 15_000_000));
    run.publish_h1();
    run.result(12_989_000, 2);
    run.advance(13_001_000);
    let finished = run
        .rows
        .iter()
        .find(|row| row.proposal.proposed_at_us.0 == 12_999_000)
        .unwrap();
    let q = finished.proposal.q;
    assert_eq!(finished.proposal.theta_us.0, 12_999_000);
    assert_eq!(finished.finalized_at_us.0, 13_000_000);
    assert!(!finished.proposal.messages.is_empty());
    let link = run.ordering_links.iter().find(|link| link.q == q).unwrap();
    assert_eq!(link.origin.delivered_tick_us, 12_999_000);
    assert!(link.message_count > 0);
    fs::write(
        run.archive.0.join("pre-propose-outcome.json"),
        serde_json::to_vec(&json!({
            "scope": "component window routing",
            "miss": {"type":"earlier proposed publication finalized in the window","link":link}
        }))
        .unwrap(),
    )
    .unwrap();
}
