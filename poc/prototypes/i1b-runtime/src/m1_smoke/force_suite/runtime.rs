//! Bounded real-worker fixture for the same-Pid installation boundary.

use crate::m1_smoke::{
    M1Result, check, checked, l1, problem,
    profile::{self, Install, NativeFinality, PublicInputs, ReadyMaterial, SECOND, SEED, SOURCE},
    worker::{self, FORCE_ACK, FORCE_INSTALL, FORCE_REJECT, FORCE_STEP, FORCE_WAIT, Launch},
};
use crate::{
    Id, hash_parts, native_config::Resolved, native_wire as p, native_wire_support as wire,
};
use poc_core::metadata::{RegionalMetadata, l2_timestamp_us};
use poc_types::domain::{
    CanonicalObject, Descriptor, Hash32, Pid, ReplayIndex, ReplayKind, ReplayPosition,
};
use poc_viewer_gfr::{
    self as gfr, GfrParameters, InitInput, ReplayReads, ReplayServices, ReplayStatus, Tail,
    VerificationProfile, VerifierBinding,
};
use prost::Message;
use serde_json::{Value, json};
use sim_espresso::{ReaderState, SimEspresso, TickUs, TimestampPolicy};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

const PARAMETERS: GfrParameters = GfrParameters {
    announcement_us: 10 * SECOND,
    grace_us: 8 * SECOND,
    expiry_us: 30 * SECOND,
};

