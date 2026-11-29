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
use governance::{Effect, Event, Physical, ProbeReport, State, Step};
use probe::ReplyResult;
use types::{FileRef, ProbeReply, SubmissionBudget};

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

impl EventInput {
    fn into_event(
        self,
        raw: &RawValue,
        seq: u64,
        state: &State,
        registry: &RegistryRecord,
        keys: &[PrivateKey; 15],
        fixture_order: [u8; 3],
    ) -> Result<(Event, Option<u64>), Box<dyn Error>> {
        match self {
            Self::Probe {
                signer,
                tick_us,
                region,
                round,
                replies,
            } => {
                let requests = probe_requests(region, round).ok_or("invalid challenge round")?;
                let replies = replies
                    .into_iter()
                    .map(|reply| reply.sign(keys, round))
                    .collect::<Result<_, _>>()?;
                let bytes = serde_json::to_vec(&ProbeReport {
                    region,
                    round,
                    requests,
                    replies,
                })?;
                let delivered =
                    envelope(seq, tick_us, Some(signer), reference("probe-round", &bytes));
                let event =
                    state.probe_event(delivered, signer, 0, region, round, registry, &bytes);
                Ok((event, Some(round)))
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
                Ok((Event::observation(observation, resolved)?, None))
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
            let (event, round) = input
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
