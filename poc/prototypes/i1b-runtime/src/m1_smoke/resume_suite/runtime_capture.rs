//! Sequence Hub evidence and bind the original worker journals at shutdown.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    PortResult,
    api::{EventRecord, FaultReceipt, FileRef},
    capture::{Capture, CaptureArtifacts, CaptureEnd, DerivationInputs, GrantPause, NativeRoot, PausedGrant, Termination},
    config::Profile,
    runtime_l1_capture,
};
use crate::m1_smoke::{check, problem};

pub(crate) struct RuntimeCapture {
    root: PathBuf,
    genesis: FileRef,
    capture: Capture,
    last_seq: u64,
    frozen_prefix: Option<FileRef>,
}

impl RuntimeCapture {
    pub(crate) fn open(
        attempt: &Path,
        run_id: &str,
        profile: &Profile,
        genesis: &FileRef,
    ) -> PortResult<Self> {
        let root = attempt.canonicalize()?;
        let mut capture = Capture::open(&root, run_id)?;
        capture.bind_final_inputs(profile, genesis)?;
        Ok(Self {
            root,
            genesis: genesis.clone(),
            capture,
            last_seq: 0,
            frozen_prefix: None,
        })
    }

    pub(crate) fn record(&mut self, mut event: EventRecord) -> PortResult<()> {
        event.seq = self
            .last_seq
            .checked_add(1)
            .ok_or_else(|| problem("RESUME capture sequence overflow"))?;
        self.capture.append(&event)?;
        self.last_seq = event.seq;
        Ok(())
    }

    pub(crate) fn fault(&mut self, receipt: &FaultReceipt) -> PortResult<()> {
        self.capture.fault_receipt(receipt)?;
        self.capture.checkpoint()
    }

    pub(crate) fn last_seq(&self) -> u64 {
        self.last_seq
    }

    pub(crate) fn bind_frozen_prefix(&mut self, reference: &FileRef) -> PortResult<()> {
        check(self.frozen_prefix.is_none(), "RESUME frozen prefix already bound")?;
        self.frozen_prefix = Some(reference.clone());
        Ok(())
    }

    pub(crate) fn begin_first_grant_pause(
        &self, tick_us: u64, prior_step: u64, pid: u32,
    ) -> PortResult<Option<GrantPause>> {
        let invocation = bound_runtime_invocation(&self.root)?;
        self.capture.begin_grant_pause(&invocation, tick_us, prior_step, pid)
    }

    pub(crate) fn record_grant_pause(&mut self, paused: PausedGrant, grant_ref: &FileRef) -> PortResult<()> {
        self.capture.record_grant_pause(paused, grant_ref)?;
        Ok(())
    }

    /// Seal after journal writers are stopped. Only existing companion pairs are indexed.
    pub(crate) fn finish(
        self,
        termination: Termination,
        reason: String,
        tick: u64,
        positions: BTreeMap<String, Value>,
        committee_artifact: Option<FileRef>,
        genesis: FileRef,
    ) -> PortResult<FileRef> {
        check(
            genesis == self.genesis,
            "RESUME capture genesis binding changed",
        )?;
        let mut native_roots = BTreeMap::new();
        for pid in 0u8..15 {
            let body = format!("runtime/worker-{pid}/root-step");
            let head = format!("runtime/worker-{pid}/root-step.head");
            if let (Some(body_path), Some(head_path)) = (
                optional_file(&self.root, &body)?,
                optional_file(&self.root, &head)?,
            ) {
                native_roots.insert(
                    pid,
                    NativeRoot {
                        body: digest_file(&body_path, body)?,
                        head: digest_file(&head_path, head)?,
                    },
                );
            }
        }
        let derivation_inputs = if let Some(committee_artifact) = committee_artifact {
            let (l1_bundle, driver_trace) = match runtime_l1_capture::seal(&self.root)? {
                Some((bundle, trace)) => (Some(bundle), Some(trace)),
                None => (None, None),
            };
            Some(DerivationInputs {
                committee_artifact,
                genesis,
                l1_bundle,
                driver_trace,
            })
        } else {
            None
        };
        self.capture.finalize(CaptureEnd {
            termination,
            stop_reason: reason,
            last_tick_us: tick,
            last_public_positions: positions,
            artifacts: CaptureArtifacts {
                native_roots,
                derivation_inputs,
                frozen_prefix: self.frozen_prefix,
                ..Default::default()
            },
        })
    }
}

pub(crate) fn bound_runtime_invocation(root: &Path) -> PortResult<FileRef> {
    let path = std::env::var_os("RESUME_SUITE_INVOCATION")
        .ok_or_else(|| problem("missing RESUME_SUITE_INVOCATION"))?;
    let path = PathBuf::from(path).canonicalize()?;
    let relative = path.strip_prefix(root)?.to_str()
        .ok_or_else(|| problem("invalid RESUME invocation path"))?;
    let sha256 = std::env::var("RESUME_SUITE_INVOCATION_SHA256")?;
    Ok(FileRef { path: relative.into(), sha256 })
}

fn optional_file(root: &Path, relative: &str) -> PortResult<Option<PathBuf>> {
    let path = root.join(relative);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    check(
        metadata.is_file() && path.canonicalize()? == path,
        format!("RESUME journal reference is not a rooted regular file: {relative}"),
    )?;
    Ok(Some(path))
}

fn digest_file(path: &Path, relative: String) -> PortResult<FileRef> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut bytes = [0; 64 * 1024];
    loop {
        let len = file.read(&mut bytes)?;
        if len == 0 {
            break;
        }
        hasher.update(&bytes[..len]);
    }
    Ok(FileRef {
        path: relative,
        sha256: poc_types::hex(&hasher.finalize()),
    })
}
