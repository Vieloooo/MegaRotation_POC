use super::{M1Result, check, problem, profile::PublicInputs};
use super::force_suite::types::{FileRef, L1Enqueue, L1EnqueueReceipt, L1EnqueueStatus, L1Lane};
use super::resume_suite::api::{HistoricalCut, ReaderId};
use batch_services::{ServiceConfig, accepted_view::{FinalizedBlock, InboxGateway}, crypto::{InboxSigners, SigningKey, decode_fixed}};
use poc_types::domain::{
    FinalizedL1Reader, Hash32, InputMissing, InputStatus, L1BlockRef, L1Header, L1Position,
};
use poc_viewer_gfr::{ControlRef, L1ControlReader, RegionalPolicy, ResumeControl, ResumeBasis};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    env,
    fs::{self,File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    rc::Rc,
};

pub(super) const SOURCE: &[u8] = b"M2/healthy-force/anvil-l1/v1";
const SUITE_SOURCE: &[u8] = b"PoC/Force/Anvil/v1";
pub(super) const SUBMIT_US: u64 = 11_500_000;
pub(super) const ACT_US: u64 = 22_000_000;
pub(super) const L1_SLOT_US: u64 = 2_000_000;
pub(super) const FINALITY_US: u64 = 1_500_000;
// Reader A completes dispatch at the finalization tick. The worker projection
// becomes readable one tick later, after all same-time scheduler waves.
pub(super) const WORKER_VISIBILITY_LAG_US: u64 = 1;

pub(super) struct Port {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    authority_values: bool,
}

impl Port {
    pub fn start(root: &Path, config: Hash32) -> M1Result<Self> {
        let mut child =
            Command::new(env::var_os("M2_PYTHON").ok_or_else(|| problem("M2_PYTHON missing"))?)
                .arg(env::var_os("M2_L1_PORT").ok_or_else(|| problem("M2_L1_PORT missing"))?)
                .args(["--anvil", &env::var("M2_ANVIL")?])
                .args(["--driver", &env::var("M2_DRIVER")?])
                .args(["--contracts", &env::var("M2_CONTRACTS")?])
                .arg("--output")
                .arg(root.join("l1"))
                .args([
                    "--config-ref",
                    &format!("0x{}", poc_types::hex(config.as_bytes())),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(File::create(root.join("l1-port.stderr"))?)
                .spawn()?;
        let input = child.stdin.take();
        let output = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| problem("missing L1 port output"))?,
        );
        Ok(Self {
            child,
            input,
            output,
            authority_values: false,
        })
    }

    pub fn step(&mut self, command: Value) -> M1Result<Value> {
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| problem("L1 port is closed"))?;
        serde_json::to_writer(&mut *input, &command)?;
        input.write_all(b"\n")?;
        input.flush()?;
        let mut reply = self.receive()?;
        if self.authority_values {
            reply.as_object_mut().and_then(|row| row.remove("value")).ok_or_else(||
                problem(format!("RESUME Authority reply has no value: {reply}")))
        } else {
            Ok(reply)
        }
    }

    fn receive(&mut self) -> M1Result<Value> {
        let mut line = String::new();
        check(
            self.output.read_line(&mut line)? != 0,
            "L1 port exited; inspect l1-port.stderr",
        )?;
        Ok(serde_json::from_str(&line)?)
    }

    pub fn finish(mut self) -> M1Result<()> {
        drop(self.input.take());
        check(
            self.child.wait()?.success(),
            "L1 port failed to flush evidence",
        )
    }
}

/// The Python child supplies deployment material and signatures. All Anvil writes
/// flow through this one Rust gateway.
pub(super) struct SuiteL1 {
    pub gateway: InboxGateway,
    pub config: l1_adapter::Config,
    pub signers: InboxSigners,
    pub signing: Rc<RefCell<Port>>,
    pub next_nonce: u64,
    pub included_slot: u64,
    pub finalized_slot: u64,
    deployment_verified: bool,
    batch_reservation: Option<batch_services::transaction::LegacyTerms>,
    boundary_reservation: Option<(L1Lane, Hash32, u64)>,
    queued: Vec<(L1Enqueue, L1EnqueueReceipt, u64)>,
    submit_records: std::collections::BTreeMap<Hash32, (l1_adapter::Command, l1_adapter::Reply)>,
    caller_frontier: std::collections::BTreeMap<u64, u64>,
    deployment: String,
    deployment_hash: String,
    next_id: u64,
    directory: PathBuf,
}

pub(super) struct DeliveryKeys {
    pub service: ServiceConfig,
    pub submitter: SigningKey,
    pub certifier: SigningKey,
    pub da: SigningKey,
}

#[derive(serde::Serialize)]
pub(super) struct DriverSubmitReceipt {
    pub command_id: u64,
    pub command_reply_ref: FileRef,
    pub rpc_ref: FileRef,
    pub queue_receipt: L1EnqueueReceipt,
    pub driver_ready: bool,
}

#[derive(serde::Serialize)]
pub(super) struct DriverReconciliation {
    pub queue_receipt: L1EnqueueReceipt,
    pub original_command_reapplied: bool,
    pub driver_observation_ref: FileRef,
}

