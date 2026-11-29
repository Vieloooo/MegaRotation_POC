use super::*;
use commonware_cryptography::{Signer, ed25519::PrivateKey};
use poc_types::domain::{Cid, L1BlockRef, Pid, RegionId, ReplayIndex};
use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use crate::{
    ClockSample, Profile,
    m1_smoke::{
        force_suite::{
            governance::{Duty, ProbeReport},
            policy::PolicyBasis,
            probe,
            types::DeliveredEvent,
        },
        profile::PublicInputs,
        resume_suite::api::{
            ChainTip, DeliveryView, EspressoTip, L1Tip, ProbeReply, PublisherPath, ReaderId,
            SignerObservation, SubmissionBudget, TraceOutcome,
        },
        worker::durable_file,
    },
};
use policy::{
    ClockMaterial, DerivedPrefix, HistoryMaterial, NativePrefix, TailMaterial, prefix::fixture_rows,
};

const SEC: u64 = 1_000_000;

struct FixtureHost {
    root: PathBuf,
    visible: [BTreeSet<PathBuf>; 3],
    force_ready: [bool; 3],
    applies: bool,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl FixtureHost {
    fn start(root: &Path, config: Hash32, authority: &str) -> Self {
        fs::create_dir_all(root.join("observed")).unwrap();
        let python = std::env::var_os("RS04_PYTHON").unwrap_or_else(|| "python3".into());
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scenarios/resume-suite/ports/governance.py");
        let mut child = Command::new(python)
            .arg("-B")
            .arg(script)
            .arg("--output")
            .arg(root)
            .args([
                "--config-ref",
                &hex(config.as_bytes()),
                "--authority",
                authority,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            root: root.to_owned(),
            visible: Default::default(),
            force_ready: [false; 3],
            applies: true,
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    fn publish(&mut self, signer: usize, label: &str, value: impl Serialize) -> FileRef {
        let raw = serde_json::to_vec(&value).unwrap();
        let sha256 = poc_types::hex(&Sha256::digest(&raw));
        let path = format!("observed/s{signer}-{label}-{sha256}.json");
        let file = self.root.join(&path);
        if !file.exists() {
            durable_file(&file, &raw).unwrap();
        }
        self.visible[signer].insert(file);
        FileRef { path, sha256 }
    }
}

impl Drop for FixtureHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Host for FixtureHost {
    fn read_signer(&self, signer: u8, reference: &FileRef) -> PortResult<Vec<u8>> {
        let file = self.root.join(&reference.path);
        if !self.visible[usize::from(signer)].contains(&file) {
            return Err(problem(
                "fixture material was never delivered to this reader",
            ));
        }
        Ok(fs::read(file)?)
    }

    fn authority(&mut self, command: Value) -> PortResult<Value> {
        serde_json::to_writer(&mut self.stdin, &command)?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;
        let mut line = String::new();
        self.stdout.read_line(&mut line)?;
        let row: Value = serde_json::from_str(&line)?;
        row.get("value")
            .cloned()
            .ok_or_else(|| problem(format!("Python Authority port: {row}")))
    }

    fn force_assessment(
        &self,
        signer: u8,
        tick: u64,
        send_in_us: u64,
    ) -> PortResult<Option<ForceAssessment>> {
        use crate::m1_smoke::force_suite::governance::Decision;
        let min = (tick / (2 * SEC) + 2) * 2;
        let ready = self.force_ready[usize::from(signer)] && tick + send_in_us < min * SEC;
        Ok(ready.then(|| ForceAssessment {
            replay_pc: Some(ReplayPosition {
                key_us: tick,
                kind: ReplayKind::Espresso,
                index: ReplayIndex::Espresso(tick),
            }),
            decision: Decision {
                reason: "STALL_ELIGIBLE".into(),
                observation: None,
                budget_ref: None,
                probe_reports: [None; 3],
                history_ref: None,
                begin_us: Some(58 * SEC),
                progress_us: Some(58 * SEC),
                tips: vec![],
                target: RegionId::new(2).ok(),
                candidate_mask: Some(4),
                order: Some([2, 0, 1]),
                recovery_budget: None,
                intent: Some(ForceIntent {
                    target_beta: 0,
                    enabled_mask: 4,
                    order: [2, 0, 1],
                    signed_floor: 3,
                }),
            },
            budget: SubmissionBudget {
                as_of_tick_us: tick,
                inclusion_min_s: min,
                inclusion_max_s: min + 2,
                broadcast_by_us: min * SEC - 1,
                valid_until_us: min * SEC,
                commitment_ref: FileRef {
                    path: "fixture-force-budget".into(),
                    sha256: String::new(),
                },
            },
            on_chain_request: 0,
            on_chain_seq: 0,
        }))
    }

    fn nonce(&self) -> PortResult<Option<u64>> {
        Ok(Some(1))
    }

    fn control_position(
        &self,
        tx: &L1Transaction,
        _: ControlRequest,
    ) -> PortResult<Option<L1Position>> {
        Ok(tx.successful.then_some(L1Position {
            block: tx.block.height,
            tx: tx.transaction_index,
            log: 1,
        }))
    }

    fn control_replay(&self, reference: &FileRef) -> PortResult<ControlReplay> {
        Ok(ControlReplay {
            position: serde_json::from_slice(&fs::read(self.root.join(&reference.path))?)?,
            applied: self.applies,
        })
    }
}

struct Fixture<'a> {
    public: &'a PublicInputs,
    port: Committee<'a, FixtureHost>,
    event: u64,
    started: PathBuf,
    last_observations: [Option<FixtureObservation>; 3],
}

#[derive(Clone, Copy)]
struct FixtureObservation {
    q: u64,
    theta: u64,
    facts: Facts,
    sampled_at: u64,
}

#[derive(Clone, Copy)]
struct Facts {
    g: u64,
    d: u64,
    halt: bool,
    min: u64,
    max: u64,
    l1: u64,
    pending: Option<u64>,
    probe_members: usize,
    publisher: Option<bool>,
    uncertainty: u64,
    d_prefix_fault: Option<PrefixFault>,
}

#[derive(Clone, Copy)]
enum PrefixFault {
    MissingPrevious,
    WrongReader,
    SubstituteG,
}

impl Facts {
    fn halted(min: u64) -> Self {
        Self {
            g: 1,
            d: 2,
            halt: true,
            min,
            max: min + 2,
            l1: 31,
            pending: Some(1),
            probe_members: 4,
            publisher: Some(true),
            uncertainty: 0,
            d_prefix_fault: None,
        }
    }
}

impl<'a> Fixture<'a> {
    fn new(fixture: &'a PublicInputs, name: &str, n: u64) -> Self {
        let archive = std::env::var_os("RS04_EVIDENCE")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("rs04-port-{}", std::process::id()))
            });
        let started = archive.join(name);
        fs::create_dir_all(&started).unwrap();
        let run_id = Hash32::new([42; 32]);
        let config_hash = Hash32::new(
            decode_fixed(
                "0x20708d5ceb552500266afed4fe7bbd0da5162ac91c95b3d718a893b71613b3ee",
                "fixture config",
            )
            .unwrap(),
        );
        let config = Config {
            public: &fixture.config,
            registry: &fixture.registry,
            run_id,
            config_hash,
            probe_origin_us: 0,
            sequence_window_blocks: n,
        };
        let authority = "0x32dcab0ef3fb2de2fce1d2e0799d36239671f04a";
        let mut host = FixtureHost::start(&started, config_hash, authority);
        let identities = host.authority(json!({"op":"identity"})).unwrap();
        let members = identities["members"].as_array().unwrap();
        let domain = AuthorityDomain {
            authority: decode_fixed(authority, "fixture Authority").unwrap(),
            caller: fixed(&identities["caller"]).unwrap(),
            members: std::array::from_fn(|i| fixed(&members[i]).unwrap()),
            chain_id: 31337,
        };
        let port = Committee::open(config, domain, host, &started).unwrap();
        Self {
            public: fixture,
            port,
            event: 0,
            started,
            last_observations: [None; 3],
        }
    }

