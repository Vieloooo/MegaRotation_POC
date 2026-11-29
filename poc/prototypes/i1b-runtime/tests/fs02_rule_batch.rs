#![allow(dead_code)]

use std::{
    error::Error,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
};

use commonware_cryptography::ed25519::PrivateKey;
use poc_native_runtime::m1_smoke::force_suite::types;
use poc_types::domain::{Hash32, Pid, RegionId, RegistryRecord};
use serde::{Deserialize, Serialize, de};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};

// The component modules are private in the library. Compile their production
// sources in this test crate and use the library's shared DTOs.
#[path = "common/fs02_fixture.rs"]
mod fs02_fixture;
#[path = "../src/m1_smoke/force_suite/governance.rs"]
mod governance;
#[path = "../src/m1_smoke/force_suite/policy.rs"]
mod policy;
#[path = "../src/m1_smoke/force_suite/probe.rs"]
mod probe;
#[path = "../src/m1_smoke/force_suite/request.rs"]
mod request;

use fs02_fixture::{
    FixtureAuthority, PROFILE, RUN, config, envelope, identity_keys, observation_parts, params,
    probe_requests, reference, registry,
};
use governance::{
    Effect, Event, Physical, ProbeGroupManifest, ProbeGroupMemberRef, ProbeReport, State, Step,
};
use probe::ReplyResult;
use types::{DeliveredEvent, FileRef, ProbeReply, SubmissionBudget};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseInput<'a> {
    case_id: String,
    #[serde(
        default = "default_fixture_order",
        deserialize_with = "deserialize_fixture_order"
    )]
    fixture_order: [u8; 3],
    #[serde(borrow)]
    events: Vec<&'a RawValue>,
}

fn default_fixture_order() -> [u8; 3] {
    [0, 1, 2]
}