impl SuiteL1 {
    pub fn delivery_keys(&self) -> M1Result<DeliveryKeys> {
        let submitter = SigningKey::new([1; 32])?;
        let certifier = SigningKey::new([2; 32])?;
        let da = SigningKey::new([3; 32])?;
        check(submitter.address() == decode_fixed(&self.config.submitter, "registered Force submitter")?
            && certifier.address() == self.signers.certifier && da.address() == self.signers.da,
            "Force batch keys differ from actual registered L1 identities")?;
        let service = ServiceConfig { inbox:self.gateway.domain(), submitter:submitter.address(), signers:self.signers,
            source_fixture:super::force_suite::delivery_source::SOURCE_ID.into() };
        Ok(DeliveryKeys { service, submitter, certifier, da })
    }

    pub fn start(root: &Path, inputs: &PublicInputs, expected_finality_us: u64) -> M1Result<Self> {
        let tool = |name| env::var_os(name).ok_or_else(|| problem(format!("missing {name}")));
        let python=PathBuf::from(tool("FORCE_SUITE_PYTHON")?);
        let script=PathBuf::from(tool("FORCE_SUITE_L1_PORT")?);
        let anvil=PathBuf::from(tool("FORCE_SUITE_ANVIL")?);
        let contracts=PathBuf::from(tool("FORCE_SUITE_CONTRACTS")?);
        let contract=contracts.join("CommitteeControlAuthority.sol/CommitteeControlAuthority.json");
        verify_launch_artifacts(root,[&python,&script,&anvil,&contract])?;
        Self::boot(root, inputs, expected_finality_us, &python, &script, &anvil, &contracts)
    }

    pub fn start_resume(root: &Path, inputs: &PublicInputs, tools: &std::collections::BTreeMap<String, PathBuf>) -> M1Result<Self> {
        let tool = |key: &str| -> M1Result<PathBuf> {
            let declared = tools.get(key).ok_or_else(|| problem(format!("missing bound runtime tool {key}")))?;
            let env_path = env::var_os(key).map(PathBuf::from)
                .ok_or_else(|| problem(format!("missing runtime tool environment {key}")))?;
            let path = declared.canonicalize()?;
            check(path == env_path.canonicalize()? && path.is_file(), format!("RESUME invocation path mismatch for {key}"))?;
            Ok(path)
        };
        let (python, script, anvil, artifact) = (
            tool("RESUME_SUITE_PYTHON")?, tool("RESUME_SUITE_L1_PORT")?,
            tool("RESUME_SUITE_ANVIL")?, tool("RESUME_SUITE_AUTHORITY_ARTIFACT")?,
        );
        let contracts = artifact.parent().and_then(Path::parent)
            .filter(|path| path.join("CommitteeControlAuthority.sol/CommitteeControlAuthority.json") == artifact)
            .ok_or_else(|| problem("invalid bound Authority artifact path"))?;
        let host = Self::boot(root, inputs, FINALITY_US, &python, &script, &anvil, contracts)?;
        host.signing.borrow_mut().authority_values = true;
        Ok(host)
    }