    fn at(&mut self, produced: u64, tick: u64) -> Delivery {
        self.event += 1;
        Delivery {
            event_id: self.event,
            producer_seq: self.event,
            produced_tick_us: produced,
            delivered_tick_us: tick,
            causal_wave: 0,
        }
    }

    fn call(&mut self, at: Delivery, input: GovernanceInput) -> Vec<GovernanceOutput> {
        let rows = self.port.step(at, input).unwrap();
        let recorded: Vec<_> = rows
            .iter()
            .map(|row| match row {
                GovernanceOutput::Evidence(evidence) => json!({"evidence":evidence}),
                GovernanceOutput::Submit(tx) => json!({"submit":tx.action_id,"tx_hash":tx.tx_hash,
                "nonce":tx.nonce,"raw":tx.raw_tx_ref,"request":tx.request_or_job_ref}),
                GovernanceOutput::Reconcile(tx) => {
                    json!({"reconcile":tx.action_id,"tx_hash":tx.tx_hash,
                "nonce":tx.nonce,"raw":tx.raw_tx_ref,"request":tx.request_or_job_ref})
                }
                GovernanceOutput::WakeAt(tick) => json!({"wake_at":tick}),
                GovernanceOutput::Probe(reply) => json!({"probe":reply}),
            })
            .collect();
        durable_file(
            &self.started.join(format!("result-{:05}.json", at.event_id)),
            &serde_json::to_vec(&json!({"delivery":at,"outputs":recorded})).unwrap(),
        )
        .unwrap();
        rows
    }

    fn poll(&mut self, tick: u64) -> Vec<GovernanceOutput> {
        let at = self.at(tick, tick);
        self.call(at, GovernanceInput::Poll)
    }

    fn observe(
        &mut self,
        signer: usize,
        tick: u64,
        q: u64,
        theta: u64,
        facts: Facts,
    ) -> Vec<GovernanceOutput> {
        let mut rows = self.install(signer, tick, q, theta, facts);
        rows.extend(self.poll(tick));
        rows
    }