fn deserialize_fixture_order<'de, D: de::Deserializer<'de>>(
    deserializer: D,
) -> Result<[u8; 3], D::Error> {
    let order = <[u8; 3]>::deserialize(deserializer)?;
    let mut sorted = order;
    sorted.sort_unstable();
    if sorted != default_fixture_order() {
        return Err(de::Error::custom(
            "fixture_order must be a permutation of [0, 1, 2]",
        ));
    }
    Ok(order)
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum EventInput {
    Probe {
        signer: u8,
        tick_us: u64,
        region: RegionId,
        round: u64,
        replies: Vec<ReplyInput>,
    },
    ProbeGroup {
        signer: u8,
        tick_us: u64,
        round: u64,
        members: [GroupMemberInput; 3],
    },
    Observation {
        signer: u8,
        tick_us: u64,
        q: u64,
        theta_us: u64,
        lease_end_us: u64,
        prefix_complete: bool,
        incumbent: RegionId,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        budget: Option<BudgetInput>,
        #[serde(deserialize_with = "strict_physical")]
        physical: Vec<Physical>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupMemberInput {
    region: RegionId,
    replies: Vec<ReplyInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyInput {
    pid: Pid,
    received_us: u64,
    #[serde(default)]
    fault: Fault,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fault {
    #[default]
    #[serde(skip)]
    None,
    BadSignature,
    WrongChallenge,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetInput {
    as_of_tick_us: u64,
    broadcast_by_us: u64,
    inclusion_min_s: u64,
    inclusion_max_s: u64,
    valid_until_us: u64,
}

impl BudgetInput {
    fn resolve(self, commitment_ref: FileRef) -> SubmissionBudget {
        SubmissionBudget {
            as_of_tick_us: self.as_of_tick_us,
            broadcast_by_us: self.broadcast_by_us,
            inclusion_min_s: self.inclusion_min_s,
            inclusion_max_s: self.inclusion_max_s,
            valid_until_us: self.valid_until_us,
            commitment_ref,
        }
    }
}

// Keep the production Serde layout, including nested types. Some of those
// types allow unknown input fields, which this verification carrier rejects.
fn strict_physical<'de, D: de::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Physical>, D::Error> {
    Vec::<Value>::deserialize(deserializer)?
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let row: Physical = serde_json::from_value(value.clone())
                .map_err(|err| de::Error::custom(format!("physical row {}: {err}", index + 1)))?;
            if serde_json::to_value(&row).map_err(de::Error::custom)? != value {
                return Err(de::Error::custom(format!(
                    "physical row {} has fields outside the production layout",
                    index + 1
                )));
            }
            Ok(row)
        })
        .collect()
}

impl ReplyInput {
    fn sign(self, keys: &[PrivateKey; 15], round: u64) -> Result<ProbeReply, &'static str> {
        let request =
            probe::challenge(RUN, PROFILE, self.pid, round, 0).ok_or("invalid challenge round")?;
        let mut signature = probe::sign(&keys[usize::from(self.pid.get())], &request);
        let mut challenge_bytes = request.challenge_bytes;
        match self.fault {
            Fault::None => {}
            Fault::BadSignature => signature[0] ^= 1,
            Fault::WrongChallenge => challenge_bytes[0] ^= 1,
        }
        Ok(ProbeReply {
            pid: self.pid,
            received_us: self.received_us,
            challenge_bytes,
            signature,
        })
    }
}

fn report_json(
    region: RegionId,
    round: u64,
    replies: Vec<ReplyInput>,
    keys: &[PrivateKey; 15],
) -> Result<String, Box<dyn Error>> {
    let requests = probe_requests(region, round).ok_or("invalid challenge round")?;
    let replies = replies
        .into_iter()
        .map(|reply| reply.sign(keys, round))
        .collect::<Result<_, _>>()?;
    Ok(serde_json::to_string(&ProbeReport {
        region,
        round,
        requests,
        replies,
    })?)
}

#[derive(Serialize)]
struct GroupEvidence {
    manifest_json: String,
    reports: [ReportEvidence; 3],
}

#[derive(Serialize)]
struct ReportEvidence {
    raw_ref: FileRef,
    report_json: String,
}

impl GroupEvidence {
    fn new(
        signer: u8,
        tick_us: u64,
        round: u64,
        mut members: [GroupMemberInput; 3],
        keys: &[PrivateKey; 15],
    ) -> Result<Self, Box<dyn Error>> {
        members.sort_by_key(|member| member.region.get());
        if members.each_ref().map(|member| member.region.get()) != [0, 1, 2] {
            return Err("probe_group members must contain regions 0, 1 and 2 once each".into());
        }
        let (_, close_us) = probe::interval(0, round).ok_or("invalid challenge round")?;
        let recipient = format!("signer{signer}");
        let mut references = Vec::with_capacity(3);
        let mut reports = Vec::with_capacity(3);
        for GroupMemberInput { region, replies } in members {
            let report_json = report_json(region, round, replies, keys)?;
            let raw_ref = reference("probe-round", report_json.as_bytes());
            references.push(ProbeGroupMemberRef {
                region,
                round,
                source: format!("fixture-probe/{}", region.get()),
                source_seq: round,
                produced_us: close_us,
                recipient: recipient.clone(),
                delivered_us: tick_us,
                raw_ref: raw_ref.clone(),
            });
            reports.push(ReportEvidence {
                raw_ref,
                report_json,
            });
        }
        let manifest = ProbeGroupManifest {
            version: 1,
            run_id: RUN,
            config_hash: PROFILE,
            signer,
            recipient,
            original_delivery_us: tick_us,
            round,
            members: references
                .try_into()
                .map_err(|_| "invalid probe_group members")?,
        };
        Ok(Self {
            manifest_json: serde_json::to_string(&manifest)?,
            reports: reports
                .try_into()
                .map_err(|_| "invalid probe_group members")?,
        })
    }

    fn envelope(&self, seq: u64, tick_us: u64, signer: u8) -> DeliveredEvent {
        let mut delivered = envelope(
            seq,
            tick_us,
            Some(signer),
            reference("probe-group-manifest", self.manifest_json.as_bytes()),
        );
        delivered.kind = "probe_group".into();
        delivered
    }

    fn event(
        &self,
        state: &State,
        delivered: DeliveredEvent,
        registry: &RegistryRecord,
    ) -> Result<Event, &'static str> {
        state.probe_group_event(
            delivered,
            self.manifest_json.as_bytes(),
            self.reports
                .each_ref()
                .map(|report| report.report_json.as_bytes()),
            registry,
        )
    }
}

struct ResolvedEvent {
    event: Event,
    round: Option<u64>,
    group: Option<GroupEvidence>,
}

impl EventInput {
    fn into_event(
        self,
        raw: &RawValue,
        seq: u64,
        state: &State,
        registry: &RegistryRecord,
        keys: &[PrivateKey; 15],
        fixture_order: [u8; 3],
    ) -> Result<ResolvedEvent, Box<dyn Error>> {
        match self {
            Self::Probe {
                signer,
                tick_us,
                region,
                round,
                replies,
            } => {
                let report = report_json(region, round, replies, keys)?;
                let bytes = report.as_bytes();
                let delivered =
                    envelope(seq, tick_us, Some(signer), reference("probe-round", bytes));
                let event = state.probe_event(delivered, signer, 0, region, round, registry, bytes);
                Ok(ResolvedEvent {
                    event,
                    round: Some(round),
                    group: None,
                })
            }
            Self::ProbeGroup {
                signer,
                tick_us,
                round,
                members,
            } => {
                let group = GroupEvidence::new(signer, tick_us, round, members, keys)?;
                let event = group.event(state, group.envelope(seq, tick_us, signer), registry)?;
                Ok(ResolvedEvent {
                    event,
                    round: Some(round),
                    group: Some(group),
                })
            }
            Self::Observation {
                signer,
                tick_us,
                q,
                theta_us,
                lease_end_us,
                prefix_complete,
                incumbent,
                budget,
                physical,
            } => {
                i64::try_from(tick_us).map_err(|_| "tick_us exceeds fixture clock range")?;
                let raw = reference("public-observation", raw.get().as_bytes());
                let delivered = envelope(seq, tick_us, Some(signer), raw.clone());
                let (mut observation, mut resolved) =
                    observation_parts(delivered, signer, q, theta_us, lease_end_us, incumbent);
                if fixture_order != default_fixture_order() {
                    let (history_hash, basis) = resolved
                        .history
                        .as_mut()
                        .expect("observation fixture includes policy history");
                    basis.order = fixture_order;
                    *history_hash = Hash32::new(Sha256::digest(serde_json::to_vec(basis)?).into());
                    let sha256 = poc_types::hex(history_hash.as_bytes());
                    observation.history_policy_ref = FileRef {
                        path: format!("fixture-history-policy/{sha256}.json"),
                        sha256,
                    };
                }
                if !prefix_complete {
                    observation.espresso_verified = None;
                }
                observation.submission_budget_ref = budget.as_ref().map(|_| raw.clone());
                resolved.budget = budget.map(|budget| (raw.clone(), budget.resolve(raw)));
                resolved.physical = physical;
                Ok(ResolvedEvent {
                    event: Event::observation(observation, resolved)?,
                    round: None,
                    group: None,
                })
            }
        }
    }
}

#[derive(Serialize)]
struct StepRow<'a> {
    kind: &'static str,
    case_id: &'a str,
    step_index: u64,
    round: Option<u64>,
    step: Step,
    state: RequestState,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<GroupEvidence>,
}