    fn boot(
        root: &Path, inputs: &PublicInputs, expected_finality_us: u64,
        python: &Path, script: &Path, anvil: &Path, contracts: &Path,
    ) -> M1Result<Self> {
        let directory = root.join("l1");
        let mut child = Command::new(python)
            .arg("-B").arg(script)
            .arg("--anvil").arg(anvil)
            .arg("--contracts").arg(contracts)
            .arg("--output").arg(&directory)
            .arg("--config-ref").arg(format!("0x{}", poc_types::hex(inputs.config.reference()?.as_bytes())))
            .arg("--genesis-origin").arg(inputs.genesis.anchor.block.origin.to_string())
            .stdin(Stdio::piped()).stdout(Stdio::piped())
            .stderr(File::create(root.join("l1-port.stderr"))?).spawn()?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().ok_or_else(|| problem("missing Force L1 child stdout"))?);
        let mut port = Port { child, input, output, authority_values: false };
        let bootstrap = port.receive()?;
        let config: l1_adapter::Config = serde_json::from_value(bootstrap["config"].clone())?;
        check(config.chain_id == inputs.config.chain_id && config.slot_seconds * 1_000_000 == inputs.config.l1_block_us
            && config.genesis_timestamp_seconds * 1_000_000 == inputs.config.l1_genesis_timestamp_us
            && config.finality_delay_us == expected_finality_us
            && config.genesis_origin == inputs.genesis.anchor.block.origin
            && config.config_ref == format!("0x{}", poc_types::hex(inputs.config.reference()?.as_bytes())),
            "Force Anvil bootstrap differs from the bound public inputs")?;
        let signers = InboxSigners {
            da: decode_fixed(&string(&bootstrap, "da")?, "Force DA address")?,
            certifier: decode_fixed(&string(&bootstrap, "certifier")?, "Force certifier address")?,
        };
        let gateway = InboxGateway::connect(string(&bootstrap, "endpoint")?.parse()?, config.clone(), signers)?;
        let mut host = Self { gateway, config, signers, signing: Rc::new(RefCell::new(port)),
            deployment: string(&bootstrap,"deployment_raw")?, deployment_hash: string(&bootstrap,"deployment_hash")?,
            next_id: 1, directory, next_nonce:0, included_slot:0, finalized_slot:0,
            deployment_verified:false, batch_reservation:None, boundary_reservation:None, queued:Vec::new(),
            submit_records: std::collections::BTreeMap::new(),
            caller_frontier: std::collections::BTreeMap::from([(0, 0)]),
        };
        host.record_rpc(0)?;
        Ok(host)
    }

    pub fn finish(self) -> M1Result<()> {
        Rc::try_unwrap(self.signing).map_err(|_| problem("Force signer still holds the L1 port"))?.into_inner().finish()
    }

    pub fn apply(&mut self, action: l1_adapter::Action) -> M1Result<l1_adapter::Reply> {
        let id = self.next_id;
        self.next_id += 1;
        let command = l1_adapter::Command { id, action };
        let reply = self.gateway.apply(command.clone());
        self.record(&command, &reply)?;
        self.included_slot=reply.included_height;
        self.finalized_slot=reply.finalized_height;
        Ok(reply)
    }

    pub fn deploy(&mut self, slot: u64) -> M1Result<()> {
        check(!self.deployment_verified && self.next_nonce == 0 && slot == self.config.genesis_origin
            && self.included_slot + 1 == slot, "Force deployment is outside its first eligible slot")?;
        let reply = self.apply(l1_adapter::Action::Submit { raw: self.deployment.clone() })?;
        check(ready(&reply)?["submitted_tx_hash"] == self.deployment_hash, "delivered a different deployment transaction")
    }

    pub fn verify_deployment(&mut self, block: &Value) -> M1Result<()> {
        let receipt = block["receipts"].as_array().into_iter().flatten()
            .find(|row| row["transactionHash"] == self.deployment_hash)
            .ok_or_else(|| problem("Force Authority deployment receipt missing"))?;
        let cursor = block["events"].as_array().into_iter().flatten().any(|row| {
            row["event"] == "cursor_initialized" && row["position"]["tx_hash"] == self.deployment_hash
                && row["cursor"]["height"] == self.config.genesis_height && row["cursor"]["origin"] == self.config.genesis_origin
        });
        let inbox_log = receipt["logs"].as_array().into_iter().flatten().any(|log| log["address"] == self.config.inbox);
        check(block["number"] == self.config.genesis_origin && receipt["status"] == "0x1"
            && receipt["contractAddress"] == self.config.authority && cursor && inbox_log,
            format!("Force Authority deployment failed or did not initialize its Inbox at slot {}: {receipt}", self.config.genesis_origin))?;
        self.deployment_verified = true;
        self.next_nonce = 1;
        Ok(())
    }

    pub fn deliver(&mut self, reader: &str, height: u64) -> M1Result<FinalizedBlock> {
        self.deliver_with_commands(reader, height)
            .map(|(block, _)| block)
    }

    pub fn deliver_with_commands(
        &mut self,
        reader: &str,
        height: u64,
    ) -> M1Result<(FinalizedBlock, [u64; 2])> {
        let reply = self.apply(l1_adapter::Action::Deliver {
            reader: reader.into(),
            through_height: height,
            from_height: None,
        })?;
        ready(&reply)?;
        let delivery_id = reply.id;
        let id = self.next_id;
        self.next_id += 1;
        let command = l1_adapter::Command {
            id,
            action: l1_adapter::Action::Read {
                reader: reader.into(),
                query: l1_adapter::Query::Block { height },
            },
        };
        let (reply, block) = self.gateway.read_finalized_block(id, reader, height);
        self.record(&command, &reply)?;
        Ok((block?, [delivery_id, id]))
    }

    pub fn cursor(&mut self, reader: &str, height: u64) -> M1Result<Result<batch_services::accepted_view::CurrentCursor, batch_services::accepted_view::ReadError>> {
        self.cursor_with_trace(reader, height).map(|(_, cursor)| cursor)
    }

    pub fn cursor_with_trace(
        &mut self, reader: &str, height: u64,
    ) -> M1Result<(Vec<(l1_adapter::Command, l1_adapter::Reply)>,
        Result<batch_services::accepted_view::CurrentCursor, batch_services::accepted_view::ReadError>)> {
        if !self.deployment_verified {
            return Ok((Vec::new(), Err(batch_services::accepted_view::ReadError::Wait("Inbox deployment not ready".into()))));
        }
        let (records, result) = self.gateway.read_current_cursor(&mut self.next_id, reader, height);
        for (command, reply) in &records { self.record(command,reply)?; }
        Ok((records, result))
    }

    /// Record the nonce prefix from the controller's successful Mine result.
    /// Reverted transactions consume an Ethereum account nonce as well.
    pub fn note_mined_caller(&mut self, height: u64, block: &Value) -> M1Result<()> {
        let mut nonce = *self.caller_frontier.get(&height.checked_sub(1)
            .ok_or_else(||problem("genesis cannot be mined"))?)
            .ok_or_else(||problem("caller nonce prefix missing prior block"))?;
        let rows = block["header_and_transactions"]["transactions"].as_array()
            .ok_or_else(||problem("missing actual mined transactions"))?;
        for tx in rows.iter().filter(|tx| tx["from"] == self.config.submitter) {
            let tx_nonce = tx["nonce"].as_str().and_then(|s|s.strip_prefix("0x"))
                .and_then(|n|u64::from_str_radix(n,16).ok());
            check(tx_nonce == Some(nonce), "mined caller nonce is not contiguous")?;
            nonce=nonce.checked_add(1).ok_or_else(||problem("caller nonce overflow"))?;
        }
        self.caller_frontier.insert(height,nonce);
        Ok(())
    }

    pub fn batch_queue_evidence(&self, finalized: u64)
        -> M1Result<(Vec<super::resume_suite::downstream::live::capability::ReleasedBatch>, Vec<Value>)> {
        use super::resume_suite::downstream::live::capability::ReleasedBatch;
        let nonce = *self.caller_frontier.get(&finalized)
            .ok_or_else(||problem("missing actual finalized caller nonce"))?;
        let mut releases=Vec::new();
        let mut original=Vec::new();
        for (action, receipt, _) in &self.queued {
            if action.nonce < nonce { continue; }
            check(action.lane == super::force_suite::types::L1Lane::Batch,
                "control transaction occupies the caller nonce suffix")?;
            let (command,reply)=self.submit_records.get(&action.tx_hash)
                .ok_or_else(||problem("missing original caller submit reply"))?;
            releases.push(ReleasedBatch {action:action.clone(),receipt:receipt.clone()});
            original.push(json!({"command":command,"reply":reply}));
        }
        Ok((releases,original))
    }

    pub fn enqueue(&mut self, archive_root: &Path, tick: u64, action: L1Enqueue, hide_reply: bool) -> M1Result<L1EnqueueReceipt> {
        check(self.deployment_verified, "Force Authority deployment not ready")?;
        if let Some((previous, receipt, _)) = self.queued.iter().find(|(row,_,_)|row.action_id == action.action_id || row.tx_hash == action.tx_hash) {
            check(previous.lane == action.lane && previous.raw_tx_ref.sha256 == action.raw_tx_ref.sha256 && previous.nonce == action.nonce
                && previous.tx_hash == action.tx_hash, "conflicting original Force transaction")?;
            return Ok(receipt.clone());
        }
        check(action.release_seq > 0 && action.nonce == self.next_nonce, "invalid Force transaction release or nonce")?;
        check(self.lane_available(action.lane), "Force lane or its next caller nonce is reserved")?;
        check(self.queued.last().is_none_or(|(prior,_,_)|prior.release_seq <= action.release_seq), "unordered Force Ack release")?;
        let slot = self.included_slot + 1;
        check(!self.queued.iter().any(|(old,_,offered)|*offered == slot && old.lane == action.lane), "Force per-slot lane capacity exhausted")?;
        let raw = super::force_suite::config::reference_bytes(archive_root, &action.raw_tx_ref)?;
        check(batch_services::frame::commitment(&raw) == action.tx_hash, "Force raw transaction hash mismatch")?;
        let sequence=self.queued.len() as u64 + 1;
        let queued_path = self.directory.join(format!("queue-{sequence:08}.json"));
        super::worker::durable_file(&queued_path,&serde_json::to_vec(&json!({"queue_seq":sequence,"slot":slot,"action":action}))?)?;
        ready(&self.apply(l1_adapter::Action::Tick { reference_us:tick })?)?;
        let submit = l1_adapter::Action::Submit { raw:batch_services::crypto::hex(&raw) };
        let reply = self.apply(submit.clone())?;
        let status = match &reply.outcome {
            l1_adapter::Outcome::Ready { result } => {
                check(result["submitted_tx_hash"] == batch_services::crypto::hex(action.tx_hash.as_bytes()), "Anvil queued a different transaction")?;
                if hide_reply { L1EnqueueStatus::Unknown } else { L1EnqueueStatus::Queued }
            }
            l1_adapter::Outcome::Wait { .. } => L1EnqueueStatus::Unknown,
            _ => return Err(problem(format!("Force Submit {reply:?}"))),
        };
        let receipt = L1EnqueueReceipt { queue_seq:sequence, tx_hash:action.tx_hash, status };
        super::worker::durable_file(&self.directory.join(format!("queue-{sequence:08}-reply.json")),&serde_json::to_vec(&receipt)?)?;
        self.queued.push((action,receipt.clone(),slot));
        self.submit_records.insert(receipt.tx_hash,(l1_adapter::Command{id:reply.id,action:submit},reply));
        self.next_nonce += 1;
        Ok(receipt)
    }

    pub fn submission_receipt(&self, root: &Path, action: &L1Enqueue)
        -> M1Result<DriverSubmitReceipt> {
        let (queue_receipt, command, reply) = self.original_submission(action)?;
        let command_id = command.id;
        Ok(DriverSubmitReceipt {
            command_id,
            command_reply_ref: self.driver_ref(root, &format!("{command_id:08}-command.json"))?,
            rpc_ref: self.driver_ref(root, &format!("{command_id:08}-rpc.json"))?,
            queue_receipt: queue_receipt.clone(),
            driver_ready: matches!(reply.outcome, l1_adapter::Outcome::Ready { .. }),
        })
    }

    /// Reuse the original driver command to resolve an unknown submit. The driver
    /// looks up the pending hash on the original ID and preserves the first RPC record.
    pub fn reconcile_submission(&mut self, root: &Path, action: &L1Enqueue, tick: u64, first: bool)
        -> M1Result<Option<DriverReconciliation>> {
        let (previous, command, original_reply) = self.original_submission(action)?;
        if !first && previous.status != L1EnqueueStatus::Unknown {
            return Ok(None);
        }
        let previous = previous.clone();
        let mut receipt = previous.clone();
        let command = command.clone();
        let original_command_reapplied = receipt.status == L1EnqueueStatus::Unknown
            && matches!(original_reply.outcome, l1_adapter::Outcome::Wait { .. });
        let reply = if original_command_reapplied {
            self.gateway.apply(command.clone())
        } else {
            original_reply.clone()
        };
        let rpc = original_command_reapplied.then(|| self.gateway.drain_rpc_evidence());
        receipt.status = match &reply.outcome {
            l1_adapter::Outcome::Ready { result } => {
                check(result["submitted_tx_hash"] == batch_services::crypto::hex(action.tx_hash.as_bytes()),
                    "driver reconciliation resolved a different transaction")?;
                L1EnqueueStatus::Queued
            }
            l1_adapter::Outcome::Wait { .. } | l1_adapter::Outcome::Infrastructure { .. } =>
                L1EnqueueStatus::Unknown,
            _ => return Err(problem(format!("RESUME driver reconciliation {reply:?}"))),
        };
        let driver_observation_ref = if let Some(rpc) = rpc {
            let name = format!("reconcile-{:08}-{tick:016}.json", command.id);
            super::worker::durable_file(&self.directory.join(&name),
                &serde_json::to_vec(&json!({"command": command, "reply": reply, "rpc": rpc}))?)?;
            self.driver_ref(root, &name)?
        } else {
            self.driver_ref(root, &format!("{:08}-command.json", command.id))?
        };
        if !first && previous == receipt {
            return Ok(None);
        }
        let (_, current, _) = self.queued.iter_mut().find(|(row, _, _)| row == action)
            .ok_or_else(|| problem("original release missing from the driver queue"))?;
        *current = receipt.clone();
        Ok(Some(DriverReconciliation {
            queue_receipt: receipt,
            original_command_reapplied,
            driver_observation_ref,
        }))
    }

    pub fn original_submission(&self, action: &L1Enqueue)
        -> M1Result<(&L1EnqueueReceipt, &l1_adapter::Command, &l1_adapter::Reply)> {
        let (_, receipt, _) = self.queued.iter().find(|(row, _, _)| row == action)
            .ok_or_else(|| problem("original release missing from the driver queue"))?;
        let (command, reply) = self.submit_records.get(&action.tx_hash)
            .ok_or_else(|| problem("missing original driver submission"))?;
        Ok((receipt, command, reply))
    }

    fn driver_ref(&self, root: &Path, name: &str) -> M1Result<FileRef> {
        let path = self.directory.join(name);
        let relative = path.strip_prefix(root)?.to_str()
            .ok_or_else(|| problem("invalid driver evidence path"))?;
        Ok(FileRef {
            path: relative.into(),
            sha256: poc_types::hex(&super::force_suite::config::sha(&fs::read(&path)?)),
        })
    }

    pub fn command_reply_ref(&self, root: &Path, command_id: u64) -> M1Result<FileRef> {
        self.driver_ref(root, &format!("{command_id:08}-command.json"))
    }

    pub fn command_rpc_ref(&self, root: &Path, command_id: u64) -> M1Result<FileRef> {
        self.driver_ref(root, &format!("{command_id:08}-rpc.json"))
    }

    pub fn lane_available(&self, lane: super::force_suite::types::L1Lane) -> bool {
        self.deployment_verified
            && self.boundary_reservation.is_none()
            && !(lane == super::force_suite::types::L1Lane::Governance
                && self.batch_reservation.is_some_and(|terms|terms.nonce == self.next_nonce))
            && !self.queued.iter().any(|(action,_,slot)|*slot == self.included_slot + 1 && action.lane == lane)
    }

    pub fn hold_boundary_nonce(&mut self, lane: L1Lane, hash: Hash32, nonce: u64) -> M1Result<()> {
        check(self.lane_available(lane) && nonce == self.next_nonce, "boundary cannot reserve this caller nonce")?;
        self.boundary_reservation = Some((lane, hash, nonce));
        Ok(())
    }

    pub fn release_boundary_nonce(&mut self, lane: L1Lane, hash: Hash32, nonce: u64) -> M1Result<()> {
        check(self.boundary_reservation == Some((lane, hash, nonce)) && nonce == self.next_nonce,
            "boundary changed the original caller nonce reservation")?;
        self.boundary_reservation = None;
        Ok(())
    }

    pub fn batch_reservation(&mut self, terms: Option<batch_services::transaction::LegacyTerms>) -> M1Result<()> {
        check(terms.is_none_or(|terms|terms.nonce <= self.next_nonce), "Force batch reserved a future caller nonce")?;
        if let (Some(previous),Some(current))=(self.batch_reservation,terms) {
            check(previous==current || previous.nonce < self.next_nonce,"Force batch changed its durable reserved terms")?;
        }
        self.batch_reservation=terms;
        Ok(())
    }

    pub fn was_queued(&self, hash:Hash32) -> bool {
        self.queued.iter().any(|(action,_,_)|action.tx_hash == hash)
    }

    fn record(&mut self, command: &l1_adapter::Command, reply: &l1_adapter::Reply) -> M1Result<()> {
        super::worker::durable_file(&self.directory.join(format!("{:08}-command.json", command.id)),
            &serde_json::to_vec(&json!({"command":command,"reply":reply}))?)?;
        self.record_rpc(command.id)
    }

    fn record_rpc(&mut self, id: u64) -> M1Result<()> {
        let raw = self.gateway.drain_rpc_evidence();
        super::worker::durable_file(&self.directory.join(format!("{id:08}-rpc.json")), &serde_json::to_vec(&raw)?)?;
        Ok(())
    }
}