    fn install(
        &mut self,
        signer: usize,
        tick: u64,
        q: u64,
        theta: u64,
        facts: Facts,
    ) -> Vec<GovernanceOutput> {
        self.refresh_before(tick);
        self.install_snapshot(
            signer,
            FixtureObservation {
                q,
                theta,
                facts,
                sampled_at: tick,
            },
        )
    }

    fn refresh_before(&mut self, tick: u64) {
        // Clock refreshes arrive independently of finalized Espresso tips.
        // Only recent observations can contribute to the next ordering sample.
        const REFRESH_US: u64 = 80_000;
        loop {
            let Some(next) = self
                .last_observations
                .iter()
                .flatten()
                .filter(|old| tick.saturating_sub(old.theta) <= SEC)
                .map(|old| old.sampled_at + REFRESH_US)
                .filter(|next| *next >= self.port.state.last_tick && *next < tick)
                .min()
            else {
                return;
            };
            for signer in 0..3 {
                if let Some(old) = self.last_observations[signer]
                    && tick.saturating_sub(old.theta) <= SEC
                    && old.sampled_at + REFRESH_US == next
                {
                    no_submit(&self.install_snapshot(
                        signer,
                        FixtureObservation {
                            sampled_at: next,
                            ..old
                        },
                    ));
                }
            }
            no_submit(&self.poll(next));
        }
    }

