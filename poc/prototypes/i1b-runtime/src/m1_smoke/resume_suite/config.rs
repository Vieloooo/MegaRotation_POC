//! Input schema and semantic checks shared by the preflight and future runtime.
use super::super::{M1Result, check, force_suite::config::reference_bytes, problem};
use super::api::{FileRef, L1Lane, Pid, ReaderId, RegionId, VERSION};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub schema_version: u16,
    pub case_id: String,
    pub run_id: String,
    pub schedule_id: String,
    pub profile: FileRef,
    pub seeds: Seeds,
    pub fault_batches: Vec<FaultBatch>,
    pub end: End,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seeds {
    pub scheduler: u64,
    pub workload: u64,
    pub fault: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub profile_version: u16,
    pub profile_id: String,
    pub config_ref: String,
    pub sequence_window_blocks: u64,
    pub expire_us: u64,
    pub session_end_grace_us: u64,
    pub reader_delays_us: ReaderDelays,
    pub materials: Materials,
    pub limits: Limits,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReaderDelays {
    pub gfr: [u64; 2],
    pub d: [u64; 2],
    pub signer: [u64; 3],
    pub certifier: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Materials {
    pub registry: FileRef,
    pub public_config: FileRef,
    pub policy_history: FileRef,
    pub l1_headers: FileRef,
    pub dep: FileRef,
    pub workload: FileRef,
    pub clock_and_links: FileRef,
}

impl Materials {
    fn refs(&self) -> [(&'static str, &FileRef); 7] {
        [
            ("registry", &self.registry),
            ("public_config", &self.public_config),
            ("policy_history", &self.policy_history),
            ("l1_headers", &self.l1_headers),
            ("dep", &self.dep),
            ("workload", &self.workload),
            ("clock_and_links", &self.clock_and_links),
        ]
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_events: u64,
    pub max_evidence_bytes: u64,
    pub dep_through_height: u64,
    pub l1_through_block: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaultBatch {
    pub id: u64,
    pub trigger: Trigger,
    pub operations: Vec<FaultOperation>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Trigger {
    Tick {
        tick_us: u64,
    },
    PublisherBeforeSubmit {
        height: u64,
        armed_tick_us: u64,
        deadline_tick_us: u64,
    },
}

impl Trigger {
    fn start(self) -> u64 {
        match self {
            Self::Tick { tick_us } => tick_us,
            Self::PublisherBeforeSubmit { armed_tick_us, .. } => armed_tick_us,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaultOperation {
    Espresso {
        mode: EspressoMode,
    },
    Service {
        role: ServiceRole,
        running: bool,
    },
    Withhold {
        reader: ReaderId,
        stream: ReaderStream,
        object_key: String,
        withheld: bool,
    },
    WorkerMaterial {
        pid: Pid,
        object_key: String,
        withheld: bool,
    },
    Signer {
        signer: u8,
        running: bool,
    },
    Reachability {
        region: RegionId,
        mask: u8,
    },
    Participation {
        region: RegionId,
        mask: u8,
    },
    LoseBroadcastReply {
        lane: L1Lane,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EspressoMode {
    Running,
    StopFinalized,
    FreezeTheta,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceRole {
    Publisher,
    Batcher,
    Certifier,
    DaWrite,
    L1Mining,
    L1Finality,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderStream {
    Espresso,
    L1,
    Da,
    Cut,
    PublisherPath,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    pub freeze: Freeze,
    pub stop: StopCondition,
    pub hard_end_us: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Freeze {
    Tick { tick_us: u64 },
    FirstGCovering { height: u64 },
    None {},
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopCondition {
    AtHardEnd,
    BothDCoverFrozenPrefix,
    BothDVerifyNextRegular,
}

#[derive(Serialize)]
struct Receipt<'a> {
    schema_version: u16,
    result: &'static str,
    run_id: &'a str,
    case_id: &'a str,
    scenario_sha256: String,
    profile_sha256: &'a str,
    config_ref: &'a str,
    sequence_window_blocks: u64,
    materials: BTreeMap<&'static str, &'a FileRef>,
    fault_batches: usize,
}

pub struct BoundInput {
    pub scenario: Scenario,
    pub profile: Profile,
    pub scenario_sha256: String,
}

impl BoundInput {
    pub fn load(scenario_path: &Path, input_root: &Path) -> M1Result<Self> {
        let root = input_root.canonicalize()?;
        let path = scenario_path.canonicalize()?;
        check(
            path.is_file() && path.starts_with(&root),
            "scenario is outside input root",
        )?;
        let raw = fs::read(&path)?;
        let scenario: Scenario = serde_json::from_slice(&raw)?;
        check(
            scenario.schema_version == VERSION,
            "unsupported RESUME schema version",
        )?;
        identifier(&scenario.case_id)?;
        identifier(&scenario.schedule_id)?;
        hash_string(&scenario.run_id)?;

        let profile_bytes = read_ref(&root, &scenario.profile)?;
        let profile: Profile = serde_json::from_slice(&profile_bytes)?;
        profile.validate()?;
        for (_, reference) in profile.materials.refs() {
            read_ref(&root, reference)?;
        }
        scenario.validate(&profile)?;

        Ok(Self {
            scenario,
            profile,
            scenario_sha256: poc_types::hex(&Sha256::digest(&raw)),
        })
    }
}

impl Profile {
    fn validate(&self) -> M1Result<()> {
        check(
            self.profile_version == VERSION,
            "unsupported RESUME profile version",
        )?;
        identifier(&self.profile_id)?;
        hash_string(&self.config_ref)?;
        let (dep_min, l1_min) = match (self.sequence_window_blocks, self.expire_us) {
            (28, 12_000_000 | 30_000_000) => (160, 100),
            (64, 30_000_000) => (2048, 1024),
            _ => return Err(problem("unsupported RESUME window and expiry combination")),
        };
        check(
            self.session_end_grace_us == 3_000_000,
            "invalid RESUME SessionEnd grace",
        )?;
        check(
            self.limits.max_events > 0
                && self.limits.max_evidence_bytes > 0
                && self.limits.dep_through_height >= dep_min
                && self.limits.l1_through_block >= l1_min,
            "invalid RESUME limits or fixture coverage",
        )
    }
}

impl Scenario {
    fn validate(&self, profile: &Profile) -> M1Result<()> {
        let hard_end = self.end.hard_end_us;
        let limits = profile.limits;
        check(hard_end > 0, "hard end must be positive")?;
        if profile.sequence_window_blocks == 28 {
            check(
                hard_end <= 160_000_000 && limits.max_events <= 1_000_000,
                "N28 hard limit exceeded",
            )?;
        }
        if self.end.stop == StopCondition::BothDVerifyNextRegular {
            check(
                profile.sequence_window_blocks == 28 && matches!(self.end.freeze, Freeze::None {}),
                "the next-regular stop requires an unfrozen N28 run",
            )?;
        }
        match self.end.freeze {
            Freeze::Tick { tick_us } => check(tick_us <= hard_end, "freeze is after hard end")?,
            Freeze::FirstGCovering { height } => check(
                height <= limits.dep_through_height,
                "freeze height beyond DEP coverage",
            )?,
            Freeze::None {} => check(
                self.end.stop != StopCondition::BothDCoverFrozenPrefix,
                "frozen-prefix stop requires a freeze",
            )?,
        }
        let mut ids = BTreeSet::new();
        let mut destinations = BTreeSet::new();
        let mut previous_tick = 0;
        for batch in &self.fault_batches {
            let start = batch.trigger.start();
            check(
                start >= previous_tick && start <= hard_end,
                "fault triggers out of order or beyond hard end",
            )?;
            check(
                batch.id > 0 && ids.insert(batch.id) && !batch.operations.is_empty(),
                "invalid or repeated fault batch",
            )?;
            if let Trigger::PublisherBeforeSubmit {
                height,
                deadline_tick_us,
                ..
            } = batch.trigger
            {
                check(
                    height > 0 && height <= limits.dep_through_height,
                    "invalid Publisher trigger height",
                )?;
                check(
                    start <= deadline_tick_us && deadline_tick_us <= hard_end,
                    "invalid Publisher trigger window",
                )?;
            }
            for operation in &batch.operations {
                let key = operation.destination()?;
                check(
                    destinations.insert((batch.trigger, key)),
                    "conflicting writes at one fault trigger",
                )?;
            }
            previous_tick = start;
        }
        Ok(())
    }
}

impl FaultOperation {
    pub(in crate::m1_smoke) fn destination(&self) -> M1Result<String> {
        let key = match self {
            Self::Espresso { .. } => "espresso".to_string(),
            Self::Service { role, .. } => format!("service/{role:?}"),
            Self::Withhold {
                reader,
                stream,
                object_key,
                ..
            } => {
                material_key(object_key)?;
                format!("reader/{reader:?}/{stream:?}/{object_key}")
            }
            Self::WorkerMaterial {
                pid, object_key, ..
            } => {
                material_key(object_key)?;
                format!("worker/{}/{object_key}", pid.get())
            }
            Self::Signer { signer, .. } => {
                check(*signer < 3, "invalid signer index")?;
                format!("signer/{signer}")
            }
            Self::Reachability { region, mask } | Self::Participation { region, mask } => {
                check(*mask <= 31, "region mask exceeds five members")?;
                let kind = if matches!(self, Self::Reachability { .. }) {
                    "reachability"
                } else {
                    "participation"
                };
                format!("{kind}/{}", region.get())
            }
            Self::LoseBroadcastReply { lane } => format!("lose_reply/{lane:?}"),
        };
        Ok(key)
    }
}

fn material_key(value: &str) -> M1Result<()> {
    check(
        !value.is_empty()
            && value.len() <= 256
            && value.bytes().all(|byte| byte.is_ascii_graphic()),
        "invalid material object key",
    )
}

fn identifier(value: &str) -> M1Result<()> {
    check(
        !value.is_empty()
            && value.len() <= 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte)),
        "invalid scenario, schedule or profile identifier",
    )
}

fn hash_string(value: &str) -> M1Result<()> {
    check(
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            && value.bytes().any(|byte| byte != b'0'),
        "expected nonzero lowercase 32-byte hex",
    )
}

fn read_ref(root: &Path, reference: &FileRef) -> M1Result<Vec<u8>> {
    hash_string(&reference.sha256)?;
    check(
        reference.path.split('/').all(|segment| {
            !segment.is_empty()
                && !matches!(segment, "." | "..")
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        }),
        "invalid RESUME FileRef path",
    )?;
    reference_bytes(root, reference)
}

pub(in crate::m1_smoke) fn check_receipt(input: &BoundInput, output: &Path) -> M1Result<()> {
    let receipt = Receipt {
        schema_version: VERSION,
        result: "INTERFACE_INPUT_BOUND",
        run_id: &input.scenario.run_id,
        case_id: &input.scenario.case_id,
        scenario_sha256: input.scenario_sha256.clone(),
        profile_sha256: &input.scenario.profile.sha256,
        config_ref: &input.profile.config_ref,
        sequence_window_blocks: input.profile.sequence_window_blocks,
        materials: input.profile.materials.refs().into_iter().collect(),
        fault_batches: input.scenario.fault_batches.len(),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    serde_json::to_writer_pretty(&mut file, &receipt)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}