pub(super) fn ready(reply: &l1_adapter::Reply) -> M1Result<&Value> {
    match &reply.outcome {
        l1_adapter::Outcome::Ready { result } => Ok(result),
        result => Err(problem(format!("Force L1 command {}: {result:?}", reply.id))),
    }
}

fn string(value: &Value, name: &str) -> M1Result<String> {
    value[name].as_str().map(ToOwned::to_owned).ok_or_else(|| problem(format!("missing Force L1 {name}")))
}

fn verify_launch_artifacts(root: &Path, required: [&PathBuf; 4]) -> M1Result<()> {
    #[derive(serde::Deserialize)]
    struct Artifact { path: PathBuf, reference: FileRef }
    let archive=root.parent().ok_or_else(||problem("Force attempt root missing"))?;
    let invocation:Value=serde_json::from_slice(&fs::read(archive.join("inputs/runtime-invocation.json"))?)?;
    let artifacts:Vec<Artifact>=serde_json::from_value(invocation["tools"].clone())?;
    for path in required {
        let canonical=path.canonicalize()?;
        check(artifacts.iter().any(|artifact|artifact.path==canonical),format!("unbound Force program or artifact {}",path.display()))?;
    }
    for artifact in artifacts {
        let expected=super::force_suite::config::reference_bytes(archive,&artifact.reference)?;
        check(fs::read(&artifact.path)?==expected,format!("Force execution dependency changed: {}",artifact.path.display()))?;
    }
    Ok(())
}