    fn install_snapshot(
        &mut self,
        signer: usize,
        snapshot: FixtureObservation,
    ) -> Vec<GovernanceOutput> {
        self.last_observations[signer] = Some(snapshot);
        let FixtureObservation {
            q,
            theta,
            facts,
            sampled_at: tick,
        } = snapshot;
        let at = self.at(theta, tick);
        let run_id = self.port.config.run_id;
        let config_hash = self.port.config.config_hash;
        let genesis = self.port.config.public.genesis_native_hash;
        let evidence = &mut self.port.host;
        let mut put = |label: &str, row: Value| evidence.publish(signer, label, row);
        let node = 100 + signer as u32;
        let clock = ClockMaterial {
            sample: ClockSample {
                run_id: *run_id.as_bytes(),
                node,
                incarnation: 1,
                clock_domain: crate::hash_parts(
                    b"I1/clock-domain/v1",
                    &[
                        run_id.as_bytes(),
                        config_hash.as_bytes(),
                        &node.to_be_bytes(),
                    ],
                ),
                rate_profile: Profile::rate_profile(),
                request_id: at.event_id,
                sequence: at.event_id,
                as_of_tick_us: tick - 250,
                node_time_at_as_of_us: (tick - 250) as i64,
                uncertainty_us: facts.uncertainty,
                lease_end_tick_us: tick + 180_000,
            },
            received_us: tick,
        };
        let l1 = L1BlockRef {
            height: facts.l1,
            hash: Hash32::new([facts.l1 as u8; 32]),
        };
        let reader = [ReaderId::Signer0, ReaderId::Signer1, ReaderId::Signer2][signer];
        let mut l1_prefix = None;
        for height in 0..=facts.l1 {
            let block = L1BlockRef {
                height,
                hash: Hash32::new([height as u8; 32]),
            };
            let input_ref = put("l1-raw", json!({"verified_block":block}));
            l1_prefix = Some(put(
                "l1",
                json!({
                    "reader":reader,"block":block,"input_ref":input_ref,"previous":l1_prefix,
                    "cursor":null,"resume_pairs":[]
                }),
            ));
        }
        let l1_tip = L1Tip {
            block: l1,
            prefix_ref: l1_prefix.expect("fixture L1 genesis"),
        };
        let ordering = EspressoTip {
            q,
            theta_us: theta,
            prefix_ref: put("ordering", json!({"q":q,"theta_us":theta})),
        };
        let pc = Some(ReplayPosition {
            key_us: theta,
            kind: ReplayKind::Espresso,
            index: ReplayIndex::Espresso(q),
        });
        let region = RegionId::new(2).unwrap();
        let cid = Cid::new(Hash32::new([7; 32]));
        let tail = TailMaterial {
            pc: pc.clone(),
            duty: if facts.halt {
                Duty::Halt
            } else {
                Duty::Next {
                    cid,
                    region: RegionId::new(0).unwrap(),
                    h_min: 1,
                    h_max: 10,
                    assignment_key_us: 0,
                }
            },
            halted_at: facts.halt.then_some(ReplayPosition {
                key_us: 24 * SEC,
                kind: ReplayKind::Expire,
                index: ReplayIndex::Height(2),
            }),
        };
        let rows = fixture_rows(self.public, facts.d, 4);
        let d_hash = rows
            .last()
            .map_or(self.public.genesis.native_hash, |row| row.native_hash);
        let (d_origin, d_root) = rows.last().map_or(
            (
                self.public.genesis.anchor.block.origin,
                self.public.genesis.state.root().unwrap(),
            ),
            |row| {
                (
                    row.native_block.metadata.origin,
                    row.native_block.post_state_root,
                )
            },
        );
        let mut g = vec![genesis];
        for h in 1..=facts.g {
            let hash = if h == 2 {
                Hash32::new([0xe2; 32])
            } else {
                rows.get((h - 1) as usize)
                    .map_or(Hash32::new([h as u8; 32]), |row| row.native_hash)
            };
            g.push(hash);
        }
        let g_source = put("g-source", json!({"verified_native_hashes":g,"pc":pc}));
        let g_ref = put(
            "g-prefix",
            json!(NativePrefix {
                version: 1,
                genesis_height: 0,
                hashes: g,
                source_ref: g_source
            }),
        );
        let mut d_ref = put(
            "d-prefix",
            json!(DerivedPrefix {
                reader,
                previous: None,
                genesis: Some(self.public.genesis.clone()),
                rows: vec![]
            }),
        );
        let count = rows.len();
        for (index, row) in rows.into_iter().enumerate() {
            let last = index + 1 == count;
            let mut previous = d_ref;
            if last && matches!(facts.d_prefix_fault, Some(PrefixFault::MissingPrevious)) {
                previous.path.push_str(".unavailable");
            }
            let reader = if last && matches!(facts.d_prefix_fault, Some(PrefixFault::WrongReader)) {
                ReaderId::DA
            } else {
                reader
            };
            d_ref = put(
                "d-prefix",
                json!(DerivedPrefix {
                    reader,
                    previous: Some(previous),
                    genesis: None,
                    rows: vec![row]
                }),
            );
        }
        if matches!(facts.d_prefix_fault, Some(PrefixFault::SubstituteG)) {
            d_ref = g_ref.clone();
        }
        let status = put(
            "service",
            json!({"verified_at":tick, "service":"fixture-ready"}),
        );
        let history = HistoryMaterial {
            basis: PolicyBasis {
                authorized_mask: 7,
                proposer_mask: 7,
                active_mask: 7,
                order: [2, 0, 1],
                floor: 3,
            },
            pc: pc.clone(),
            branch: 0,
            l1,
            on_chain_request: 0,
            on_chain_seq: 0,
            public_control_pending: false,
            anchor_ready_refs: [None, None, Some(status.clone())],
        };
        let round = (tick - 300_000) / SEC;
        let requests: Vec<_> = (10..15)
            .map(|i| probe::challenge(run_id, config_hash, Pid::new(i).unwrap(), round, 0).unwrap())
            .collect();
        let replies = requests
            .iter()
            .take(facts.probe_members)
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
        let round_ref = put(
            "probes",
            json!(ProbeReport {
                region,
                round,
                requests,
                replies
            }),
        );
        let budget = SubmissionBudget {
            as_of_tick_us: tick,
            broadcast_by_us: facts.min * SEC - 1_000,
            inclusion_min_s: facts.min,
            inclusion_max_s: facts.max,
            valid_until_us: facts.min * SEC,
            commitment_ref: status.clone(),
        };
        let observation = SignerObservation {
            signer_id: signer as u8,
            delivered_event: DeliveredEvent {
                seq: at.event_id,
                run_id: poc_types::hex(run_id.as_bytes()),
                event_id: at.event_id,
                source: "fixture-reader".to_owned(),
                source_seq: at.producer_seq,
                produced_us: theta,
                delivered_us: tick,
                recipient: format!("signer-{signer}"),
                kind: "signer_observation".to_owned(),
                raw_ref: status.clone(),
                outcome: TraceOutcome::Committed,
            },
            clock_sample_and_lease_ref: put("clock", json!(clock)),
            l1_advertised: Some(l1_tip.clone()),
            l1_verified: Some(l1_tip.clone()),
            espresso_advertised: Some(ordering.clone()),
            espresso_verified: Some(ordering),
            replay_pc: pc,
            tail_ref: put("tail", json!(tail)),
            branch: 0,
            cid: (!facts.halt).then_some(cid),
            g_head_ref: g_ref,
            gprime_head_ref: status.clone(),
            d_head_ref: d_ref.clone(),
            q: Some(q),
            theta_us: Some(theta),
            x_begin_us: None,
            x_progress_us: None,
            probe_round_refs: vec![round_ref],
            history_policy_ref: put("history", json!(history)),
            submission_budget_ref: Some(put("budget", json!(budget))),
            missing: vec![],
        };
        let delivery = DeliveryView {
            reader,
            verified_l1: Some(l1_tip),
            d: Some(ChainTip {
                height: facts.d,
                native_hash: d_hash,
                prefix_ref: d_ref,
                origin: L1BlockRef {
                    height: d_origin,
                    hash: Hash32::new([d_origin as u8; 32]),
                },
                post_state_root: d_root,
            }),
            inbox_cursor: Some(1),
            cursor_written_at: None,
            pending_advance_bound: facts.pending,
            pending_bound_through_block: Some(facts.max / 2),
            pending_jobs_ref: Some(status.clone()),
            l1_write_ready_ref: Some(status.clone()),
            batcher_ready_ref: Some(status.clone()),
            certifier_ready_ref: Some(status.clone()),
            da_ready_ref: Some(status),
            missing: vec![],
        };
        let publisher_paths = facts
            .publisher
            .map(|ready| PublisherPath {
                region,
                publisher_id: "shared-publisher".into(),
                endpoint_id: "fixture-outlet".into(),
                ready,
                observed_tick_us: if ready { 30 * SEC } else { tick },
                evidence_ref: put("publisher", json!({"ready":ready,"probe_tick":tick})),
            })
            .into_iter()
            .collect();
        self.call(
            at,
            GovernanceInput::Signer {
                observation: Box::new(observation),
                delivery: Some(Box::new(delivery)),
                publisher_paths,
            },
        )
    }