fn save(root: &Path, name: &str, value: &Value) -> M1Result<()> {
    worker::durable_file(&root.join(name), &serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

fn l1_prefix(
    reader: &mut l1::Reader,
    inputs: &PublicInputs,
    first: usize,
    through_us: u64,
    control_height: u64,
    evidence: &mut Vec<Value>,
) -> M1Result<()> {
    for row in inputs
        .l1
        .rows
        .iter()
        .skip(first)
        .take_while(|row| row.finalized_at_us <= through_us)
    {
        let header = &row.header;
        let events = if header.height == control_height {
            vec![json!({
                "event":"force", "act":header.timestamp_s + PARAMETERS.announcement_us / SECOND,
                "position":{"block":header.height,"tx":0,"log":0},
                "seq":1,"branch":0,
                "policy":{"enabled_mask":1,"order":[0,1,2],"l1_floor":inputs.genesis.anchor.block.origin}
            })]
        } else {
            Vec::new()
        };
        let value = json!({
            "number":header.height, "timestamp":header.timestamp_s,
            "hash":format!("0x{}", poc_types::hex(header.hash.as_bytes())),
            "header_and_transactions": {
                "parentHash":format!("0x{}", poc_types::hex(header.parent_hash.as_bytes()))
            },
            "finalized_at_us":row.finalized_at_us, "events":events
        });
        reader.receive(&value, inputs)?;
        evidence.push(value);
    }
    Ok(())
}

fn fixture_launches(root: &Path, pid: Pid) -> M1Result<(Launch, Install)> {
    let inputs = PublicInputs::fixture()?;
    let setup = inputs.setup()?;
    let finality = NativeFinality(inputs.plans()?);
    let verification = VerificationProfile::Native {
        protocol_version: 1,
        verifier_version: 1,
        source_revision: std::env::var("M1_CANDIDATE")
            .unwrap_or_else(|_| "commonware-2026.10.0".into()),
    };
    let mut l1 = l1::Reader::regional();
    let mut history = Vec::new();
    let control = &inputs.l1.rows[4];
    l1_prefix(
        &mut l1,
        &inputs,
        0,
        control.finalized_at_us - 1,
        control.header.height,
        &mut history,
    )?;
    let mut reader = checked(ReaderState::new(
        SOURCE.to_vec(),
        b"force-suite-two-cid".to_vec(),
    ))?;
    let initial = {
        let metadata = RegionalMetadata::new(&inputs.config, &l1)?;
        checked(gfr::init(
            &InitInput::Genesis {
                config: inputs.config.clone(),
                genesis: inputs.genesis.clone(),
                parameters: PARAMETERS,
                expected_verification: verification.clone(),
            },
            &ReplayReads {
                espresso: &reader,
                l1: &l1,
            },
            &ReplayServices {
                config: &inputs.config,
                plan: &finality.0,
                metadata: &metadata,
                dep: setup.dep(),
                finality: Some(VerifierBinding {
                    verifier: &finality,
                    basis: &finality,
                    profile: verification.clone(),
                }),
            },
        ))?
        .state
        .ok_or_else(|| problem("fixture GFR did not initialize genesis"))?
    };
    let Tail::Next(a) = &initial.public_state().tail else {
        return Err(problem("fixture GFR did not assign A"));
    };
    let a_tick = l2_timestamp_us(&inputs.config, a.plan.window.h_min)?;
    let install_a = genesis_install(a.clone(), &inputs, a_tick - 40_000, None);

    let act_bound = control.header.timestamp_s * SECOND + PARAMETERS.announcement_us;
    let mut espresso = checked(SimEspresso::new(
        SOURCE.to_vec(),
        TimestampPolicy::Offset {
            offset_us: 0,
            quantum_us: 1,
        },
    ))?;
    let q = checked(espresso.propose(TickUs(act_bound), true, Vec::new()))?.q;
    let finalized_at = act_bound + 250_000;
    let row = checked(espresso.finalize(q, TickUs(finalized_at)))?.clone();
    worker::durable_file(
        &root.join("espresso.bin"),
        &checked(sim_espresso::encode_finalized(SOURCE, &row))?,
    )?;
    checked(reader.receive_block(SOURCE, row, TickUs(finalized_at)))?;
    let first = history.len();
    l1_prefix(
        &mut l1,
        &inputs,
        first,
        finalized_at,
        control.header.height,
        &mut history,
    )?;
    let metadata = RegionalMetadata::new(&inputs.config, &l1)?;
    let through = ReplayPosition {
        key_us: act_bound,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(q),
    };
    let replay = gfr::advance_global(
        &initial,
        &ReplayReads {
            espresso: &reader,
            l1: &l1,
        },
        &ReplayServices {
            config: &inputs.config,
            plan: &finality.0,
            metadata: &metadata,
            dep: setup.dep(),
            finality: Some(VerifierBinding {
                verifier: &finality,
                basis: &finality,
                profile: verification,
            }),
        },
        Some(&through),
    );
    check(
        replay.status == ReplayStatus::Ready,
        format!("fixture GFR replay {:?}", replay.status),
    )?;
    let state = replay.state.public_state();
    let Tail::Next(b) = &state.tail else {
        return Err(problem("fixture GFR did not assign B"));
    };
    let basis = state
        .plan_bases
        .get(&b.cid)
        .ok_or_else(|| problem("fixture GFR did not bind the historical plan"))?;
    let force_position = replay
        .added_records
        .iter()
        .find_map(|record| {
            (record.position.kind == ReplayKind::Force
                && record.position.index == ReplayIndex::L1(basis.active.force))
            .then_some(&record.position)
        })
        .ok_or_else(|| problem("fixture GFR did not commit the positioned Force record"))?;
    check(
        state.entries.is_empty() && b.cid != a.cid && b.anchor == inputs.genesis.anchor,
        "fixture Force changed G or failed to assign a distinct session",
    )?;
    let b_tick = l2_timestamp_us(&inputs.config, b.plan.window.h_min)?;
    let install_b = genesis_install(b.clone(), &inputs, b_tick - 40_000, Some(basis.encode()));
    ReadyMaterial::prepare(inputs.clone(), &install_a, pid)?;
    ReadyMaterial::prepare(inputs.clone(), &install_b, pid)?;
    save(
        root,
        "public-history.json",
        &json!({
            "source":"historical-control-fixture", "l1_source":poc_types::hex(l1::SOURCE),
            "before":{"branch":initial.public_state().branch,"g_rows":initial.public_state().entries.len(),"descriptor":a},
            "after":{"branch":state.branch,"g_rows":state.entries.len(),"descriptor":b,"l1_floor":state.l1_floor},
            "parameters":{"announcement_us":PARAMETERS.announcement_us,"grace_us":PARAMETERS.grace_us,"expiry_us":PARAMETERS.expiry_us},
            "l1_prefix":history,"espresso_delivered_us":finalized_at,
            "force_position":poc_types::hex(&checked(gfr::encode_position(force_position))?),
            "through":poc_types::hex(&checked(gfr::encode_position(&through))?),
            "lifecycle":replay.events,
        }),
    )?;
    worker::durable_file(
        &root.join("registry.bin"),
        &inputs.registry.encode_checked()?,
    )?;
    worker::durable_file(&root.join("namespace-a.bin"), &profile::namespace(a))?;
    worker::durable_file(&root.join("namespace-b.bin"), &profile::namespace(b))?;
    Ok((
        Launch {
            install: install_a,
            inputs,
            suite_run: None,
        },
        install_b,
    ))
}

fn genesis_install(
    descriptor: Descriptor,
    inputs: &PublicInputs,
    prepared_at_us: u64,
    plan_basis: Option<Vec<u8>>,
) -> Install {
    Install {
        descriptor,
        execution: inputs.genesis.clone(),
        prepared_at_us,
        plan_basis,
        history: Vec::new(),
        projected_l1_lag_us: None,
        resume_cut: None,
        resume_cut_digest: None,
    }
}

struct Process {
    child: Child,
    tx: Option<ChildStdin>,
    rx: ChildStdout,
    evidence: PathBuf,
    home: PathBuf,
    next_step: u64,
    exchange: u64,
    sample_seq: u64,
}

impl Process {
    fn start(root: &Path, pid: Pid, launch: &Launch) -> M1Result<Self> {
        let home = root.join("worker");
        let evidence = root.join("frames");
        fs::create_dir(&home)?;
        fs::create_dir(&evidence)?;
        let mut child = Command::new(std::env::current_exe()?)
            .args(["--force-suite-worker", &pid.get().to_string()])
            .arg(&home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(root.join("worker.stderr"))?)
            .spawn()?;
        let mut tx = child
            .stdin
            .take()
            .ok_or_else(|| problem("missing worker stdin"))?;
        let rx = child
            .stdout
            .take()
            .ok_or_else(|| problem("missing worker stdout"))?;
        let launch = serde_json::to_vec(launch)?;
        worker::durable_file(&evidence.join("000-launch.bin"), &launch)?;
        worker::write_frame(&mut tx, &launch)?;
        save(
            root,
            "process.json",
            &json!({"os_pid":child.id(),"pid":pid,"seed":SEED}),
        )?;
        Ok(Self {
            child,
            tx: Some(tx),
            rx,
            evidence,
            home,
            next_step: 0,
            exchange: 0,
            sample_seq: 0,
        })
    }

    fn grant(&mut self, config: &Resolved, tick: u64, kind: p::input::Kind) -> p::Grant {
        self.next_step += 1;
        let mut grant = p::Grant {
            binding: Some(config.binding(0)),
            logical_step_id: self.next_step,
            event_id: self.next_step,
            tick_us: tick,
            causal_wave: 0,
            tie_rank: wire::tie_hash(SEED, self.next_step).to_vec(),
            input: Some(p::Input { kind: Some(kind) }),
            grant_hash: Vec::new(),
        };
        grant.grant_hash = wire::grant_hash(&grant).to_vec();
        grant
    }

    fn exchange(&mut self, label: &str, command: &[u8]) -> M1Result<Vec<u8>> {
        self.exchange += 1;
        let tag = format!("{:03}-{label}", self.exchange);
        worker::durable_file(&self.evidence.join(format!("{tag}-input.bin")), command)?;
        let len = u32::from_be_bytes(command[33..37].try_into()?) as usize;
        worker::durable_file(
            &self.evidence.join(format!("{tag}-grant.bin")),
            &command[37..37 + len],
        )?;
        worker::write_frame(
            self.tx
                .as_mut()
                .ok_or_else(|| problem("worker input closed"))?,
            command,
        )?;
        let received =
            worker::frame(&mut self.rx)?.ok_or_else(|| problem("worker exited before response"))?;
        if received.first() == Some(&FORCE_ACK) {
            worker::durable_file(
                &self.evidence.join(format!("{tag}-ack.bin")),
                &received[1..],
            )?;
        } else {
            worker::durable_file(&self.evidence.join(format!("{tag}-reply.bin")), &received)?;
        }
        Ok(received)
    }

    fn apply(&mut self, label: &str, grant: &p::Grant, command: &[u8]) -> M1Result<p::Ack> {
        let reply = self.exchange(label, command)?;
        check(
            reply.first() == Some(&FORCE_ACK),
            format!("fixture {label} did not receive Ack: {reply:?}"),
        )?;
        let ack = p::Ack::decode(&reply[1..])?;
        let head = fs::read(self.home.join("root-step.head"))?;
        let binding = grant
            .binding
            .as_ref()
            .ok_or_else(|| problem("fixture missing worker binding"))?;
        check(
            ack.binding == grant.binding
                && ack.logical_step_id == grant.logical_step_id
                && ack.event_id == grant.event_id
                && ack.grant_hash == grant.grant_hash
                && ack.logical_ack_hash == wire::ack_hash(&ack)
                && head.len() == 88
                && &head[..8] == b"I1SHEAD1"
                && head[16..24] == ack.durable_step_sequence.to_be_bytes()
                && head[24..56] == ack.durable_step_hash
                && head[56..]
                    == hash_parts(
                        b"I1b/root-step-head/v1",
                        &[
                            &binding.run_id,
                            &binding.config_hash,
                            &binding.worker_id.to_be_bytes(),
                            &head[..56],
                        ],
                    ),
            "fixture Ack disagrees with binding or durable root-step head",
        )?;
        Ok(ack)
    }

    fn step(
        &mut self,
        label: &str,
        config: &Resolved,
        tick: u64,
        kind: p::input::Kind,
    ) -> M1Result<p::Ack> {
        let grant = self.grant(config, tick, kind);
        self.apply(label, &grant, &dispatch(config.cid, &grant, None))
    }

    fn clock(&mut self, config: &Resolved, at: u64) -> M1Result<u64> {
        let request = self.step(
            "clock-request",
            config,
            at,
            p::input::Kind::RequestSample(p::Empty {}),
        )?;
        let request_id = request
            .effects
            .iter()
            .find_map(|effect| match &effect.kind {
                Some(p::effect::Kind::ClockRequest(value)) => Some(value.request_id),
                _ => None,
            })
            .ok_or_else(|| problem("fixture ClockRequest missing"))?;
        self.sample_seq += 1;
        let node = config.profile(0);
        let lease_end = at + profile::LEASE_US;
        let sample = p::ClockSample {
            run_id: node.run_id.to_vec(),
            worker_id: node.node,
            incarnation: node.incarnation,
            clock_domain: node.clock_domain().to_vec(),
            rate_profile: crate::Profile::rate_profile().to_vec(),
            request_id,
            sequence: self.sample_seq,
            as_of_tick_us: at + profile::CLOCK_TRANSIT_US,
            node_time_at_as_of_us: i64::try_from(at + profile::CLOCK_TRANSIT_US)? + node.epsilon_us,
            uncertainty_us: node.epsilon_us.unsigned_abs(),
            lease_end_tick_us: lease_end,
        };
        self.step(
            "clock-sample",
            config,
            at + 2 * profile::CLOCK_TRANSIT_US,
            p::input::Kind::Sample(sample),
        )?;
        Ok(lease_end)
    }

    fn finish(&mut self) -> M1Result<()> {
        drop(self.tx.take());
        check(
            self.child.wait()?.success(),
            "fixture worker exited unsuccessfully",
        )
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn dispatch(cid: Id, grant: &p::Grant, install: Option<&[u8]>) -> Vec<u8> {
    let grant = grant.encode_to_vec();
    let mut bytes = Vec::new();
    bytes.push(if install.is_some() {
        FORCE_INSTALL
    } else {
        FORCE_STEP
    });
    bytes.extend_from_slice(&cid);
    bytes.extend_from_slice(&(grant.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&grant);
    bytes.extend_from_slice(install.unwrap_or_default());
    bytes
}

fn lifecycle(ack: &p::Ack, cid: Id, event: &str) -> bool {
    ack.effects.iter().any(|effect| {
        matches!(&effect.kind, Some(p::effect::Kind::Lifecycle(value))
        if value.cid == cid && value.event == event)
    })
}

fn vote(
    child: &mut Process,
    config: &Resolved,
    tick: u64,
    label: &str,
) -> M1Result<(p::Work, p::Timer, p::Envelope, u64)> {
    let start = child.step(
        &format!("{label}-enter"),
        config,
        tick,
        p::input::Kind::Start(config.start()),
    )?;
    check(
        lifecycle(&start, config.cid, "started"),
        "fixture expected real Enter",
    )?;
    let work = start
        .effects
        .iter()
        .find_map(|effect| match &effect.kind {
            Some(p::effect::Kind::Work(value)) if value.kind == p::WorkKind::Propose as i32 => {
                Some(value.clone())
            }
            _ => None,
        })
        .ok_or_else(|| problem("fixture native leader did not request a proposal"))?;
    let due = tick + work.duration_us;
    let completed = child.step(
        &format!("{label}-work"),
        config,
        due,
        p::input::Kind::WorkCompleted(work.clone()),
    )?;
    check(
        completed.effects.iter().any(|effect| {
            matches!(&effect.kind, Some(p::effect::Kind::Sign(sign))
        if sign.cid == config.cid && sign.action == p::SignAction::Created as i32)
        }),
        "fixture did not produce a real native signature",
    )?;
    let timer = completed
        .effects
        .iter()
        .find_map(|effect| match &effect.kind {
            Some(p::effect::Kind::TimerArm(value)) => Some(value.clone()),
            _ => None,
        })
        .ok_or_else(|| problem("fixture native vote did not leave a pending timer"))?;
    let sent = completed
        .effects
        .iter()
        .find_map(|effect| match &effect.kind {
            Some(p::effect::Kind::Send(value)) if value.channel == p::Channel::Vote as i32 => {
                Some(value.clone())
            }
            _ => None,
        })
        .ok_or_else(|| problem("fixture did not persist a native Vote send"))?;
    Ok((work, timer, sent, due))
}

pub(in crate::m1_smoke) fn two_cid(root: PathBuf, expire_clock: bool) -> M1Result<()> {
    fs::create_dir(&root)?;
    let pid = Pid::new(0)?;
    let (launch, install_b) = fixture_launches(&root, pid)?;
    let plans = launch.inputs.plans()?;
    let a = Resolved::normal(&plans, &launch.install.descriptor)?;
    let b = Resolved::normal(&plans, &install_b.descriptor)?;
    let b_bytes = serde_json::to_vec(&install_b)?;
    let a_slot = l2_timestamp_us(
        &launch.inputs.config,
        launch.install.descriptor.plan.window.h_min,
    )?;
    let b_slot = l2_timestamp_us(
        &launch.inputs.config,
        install_b.descriptor.plan.window.h_min,
    )?;
    let mut child = Process::start(&root, pid, &launch)?;
    let early = child.grant(
        &b,
        install_b.prepared_at_us,
        p::input::Kind::DriveReady(p::Empty {}),
    );
    check(
        child.exchange(
            "install-before-terminal",
            &dispatch(b.cid, &early, Some(&b_bytes)),
        )? == [FORCE_REJECT],
        "fixture accepted installation before A terminal",
    )?;
    let lease_end = child.clock(&a, launch.install.prepared_at_us)?;
    let ready = child.step(
        "a-ready",
        &a,
        launch.install.prepared_at_us + 1_000,
        p::input::Kind::DriveReady(p::Empty {}),
    )?;
    check(
        lifecycle(&ready, a.cid, "prepared"),
        "fixture expected A Ready",
    )?;
    let (work, timer, sent, signed_at) = vote(&mut child, &a, a_slot + 1_001, "a")?;
    let (terminal_tick, terminal_input) = if expire_clock {
        (lease_end, p::input::Kind::DriveReady(p::Empty {}))
    } else {
        (
            signed_at + 1_000,
            p::input::Kind::Close(p::Cid {
                cid: a.cid.to_vec(),
            }),
        )
    };
    let terminal_grant = child.grant(&a, terminal_tick, terminal_input);
    let terminal_cmd = dispatch(a.cid, &terminal_grant, None);
    let terminal = child.apply("a-terminal", &terminal_grant, &terminal_cmd)?;
    check(
        lifecycle(&terminal, a.cid, "terminated"),
        "fixture expected A terminal",
    )?;
    check(terminal.effects.iter().any(|effect| matches!(&effect.kind, Some(p::effect::Kind::Lifecycle(value))
        if value.event == "terminated" && value.reason == if expire_clock { "ClockUnsafe" } else { "Close" })),
        "fixture terminal reason differs")?;
    let mut raw_terminal = vec![FORCE_ACK];
    raw_terminal.extend_from_slice(&terminal.encode_to_vec());
    let old_witness = fs::read(child.home.join("witness"))?;
    check(
        child.exchange("a-replay-before-b", &terminal_cmd)? == raw_terminal,
        "fixture did not receive original A Ack before B",
    )?;

    child.clock(&a, install_b.prepared_at_us - 2_000)?;
    let restart = child.grant(
        &a,
        install_b.prepared_at_us,
        p::input::Kind::Start(a.start()),
    );
    check(
        child.exchange(
            "a-start-after-clock-recovery",
            &dispatch(a.cid, &restart, None),
        )? == [FORCE_REJECT],
        "fixture restarted A after a fresh clock sample",
    )?;
    let missing = child.grant(
        &b,
        install_b.prepared_at_us,
        p::input::Kind::DriveReady(p::Empty {}),
    );
    check(
        child.exchange("b-install-missing", &dispatch(b.cid, &missing, Some(&[])))? == [FORCE_WAIT],
        "fixture did not wait for B installation material",
    )?;
    let mut wrong: Install = serde_json::from_slice(&b_bytes)?;
    wrong.execution.native_hash = Hash32::new([0; 32]);
    let wrong_anchor = child.grant(
        &b,
        install_b.prepared_at_us,
        p::input::Kind::DriveReady(p::Empty {}),
    );
    check(
        child.exchange(
            "b-install-wrong-anchor",
            &dispatch(b.cid, &wrong_anchor, Some(&serde_json::to_vec(&wrong)?)),
        )? == [FORCE_REJECT],
        "fixture accepted contradictory B anchor",
    )?;
    let try_install = child.grant(
        &b,
        install_b.prepared_at_us,
        p::input::Kind::DriveReady(p::Empty {}),
    );
    let ready_b = child.apply(
        "b-install-ready",
        &try_install,
        &dispatch(b.cid, &try_install, Some(&b_bytes)),
    )?;
    check(
        lifecycle(&ready_b, b.cid, "prepared"),
        "fixture expected B Ready",
    )?;
    check(
        child.exchange("a-replay-after-b", &terminal_cmd)? == raw_terminal,
        "fixture did not receive original A Ack after B",
    )?;
    check(
        child.exchange(
            "a-replay-changed-cid",
            &dispatch(b.cid, &terminal_grant, None),
        )? == [FORCE_REJECT],
        "fixture accepted replay under a different cid",
    )?;
    let mut altered = terminal_grant.clone();
    altered.causal_wave += 1;
    altered.grant_hash = wire::grant_hash(&altered).to_vec();
    check(
        child.exchange("a-replay-changed-content", &dispatch(a.cid, &altered, None))?
            == [FORCE_REJECT],
        "fixture accepted altered replay content",
    )?;
    let mut repeated_event = child.grant(
        &b,
        install_b.prepared_at_us,
        p::input::Kind::DriveReady(p::Empty {}),
    );
    repeated_event.event_id = terminal_grant.event_id;
    repeated_event.tie_rank = terminal_grant.tie_rank.clone();
    repeated_event.grant_hash = wire::grant_hash(&repeated_event).to_vec();
    check(
        child.exchange("a-event-reused", &dispatch(b.cid, &repeated_event, None))?
            == [FORCE_REJECT],
        "fixture accepted committed event using another step",
    )?;
    for (label, kind) in [
        ("work", p::input::Kind::WorkCompleted(work)),
        ("timer", p::input::Kind::TimerFired(timer)),
        ("delivery", p::input::Kind::Deliver(sent)),
    ] {
        let grant = child.grant(&a, install_b.prepared_at_us, kind);
        check(
            child.exchange(&format!("late-a-{label}"), &dispatch(a.cid, &grant, None))?
                == [FORCE_REJECT],
            "fixture accepted late A input",
        )?;
        check(
            child.exchange(
                &format!("late-a-{label}-as-b"),
                &dispatch(b.cid, &grant, None),
            )? == [FORCE_REJECT],
            "fixture accepted A input under B cid",
        )?;
    }
    let (_, _, _, b_signed_at) = vote(&mut child, &b, b_slot + 1_001, "b")?;
    let done = child.step(
        "b-terminal",
        &b,
        b_signed_at + 1_000,
        p::input::Kind::Close(p::Cid {
            cid: b.cid.to_vec(),
        }),
    )?;
    check(
        lifecycle(&done, b.cid, "terminated"),
        "fixture expected B terminal before shutdown",
    )?;
    check(
        fs::read(child.home.join("witness"))? == old_witness,
        "fixture modified A witness after B",
    )?;
    child.finish()?;
    save(
        &root,
        "fixture.json",
        &json!({"seed":SEED,"terminal":if expire_clock {"ClockUnsafe"} else {"Close"},
        "pid":pid,"a_cid":a.cid,"b_cid":b.cid,"source":"historical-control-fixture",
        "scope":"native-runtime-worker", "workers_started":1, "final_certificates":0}),
    )
}