impl Drop for Port {
    fn drop(&mut self) {
        drop(self.input.take());
        // The child observes EOF and tears down its Anvil instance and driver.
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(super) struct Reader {
    headers: Vec<L1Header>,
    controls: Vec<Vec<ControlRef>>,
    regional: bool,
    resumable: bool,
    suite: bool,
    resume_receipts: std::collections::BTreeMap<L1Position, ResumeReceipt>,
    cuts: std::collections::BTreeMap<L1Position, (ResumeBasis, Vec<u8>)>,
}

struct ResumeReceipt {
    resume: Value,
    set: Value,
    raw_receipt: Value,
}

impl Reader {
    pub fn latest_control_seq(&self) -> Option<u64> {
        self.controls.iter().flatten().map(|control| control.control_seq).max()
    }

    pub fn regional() -> Self {
        Self { regional: true, ..Self::default() }
    }

    pub fn resumable() -> Self {
        Self { regional: true,resumable:true, ..Self::default() }
    }

    pub fn suite() -> Self {
        Self { regional: true, suite: true, ..Self::default() }
    }

    pub fn resume_suite() -> Self {
        Self { resumable: true, ..Self::suite() }
    }

    pub fn cut_bytes(&self, at:L1Position) -> Option<&[u8]> {
        self.cuts.get(&at).map(|(_,bytes)|bytes.as_slice())
    }

    /// A cut may arrive before the reader's receipt. The Hub retries it then.
    pub fn attach_resume_cut(
        &mut self, reader: ReaderId, cut: &HistoricalCut, bytes: Vec<u8>, receipt: &Value,
        inputs: &PublicInputs,
    ) -> M1Result<bool> {
        let pair = &cut.pair;
        check(self.suite && self.resumable && cut.reader == reader, "RESUME cut reader mismatch")?;
        let Some(header) = self.headers.get(usize::try_from(pair.resume_recorded.block)?) else {
            return Ok(false);
        };
        let ResumeReceipt { resume, set, raw_receipt } = self.resume_receipts.get(&pair.resume_recorded)
            .ok_or_else(|| problem("RESUME cut has no matching finalized receipt"))?;
        let basis = super::m4::project_cut(&bytes)?;
        let evidence = &cut.cut.evidence;
        check(
            receipt == raw_receipt
                && serde_json::to_vec(&cut.cut)? == bytes
                && basis == cut.basis
                && basis.config_ref == inputs.config.reference()?
                && basis.genesis == inputs.genesis
                && pair.block == header.reference()
                && pair.timestamp_s == header.timestamp_s
                && basis.including_block == pair.block
                && basis.position == pair.resume_recorded
                && basis.set_position == pair.cursor_set
                && pair.cursor_set.log == field(&set["position"], "log")?
                && basis.transaction_hash == pair.tx_hash
                && pair.tx_hash == bytes32(&resume["position"]["tx_hash"])?
                && pair.request_id == bytes32(&resume["request_id"])?
                && pair.control_seq == field(resume, "seq")?
                && pair.prev_cursor == field(&set["old"], "height")?
                && pair.target_height == field(resume, "height")?
                && pair.target_height == cut.cut.target_height
                && pair.signed_origin == field(resume, "origin")?
                && pair.cursor_set_rpc_log_index == field(&set["position"], "rpc_log_index")?
                && pair.resume_rpc_log_index == field(&resume["position"], "rpc_log_index")?
                && evidence.request_id == pair.request_id
                && evidence.sequence == pair.control_seq
                && evidence.cursor_set_rpc_log_index == pair.cursor_set_rpc_log_index
                && evidence.resume_rpc_log_index == pair.resume_rpc_log_index,
            "RESUME cut disagrees with the reader's finalized receipt",
        )?;
        if let Some(previous) = self.cuts.get(&basis.position) {
            check(previous == &(basis, bytes), "conflicting RESUME cut replay")?;
        } else {
            self.cuts.insert(basis.position, (basis, bytes));
        }
        Ok(true)
    }

    pub fn receive(&mut self, value: &Value, inputs: &PublicInputs) -> M1Result<L1Header> {
        let height = field(value, "number")?;
        check(
            height == self.headers.len() as u64,
            "noncontiguous finalized L1 delivery",
        )?;
        let header = L1Header {
            height,
            hash: bytes32(&value["hash"])?,
            parent_hash: bytes32(&value["header_and_transactions"]["parentHash"])?,
            timestamp_s: field(value, "timestamp")?,
        };
        let previous = self.headers.last().map_or(Hash32::new([0; 32]), |h| h.hash);
        check(
            header.parent_hash == previous,
            "actual L1 header ancestry mismatch",
        )?;
        let projected = inputs
            .l1
            .rows
            .get(height as usize)
            .ok_or_else(|| problem("L1 metadata projection out of range"))?;
        check(
            projected.header.height == height && projected.header.timestamp_s == header.timestamp_s,
            "actual L1 header disagrees with worker metadata projection",
        )?;
        let mut controls = Vec::new();
        let mut receipts = Vec::new();
        let events = value["events"]
            .as_array()
            .ok_or_else(|| problem("missing L1 events"))?;
        for (index, event) in events.iter().enumerate() {
            match event["event"].as_str() {
                Some("cursor_initialized") => (),
                Some("force") => {
                    let policy = &event["policy"];
                    check(
                        field(event, "act")? == header.timestamp_s + 10,
                        "inconsistent control activation",
                    )?;
                    let position = &event["position"];
                    let at = L1Position {
                        block: field(position, "block")?,
                        tx: field(position, "tx")?,
                        log: field(position, "log")?,
                    };
                    let seq = field(event, "seq")?;
                    let branch = field(event, "branch")?;
                    let mask = u8::try_from(field(policy, "enabled_mask")?)?;
                    let order: [u8; 3] = serde_json::from_value(policy["order"].clone())?;
                    if self.regional {
                        controls.push(ControlRef::policy_force(at, seq, branch, super::checked(
                            RegionalPolicy::from_parts([mask, order[0], order[1], order[2]], field(policy, "l1_floor")?)
                        )?));
                    } else {
                        check(mask == 7 && order == [0, 1, 2], "non-static Force on M2 stream")?;
                        controls.push(ControlRef::static_force(at, seq, branch));
                    }
                }
                Some("cursor_advanced" | "cursor_set") if self.resumable => {},
                Some("cursor_advanced") if self.suite => {},
                Some("resume") if self.resumable => {
                    let position=&event["position"];
                    let at=L1Position {block:field(position,"block")?,tx:field(position,"tx")?,log:field(position,"log")?};
                    let set=&event["set"];
                    let policy=&event["policy"];
                    let order:[u8;3]=serde_json::from_value(policy["order"].clone())?;
                    check(at.block==height && field(set,"block")?==at.block && field(set,"tx")?==at.tx
                        && set["tx_hash"]==position["tx_hash"] && field(event,"act")?==header.timestamp_s+10, "RESUME pair")?;
                    if self.suite {
                        let paired_set = index.checked_sub(1).and_then(|i| events.get(i))
                            .filter(|row| row["event"] == "cursor_set" && row["position"] == *set
                                && row["resume"] == *position)
                            .ok_or_else(|| problem("missing finalized CursorSet/ResumeRecorded pair"))?;
                        check(field(set, "log")? < at.log, "CursorSet follows RESUME")?;
                        let tx = usize::try_from(at.tx)?;
                        let raw_receipt = value["receipts"].as_array().and_then(|rows| rows.get(tx))
                            .filter(|receipt| receipt["transactionHash"] == position["tx_hash"]
                                && receipt["status"] == "0x1")
                            .ok_or_else(|| problem("RESUME requires the successful original receipt"))?;
                        receipts.push((at, ResumeReceipt {
                            resume: event.clone(), set: paired_set.clone(), raw_receipt: raw_receipt.clone(),
                        }));
                    }
                    let policy=super::checked(RegionalPolicy::from_parts([u8::try_from(field(policy,"enabled_mask")?)?,
                        order[0],order[1],order[2]],field(policy,"l1_floor")?))?;
                    controls.push(ControlRef::resume(at,field(event,"seq")?,ResumeControl {
                        target_height:field(event,"height")?,signed_origin:field(event,"origin")?,
                        policy,set_log:field(set,"log")?,transaction_hash:bytes32(&position["tx_hash"])?,
                    }));
                }
                _ => return Err(problem("unexpected event in healthy Force L1 prefix")),
            }
        }
        if self.resumable && !self.suite && let Some(cuts)=value["derivation"]["cuts"].as_array() {
            for raw in cuts {
                let bytes:Vec<u8>=serde_json::from_value(raw["bytes"].clone())?;
                let cut=super::m4::project_cut(&bytes)?;
                let digest:Hash32=serde_json::from_value(raw["digest"].clone())?;
                let position:L1Position=serde_json::from_value(raw["position"].clone())?;
                check(cut.digest==digest && cut.position==position,"RESUME cut disagrees with committed reference")?;
                let actual=if cut.position.block==height {Some(&header)} else {self.headers.get(cut.position.block as usize)};
                check(actual.is_some_and(|h|h.reference()==cut.including_block),"RESUME cut header does not belong to reader")?;
                check(self.cuts.get(&cut.position).is_none_or(|old|old==&(cut.clone(),bytes.clone())),"conflicting cut")?;
                self.cuts.insert(cut.position,(cut,bytes));
            }
        }
        self.headers.push(header.clone());
        self.controls.push(controls);
        self.resume_receipts.extend(receipts);
        Ok(header)
    }
}

impl FinalizedL1Reader for Reader {
    fn header(&self, height: u64) -> InputStatus<L1Header> {
        self.headers.get(height as usize).cloned().map_or(
            InputStatus::Wait(InputMissing::L1Header(height)),
            InputStatus::Ready,
        )
    }

    fn require_control_coverage(&self, through_height: u64) -> InputStatus<()> {
        if through_height < self.controls.len() as u64 {
            InputStatus::Ready(())
        } else {
            InputStatus::Wait(InputMissing::ControlCoverage(through_height))
        }
    }

    fn finalized_tip(&self) -> Option<L1BlockRef> {
        self.headers.last().map(|h| L1BlockRef {
            height: h.height,
            hash: h.hash,
        })
    }
}

impl L1ControlReader for Reader {
    fn source_id(&self) -> &[u8] {
        if self.suite { SUITE_SOURCE } else { SOURCE }
    }

    fn resume_cut(&self, position:L1Position)->InputStatus<ResumeBasis> {
        self.cuts.get(&position).map(|(basis,_)|InputStatus::Ready(basis.clone()))
            .unwrap_or(InputStatus::Wait(InputMissing::ControlCoverage(position.block)))
    }
    fn controls_at(&self, height: u64) -> InputStatus<Vec<ControlRef>> {
        self.controls.get(height as usize).cloned().map_or(
            InputStatus::Wait(InputMissing::ControlCoverage(height)),
            InputStatus::Ready,
        )
    }
}

fn field(value: &Value, name: &str) -> M1Result<u64> {
    value[name]
        .as_u64()
        .ok_or_else(|| problem(format!("missing L1 integer {name}")))
}

fn bytes32(value: &Value) -> M1Result<Hash32> {
    let text = value
        .as_str()
        .and_then(|v| v.strip_prefix("0x"))
        .ok_or_else(|| problem("expected hexadecimal L1 hash"))?;
    check(
        text.len() == 64 && text.is_ascii(),
        "unexpected L1 hash length",
    )?;
    let bytes = (0..32)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Hash32::try_from(bytes.as_slice())?)
}

#[derive(Clone, Copy)]
pub(super) enum Event {
    Genesis,
    Deploy,
    Submit,
    Retry,
    Mine(u64),
    Finalize(u64),
    Deliver(u64, &'static str),
}

impl Event {
    pub fn command(self, tick_us: u64) -> Value {
        let (op, height, reader) = match self {
            Self::Genesis => ("genesis", 0, "A"),
            Self::Deploy => ("deploy", 0, "A"),
            Self::Submit => ("submit", 0, "A"),
            Self::Retry => ("retry", 0, "A"),
            Self::Mine(height) => ("mine", height, "A"),
            Self::Finalize(height) => ("finalize", height, "A"),
            Self::Deliver(height, reader) => ("deliver", height, reader),
        };
        json!({"op": op, "height": height, "reader": reader, "tick_us": tick_us})
    }
}