    fn pair(&mut self, q: u64, theta: u64, facts: Facts) {
        for signer in 0..2 {
            no_submit(&self.observe(
                signer,
                theta + 1_000 + signer as u64 * 10_000,
                q,
                theta,
                facts,
            ));
        }
    }

    fn check_release(&mut self, eligible_at: u64, height: u64) -> TxIntent {
        no_submit(&self.poll(eligible_at + SIGN_US));
        let rows = self.poll(eligible_at + SIGN_US + BROADCAST_US);
        let tx = rows
            .into_iter()
            .find_map(|row| match row {
                GovernanceOutput::Submit(tx) => Some(tx),
                _ => None,
            })
            .expect("release after two fresh independent signers");
        let req = self.port.state.requests.active().unwrap();
        let ControlIntent::Resume(intent) = req.payload.intent else {
            panic!("expected RESUME")
        };
        assert_eq!(intent.target_height, height);
        assert_eq!(self.port.state.eligible_at, Some(eligible_at));
        assert_eq!(req.signatures.keys().copied().collect::<Vec<_>>(), [0, 1]);
        tx
    }

    fn decision(&mut self, signer: usize, now: u64) -> Value {
        json!(self.port.state.signers[signer].decide(&self.port.config, now, 0))
    }
}

fn no_submit(rows: &[GovernanceOutput]) {
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, GovernanceOutput::Submit(_)))
    );
}

#[test]
fn rs04_p1_publisher_delayed_signer_and_restart_reconcile() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "p1-publisher-delay", 28);
    let early = Facts::halted(64);
    for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
        let facts = Facts {
            d: if q < 3 { 1 } else { 2 },
            ..early
        };
        no_submit(&f.observe(0, theta + 1_000, q, theta, facts));
        no_submit(&f.observe(
            1,
            theta + 11_000,
            q,
            theta,
            Facts {
                publisher: None,
                ..facts
            },
        ));
    }
    assert_eq!(
        f.decision(1, 63_511_000)["wait"],
        "PUBLISHER_PATH_NOT_READY"
    );
    assert_eq!(f.port.state.requests.active().unwrap().signatures.len(), 1);
    assert_eq!(f.decision(0, 63_511_000)["solution"]["h_guard"], 5);
    no_submit(&f.poll(64_501_000));
    assert!(f.port.state.requests.active().is_none());
    let late = Facts {
        l1: 32,
        ..Facts::halted(66)
    };
    for (q, theta) in [(4, 65_000_000), (5, 65_250_000), (6, 65_500_000)] {
        no_submit(&f.observe(0, theta + 1_000, q, theta, late));
        no_submit(&f.observe(
            1,
            theta + 11_000,
            q,
            theta,
            Facts {
                publisher: None,
                ..late
            },
        ));
    }
    no_submit(&f.observe(1, 65_610_000, 6, 65_500_000, late));
    let tx = f.check_release(65_610_000, 70);
    no_submit(&f.observe(2, 65_631_000, 6, 65_500_000, late));
    assert_eq!(f.port.state.requests.last_request_id, 2);
    assert!(matches!(
        f.port.state.requests.history[&1].stage,
        Stage::Abandoned(_)
    ));

    let config = Config {
        public: &public.config,
        registry: &public.registry,
        run_id: f.port.config.run_id,
        config_hash: f.port.config.config_hash,
        probe_origin_us: 0,
        sequence_window_blocks: 28,
    };
    let domain = f.port.binding.domain;
    let host = FixtureHost::start(&f.started, config.config_hash, &hex(&domain.authority));
    f.port = Committee::open(config, domain, host, &f.started).unwrap();
    let rows = f.poll(65_731_000);
    assert!(
        rows.iter()
            .any(|row| matches!(row,GovernanceOutput::Reconcile(x)
        if x.tx_hash==tx.tx_hash && x.nonce==tx.nonce && x.raw_tx_ref==tx.raw_tx_ref))
    );
    no_submit(&rows);

    let block = L1BlockRef {
        height: 34,
        hash: Hash32::new([34; 32]),
    };
    let receipt_ref = f.port.host.publish(
        0,
        "receipt-fixture",
        json!({"block":block,"tx_hash":tx.tx_hash}),
    );
    for (tick, stage) in [
        (68 * SEC, L1Stage::Included),
        (69_500_000, L1Stage::Finalized),
    ] {
        let at = f.at(tick, tick);
        no_submit(&f.call(
            at,
            GovernanceInput::Transaction(L1Transaction {
                lane: L1Lane::Governance,
                tx_hash: tx.tx_hash,
                nonce: tx.nonce,
                block,
                timestamp_s: 68,
                transaction_index: 0,
                successful: true,
                stage,
                receipt_ref: receipt_ref.clone(),
            }),
        ));
    }
    no_submit(&f.poll(77 * SEC));
    assert!(matches!(
        f.port.state.requests.active().unwrap().stage,
        Stage::Finalized(_)
    ));
    let position = L1Position {
        block: 34,
        tx: 0,
        log: 1,
    };
    let replay = ReplayPosition {
        key_us: 78 * SEC,
        kind: ReplayKind::Resume,
        index: ReplayIndex::L1(position),
    };
    let replay_ref = f.port.host.publish(0, "replay-fixture", &replay);
    let at = f.at(78 * SEC, 78 * SEC);
    no_submit(&f.call(
        at,
        GovernanceInput::ControlApplied {
            position,
            replay_ref,
        },
    ));
    assert!(f.port.state.requests.active().is_none());
    assert_eq!(
        f.port
            .state
            .applied_floor
            .as_ref()
            .map(|position| position.key_us),
        Some(78 * SEC)
    );

    // The late old HALT from S2 cannot veto eligible Force in the new branch.
    f.port.host.force_ready = [true, true, false];
    no_submit(&f.observe(2, 78_010_000, 6, 65_500_000, late));
    assert!(matches!(
        f.port.state.requests.active().unwrap().payload.intent,
        ControlIntent::Force(_)
    ));
}