#[derive(Serialize)]
struct RequestState {
    active: Option<u64>,
    last_request_id: u64,
    last_control_seq: u64,
}

#[derive(Default, Serialize)]
struct Summary {
    kind: &'static str,
    cases_completed: u64,
    step_calls: u64,
    authenticated_replies: usize,
    proposals: u64,
    sign_intents: u64,
    actual_signatures: u64,
    released_broadcasts: u64,
    evm_receipts: u64,
    unique_valid_controls: u64,
}

impl Summary {
    fn record(&mut self, step: &Step) {
        self.authenticated_replies += step
            .probe_log
            .iter()
            .flat_map(|log| &log.replies)
            .filter(|&&reply| reply == ReplyResult::Counted)
            .count();
        for effect in &step.actions {
            match effect {
                Effect::Propose { .. } => self.proposals += 1,
                Effect::Sign { .. } => self.sign_intents += 1,
                _ => {}
            }
        }
    }
}

fn write_row(writer: &mut impl Write, row: &impl Serialize) -> Result<(), Box<dyn Error>> {
    serde_json::to_writer(&mut *writer, row)?;
    writer.write_all(b"\n")?;
    Ok(())
}

#[test]
#[ignore = "requires FS02_BATCH_INPUT and FS02_BATCH_OUTPUT JSONL paths"]
fn run_rule_batch() -> Result<(), Box<dyn Error>> {
    let input_path = std::env::var_os("FS02_BATCH_INPUT").ok_or("FS02_BATCH_INPUT is required")?;
    let output_path =
        std::env::var_os("FS02_BATCH_OUTPUT").ok_or("FS02_BATCH_OUTPUT is required")?;
    let input = File::open(&input_path)?;
    if std::fs::canonicalize(&output_path).ok().as_ref()
        == Some(&std::fs::canonicalize(&input_path)?)
    {
        return Err("FS02_BATCH_INPUT and FS02_BATCH_OUTPUT must be separate files".into());
    }
    let mut output = BufWriter::new(File::create(output_path)?);
    let public = config();
    let cfg = params(&public);
    let keys = identity_keys();
    let registry = registry(&keys);
    let mut summary = Summary {
        kind: "summary",
        ..Summary::default()
    };

    for (line_index, line) in BufReader::new(input).lines().enumerate() {
        let line_number = line_index + 1;
        let line = line.map_err(|err| format!("line {line_number}: {err}"))?;
        let case: CaseInput<'_> =
            serde_json::from_str(&line).map_err(|err| format!("line {line_number}: {err}"))?;
        let mut state = State::new(RUN, PROFILE);
        for (index, raw) in case.events.into_iter().enumerate() {
            let step_index = (index + 1) as u64;
            let at_event = |err: &dyn std::fmt::Display| {
                format!(
                    "line {line_number}, case {:?}, event {step_index}: {err}",
                    case.case_id
                )
            };
            let input: EventInput =
                serde_json::from_str(raw.get()).map_err(|err| at_event(&err))?;
            let ResolvedEvent {
                event,
                round,
                group,
            } = input
                .into_event(
                    raw,
                    step_index,
                    &state,
                    &registry,
                    &keys,
                    case.fixture_order,
                )
                .map_err(|err| at_event(&err))?;
            summary.step_calls += 1;
            let step = state
                .step(&cfg, &FixtureAuthority, event)
                .map_err(|err| at_event(&err))?;
            summary.record(&step);
            write_row(
                &mut output,
                &StepRow {
                    kind: "step",
                    case_id: &case.case_id,
                    step_index,
                    round,
                    step,
                    state: RequestState {
                        active: state.requests.active,
                        last_request_id: state.requests.last_request_id,
                        last_control_seq: state.requests.last_control_seq,
                    },
                    group,
                },
            )
            .map_err(|err| at_event(&err))?;
        }
        summary.cases_completed += 1;
    }
    write_row(&mut output, &summary)?;
    output.flush()?;
    Ok(())
}

