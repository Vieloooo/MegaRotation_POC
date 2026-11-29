//! Original Force suite role bytes and the inputs consumed by the native profile.

use super::types::{
    BackendKind, FileRef, Freeze, Limits, ScenarioInput, ScenarioProvenance, StopCondition,
    SuiteProfile,
};
use crate::{
    Id, hash_parts,
    m1_smoke::{
        M1Result, check, problem,
        profile::{self, PublicInputs, SECOND, SEED},
    },
};
use poc_types::domain::{
    Credit, DepFixture, ExecutionAnchor, Hash32, L1Fixture, L1FixtureRow, L1Header,
    MAX_FIXTURE_ROWS, Pid, PublicConfig, RegistryRecord, empty_control_commitment,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use sim_espresso::LogCapacity;
use std::{
    fs,
    io::Write,
    path::{Component, Path},
};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryMaterial {
    format: String,
    registry: RegistryRecord,
    signer_index_by_pid: [u8; 15],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicMaterial {
    format: String,
    config: PublicConfig,
    genesis: ExecutionAnchor,
    worker_l1_projection: L1Fixture,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InitialPolicy {
    format: String,
    pub branch: u64,
    pub administrative_mask: u8,
    pub enabled_mask: u8,
    pub order: [u8; 3],
    pub floor: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DepMaterial {
    format: String,
    fixture: DepFixture,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Workload {
    rule: String,
    seed: u64,
    payer: u64,
    payee: u64,
    initial_balance: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClockAndLinks {
    format: String,
    pub replica_offsets_us: [i64; 15],
    pub rpc_one_way_us: u64,
    pub replica_refresh_us: u64,
    pub replica_lease_us: u64,
    pub region_link_us: u64,
    pub publisher_link_us: u64,
    pub espresso_heartbeat_us: u64,
    pub espresso_finalize_us: u64,
    pub public_reader_delivery_us: [u64; 2],
    pub signer_reader_delivery_us: [u64; 3],
    pub delivery_reader_delivery_us: [u64; 2],
    pub probe_round_us: u64,
    pub probe_response_us: u64,
    pub probe_close_us: u64,
    pub governance_poll_us: u64,
    pub l1_finality_us: u64,
}

impl ClockAndLinks {
    fn p0() -> Self {
        Self {
            format: "force-clock-links-v1".into(),
            replica_offsets_us: std::array::from_fn(|i| [-1000, -500, 0, 500, 1000][i % 5]),
            rpc_one_way_us: profile::CLOCK_TRANSIT_US,
            replica_refresh_us: profile::REFRESH_US,
            replica_lease_us: profile::LEASE_US,
            region_link_us: profile::LINK_US,
            publisher_link_us: 5_000,
            espresso_heartbeat_us: 250_000,
            espresso_finalize_us: 1_000,
            public_reader_delivery_us: [0, 5_000],
            // F1 uses these first two signer arrivals and independent D readers.
            signer_reader_delivery_us: [0, 10_000, 20_000],
            delivery_reader_delivery_us: [0, 10_000],
            probe_round_us: SECOND,
            probe_response_us: 10_000,
            probe_close_us: 300_000,
            governance_poll_us: 100_000,
            l1_finality_us: 1_500_000,
        }
    }
}

pub(crate) struct RunInput {
    pub scenario: ScenarioInput,
    pub run_id: Id,
    pub profile_hash: Id,
    pub inputs: PublicInputs,
    pub policy: InitialPolicy,
    pub clocks: ClockAndLinks,
    ordering_capacity: LogCapacity,
}

impl RunInput {
    pub(crate) fn load(scenario_path: &Path, input_root: &Path) -> M1Result<Self> {
        let scenario: ScenarioInput = read_json(scenario_path)?;
        check(
            scenario.version == "fs01-i-v1" && scenario.provenance == ScenarioProvenance::Scenario,
            "expected a recorded-input Force suite scenario",
        )?;
        let profile_path = scenario_path.with_file_name("profile.json");
        let profile_raw = fs::read(&profile_path)?;
        let profile: SuiteProfile = serde_json::from_slice(&profile_raw)?;
        check(
            profile == scenario.profile,
            "assembled scenario profile differs from archived profile",
        )?;
        check_profile(&profile)?;
        let run_id = decode_sha(&scenario.run_id)?;
        check(
            scenario.seeds.workload == SEED && scenario.seeds.scheduler == SEED,
            "native Force v1 requires scheduler and workload seed 42",
        )?;
        check(
            matches!(scenario.grace_us, 3_000_000 | 8_000_000) && scenario.end.hard_end_us > 0,
            "unsupported Force grace or hard endpoint",
        )?;

        let root = input_root.canonicalize()?;
        let ordering_capacity = if verified_long_schedule(&scenario, &root)?.is_some() {
            LogCapacity::LONG
        } else {
            LogCapacity::STANDARD
        };
        let registry: RegistryMaterial = read_ref(&root, &profile.registry, "registry")?;
        let public: PublicMaterial = read_ref(&root, &profile.public_config, "public_config")?;
        let policy: InitialPolicy = read_ref(&root, &profile.policy_history, "policy_history")?;
        let dep: DepMaterial = read_ref(&root, &profile.dep, "dep")?;
        let workload: Workload = read_ref(&root, &profile.workload, "workload")?;
        let clocks: ClockAndLinks = read_ref(&root, &profile.clock_and_links, "clock_and_links")?;
        check(
            public.format == "force-public-v1" && dep.format == "force-dep-v1",
            "Force public/DEP role mismatch",
        )?;
        let inputs = PublicInputs {
            config: public.config,
            registry: registry.registry.clone(),
            genesis: public.genesis,
            dep: dep.fixture,
            l1: public.worker_l1_projection,
        };
        inputs.setup()?;
        let canonical = p0_inputs(profile.limits)?;
        check(
            inputs == canonical,
            "unsupported native Force v1 registry or public/DEP/genesis profile",
        )?;
        check(
            registry == registry_material(&inputs)?,
            "registry signer order mismatch",
        )?;
        check(
            policy == initial_policy(&inputs),
            "unsupported genesis policy history",
        )?;
        check(
            workload == fixed_workload(profile.limits.payer_initial_balance),
            "unsupported v1 transfer workload",
        )?;
        check(
            clocks == ClockAndLinks::p0(),
            "unsupported v1 clock/link delivery configuration",
        )?;
        Ok(Self {
            scenario,
            run_id,
            profile_hash: sha(&profile_raw),
            inputs,
            policy,
            clocks,
            ordering_capacity,
        })
    }

    pub fn ordering_capacity(&self) -> LogCapacity {
        self.ordering_capacity
    }
}

pub(super) fn verified_long_schedule(
    scenario: &ScenarioInput,
    package: &Path,
) -> M1Result<Option<String>> {
    let Some(schedule) = &scenario.schedule else {
        return Ok(None);
    };
    check(
        schedule.format == "force-long-v1"
            && schedule.file.sha256
                == "952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2",
        "unrecognized Force long schedule binding",
    )?;
    let text = String::from_utf8(reference_bytes(package, &schedule.file)?)?;
    #[derive(Deserialize)]
    struct Header {
        #[serde(rename = "type")]
        kind: String,
        format: String,
        fault_seed: u64,
        active_until_us: u64,
        drain_until_us: u64,
    }
    let first = text
        .lines()
        .next()
        .ok_or_else(|| problem("missing Force schedule header"))?;
    let header: Header = serde_json::from_str(first)?;
    check(
        header.kind == "header"
            && header.format == schedule.format
            && header.fault_seed == scenario.seeds.fault
            && scenario.end.freeze
                == (Freeze::AtTick {
                    tick_us: header.active_until_us,
                })
            && scenario.end.stop == StopCondition::AtHardEnd
            && scenario.end.hard_end_us == header.drain_until_us,
        "Force long schedule header disagrees with scenario seed or endpoint",
    )?;
    Ok(Some(text))
}

pub(crate) fn ordering_resources(capacity: LogCapacity) -> serde_json::Value {
    serde_json::json!({
        "profile": if capacity == LogCapacity::LONG { "force-long-v1" } else { "standard" },
        "block_limit": capacity.block_limit(),
        "encoded_byte_limit": capacity.byte_limit(),
    })
}

pub(crate) fn export(template_path: &Path, output: &Path) -> M1Result<()> {
    let mut profile: SuiteProfile = read_json(template_path)?;
    check_profile(&profile)?;
    let inputs = p0_inputs(profile.limits)?;
    fs::create_dir(output)?;
    fs::create_dir(output.join("inputs"))?;
    profile.registry = write_role(output, "inputs/registry.json", &registry_material(&inputs)?)?;
    profile.public_config = write_role(
        output,
        "inputs/public-config.json",
        &PublicMaterial {
            format: "force-public-v1".into(),
            config: inputs.config.clone(),
            genesis: inputs.genesis.clone(),
            worker_l1_projection: inputs.l1.clone(),
        },
    )?;
    profile.policy_history = write_role(
        output,
        "inputs/policy-history.json",
        &initial_policy(&inputs),
    )?;
    profile.dep = write_role(
        output,
        "inputs/dep.json",
        &DepMaterial {
            format: "force-dep-v1".into(),
            fixture: inputs.dep,
        },
    )?;
    profile.workload = write_role(
        output,
        "inputs/workload.json",
        &fixed_workload(profile.limits.payer_initial_balance),
    )?;
    profile.clock_and_links =
        write_role(output, "inputs/clock-and-links.json", &ClockAndLinks::p0())?;
    write_role(output, "profile.json", &profile)?;
    Ok(())
}

pub(crate) fn check_receipt(bound: &RunInput, output: &Path) -> M1Result<()> {
    fs::create_dir(output)?;
    write_role(
        output,
        "material-check.json",
        &serde_json::json!({
            "status": "MATERIAL_VERIFIED", "execution": "NOT_RUN", "run_id": poc_types::hex(&bound.run_id),
            "config_hash": poc_types::hex(&bound.profile_hash), "config_ref": bound.inputs.config.reference()?,
            "limits": bound.scenario.profile.limits, "policy": bound.policy, "clock_and_links": bound.clocks,
            "ordering_capacity": ordering_resources(bound.ordering_capacity()),
            "roles": ["registry", "public_config", "policy_history", "dep", "workload", "clock_and_links"],
        }),
    )?;
    Ok(())
}

fn check_profile(profile: &SuiteProfile) -> M1Result<()> {
    let limits = profile.limits;
    check(
        profile.id == "force-f1-n64-v1"
            && profile.backend_kind == BackendKind::Native15
            && profile.sequence_window_blocks == 64
            && profile.window_heights == 10
            && profile.clock_error_us == 1_000
            && profile.rpc_one_way_us == profile::CLOCK_TRANSIT_US
            && profile.l1_slot_us == 2 * SECOND
            && profile.l2_slot_us == SECOND,
        "unsupported native Force profile",
    )?;
    check(
        limits.max_events > 0
            && limits.max_evidence_bytes > 0
            && limits.payer_initial_balance >= 10_000
            && (2048..=MAX_FIXTURE_ROWS as u64).contains(&limits.dep_through_height)
            && (1024..MAX_FIXTURE_ROWS as u64).contains(&limits.l1_through_block),
        "invalid Force material limits",
    )
}

fn p0_inputs(limits: Limits) -> M1Result<PublicInputs> {
    let mut inputs = PublicInputs::fixture()?;
    inputs.config.chain_id = 31337;
    inputs
        .genesis
        .state
        .accounts
        .get_mut(&1)
        .ok_or_else(|| problem("Force payer missing"))?
        .balance = limits.payer_initial_balance;
    inputs
        .dep
        .rows
        .extend((41..=limits.dep_through_height).map(|amount| vec![Credit { to: 2, amount }]));
    let mut parent_hash = inputs
        .l1
        .rows
        .last()
        .ok_or_else(|| problem("worker L1 projection missing"))?
        .header
        .hash;
    for height in inputs.l1.rows.len() as u64..=limits.l1_through_block {
        let hash = Hash32::new(hash_parts(
            b"PoC/Force/L1-timestamp-projection/v1",
            &[&height.to_be_bytes(), parent_hash.as_bytes()],
        ));
        let timestamp_s = 2 * height;
        inputs.l1.rows.push(L1FixtureRow {
            header: L1Header {
                height,
                hash,
                parent_hash,
                timestamp_s,
            },
            finalized_at_us: timestamp_s * SECOND + ClockAndLinks::p0().l1_finality_us,
            empty_control_commitment: empty_control_commitment(),
        });
        parent_hash = hash;
    }
    inputs.config.genesis_state_root = inputs.genesis.state.root()?;
    inputs.config.dep_fixture_hash = inputs.dep.digest()?;
    inputs.config.l1_fixture_hash = inputs.l1.digest()?;
    inputs.setup()?;
    Ok(inputs)
}

fn registry_material(inputs: &PublicInputs) -> M1Result<RegistryMaterial> {
    let plans = inputs.plans()?;
    let mut index = [0u8; 15];
    for (i, row) in index.iter_mut().enumerate() {
        *row = plans.registry().signer_index(Pid::new(i as u8)?).get();
    }
    Ok(RegistryMaterial {
        format: "force-registry-v1".into(),
        registry: inputs.registry.clone(),
        signer_index_by_pid: index,
    })
}

fn initial_policy(inputs: &PublicInputs) -> InitialPolicy {
    InitialPolicy {
        format: "force-genesis-policy-v1".into(),
        branch: 0,
        administrative_mask: 7,
        enabled_mask: 7,
        order: [0, 1, 2],
        floor: inputs.genesis.anchor.block.origin,
    }
}

fn fixed_workload(initial_balance: u64) -> Workload {
    Workload {
        rule: "p0-transfer-1-plus-seed-plus-height-mod-3-v1".into(),
        seed: SEED,
        payer: 1,
        payee: 2,
        initial_balance,
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> M1Result<T> {
    serde_json::from_slice(&fs::read(path)?)
        .map_err(|error| problem(format!("{}: {error}", path.display())))
}

fn read_ref<T: DeserializeOwned>(root: &Path, reference: &FileRef, role: &str) -> M1Result<T> {
    let bytes = reference_bytes(root, reference)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| problem(format!("Force {role} material: {error}")))
}

pub(crate) fn reference_bytes(root: &Path, reference: &FileRef) -> M1Result<Vec<u8>> {
    let relative = Path::new(&reference.path);
    check(
        !reference.path.is_empty()
            && relative
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "invalid Force FileRef path",
    )?;
    let path = root.join(relative).canonicalize()?;
    check(
        path.starts_with(root) && path.is_file(),
        "Force FileRef is not a rooted file",
    )?;
    let want = decode_sha(&reference.sha256)?;
    check(want != [0; 32], "Force role has placeholder SHA-256")?;
    let bytes = fs::read(&path)?;
    check(
        sha(&bytes) == want,
        format!("Force FileRef digest mismatch: {}", reference.path),
    )?;
    Ok(bytes)
}

fn write_role(root: &Path, path: &str, role: &impl Serialize) -> M1Result<FileRef> {
    let mut bytes = serde_json::to_vec(role)?;
    bytes.push(b'\n');
    let file = root.join(path);
    let mut stream = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)?;
    stream.write_all(&bytes)?;
    stream.sync_all()?;
    Ok(FileRef {
        path: path.into(),
        sha256: poc_types::hex(&sha(&bytes)),
    })
}

pub(crate) fn sha(bytes: &[u8]) -> Id {
    Sha256::digest(bytes).into()
}

pub(crate) fn decode_sha(text: &str) -> M1Result<Id> {
    check(
        text.len() == 64
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "expected 32 lowercase hex bytes",
    )?;
    let mut raw = [0u8; 32];
    for (i, byte) in raw.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16)?;
    }
    Ok(raw)
}

#[cfg(test)]
mod capacity_tests {
    use super::*;

    #[test]
    fn long_capacity_requires_the_real_bound_schedule() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let suite = repo.join("poc/scenarios/force-suite");
        let mut input: serde_json::Value = read_json(&suite.join("cases/long.json")).unwrap();
        input["profile"] = read_json(&suite.join("profiles/force-f1-n64-v1.json")).unwrap();
        let mut scenario: ScenarioInput = serde_json::from_value(input).unwrap();

        scenario.case_id = "any-archive-id".into();
        assert!(verified_long_schedule(&scenario, &repo).unwrap().is_some());

        let mut wrong_end = scenario.clone();
        wrong_end.end.hard_end_us += 1;
        assert!(verified_long_schedule(&wrong_end, &repo).is_err());

        let mut wrong_bytes = scenario.clone();
        wrong_bytes.schedule.as_mut().unwrap().file.path =
            "poc/scenarios/force-suite/cases/long.json".into();
        assert!(verified_long_schedule(&wrong_bytes, &repo).is_err());

        scenario.case_id = "long".into();
        scenario.schedule = None;
        assert!(verified_long_schedule(&scenario, &repo).unwrap().is_none());
    }
}