#[test]
fn rs04_e3b_three_fresh_observations_and_b1_batch_bound() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "e3b", 28);
    let e3 = Facts::halted(70);
    for (i, theta) in [13_000_000, 16_000_000, 24_500_000].into_iter().enumerate() {
        f.pair(
            i as u64 + 1,
            theta,
            Facts {
                d: 1,
                halt: theta >= 24 * SEC,
                publisher: None,
                l1: theta / (2 * SEC) - 1,
                ..e3
            },
        );
        assert!(f.port.state.requests.active().is_none());
    }
    for (i, theta) in [
        63_500_000, 65_000_000, 66_500_000, 68_000_000, 68_250_000, 68_500_000,
    ]
    .into_iter()
    .enumerate()
    {
        f.pair(i as u64 + 4, theta, e3);
        if i < 5 {
            assert!(f.port.state.requests.active().is_none());
        }
    }
    f.check_release(68_511_000, 74);

    let mut f = Fixture::new(&public, "b1-batch-bound", 28);
    let b1 = Facts {
        g: 2,
        halt: false,
        pending: None,
        ..Facts::halted(66)
    };
    for (i, theta) in [
        63_000_000, 63_250_000, 63_500_000, 64_000_000, 64_500_000, 65_000_000, 65_250_000,
    ]
    .into_iter()
    .enumerate()
    {
        f.pair(
            i as u64 + 1,
            theta,
            Facts {
                d: if i < 2 { 1 } else { 2 },
                ..b1
            },
        );
    }
    let decision = f.decision(1, 65_261_000);
    assert_eq!(decision["reason"]["kind"], "HASH_DIVERGENCE");
    assert_eq!(decision["reason"]["height"], 2);
    assert_eq!(decision["wait"], "BATCH_BOUND_UNKNOWN");
    f.pair(
        8,
        65_500_000,
        Facts {
            l1: 32,
            pending: Some(1),
            ..b1
        },
    );
    f.check_release(65_511_000, 70);
}

#[test]
fn rs04_numeric_bounds_and_send_recheck() {
    let public = PublicInputs::fixture().unwrap();
    for (n, expected_guard) in [(28, 5), (64, 3)] {
        let mut f = Fixture::new(&public, &format!("n{n}"), n);
        let facts = Facts::halted(64);
        for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
            f.pair(q, theta, facts);
        }
        assert_eq!(
            f.decision(1, 63_511_000)["solution"]["d_max"],
            expected_guard
        );
        no_submit(&f.poll(63_521_000));
        no_submit(&f.observe(
            1,
            63_525_000,
            3,
            63_500_000,
            Facts {
                publisher: Some(false),
                ..facts
            },
        ));
        no_submit(&f.poll(63_531_000));
        assert!(f.port.state.requests.active().is_none());
        assert!(
            matches!(&f.port.state.requests.history[&1].stage, Stage::Abandoned(reason) if reason == "SEND_GUARD_LOST")
        );
    }
    for (name, facts, wait) in [
        (
            "guard-equality",
            Facts {
                g: 68,
                ..Facts::halted(64)
            },
            "NO_TARGET_HEIGHT",
        ),
        (
            "no-integer",
            Facts {
                max: 68,
                ..Facts::halted(64)
            },
            "NO_TARGET_HEIGHT",
        ),
        (
            "compatible-next",
            Facts {
                halt: false,
                ..Facts::halted(64)
            },
            "NO_RESUME_REASON",
        ),
        (
            "three-probes",
            Facts {
                probe_members: 3,
                ..Facts::halted(64)
            },
            "NO_TARGET_REGION",
        ),
    ] {
        let mut f = Fixture::new(&public, name, 28);
        for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
            f.pair(q, theta, facts);
        }
        assert_eq!(f.decision(1, 63_511_000)["wait"], wait);
        assert!(f.port.state.requests.active().is_none());
    }
}