#[test]
fn joint_replay_and_atomic_rejection() -> Result<(), Box<dyn Error>> {
    use fs02_fixture::{CID, HEAD};
    use poc_types::domain::{ReplayIndex, ReplayKind, ReplayPosition, ResultKey};
    use serde_json::json;

    const TICK: u64 = 14_300_000;
    let public = config();
    let cfg = params(&public);
    let keys = identity_keys();
    let registry = registry(&keys);
    let members = |round, counts: [u8; 3]| -> [GroupMemberInput; 3] {
        std::array::from_fn(|index| {
            let region = index as u8;
            GroupMemberInput {
                region: RegionId::new(region).unwrap(),
                replies: (0..counts[index])
                    .map(|member| ReplyInput {
                        pid: Pid::new(5 * region + member).unwrap(),
                        received_us: round * 1_000_000 + 300_000,
                        fault: Fault::None,
                    })
                    .collect(),
            }
        })
    };
    let single = |state: &mut State,
                  seq,
                  tick,
                  round,
                  member: GroupMemberInput|
     -> Result<Step, Box<dyn Error>> {
        let report = report_json(member.region, round, member.replies, &keys)?;
        let delivered = envelope(
            seq,
            tick,
            Some(0),
            reference("probe-round", report.as_bytes()),
        );
        let event = state.probe_event(
            delivered,
            0,
            0,
            member.region,
            round,
            &registry,
            report.as_bytes(),
        );
        Ok(state.step(&cfg, &FixtureAuthority, event)?)
    };
    let mut baseline = State::new(RUN, PROFILE);
    let mut seq = 1;
    let physical = Physical {
        branch: 0,
        result: ResultKey {
            cid: CID,
            block_hash: HEAD,
        },
        native_hash: HEAD,
        available: governance::Tip {
            q: 1,
            theta_us: 11_200_000,
        },
        accepted: ReplayPosition {
            key_us: 11_200_000,
            kind: ReplayKind::Espresso,
            index: ReplayIndex::Espresso(1),
        },
        qualified_at_us: 11_200_000,
    };
    for round in 12..=14 {
        let theta = round * 1_000_000 + 200_000;
        let observation = RawValue::from_string(json!({
            "kind": "observation", "signer": 0, "tick_us": theta, "q": round - 10,
            "theta_us": theta, "lease_end_us": 16_000_000, "prefix_complete": true,
            "incumbent": 0, "physical": if round == 12 { vec![physical.clone()] } else { vec![] },
            "budget": {"as_of_tick_us": theta, "broadcast_by_us": 15_000_000,
                "inclusion_min_s": 16, "inclusion_max_s": 16, "valid_until_us": 16_000_000}
        }).to_string())?;
        let event = serde_json::from_str::<EventInput>(observation.get())?
            .into_event(
                &observation,
                seq,
                &baseline,
                &registry,
                &keys,
                default_fixture_order(),
            )?
            .event;
        assert!(
            baseline
                .step(&cfg, &FixtureAuthority, event)?
                .actions
                .is_empty()
        );
        seq += 1;
        if round < 14 {
            for member in members(round, [3; 3]) {
                assert!(
                    single(&mut baseline, seq, theta + 100_000, round, member)?
                        .actions
                        .is_empty()
                );
                seq += 1;
            }
        }
    }

    let evidence = GroupEvidence::new(0, TICK, 14, members(14, [3, 4, 5]), &keys)?;
    let mut replay_state = baseline.clone();
    let delivered = evidence.envelope(seq, TICK, 0);
    let original = evidence.event(&replay_state, delivered.clone(), &registry)?;

    let mut other_profile = State::new(RUN, Hash32::new([18; 32]));
    let poll = envelope(seq, TICK, Some(0), reference("poll", b"poll"));
    other_profile.step(
        &cfg,
        &FixtureAuthority,
        Event::delivered(poll, Some(0), governance::Input::Poll)?,
    )?;
    let other_before = serde_json::to_vec(&other_profile)?;
    assert_eq!(
        other_profile.step(&cfg, &FixtureAuthority, original.clone()),
        Err("PROBE_GROUP_SCOPE")
    );
    assert_eq!(serde_json::to_vec(&other_profile)?, other_before);

    let original_step = replay_state.step(&cfg, &FixtureAuthority, original)?;
    assert_eq!(original_step.log_seq, seq);
    assert_eq!(original_step.decisions[0].reason, "STALL_ELIGIBLE");
    assert_eq!(original_step.decisions[0].target, RegionId::new(1).ok());
    assert_eq!(original_step.reason.as_deref(), Some("NO_QUORUM"));
    assert!(
        matches!(original_step.actions.as_slice(), [Effect::Propose { payload, signer: 0, .. }]
        if payload.request_id == 1 && payload.control_seq == 1 && payload.intent.enabled_mask == 6)
    );
    assert_eq!(replay_state.requests.history.len(), 1);
    assert_eq!(
        original_step
            .probe_log
            .iter()
            .map(|row| row.responsive_count)
            .collect::<Vec<_>>(),
        [Some(3), Some(4), Some(5)]
    );

    let replay_before = serde_json::to_vec(&replay_state)?;
    let replay_delivery = DeliveredEvent {
        seq: seq + 1,
        delivered_us: 20_000_000,
        ..delivered
    };
    let replay = evidence.event(&replay_state, replay_delivery.clone(), &registry)?;
    assert_eq!(
        replay_state.step(&cfg, &FixtureAuthority, replay)?,
        original_step
    );
    let changed = GroupEvidence::new(0, TICK, 14, members(14, [3, 4, 4]), &keys)?;
    let changed_delivery = DeliveredEvent {
        raw_ref: reference("probe-group-manifest", changed.manifest_json.as_bytes()),
        ..replay_delivery
    };
    let conflict = changed.event(&replay_state, changed_delivery, &registry)?;
    assert_eq!(
        replay_state.step(&cfg, &FixtureAuthority, conflict),
        Err("CONFLICTING_EVENT")
    );
    assert_eq!(serde_json::to_vec(&replay_state)?, replay_before);

    let [_, _, prior_c] = members(14, [3; 3]);
    assert!(
        single(&mut baseline, seq, TICK, 14, prior_c)?
            .actions
            .is_empty()
    );
    seq += 1;
    let atomic_before = serde_json::to_vec(&baseline)?;
    let delivered = evidence.envelope(seq, TICK, 0);
    let bad_group = evidence.event(&baseline, delivered.clone(), &registry)?;
    assert_eq!(
        baseline.step(&cfg, &FixtureAuthority, bad_group),
        Err("CONFLICTING_PROBE_REPORT")
    );
    assert_eq!(serde_json::to_vec(&baseline)?, atomic_before);

    let original_reports = evidence
        .reports
        .each_ref()
        .map(|row| row.report_json.as_bytes());
    let mut wrong_report = original_reports[0].to_vec();
    wrong_report.push(b'\n');
    let [_, b, c] = original_reports;
    assert!(matches!(
        baseline.probe_group_event(
            delivered,
            evidence.manifest_json.as_bytes(),
            [&wrong_report, b, c],
            &registry
        ),
        Err("PROBE_GROUP_REPORT_REF")
    ));
    assert_eq!(serde_json::to_vec(&baseline)?, atomic_before);

    let [_, later_b, _] = members(14, [3, 4, 5]);
    let next = single(&mut baseline, seq, TICK, 14, later_b)?;
    assert_eq!(next.log_seq, seq);
    assert!(
        matches!(next.actions.as_slice(), [Effect::Propose { payload, .. }]
        if payload.request_id == 1 && payload.control_seq == 1 && payload.intent.enabled_mask == 2)
    );
    Ok(())
}
