//! Append-only formal evidence for events and stops supplied by the Hub.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

use poc_authorization::ValidatedRegistry;
use poc_types::domain::{CanonicalObject, ExecutionAnchor, Pid, PublicConfig, RegistryRecord};
use prost::Message;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    PortResult,
    api::{EventRecord, FaultReceipt, FileRef, TraceOutcome, VERSION},
    config::Profile,
};
use crate::{
    m1_smoke::{
        check,
        force_suite::config::{decode_sha, reference_bytes},
        problem,
        worker::durable_file,
    },
    native_wire::Grant,
    native_wire_support,
};

const EVENTS: &str = "runtime/events.jsonl";
const FAULTS: &str = "runtime/fault-receipts.jsonl";
const INDEX: &str = "runtime/capture.json";
const FINAL_INPUTS: &str = "runtime/final-inputs.json";
const PAUSE_RECEIPT: &str = "runtime/wall-pause-receipt.json";
const GRANT_BOUNDARY: &str = "before-first-controlled-grant";
const PAUSE_US: u64 = 650_000;

#[derive(Deserialize)]
struct PauseInvocation {
    run_id: String,
    wall_pause: Option<PauseRequest>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseRequest {
    grant_boundary: String,
    duration_us: u64,
}

pub(crate) struct GrantPause {
    began: Instant,
    start_tick_us: u64,
    pid: u32,
}

pub(crate) struct PausedGrant {
    elapsed_us: u64,
    tick_us: u64,
    pid: u32,
}

impl GrantPause {
    pub(crate) fn duration(&self) -> Duration {
        Duration::from_micros(PAUSE_US)
    }