#[test]
fn rs04_watermark_age_and_frozen_tip_boundaries() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "watermark", 28);
    let facts = Facts {
        uncertainty: 1_000,
        publisher: None,
        ..Facts::halted(64)
    };
    for (q, theta) in [(1, 62_012_000), (2, 62_262_000), (3, 62_512_000)] {
        f.pair(q, theta, facts);
    }
    no_submit(&f.observe(0, 63_511_000, 3, 62_512_000, facts));
    let decision = f.decision(0, 63_511_000);
    assert_eq!(decision["ordering_age_us"], 1_000_000);
    assert_eq!(decision["sorting"].as_array().unwrap().len(), 3);
    let decision = f.decision(0, 63_511_001);
    assert_eq!(decision["wait"], "ORDERING_STALE");
    assert!(decision["sorting"].as_array().unwrap().is_empty());

    let ready = Facts {
        publisher: Some(true),
        ..facts
    };
    f.pair(4, 63_750_000, ready);
    no_submit(&f.observe(0, 63_800_000, 5, 63_750_000, ready));
    assert_eq!(f.decision(0, 63_800_000)["wait"], "ORDERING_NOT_ADVANCING");
    assert!(
        f.decision(0, 63_800_000)["sorting"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(f.port.state.requests.active().is_none());
}

#[test]
fn rs04_shared_slot_arbitrates_both_control_kinds() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "common-force-then-resume", 28);
    f.port.host.force_ready = [false, false, true];
    no_submit(&f.poll(62_990_000));
    let reserved = f.port.state.requests.active().unwrap();
    assert_eq!(reserved.stage, Stage::Proposed);
    assert!(matches!(reserved.payload.intent, ControlIntent::Force(_)));
    let force_id = reserved.payload.request_id;
    let config = Config {
        public: &public.config,
        registry: &public.registry,
        run_id: f.port.config.run_id,
        config_hash: f.port.config.config_hash,
        probe_origin_us: 0,
        sequence_window_blocks: 28,
    };
    let domain = f.port.binding.domain;
    let mut host = FixtureHost::start(&f.started, config.config_hash, &hex(&domain.authority));
    host.force_ready = [false, false, true];
    f.port = Committee::open(config, domain, host, &f.started).unwrap();
    assert_eq!(
        f.port.state.requests.active(),
        f.port.state.requests.history.get(&force_id)
    );
    let facts = Facts::halted(64);
    for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
        f.pair(q, theta, facts);
    }
    assert_eq!(f.decision(1, 63_511_000)["intent"]["target_height"], 68);
    assert_eq!(f.port.state.requests.active, Some(force_id));
    assert_eq!(f.port.state.requests.last_request_id, force_id);
    f.port.host.force_ready = [false; 3];
    no_submit(&f.poll(63_520_000));
    assert!(matches!(&f.port.state.requests.history[&force_id].stage,
        Stage::Abandoned(cause) if cause == "PROPOSER_GUARD_LOST"));
    let selected = f.port.state.requests.active().unwrap().payload;
    assert_eq!(selected.request_id, force_id + 1);
    assert!(matches!(selected.intent, ControlIntent::Resume(_)));
    f.port.host.force_ready = [true; 3];
    f.check_release(63_520_000, 68);
    assert!(matches!(
        f.port.state.requests.active().unwrap().payload.intent,
        ControlIntent::Resume(_)
    ));

    for resume_first in [false, true] {
        let mut f = Fixture::new(
            &public,
            &format!("common-tick-resume-first-{resume_first}"),
            28,
        );
        for (q, theta) in [(1, 63_000_000), (2, 63_250_000)] {
            f.pair(q, theta, Facts { d: 1, ..facts });
        }
        f.refresh_before(63_511_000);
        if !resume_first {
            f.port.host.force_ready = [true; 3];
        }
        // Both observations and the passive Force view belong to one tick.
        for signer in 0..2 {
            no_submit(&f.install(signer, 63_511_000, 3, 63_500_000, facts));
        }
        if resume_first {
            f.port.host.force_ready = [true; 3];
        }
        assert!(f.port.state.requests.active().is_none());
        no_submit(&f.poll(63_511_000));
        assert_eq!(f.port.state.requests.history.len(), 1);
        assert!(matches!(
            f.port.state.requests.active().unwrap().payload.intent,
            ControlIntent::Resume(_)
        ));
        f.check_release(63_511_000, 68);
    }
}

#[test]
fn rs04_shared_slot_force_recovery_and_public_noop() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "common-force-noop", 28);
    f.port.host.force_ready = [true, true, false];
    no_submit(&f.poll(63_000_000));
    no_submit(&f.poll(63_010_000));
    let released = f.poll(63_020_000);
    let tx = released
        .into_iter()
        .find_map(|row| match row {
            GovernanceOutput::Submit(tx) => Some(tx),
            _ => None,
        })
        .unwrap();
    let id = f.port.state.requests.active.unwrap();
    let config = Config {
        public: &public.config,
        registry: &public.registry,
        run_id: f.port.config.run_id,
        config_hash: f.port.config.config_hash,
        probe_origin_us: 0,
        sequence_window_blocks: 28,
    };
    let domain = f.port.binding.domain;
    let host = FixtureHost::start(&f.started, config.config_hash, &hex(&domain.authority));
    f.port = Committee::open(config, domain, host, &f.started).unwrap();
    let out = f.poll(63_120_000);
    assert!(out.iter().any(|o| matches!(o, GovernanceOutput::Reconcile(same)
        if same.tx_hash == tx.tx_hash && same.nonce == tx.nonce && same.raw_tx_ref == tx.raw_tx_ref)));
    let block = L1BlockRef {
        height: 33,
        hash: Hash32::new([33; 32]),
    };
    let receipt_ref = f.port.host.publish(
        0,
        "force-receipt-fixture",
        json!({"block":block,"tx_hash":tx.tx_hash}),
    );
    let at = f.at(67_500_000, 67_500_000);
    no_submit(&f.call(
        at,
        GovernanceInput::Transaction(L1Transaction {
            lane: L1Lane::Governance,
            tx_hash: tx.tx_hash,
            nonce: tx.nonce,
            block,
            timestamp_s: 66,
            transaction_index: 0,
            successful: true,
            stage: L1Stage::Finalized,
            receipt_ref,
        }),
    ));
    assert!(matches!(
        f.port.state.requests.active().unwrap().stage,
        Stage::Finalized(_)
    ));
    let position = L1Position {
        block: 33,
        tx: 0,
        log: 1,
    };
    let mut replay = ReplayPosition {
        key_us: 76 * SEC,
        kind: ReplayKind::Resume,
        index: ReplayIndex::L1(position),
    };
    let wrong_ref = f.port.host.publish(0, "wrong-control-kind", &replay);
    let at = f.at(76 * SEC, 76 * SEC);
    no_submit(&f.call(
        at,
        GovernanceInput::ControlApplied {
            position,
            replay_ref: wrong_ref,
        },
    ));
    assert_eq!(f.port.state.requests.active, Some(id));
    replay.kind = ReplayKind::Force;
    f.port.host.applies = false;
    let replay_ref = f.port.host.publish(0, "force-noop-fixture", &replay);
    let at = f.at(76 * SEC, 76 * SEC);
    no_submit(&f.call(
        at,
        GovernanceInput::ControlApplied {
            position,
            replay_ref,
        },
    ));
    assert!(f.port.state.requests.active().is_none());
    assert_eq!(
        f.port.state.requests.history[&id].stage,
        Stage::Noop(replay)
    );
}

#[test]
fn rs04_reader_bound_derived_prefix_required() {
    let public = PublicInputs::fixture().unwrap();
    for (name, fault) in [
        ("rs03-d-valid", None),
        (
            "rs03-d-missing-previous",
            Some(PrefixFault::MissingPrevious),
        ),
        ("rs03-d-wrong-reader", Some(PrefixFault::WrongReader)),
        ("rs03-d-g-substitution", Some(PrefixFault::SubstituteG)),
    ] {
        let mut f = Fixture::new(&public, name, 28);
        let facts = Facts {
            d_prefix_fault: fault,
            ..Facts::halted(64)
        };
        for (q, theta) in [(1, 63_000_000), (2, 63_250_000), (3, 63_500_000)] {
            no_submit(&f.observe(0, theta + 1_000, q, theta, facts));
        }
        let decision = f.decision(0, 63_501_000);
        if fault.is_none() {
            assert_eq!(decision["reason"]["kind"], "HALTED_D_ADVANCED");
            assert_eq!(decision["intent"]["target_height"], 68);
            assert!(matches!(
                f.port.state.requests.active().unwrap().stage,
                Stage::Proposed
            ));
        } else {
            assert_eq!(decision["wait"], "VERIFIED_PREFIX_INCOMPLETE");
            assert!(decision["reason"].is_null());
            assert!(f.port.state.requests.active().is_none());
        }
    }
}

#[test]
fn rs04_clock_gap_resets_without_intervening_poll() {
    let public = PublicInputs::fixture().unwrap();
    let mut f = Fixture::new(&public, "clock-gap", 28);
    let facts = Facts {
        publisher: None,
        ..Facts::halted(64)
    };
    no_submit(&f.observe(0, 62_901_000, 1, 62_900_000, facts));
    no_submit(&f.observe(0, 63_001_000, 2, 63_000_000, facts));
    assert_eq!(
        f.decision(0, 63_001_000)["sorting"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    no_submit(&f.install_snapshot(
        0,
        FixtureObservation {
            q: 3,
            theta: 63_250_000,
            facts,
            sampled_at: 63_251_000,
        },
    ));
    assert_eq!(
        f.decision(0, 63_251_000)["sorting"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(f.decision(0, 63_251_000)["wait"], "ORDERING_NOT_ADVANCING");
}

#[path = "../live_governance/governance_boundaries.rs"]
mod rs02_governance_boundaries;