    pub(crate) fn finish(self, tick_us: u64, prior_step: u64) -> PortResult<PausedGrant> {
        let elapsed_us = u64::try_from(self.began.elapsed().as_micros())?;
        check(
            elapsed_us >= PAUSE_US && tick_us == self.start_tick_us && prior_step == 0,
            "wall wait did not preserve the first controlled Grant boundary",
        )?;
        Ok(PausedGrant {
            elapsed_us,
            tick_us,
            pid: self.pid,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Termination {
    Complete,
    Truncated,
    InfrastructureError,
}

#[derive(Serialize)]
pub(crate) struct CaptureEnd {
    pub termination: Termination,
    pub stop_reason: String,
    pub last_tick_us: u64,
    pub last_public_positions: BTreeMap<String, Value>,
    #[serde(flatten)]
    pub artifacts: CaptureArtifacts,
}

#[derive(Default, Serialize)]
pub(crate) struct CaptureArtifacts {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub native_roots: BTreeMap<u8, NativeRoot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derivation_inputs: Option<DerivationInputs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frozen_prefix: Option<FileRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_pause_receipt: Option<FileRef>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pair_streams: BTreeMap<String, FileRef>,
}

#[derive(Serialize)]
pub(crate) struct NativeRoot {
    pub body: FileRef,
    pub head: FileRef,
}

#[derive(Serialize)]
pub(crate) struct DerivationInputs {
    pub committee_artifact: FileRef,
    pub genesis: FileRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub l1_bundle: Option<FileRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver_trace: Option<FileRef>,
}

#[derive(Serialize)]
struct FinalInputs {
    package_registry: FileRef,
    package_config: FileRef,
}

#[derive(Serialize)]
struct Index<'a> {
    schema_version: u16,
    run_id: &'a str,
    events: FileRef,
    fault_receipts: FileRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    final_inputs: Option<&'a FinalInputs>,
    #[serde(flatten)]
    end: CaptureEnd,
}

pub(crate) struct Capture {
    root: PathBuf,
    run_id: String,
    events: File,
    faults: File,
    last_seq: Option<u64>,
    observed_tick_us: u64,
    has_commit: bool,
    write_failed: bool,
    final_inputs: Option<FinalInputs>,
    wall_pause_receipt: Option<FileRef>,
}

impl Capture {
    pub(crate) fn open(attempt: &Path, run_id: &str) -> PortResult<Self> {
        check(decode_sha(run_id)? != [0; 32], "zero capture run ID")?;
        let root = attempt.canonicalize()?;
        let runtime = root.join("runtime");
        check(
            runtime.is_dir() && runtime.canonicalize()? == runtime,
            "capture runtime directory",
        )?;
        let events = File::options()
            .write(true)
            .create_new(true)
            .open(root.join(EVENTS))?;
        let faults = File::options()
            .write(true)
            .create_new(true)
            .open(root.join(FAULTS))?;
        File::open(runtime)?.sync_all()?;
        Ok(Self {
            root,
            run_id: run_id.to_owned(),
            events,
            faults,
            last_seq: None,
            observed_tick_us: 0,
            has_commit: false,
            write_failed: false,
            final_inputs: None,
            wall_pause_receipt: None,
        })
    }

    /// Called from the original Force first-Grant branch before allocating a step or sending.
    pub(crate) fn begin_grant_pause(
        &self,
        invocation: &FileRef,
        tick_us: u64,
        prior_step: u64,
        pid: u32,
    ) -> PortResult<Option<GrantPause>> {
        check(
            prior_step == 0 && pid < 15 && self.wall_pause_receipt.is_none(),
            "wall pause is only allowed before the first controlled Grant",
        )?;
        let request: PauseInvocation =
            serde_json::from_slice(&reference_bytes(&self.root, invocation)?)?;
        check(
            request.run_id == self.run_id,
            "wall pause invocation run ID differs",
        )?;
        let Some(request) = request.wall_pause else {
            return Ok(None);
        };
        check(
            request.grant_boundary == GRANT_BOUNDARY && request.duration_us == PAUSE_US,
            "unsupported named Grant wall pause",
        )?;
        Ok(Some(GrantPause {
            began: Instant::now(),
            start_tick_us: tick_us,
            pid,
        }))
    }

    /// Seal the monotonic wall observation with the exact committed original Grant.
    pub(crate) fn record_grant_pause(
        &mut self,
        paused: PausedGrant,
        grant_ref: &FileRef,
    ) -> PortResult<FileRef> {
        check(
            self.wall_pause_receipt.is_none(),
            "wall pause already captured",
        )?;
        let bytes = reference_bytes(&self.root, grant_ref)?;
        let grant = Grant::decode(bytes.as_slice())?;
        let binding = grant
            .binding
            .as_ref()
            .ok_or_else(|| problem("first Grant binding missing"))?;
        check(
            grant.logical_step_id == 1
                && grant.event_id > 0
                && grant.tick_us == paused.tick_us
                && binding.worker_id == paused.pid
                && binding.run_id == decode_sha(&self.run_id)?
                && grant.encode_to_vec() == bytes
                && grant.grant_hash == native_wire_support::grant_hash(&grant),
            "wall pause does not identify the committed first original Grant",
        )?;
        let receipt = publish(
            &self.root,
            PAUSE_RECEIPT,
            &json!({
                "schema_version":VERSION, "run_id":self.run_id, "grant_boundary":GRANT_BOUNDARY,
                "duration_us":PAUSE_US, "elapsed_us":paused.elapsed_us, "tick_us":paused.tick_us,
                "pid":paused.pid, "event_id":grant.event_id, "logical_step_id":grant.logical_step_id,
                "grant_ref":grant_ref, "grant_hash":poc_types::hex(&grant.grant_hash),
            }),
        )?;
        self.wall_pause_receipt = Some(receipt.clone());
        Ok(receipt)
    }

    pub(crate) fn bind_final_inputs(
        &mut self,
        profile: &Profile,
        genesis: &FileRef,
    ) -> PortResult<()> {
        check(
            self.final_inputs.is_none(),
            "capture Final inputs already bound",
        )?;
        let config: PublicConfig = native_object(&self.root, &profile.materials.public_config)?;
        let record: RegistryRecord = native_object(&self.root, &profile.materials.registry)?;
        let genesis: ExecutionAnchor = native_object(&self.root, genesis)?;
        check(
            poc_types::hex(config.reference()?.as_bytes()) == profile.config_ref,
            "capture PublicConfig does not match profile config_ref",
        )?;
        let registry = ValidatedRegistry::load(record)
            .map_err(|error| problem(format!("capture invalid native registry: {error:?}")))?;
        check(
            registry.digest() == config.registry_hash,
            "capture registry does not match PublicConfig",
        )?;
        check(
            genesis.anchor == config.genesis
                && genesis.native_hash == config.genesis_native_hash
                && genesis.state.root()? == config.genesis_state_root,
            "capture genesis does not match PublicConfig descriptor/native hash/state root",
        )?;
        let mut signer_index_by_pid = [0u8; 15];
        for (pid, index) in signer_index_by_pid.iter_mut().enumerate() {
            *index = registry.signer_index(Pid::new(pid as u8)?).get();
        }
        let package_registry = publish(
            &self.root,
            "runtime/final-registry.json",
            &json!({"format": "force-registry-v1", "registry": registry.record(),
                    "signer_index_by_pid": signer_index_by_pid}),
        )?;
        let package_config = publish(
            &self.root,
            "runtime/final-config.json",
            &json!({"format": "force-public-v1", "config": config, "genesis": genesis}),
        )?;
        let inputs = FinalInputs {
            package_registry,
            package_config,
        };
        publish(&self.root, FINAL_INPUTS, &inputs)?;
        self.final_inputs = Some(inputs);
        Ok(())
    }

    pub(crate) fn append(&mut self, event: &EventRecord) -> PortResult<()> {
        check(
            event.schema_version == VERSION
                && event.run_id == self.run_id
                && self.last_seq.is_none_or(|seq| event.seq > seq),
            "capture event version, run ID or sequence differs",
        )?;
        write_row(&mut self.events, &mut self.write_failed, event)?;
        self.last_seq = Some(event.seq);
        self.has_commit |= event.outcome == TraceOutcome::Committed;
        self.observed_tick_us = self.observed_tick_us.max(event.delivery.delivered_tick_us);
        Ok(())
    }

    pub(crate) fn fault_receipt(&mut self, receipt: &FaultReceipt) -> PortResult<()> {
        check(
            receipt.run_id == self.run_id,
            "capture fault receipt run ID differs",
        )?;
        write_row(&mut self.faults, &mut self.write_failed, receipt)?;
        self.observed_tick_us = self.observed_tick_us.max(receipt.resolved_tick_us);
        Ok(())
    }

    pub(crate) fn checkpoint(&self) -> PortResult<()> {
        self.events.sync_data()?;
        self.faults.sync_data()?;
        Ok(())
    }

    pub(crate) fn finalize(self, mut end: CaptureEnd) -> PortResult<FileRef> {
        check(
            !self.write_failed,
            "cannot seal after a capture stream write failed",
        )?;
        check(
            !end.stop_reason.trim().is_empty() && end.last_tick_us >= self.observed_tick_us,
            "capture end lacks a reason or precedes an observed record",
        )?;
        if matches!(end.termination, Termination::Complete) {
            check(
                self.has_commit && !end.last_public_positions.is_empty(),
                "complete capture needs a committed event and a named terminal position",
            )?;
        }
        self.checkpoint()?;
        check(
            end.artifacts
                .wall_pause_receipt
                .as_ref()
                .is_none_or(|provided| self.wall_pause_receipt.as_ref() == Some(provided)),
            "wall pause receipt must come from the captured first Grant measurement",
        )?;
        end.artifacts.wall_pause_receipt = self.wall_pause_receipt.clone();
        end.artifacts.verify(&self.root)?;
        if let Some(inputs) = &self.final_inputs {
            verify_ref(&self.root, &inputs.package_registry)?;
            verify_ref(&self.root, &inputs.package_config)?;
        }
        let index = Index {
            schema_version: VERSION,
            run_id: &self.run_id,
            events: file_ref(&self.root, EVENTS)?,
            fault_receipts: file_ref(&self.root, FAULTS)?,
            final_inputs: self.final_inputs.as_ref(),
            end,
        };
        publish(&self.root, INDEX, &index)
    }
}

impl CaptureArtifacts {
    fn verify(&self, root: &Path) -> PortResult<()> {
        for (&pid, step) in &self.native_roots {
            check(
                pid < 15,
                "capture root-step pid is outside the native registry",
            )?;
            verify_ref(root, &step.body)?;
            verify_ref(root, &step.head)?;
        }
        if let Some(inputs) = &self.derivation_inputs {
            verify_ref(root, &inputs.committee_artifact)?;
            verify_ref(root, &inputs.genesis)?;
            for item in [&inputs.l1_bundle, &inputs.driver_trace]
                .into_iter()
                .flatten()
            {
                verify_ref(root, item)?;
            }
        }
        for item in self
            .frozen_prefix
            .iter()
            .chain(self.wall_pause_receipt.iter())
            .chain(self.pair_streams.values())
        {
            verify_ref(root, item)?;
        }
        Ok(())
    }
}

fn json_line(value: &impl Serialize) -> PortResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_row(stream: &mut File, failed: &mut bool, value: &impl Serialize) -> PortResult<()> {
    check(!*failed, "capture stream previously failed")?;
    if let Err(error) = stream.write_all(&json_line(value)?) {
        *failed = true;
        return Err(error.into());
    }
    Ok(())
}

fn native_object<T: CanonicalObject>(root: &Path, reference: &FileRef) -> PortResult<T> {
    let bytes = reference_bytes(root, reference)?;
    let object = T::decode(&bytes)?;
    check(
        object.encode_checked()? == bytes,
        "capture native input has a noncanonical encoding",
    )?;
    Ok(object)
}

fn file_ref(root: &Path, relative: &str) -> PortResult<FileRef> {
    let path = Path::new(relative);
    check(
        !relative.is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            && path.to_str() == Some(relative)
            && relative.split('/').all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            }),
        "capture FileRef path is not canonical",
    )?;
    let target = root.join(path);
    check(
        target.canonicalize()? == target && target.is_file(),
        "capture FileRef needs a rooted regular file",
    )?;
    let mut file = File::open(target)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(FileRef {
        path: relative.to_owned(),
        sha256: poc_types::hex(&digest.finalize()),
    })
}

fn verify_ref(root: &Path, reference: &FileRef) -> PortResult<()> {
    check(
        file_ref(root, &reference.path)? == *reference,
        format!("capture FileRef digest: {}", reference.path),
    )
}

fn publish(root: &Path, name: &str, value: &impl Serialize) -> PortResult<FileRef> {
    let temp = root.join(format!("{name}.tmp"));
    durable_file(&temp, &json_line(value)?)?;
    let target = root.join(name);
    // Link only a fully written file without replacing any previous sealed artifact.
    fs::hard_link(&temp, &target)?;
    fs::remove_file(temp)?;
    File::open(root.join("runtime"))?.sync_all()?;
    file_ref(root, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m1_smoke::resume_suite::{
        api::{Delivery, FaultStatus},
        config::Trigger,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    const RUN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    struct Attempt(PathBuf);

    impl Attempt {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "rs06-native-capture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("runtime")).unwrap();
            Self(root.canonicalize().unwrap())
        }
    }

    impl Drop for Attempt {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn end(tick: u64) -> CaptureEnd {
        CaptureEnd {
            termination: Termination::Complete,
            stop_reason: "test_hub_stop".into(),
            last_tick_us: tick,
            last_public_positions: BTreeMap::from([("gfr_a".into(), json!({"key_us": tick}))]),
            artifacts: CaptureArtifacts::default(),
        }
    }

    #[test]
    fn rs06_capture_prefix_then_terminal_index() {
        let attempt = Attempt::new();
        let mut capture = Capture::open(&attempt.0, RUN).unwrap();
        let raw = publish(&attempt.0, "runtime/raw.json", &json!({"fixture": true})).unwrap();
        let record = EventRecord {
            schema_version: VERSION,
            run_id: RUN.into(),
            seq: 3,
            producer: "espresso".into(),
            recipient: "gfr_b".into(),
            kind: "test_delivery".into(),
            delivery: Delivery {
                event_id: 5,
                producer_seq: 7,
                produced_tick_us: 10,
                delivered_tick_us: 11,
                causal_wave: 2,
            },
            tie_rank: "b".repeat(64),
            public_key_us: None,
            replay_position: None,
            l1_position: None,
            local_clock: None,
            raw_ref: raw.clone(),
            committed_ack_ref: None,
            outcome: TraceOutcome::Committed,
            outcome_ref: None,
        };
        capture.append(&record).unwrap();
        assert!(capture.append(&record).is_err());
        let receipt = FaultReceipt {
            run_id: RUN.into(),
            batch_id: 1,
            trigger: Trigger::Tick { tick_us: 9 },
            resolved_tick_us: 9,
            status: FaultStatus::Committed,
            operations_ref: raw,
            hit_ref: None,
            before_after_ref: None,
        };
        capture.fault_receipt(&receipt).unwrap();
        capture.checkpoint().unwrap();
        assert_eq!(
            fs::read(attempt.0.join(EVENTS)).unwrap(),
            json_line(&record).unwrap()
        );
        assert_eq!(
            fs::read(attempt.0.join(FAULTS)).unwrap(),
            json_line(&receipt).unwrap()
        );
        assert!(!attempt.0.join(INDEX).exists());
        assert!(Capture::open(&attempt.0, RUN).is_err());
        let result = capture.finalize(end(11)).unwrap();
        verify_ref(&attempt.0, &result).unwrap();
        let index: Value =
            serde_json::from_slice(&fs::read(attempt.0.join(INDEX)).unwrap()).unwrap();
        assert_eq!(index["last_tick_us"], 11);
        assert_eq!(
            index["events"],
            json!(file_ref(&attempt.0, EVENTS).unwrap())
        );
        assert_eq!(
            index["fault_receipts"],
            json!(file_ref(&attempt.0, FAULTS).unwrap())
        );
    }

    #[test]
    fn rs06_capture_empty_complete_preserves_prefix_without_terminal() {
        let attempt = Attempt::new();
        let capture = Capture::open(&attempt.0, RUN).unwrap();
        assert!(capture.finalize(end(11)).is_err());
        assert!(attempt.0.join(EVENTS).is_file());
        assert!(attempt.0.join(FAULTS).is_file());
        assert!(!attempt.0.join(INDEX).exists());
    }

    #[test]
    fn rs06_capture_rejects_caller_only_pause_receipt() {
        let attempt = Attempt::new();
        let capture = Capture::open(&attempt.0, RUN).unwrap();
        let row = publish(
            &attempt.0,
            "runtime/unmeasured.json",
            &json!({"elapsed_us":PAUSE_US}),
        )
        .unwrap();
        let mut terminal = end(11);
        terminal.termination = Termination::Truncated;
        terminal.artifacts.wall_pause_receipt = Some(row);
        assert!(capture.finalize(terminal).is_err());
        assert!(!attempt.0.join(INDEX).exists());
    }

    #[test]
    fn rs06_capture_actual_wall_wait_binds_only_the_first_grant() {
        let attempt = Attempt::new();
        let mut capture = Capture::open(&attempt.0, RUN).unwrap();
        let invocation = publish(
            &attempt.0,
            "runtime/test-invocation.json",
            &json!({
                "run_id":RUN,
                "wall_pause":{"grant_boundary":GRANT_BOUNDARY,"duration_us":PAUSE_US},
            }),
        )
        .unwrap();
        assert!(capture.begin_grant_pause(&invocation, 11, 1, 3).is_err());
        let started = capture
            .begin_grant_pause(&invocation, 11, 0, 3)
            .unwrap()
            .unwrap();
        std::thread::sleep(started.duration());
        let paused = started.finish(11, 0).unwrap();
        let mut grant = Grant {
            logical_step_id: 1,
            event_id: 5,
            tick_us: 11,
            ..Default::default()
        };
        let binding = grant.binding.get_or_insert_default();
        binding.worker_id = 3;
        binding.run_id = decode_sha(RUN).unwrap().to_vec();
        grant.grant_hash = native_wire_support::grant_hash(&grant).to_vec();
        let mut wrong = grant.clone();
        wrong.logical_step_id = 2;
        wrong.grant_hash = native_wire_support::grant_hash(&wrong).to_vec();
        durable_file(
            &attempt.0.join("runtime/wrong-grant.bin"),
            &wrong.encode_to_vec(),
        )
        .unwrap();
        assert!(
            capture
                .record_grant_pause(
                    PausedGrant {
                        elapsed_us: PAUSE_US,
                        tick_us: 11,
                        pid: 3
                    },
                    &file_ref(&attempt.0, "runtime/wrong-grant.bin").unwrap()
                )
                .is_err()
        );
        assert!(!attempt.0.join(PAUSE_RECEIPT).exists());
        durable_file(
            &attempt.0.join("runtime/first-grant.bin"),
            &grant.encode_to_vec(),
        )
        .unwrap();
        let grant_ref = file_ref(&attempt.0, "runtime/first-grant.bin").unwrap();
        let receipt = capture.record_grant_pause(paused, &grant_ref).unwrap();
        verify_ref(&attempt.0, &receipt).unwrap();
        let value: Value =
            serde_json::from_slice(&fs::read(attempt.0.join(PAUSE_RECEIPT)).unwrap()).unwrap();
        assert_eq!(value["grant_ref"], json!(grant_ref));
        assert!(value["elapsed_us"].as_u64().unwrap() >= PAUSE_US);
    }

    #[test]
    fn rs06_capture_native_projection() {
        let attempt = Attempt::new();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/resume-suite");
        let bytes = fs::read(source.join("profiles/n28-upstream.json")).unwrap();
        let profile: Profile = serde_json::from_slice(&bytes).unwrap();
        fs::create_dir(attempt.0.join("materials")).unwrap();
        for name in ["registry.bin", "config.bin", "genesis.bin"] {
            let relative = format!("materials/{name}");
            fs::copy(source.join(&relative), attempt.0.join(&relative)).unwrap();
        }
        let genesis = file_ref(&attempt.0, "materials/genesis.bin").unwrap();
        let mut capture = Capture::open(&attempt.0, RUN).unwrap();
        let mut wrong_digest = genesis.clone();
        wrong_digest.sha256 = "c".repeat(64);
        assert!(capture.bind_final_inputs(&profile, &wrong_digest).is_err());
        let mut wrong_identity = profile.clone();
        wrong_identity.config_ref = "c".repeat(64);
        assert!(
            capture
                .bind_final_inputs(&wrong_identity, &genesis)
                .is_err()
        );
        let mut wrong_state: ExecutionAnchor = native_object(&attempt.0, &genesis).unwrap();
        wrong_state.state.accounts.get_mut(&1).unwrap().balance += 1;
        fs::write(
            attempt.0.join("wrong-genesis.bin"),
            wrong_state.encode_checked().unwrap(),
        )
        .unwrap();
        let wrong_state = file_ref(&attempt.0, "wrong-genesis.bin").unwrap();
        assert!(capture.bind_final_inputs(&profile, &wrong_state).is_err());
        assert!(!attempt.0.join(FINAL_INPUTS).exists());
        capture.bind_final_inputs(&profile, &genesis).unwrap();
        let index: Value =
            serde_json::from_slice(&fs::read(attempt.0.join(FINAL_INPUTS)).unwrap()).unwrap();
        let output = std::env::var_os("RS06_CAPTURE_SAMPLE_OUT").map(PathBuf::from);
        if let Some(out) = output.as_ref() {
            fs::create_dir(out).unwrap();
        }
        for (role, format) in [
            ("package_registry", "force-registry-v1"),
            ("package_config", "force-public-v1"),
        ] {
            let reference: FileRef = serde_json::from_value(index[role].clone()).unwrap();
            verify_ref(&attempt.0, &reference).unwrap();
            let bytes = fs::read(attempt.0.join(&reference.path)).unwrap();
            let role_json: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(role_json["format"], format);
            if let Some(out) = output.as_ref() {
                durable_file(&out.join(format!("{role}.json")), &bytes).unwrap();
            }
        }
    }
}
