//! Continuous batch outbox and independent N64 derivation readers.
use super::delivery_source::{CommittedGSource, SOURCE_ID, gpos_hex, invalid, pending};
use super::types::{DeliveryEvent, DeliveryStage, FileRef, L1Enqueue, L1Lane};
use batch_services::{
    ServiceConfig,
    accepted_view::{AcceptedRecord, CurrentCursor, FinalizedBlock, ReadError, VerifiedDaObject},
    batcher::{BatchJob, Batcher, JobPhase, JobTerminal, process as batcher_process},
    certifier::Certifier,
    crypto::{BatchWire, SigningKey, hex},
    da::DaStore,
    frame::{MAX_BATCH_RECORDS, commitment, verify_payload},
    source::SourceQuery,
    transaction::{LegacyTerms, PreparedTransaction},
};
use l1_adapter::{Action, Command, Config, Outcome as L1Outcome, Reply};
use poc_core::fixture::ValidatedDepFixture;
use poc_derivation::{
    Checkpoint, Derivation, DerivationCause, DerivationConfig, GatewaySource, Outcome, Wait,
};
use poc_types::domain::{ExecutionAnchor, Hash32, L1Position, PublicConfig};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) const SEQUENCE_WINDOW: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatcherBoundaryPhase {
    BeforeAssembly,
    DaBytesWithoutReceipt,
    DaDurable,
    SignedUnsent,
    BroadcastBeforeReceipt,
    IncludedBeforeReconcile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BatcherBoundaryTarget {
    pub phase: BatcherBoundaryPhase,
    pub first_height: u64,
}

impl BatcherBoundaryTarget {
    fn matches(self, plan: &Plan, phase: BatcherBoundaryPhase) -> bool {
        self.first_height == plan.first && self.phase == phase
    }
}

#[derive(Serialize)]
pub(crate) struct BatcherBoundaryEvidence {
    pub pid: u32,
    pub journal_sha256: String,
    pub journal_hash: Hash32,
    pub job_id: Option<Hash32>,
    pub tx_hash: Option<Hash32>,
    pub nonce: u64,
    pub material: Value,
    #[serde(skip)]
    pub journal_bytes: Vec<u8>,
}

pub(crate) enum BatchPreparation {
    Progress(Option<PreparedBatch>),
    Boundary(BatcherBoundaryEvidence),
}

#[derive(Clone, Serialize, Deserialize)]
struct Plan {
    prev: Value,
    written_at: L1Position,
    gpos: Vec<u8>,
    first: u64,
    last: u64,
    terms: LegacyTerms,
    job: Option<Hash32>,
}

/// A durable batch effect. The caller binds its sequence when the Hub releases the Ack.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PreparedBatch {
    pub job_id: Hash32,
    pub raw_tx_ref: FileRef,
    pub tx_hash: Hash32,
    pub nonce: u64,
    pub job_ref: FileRef,
    pub prev_written_at: L1Position,
}

impl PreparedBatch {
    pub(crate) fn released(self, release_seq: u64) -> Result<L1Enqueue, ReadError> {
        if release_seq == 0 {
            return Err(invalid("missing Ack release sequence"));
        }
        Ok(L1Enqueue {
            lane: L1Lane::Batch,
            action_id: gpos_hex(self.job_id.as_bytes()),
            raw_tx_ref: self.raw_tx_ref,
            tx_hash: self.tx_hash,
            nonce: self.nonce,
            request_or_job_ref: self.job_ref,
            release_seq,
        })
    }
}

enum BatcherRole {
    Local(Batcher),
    Child(batcher_process::Client),
}

impl BatcherRole {
    fn job(&self, id: Hash32) -> Option<&BatchJob> {
        match self {
            Self::Local(batcher) => batcher.job(id),
            Self::Child(batcher) => batcher.job(id),
        }
    }

    fn is_available(&self) -> bool {
        match self {
            Self::Local(batcher) => batcher.is_available(),
            Self::Child(batcher) => batcher.is_running(),
        }
    }

    fn set_available(&mut self, available: bool) -> Result<Value, ReadError> {
        match self {
            Self::Local(batcher) => {
                batcher.set_available(available);
                Ok(json!({"event":"local_gate","running":available}))
            }
            Self::Child(batcher) if available => batcher.start(),
            Self::Child(batcher) => batcher.stop(),
        }
    }

    fn retire_stale(
        &mut self,
        cmd: u64,
        job: Hash32,
        cursor: &CurrentCursor,
    ) -> Result<BatchJob, ReadError> {
        match self {
            Self::Local(batcher) => batcher.retire_stale(cmd, job, cursor),
            Self::Child(batcher) => batcher.retire_stale(cmd, job, cursor),
        }
    }

    fn build(
        &mut self,
        cmd: u64,
        cursor: &CurrentCursor,
        range: &super::delivery_source::CommittedRange,
        query: &SourceQuery<'_>,
    ) -> Result<BatchJob, ReadError> {
        match self {
            Self::Local(batcher) => batcher.build(
                cmd,
                cursor,
                cursor.cursor(),
                query.gpos,
                query.first,
                query.last,
                range,
            ),
            Self::Child(batcher) => {
                batcher.build(cmd, cursor, range, query.gpos, query.first, query.last)
            }
        }
    }

    fn record_da(
        &mut self,
        cmd: u64,
        job: Hash32,
        d: Hash32,
        certificate: &[u8],
    ) -> Result<BatchJob, ReadError> {
        match self {
            Self::Local(batcher) => batcher.record_da(cmd, job, d, certificate),
            Self::Child(batcher) => batcher.record_da(cmd, job, d, certificate),
        }
    }

    fn record_certified(
        &mut self,
        cmd: u64,
        job: Hash32,
        batch: &BatchWire,
    ) -> Result<BatchJob, ReadError> {
        match self {
            Self::Local(batcher) => batcher.record_certified(cmd, job, batch),
            Self::Child(batcher) => batcher.record_certified(cmd, job, batch),
        }
    }

    fn prepare_transaction(
        &mut self,
        cmd: u64,
        id: Hash32,
        terms: LegacyTerms,
    ) -> Result<PreparedTransaction, ReadError> {
        match self {
            Self::Local(batcher) => batcher.prepare_transaction(cmd, id, terms),
            Self::Child(batcher) => batcher.prepare_transaction(cmd, id, terms),
        }
    }

    fn pending_transaction(&self, id: Hash32) -> Result<&PreparedTransaction, ReadError> {
        match self {
            Self::Local(batcher) => batcher.pending_transaction(id),
            Self::Child(batcher) => {
                let tx = batcher
                    .job(id)
                    .and_then(BatchJob::transaction)
                    .ok_or_else(|| invalid("Batcher outbox missing prepared transaction"))?;
                if commitment(tx.raw()) != tx.hash() {
                    return Err(invalid("Batcher outbox raw transaction digest differs"));
                }
                Ok(tx)
            }
        }
    }

    fn reconcile(
        &mut self,
        cmd: u64,
        id: Hash32,
        prefix: &[FinalizedBlock],
    ) -> Result<JobTerminal, ReadError> {
        match self {
            Self::Local(batcher) => batcher.reconcile(cmd, id, prefix),
            Self::Child(batcher) => batcher.reconcile(cmd, id, prefix),
        }
    }
}

pub(crate) struct Delivery {
    batcher: BatcherRole,
    certifier: Certifier,
    da: DaStore,
    da_writable: bool,
    config: ServiceConfig,
    batcher_reader: String,
    certifier_reader: String,
    run: PathBuf,
    plan: Option<Plan>,
    batcher_incarnation: u64,
    batcher_open_receipt: Option<Value>,
}

pub(crate) struct RecoveryServiceProbe {
    pub canonical: Value,
    pub batcher_diagnostics: BatcherProbeDiagnostics,
}

pub(crate) struct BatcherProbeDiagnostics {
    pub child_pid: u32,
    pub open_receipt: Value,
}

impl Delivery {
    pub(crate) fn open(
        run: &Path,
        config: ServiceConfig,
        batcher_reader: &str,
        certifier_reader: &str,
        submitter: SigningKey,
        certifier_key: SigningKey,
        da_key: SigningKey,
    ) -> Result<Self, ReadError> {
        if batcher_reader == certifier_reader || config.source_fixture != SOURCE_ID {
            return Err(invalid(
                "delivery requires independent reader names and the committed GFR source",
            ));
        }
        let root = run.join("delivery");
        let batcher = Batcher::open(
            &root.join("batcher"),
            config.clone(),
            batcher_reader,
            submitter,
        )?;
        let certifier = Certifier::open(
            &root.join("certifier"),
            config.clone(),
            certifier_reader,
            certifier_key,
        )?;
        let da = DaStore::open(&root.join("da"), config.clone(), da_key)?;
        let plan = read_json(&root.join("active.json"))?.flatten();
        Ok(Self {
            batcher: BatcherRole::Local(batcher),
            certifier,
            da,
            da_writable: true,
            config,
            run: run.into(),
            plan,
            batcher_reader: batcher_reader.into(),
            certifier_reader: certifier_reader.into(),
            batcher_incarnation: 0,
            batcher_open_receipt: None,
        })
    }

    pub(crate) fn set_batcher_available(&mut self, available: bool) {
        if let BatcherRole::Local(batcher) = &mut self.batcher {
            batcher.set_available(available);
        }
    }

    pub(crate) fn set_batcher_running(&mut self, running: bool) -> Result<Value, ReadError> {
        let receipt = self.batcher.set_available(running)?;
        if receipt["event"] == "opened" {
            self.batcher_incarnation = self.batcher_incarnation.checked_add(1)
                .ok_or_else(|| invalid("Batcher incarnation overflow"))?;
            self.batcher_open_receipt = Some(receipt.clone());
        } else if !running {
            self.batcher_open_receipt = None;
        }
        Ok(receipt)
    }

    pub(crate) fn enable_batcher_process(
        &mut self,
        program: PathBuf,
        submitter_key: [u8; 32],
    ) -> Result<Value, ReadError> {
        if !matches!(self.batcher, BatcherRole::Local(_)) {
            return Err(invalid("Batcher process mode already selected"));
        }
        let client = batcher_process::Client::new(
            program,
            &self.run.join("delivery/batcher"),
            &self.batcher_reader,
            self.config.clone(),
            submitter_key,
        )?;
        self.batcher = BatcherRole::Child(client);
        self.set_batcher_running(true)
    }

    pub(crate) fn set_certifier_available(&mut self, available: bool) {
        self.certifier.set_available(available);
    }

    pub(crate) fn set_da_available(&mut self, available: bool) {
        self.da.set_available(available);
    }

    pub(crate) fn set_da_writable(&mut self, writable: bool) {
        self.da_writable = writable;
    }

    pub(crate) fn retrieve_da(
        &mut self,
        event_seq: u64,
        hash: Hash32,
    ) -> Result<VerifiedDaObject, ReadError> {
        self.da.retrieve(command_id(event_seq, 8)?, hash)
    }

    /// Exercise the real Batcher, Certifier and DA endpoints on prior verified
    /// work, then snapshot the scheduler's durable plan and Batcher journal.
    /// Neither this probe nor the snapshot authorizes a new transaction.
    pub(crate) fn probe_recovery_services(
        &mut self,
        event_seq: u64,
        batch_cursor: &CurrentCursor,
        cert_cursor: &CurrentCursor,
        batch_prefix: &[FinalizedBlock],
        accepted: &AcceptedRecord,
        cert_accepted: &AcceptedRecord,
    ) -> Result<RecoveryServiceProbe, ReadError> {
        self.check_reader(batch_cursor, &self.batcher_reader)?;
        self.check_reader(cert_cursor, &self.certifier_reader)?;
        let hash = &accepted.evidence().transaction["hash"];
        if accepted.position() > batch_cursor.written_at()
            || accepted.evidence().reader != self.batcher_reader
            || cert_accepted.position() != accepted.position()
            || cert_accepted.submission() != accepted.submission()
            || cert_accepted.evidence().transaction["hash"] != *hash
        {
            return Err(invalid("recovery probe uses mismatched named acceptance"));
        }
        let job_id = accepted.request_id();
        let job = self.batcher.job(job_id)
            .ok_or_else(|| pending("accepted job missing from Batcher journal"))?;
        let tx = job.transaction()
            .filter(|tx| hex(tx.hash().as_bytes()) == *hash)
            .ok_or_else(|| invalid("accepted job differs from Batcher raw transaction"))?;
        let nonce = tx.nonce();
        if !matches!(job.terminal(), Some(JobTerminal::Accepted { .. })) {
            return Err(pending("capability sample still awaits reconciliation"));
        }
        let batch_command = command_id(event_seq, 1)?;
        let terminal = self.batcher.reconcile(batch_command, job_id, batch_prefix)?;
        let JobTerminal::Accepted { evidence } = &terminal else {
            return Err(invalid("Batcher capability replay lost accepted terminal state"));
        };
        let original = json!(accepted);
        if evidence["position"] != original["position"]
            || evidence["request_id"] != original["request_id"]
            || evidence["identity"] != original["identity"]
        {
            return Err(invalid("Batcher capability replay returned different acceptance"));
        }

        if !self.da_writable {
            return Err(pending("DA writes paused"));
        }
        let retained_read_command = command_id(event_seq, 2)?;
        let write_command = command_id(event_seq, 3)?;
        let read_command = command_id(event_seq, 5)?;
        let retained = self.da.retrieve(retained_read_command, accepted.commitment())?;
        if retained.receipt() != accepted.load_payload(Some(retained.payload()))?.da_object().receipt()
        {
            return Err(invalid("DA read differs from verified retained acceptance"));
        }
        let mut probe_bytes = b"PoC/RESUME/DA-fresh-probe/v1\0".to_vec();
        probe_bytes.extend(serde_json::to_vec(&json!({
            "event_id": event_seq,
            "batcher_cursor": batch_cursor,
            "certifier_cursor": cert_cursor,
            "accepted_position": accepted.position(),
            "accepted_commitment": accepted.commitment(),
        })).map_err(infrastructure)?);
        let expected = commitment(&probe_bytes);
        if expected == retained.commitment() {
            return Err(invalid("fresh DA probe has the retained commitment"));
        }
        let (written, receipt) = self.da.disperse(write_command, &probe_bytes)?;
        let readback = self.da.retrieve(read_command, written)?;
        if written != expected || readback.commitment() != written
            || readback.payload() != probe_bytes || readback.receipt() != &receipt
        {
            return Err(invalid("DA capability readback differs from the durable probe"));
        }
        let certificate = self.certifier.confirm_recovery_capability(
            command_id(event_seq, 4)?, cert_cursor, cert_accepted, &retained,
        )?;
        let role = self.run.join("delivery");
        let persisted = read_json::<Option<Plan>>(&role.join("active.json"))?
            .ok_or_else(|| pending("no durable FIFO plan record"))?;
        if json!(persisted) != json!(self.plan) {
            return Err(invalid("scheduler plan differs from durable FIFO record"));
        }
        let journal = fs::read(role.join("batcher/state.json")).map_err(infrastructure)?;
        let disk: Value = serde_json::from_slice(&journal).map_err(infrastructure)?;
        let jobs: BTreeMap<String, BatchJob> = serde_json::from_value(disk["jobs"].clone())
            .map_err(infrastructure)?;
        let mut rows = Vec::with_capacity(jobs.len());
        let mut all_accounted = true;
        for (label, job) in &jobs {
            if hex(job.id().as_bytes()) != *label {
                return Err(invalid("durable Batcher job key differs from its job"));
            }
            let known = self.batcher.job(job.id())
                .is_some_and(|known| json!(known) == json!(job));
            let actual = verify_payload(job.commitment(), job.payload()).ok();
            let first = actual.as_ref().and_then(|frame| frame.records.first()).map(|row| row.block_number);
            let last = actual.as_ref().and_then(|frame| frame.records.last()).map(|row| row.block_number);
            let gpos = serde_json::from_value::<Vec<u8>>(json!(job)["gpos"].clone()).ok()
                .filter(|position| poc_viewer_gfr::decode_position(position).is_ok());
            let active = persisted.as_ref().is_some_and(|plan| plan.job == Some(job.id()));
            let active_matches = persisted.as_ref().is_some_and(|plan|
                active && first == Some(plan.first) && last == Some(plan.last) && gpos.as_ref() == Some(&plan.gpos));
            all_accounted &= known && (job.terminal().is_some() || active_matches);
            rows.push(json!({"id":job.id(),"phase":job.phase(),"terminal":job.terminal(),
                "tx_hash":job.transaction().map(|tx|tx.hash()), "nonce":job.transaction().map(|tx|tx.nonce()),
                "first_height":first, "last_height":last, "gpos":gpos,
                "commitment":actual.as_ref().map(|_|job.commitment()),
                "journal_mirror_matches":known, "active_plan":active}));
        }
        let child_pid = match &self.batcher {
            BatcherRole::Local(_) => None,
            BatcherRole::Child(child) => child.running_pid(),
        }.filter(|pid| *pid != 0 && *pid != std::process::id())
            .ok_or_else(|| pending("batcher_child_pid_receipt_missing"))?;
        let open_receipt = self.batcher_open_receipt.as_ref()
            .filter(|receipt| receipt["pid"] == child_pid && receipt["identity"] == self.batcher_reader)
            .ok_or_else(|| pending("batcher_child_pid_receipt_missing"))?;
        let journal_sha256 = poc_types::hex(&Sha256::digest(&journal));
        let original_hash = hash.clone();
        let canonical = json!({
            "batcher":{"kind":"batcher_reconciled_probe","command_id":batch_command,
                "reader":self.batcher_reader,"cursor":batch_cursor,
                "position":accepted.position(),"request_id":job_id,"tx_hash":original_hash,
                "nonce":nonce,"terminal":terminal,"journal_sha256":journal_sha256,
                "service_identity":{"reader":self.batcher_reader,"inbox":self.config.inbox,
                    "submitter":self.config.submitter,"source_fixture":self.config.source_fixture},
                "incarnation":self.batcher_incarnation},
            "certifier":certificate,
            "da":{"kind":"da_verified_fresh_write","read_command":read_command,
                "write_command":write_command,"position":accepted.position(),"commitment":written,
                "probe_bytes":probe_bytes,"receipt":hex(&receipt),
                "payload_sha256":poc_types::hex(&Sha256::digest(&probe_bytes)),
                "retained_read_command":retained_read_command,"retained_commitment":retained.commitment()},
            "pending":{"plan":persisted,"all_accounted":all_accounted,"jobs":rows,
                "journal_sha256":journal_sha256}
        });
        Ok(RecoveryServiceProbe {
            canonical,
            batcher_diagnostics: BatcherProbeDiagnostics {child_pid,open_receipt:open_receipt.clone()},
        })
    }

    /// Terms held by the durable active FIFO selection, including while it waits.
    pub(crate) fn reserved_terms(&self) -> Option<LegacyTerms> {
        self.plan.as_ref().map(|plan| plan.terms)
    }

    /// Called on a scheduled delivery attempt. The result is a prepared outbox effect for
    /// the host's Grant/Ack. Only the host can add release_seq and release it to the L1 queue.
    pub(crate) fn prepare(
        &mut self,
        event_seq: u64,
        tick_us: u64,
        batch_cursor: &CurrentCursor,
        cert_cursor: Option<&CurrentCursor>,
        batch_source: &CommittedGSource,
        cert_source: &CommittedGSource,
        terms: LegacyTerms,
    ) -> Result<Option<PreparedBatch>, ReadError> {
        match self.prepare_until(
            event_seq,
            tick_us,
            batch_cursor,
            cert_cursor,
            batch_source,
            cert_source,
            terms,
            None,
            MAX_BATCH_RECORDS,
        )? {
            BatchPreparation::Progress(batch) => Ok(batch),
            BatchPreparation::Boundary(_) => unreachable!("ordinary preparation has no boundary"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_until(
        &mut self,
        event_seq: u64,
        tick_us: u64,
        batch_cursor: &CurrentCursor,
        cert_cursor: Option<&CurrentCursor>,
        batch_source: &CommittedGSource,
        cert_source: &CommittedGSource,
        terms: LegacyTerms,
        target: Option<BatcherBoundaryTarget>,
        max_records: usize,
    ) -> Result<BatchPreparation, ReadError> {
        use BatcherBoundaryPhase::*;
        self.check_reader(batch_cursor, &self.batcher_reader)?;
        if !self.batcher.is_available() {
            return Err(pending("Batcher unavailable"));
        }
        if self.plan.is_none() {
            let Some((gpos, first, last)) =
                batch_source.next_range(batch_cursor.cursor().height, max_records)?
            else {
                return Ok(BatchPreparation::Progress(None));
            };
            self.save_plan(Some(Plan {
                prev: json!(batch_cursor.cursor()),
                written_at: batch_cursor.written_at(),
                gpos: gpos.to_vec(),
                first,
                last,
                terms,
                job: None,
            }))?;
        }
        let mut plan = self.plan.clone().expect("selected FIFO range");
        let selected = target
            .filter(|point| point.first_height == plan.first)
            .map(|point| point.phase);
        if let Some(job) = plan.job {
            let job = self
                .batcher
                .job(job)
                .ok_or_else(|| invalid("selected job missing from Batcher journal"))?;
            if job.terminal().is_some() {
                if matches!(job.terminal(), Some(JobTerminal::StalePrev)) {
                    self.save_plan(None)?;
                    return Err(pending(
                        "unissued job retired against a newer finalized cursor",
                    ));
                }
                return Err(pending("terminal batch awaits finalized reconciliation"));
            }
            if job.transaction().is_some() {
                let tx = self.batcher.pending_transaction(job.id())?;
                let stop = selected == Some(SignedUnsent)
                    && batch_cursor.written_at() == plan.written_at
                    && json!(batch_cursor.cursor()) == plan.prev;
                return self.prepared_effect(&plan, job, tx, batch_cursor, stop, None);
            }
        }
        let prev_height = plan.prev["height"]
            .as_u64()
            .ok_or_else(|| invalid("selected prev cursor lacks height"))?;
        if json!(batch_cursor.cursor()) != plan.prev || batch_cursor.written_at() != plan.written_at
        {
            if batch_cursor.cursor().height <= prev_height {
                return Err(invalid(
                    "Batcher cursor regressed or conflicts with selected prev",
                ));
            }
            if let Some(job) = plan.job {
                self.batcher
                    .retire_stale(command_id(event_seq, 0)?, job, batch_cursor)?;
            }
            self.save_plan(None)?;
            return Err(pending(
                "unissued job retired against a newer finalized cursor",
            ));
        }

        if let Some(id) = plan.job
            && self
                .batcher
                .job(id)
                .is_some_and(|job| job.phase() == JobPhase::Certified)
        {
            // A persisted certification remains usable while the issuer is unavailable.
            return self.prepare_signed(event_seq, &plan, batch_cursor, id, selected);
        }

        let query = query_for(&plan, batch_cursor);
        let batch_range = batch_source.read(&query)?;
        if selected == Some(BeforeAssembly) && plan.job.is_none() {
            return self
                .boundary(&plan, json!({"cursor":batch_cursor,"next_command":"build"}))
                .map(BatchPreparation::Boundary);
        }
        let mut job = self.batcher.build(
            command_id(event_seq, 1)?,
            batch_cursor,
            &batch_range,
            &query,
        )?;
        if job
            .execution_audit()
            .iter()
            .map(|row| row.native_hash)
            .ne(batch_range.native_hashes.iter().copied())
            || plan.job.is_some_and(|saved| saved != job.id())
        {
            return Err(invalid(
                "Batcher execution or job identity differs from committed G",
            ));
        }
        if plan.job.is_none() {
            plan.job = Some(job.id());
            self.save_plan(Some(plan.clone()))?;
        }
        let base = job_path(job.id());
        record_first(
            &self.run,
            &format!("{base}/batcher-cursor.json"),
            &json!({"tick_us":tick_us,"cursor":batch_cursor}),
        )?;
        let mut da_write = None;
        if job.phase() == JobPhase::Built {
            if !self.da_writable {
                return Err(pending("DA writes are stopped"));
            }
            let write = command_id(event_seq, 2)?;
            if selected == Some(DaBytesWithoutReceipt)
                && let Some(digest) = self.da.persist_before_receipt(write, job.payload())?
            {
                let read = command_id(event_seq, 4)?;
                match self.da.retrieve(read, digest) {
                    Err(ReadError::Wait(reason)) if reason == "DA bytes or receipt missing" => {
                        return self.boundary(&plan, json!({"cursor":batch_cursor,"da":{"write_command":write,
                            "read_command":read,"commitment":digest,"payload_sha256":poc_types::hex(&Sha256::digest(job.payload())),
                            "wait":reason}})).map(BatchPreparation::Boundary);
                    }
                    Err(error) => return Err(error),
                    Ok(_) => {
                        return Err(invalid("partial DA operation returned a verified object"));
                    }
                }
            }
            let (d, receipt) = self.da.disperse(write, job.payload())?;
            da_write = Some(write);
            job = self
                .batcher
                .record_da(command_id(event_seq, 3)?, job.id(), d, &receipt)?;
        }
        let d = job.commitment();
        if selected == Some(DaDurable) && job.phase() == JobPhase::DaReady {
            let read = command_id(event_seq, 4)?;
            let object = self.da.retrieve(read, d)?;
            if object.payload() != job.payload()
                || object.receipt().as_slice() != job.certification_request()?.da_certificate
            {
                return Err(invalid("durable batch DA differs from verified readback"));
            }
            return self
                .boundary(
                    &plan,
                    json!({"cursor":batch_cursor,"da":{"write_command":da_write,
                "read_command":read,"commitment":d,"receipt":hex(object.receipt()),
                "payload_sha256":poc_types::hex(&Sha256::digest(object.payload()))}}),
                )
                .map(BatchPreparation::Boundary);
        }

        let cert_cursor =
            cert_cursor.ok_or_else(|| pending("Certifier finalized cursor unavailable"))?;
        self.check_reader(cert_cursor, &self.certifier_reader)?;
        if json!(cert_cursor.cursor()) != plan.prev || cert_cursor.written_at() != plan.written_at {
            if cert_cursor.cursor().height > prev_height {
                return Err(pending(
                    "Batcher has not received Certifier's newer finalized cursor",
                ));
            }
            if cert_cursor.as_of() >= plan.written_at.block {
                return Err(invalid("Certifier disagrees on covered finalized cursor"));
            }
            return Err(pending("Certifier reader has not received finalized prev"));
        }
        if batch_cursor.latest_resume() != cert_cursor.latest_resume() {
            return Err(invalid(
                "independent readers disagree on finalized RESUME history",
            ));
        }
        let cert_range = cert_source.read(&query_for(&plan, cert_cursor))?;
        // Each source checks the required RESUME against its own control coverage.
        // Agree on the committed batch inputs even when the verified prefixes differ.
        let batch = &batch_range.snapshot;
        let cert = &cert_range.snapshot;
        if batch.source_fixture != cert.source_fixture
            || batch.gpos != cert.gpos
            || batch.position != cert.position
            || batch.config != cert.config
            || batch.dep != cert.dep
            || batch.parent != cert.parent
            || batch.native_parent != cert.native_parent
            || batch.blocks != cert.blocks
            || batch_range.native_hashes != cert_range.native_hashes
        {
            return Err(invalid(
                "independent GFR readers disagree on the selected source range",
            ));
        }
        let data = self.da.retrieve(command_id(event_seq, 4)?, d)?;
        let certified = self.certifier.certify(
            command_id(event_seq, 5)?,
            &job.certification_request()?,
            cert_cursor,
            Some(&data),
            &cert_range,
        )?;
        record_first(
            &self.run,
            &format!("{base}/certifier-cursor.json"),
            &json!({"tick_us":tick_us,"cursor":cert_cursor}),
        )?;
        self.batcher
            .record_certified(command_id(event_seq, 6)?, job.id(), &certified)?;
        self.prepare_signed(event_seq, &plan, batch_cursor, job.id(), selected)
    }

    fn prepare_signed(
        &mut self,
        event_seq: u64,
        plan: &Plan,
        cursor: &CurrentCursor,
        id: Hash32,
        selected: Option<BatcherBoundaryPhase>,
    ) -> Result<BatchPreparation, ReadError> {
        let command = command_id(event_seq, 7)?;
        let tx = self.batcher.prepare_transaction(command, id, plan.terms)?;
        let job = self.batcher.job(id).expect("durable prepared job");
        self.prepared_effect(
            plan,
            job,
            &tx,
            cursor,
            selected == Some(BatcherBoundaryPhase::SignedUnsent),
            Some(command),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn prepared_effect(
        &self,
        plan: &Plan,
        job: &BatchJob,
        tx: &PreparedTransaction,
        cursor: &CurrentCursor,
        stop: bool,
        command: Option<u64>,
    ) -> Result<BatchPreparation, ReadError> {
        let batch = self.effect(plan, job, tx)?;
        if stop {
            return self
                .boundary(
                    plan,
                    json!({"cursor":cursor,"sign_command":command,
                "raw_tx_ref":batch.raw_tx_ref,"job_ref":batch.job_ref}),
                )
                .map(BatchPreparation::Boundary);
        }
        Ok(BatchPreparation::Progress(Some(batch)))
    }

    fn check_reader(&self, cursor: &CurrentCursor, reader: &str) -> Result<(), ReadError> {
        if cursor.reader() != reader || cursor.domain() != self.config.inbox {
            return Err(invalid("cursor is not from the configured role and Inbox"));
        }
        Ok(())
    }

    fn save_plan(&mut self, plan: Option<Plan>) -> Result<(), ReadError> {
        write_atomic(
            &self.run.join("delivery/active.json"),
            &serde_json::to_vec(&plan).map_err(infrastructure)?,
        )?;
        self.plan = plan;
        Ok(())
    }

    fn effect(
        &self,
        plan: &Plan,
        job: &BatchJob,
        tx: &PreparedTransaction,
    ) -> Result<PreparedBatch, ReadError> {
        let base = job_path(job.id());
        let raw_tx_ref = immutable_bytes(&self.run, &format!("{base}/raw.bin"), tx.raw())?;
        let job_ref = immutable_json(
            &self.run,
            &format!("{base}/job.json"),
            &json!({
                "job":job,"first":plan.first,"last":plan.last,"gpos":gpos_hex(&plan.gpos),
                "prev_written_at":plan.written_at,"commitment":job.commitment(),
            }),
        )?;
        Ok(PreparedBatch {
            job_id: job.id(),
            raw_tx_ref,
            tx_hash: tx.hash(),
            nonce: tx.nonce(),
            job_ref,
            prev_written_at: plan.written_at,
        })
    }

    fn boundary(&self, plan: &Plan, material: Value) -> Result<BatcherBoundaryEvidence, ReadError> {
        let BatcherRole::Child(child) = &self.batcher else {
            return Err(invalid("X02 boundary requires the real Batcher child"));
        };
        let pid = child
            .running_pid()
            .ok_or_else(|| pending("Batcher process is stopped"))?;
        let root = self.run.join("delivery");
        let persisted = read_json::<Option<Plan>>(&root.join("active.json"))?
            .ok_or_else(|| invalid("X02 boundary lacks the durable active plan"))?;
        if json!(persisted.as_ref()) != json!(plan) {
            return Err(invalid("X02 active plan differs from disk"));
        }
        let journal = fs::read(root.join("batcher/state.json")).map_err(infrastructure)?;
        let disk: Value = serde_json::from_slice(&journal).map_err(infrastructure)?;
        let jobs = disk["jobs"]
            .as_object()
            .ok_or_else(|| invalid("invalid Batcher journal jobs"))?;
        let job = if let Some(id) = plan.job {
            let job = child
                .job(id)
                .ok_or_else(|| invalid("X02 job missing from Batcher child"))?;
            if jobs.get(&hex(id.as_bytes())) != Some(&json!(job)) || job.terminal().is_some() {
                return Err(invalid("X02 job already terminal or differs from disk"));
            }
            Some(job)
        } else {
            if jobs.values().any(|job| {
                job["terminal"].is_null()
                    && job["prev"] == plan.prev
                    && job["gpos"] == json!(plan.gpos)
            }) {
                return Err(invalid("selected batch already exists in Batcher journal"));
            }
            None
        };
        let tx = job.and_then(BatchJob::transaction);
        if tx.is_some_and(|tx| tx.nonce() != plan.terms.nonce) {
            return Err(invalid("X02 transaction differs from reserved nonce"));
        }
        Ok(BatcherBoundaryEvidence {
            pid,
            journal_sha256: poc_types::hex(&Sha256::digest(&journal)),
            journal_hash: commitment(&journal),
            job_id: plan.job,
            tx_hash: tx.map(PreparedTransaction::hash),
            nonce: plan.terms.nonce,
            material: json!({"plan":plan,"phase":job.map(BatchJob::phase),
                "commitment":job.map(BatchJob::commitment),"observed":material}),
            journal_bytes: journal,
        })
    }

    /// The Hub offers its sole driver's original completed step before delivering
    /// the finalized block to the Batcher service.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn driver_boundary(
        &self,
        target: BatcherBoundaryTarget,
        command: &Command,
        reply: &Reply,
        observed_us: u64,
        prefix: &[FinalizedBlock],
        rpc: &[Value],
        [command_ref, rpc_ref]: [&FileRef; 2],
    ) -> Result<Option<BatcherBoundaryEvidence>, ReadError> {
        let Some((plan, job, tx)) = self.active_outbox()? else {
            return Ok(None);
        };
        if job.terminal().is_some() {
            return Ok(None);
        }
        if command.id != reply.id || command.id == 0 || reply.reference_us > observed_us {
            return Err(invalid("X02 L1 driver command and reply disagree"));
        }
        let L1Outcome::Ready { result } = &reply.outcome else {
            return Ok(None);
        };
        let tx_hex = hex(tx.hash().as_bytes());
        let original = match &command.action {
            Action::Submit { raw }
                if target.matches(plan, BatcherBoundaryPhase::BroadcastBeforeReceipt)
                    && raw == &hex(tx.raw())
                    && result["submitted_tx_hash"] == tx_hex =>
            {
                if !rpc_result(rpc, "eth_sendRawTransaction", &json!([raw]), &json!(tx_hex))
                    || prefix.iter().any(|block| {
                        block
                            .raw_receipts()
                            .iter()
                            .any(|row| row["transactionHash"] == tx_hex)
                    })
                {
                    return Ok(None);
                }
                json!({"observed_us":observed_us,"original_tx_hash":tx_hex})
            }
            Action::Mine { slot }
                if target.matches(plan, BatcherBoundaryPhase::IncludedBeforeReconcile)
                    && result["included_block"]["number"] == *slot
                    && reply.included_height == *slot =>
            {
                let Some(receipt) = Self::inclusion_material(
                    plan,
                    job,
                    tx,
                    reply,
                    reply.reference_us,
                    observed_us,
                )?
                else {
                    return Ok(None);
                };
                if !rpc_result(
                    rpc,
                    "eth_getTransactionReceipt",
                    &json!([tx_hex]),
                    &receipt["receipt"],
                ) {
                    return Ok(None);
                }
                receipt
            }
            _ => return Ok(None),
        };
        let prepared = self.effect(plan, job, tx)?;
        self.boundary(
            plan,
            json!({"command":command,"reply":reply,"command_ref":command_ref,"rpc_ref":rpc_ref,"l1":original,
            "raw_tx_ref":prepared.raw_tx_ref,"job_ref":prepared.job_ref}),
        )
        .map(Some)
    }

    /// Ordinary inclusion is diagnostic. Its original slot tick comes from the sole L1 driver.
    pub(crate) fn observe_inclusion(
        &self,
        mine: &Reply,
        inclusion_us: u64,
        observed_us: u64,
        next_event_id: &mut u64,
    ) -> Result<Option<DeliveryEvent>, ReadError> {
        let Some((plan, job, tx)) = self.active_outbox()? else {
            return Ok(None);
        };
        let Some(material) =
            Self::inclusion_material(plan, job, tx, mine, inclusion_us, observed_us)?
        else {
            return Ok(None);
        };
        self.stage_for_outbox(
            plan,
            job,
            DeliveryStage::Included,
            inclusion_us,
            &material,
            next_event_id,
        )
        .map(Some)
    }

    fn inclusion_material(
        plan: &Plan,
        job: &BatchJob,
        tx: &PreparedTransaction,
        mine: &Reply,
        inclusion_us: u64,
        observed_us: u64,
    ) -> Result<Option<Value>, ReadError> {
        let L1Outcome::Ready { result } = &mine.outcome else {
            return Ok(None);
        };
        let block = &result["included_block"];
        if block.is_null() {
            return Ok(None);
        }
        let hash = hex(tx.hash().as_bytes());
        let events = block["events"]
            .as_array()
            .ok_or_else(|| invalid("mine reply lacks verified events"))?;
        let Some(advanced) = events.iter().find(|event| {
            event["event"] == "cursor_advanced"
                && event["position"]["tx_hash"] == hash
                && event["batch"]["request_id"] == hex(job.id().as_bytes())
        }) else {
            return Ok(None);
        };
        let receipt = block["receipts"]
            .as_array()
            .and_then(|receipts| {
                receipts.iter().find(|receipt| {
                    receipt["transactionHash"] == hash && receipt["status"] == "0x1"
                })
            })
            .ok_or_else(|| invalid("included acceptance lacks successful receipt"))?;
        if observed_us < inclusion_us
            || advanced["batch"]["first_height"] != plan.first
            || advanced["batch"]["last_height"] != plan.last
            || advanced["batch"]["commitment"] != hex(job.commitment().as_bytes())
        {
            return Err(invalid(
                "included evidence conflicts with the prepared batch",
            ));
        }
        let normalized_tx = &block["header_and_transactions"]["transactions"]
            [advanced["position"]["tx"]
                .as_u64()
                .ok_or_else(|| invalid("included acceptance lacks transaction index"))?
                as usize];
        if normalized_tx["hash"] != hash {
            return Err(invalid(
                "included acceptance transaction index differs from receipt",
            ));
        }
        Ok(Some(json!({
            "l1_height":block["number"],"block_hash":block["hash"],"timestamp":block["timestamp"],
            "tx_hash":hash,"position":advanced["position"],"transaction":normalized_tx,"receipt":receipt,
            "inclusion_us":inclusion_us,"observed_us":observed_us,"batch":advanced["batch"],
        })))
    }

    /// Use the sole driver's successful Finalize reply with the previously recorded inclusion.
    /// Reader visibility is emitted from independent named block reads.
    pub(crate) fn observe_finality(
        &self,
        finalize: &Reply,
        next_event_id: &mut u64,
    ) -> Result<Option<DeliveryEvent>, ReadError> {
        let Some((plan, job, _)) = self.active_outbox()? else {
            return Ok(None);
        };
        let L1Outcome::Ready { result } = &finalize.outcome else {
            return Ok(None);
        };
        let Some(through) = result["finalized_through"].as_u64() else {
            return Ok(None);
        };
        let path = event_path(&format!("included-{}", gpos_hex(job.id().as_bytes())));
        let Some(included) = read_json::<DeliveryEvent>(&self.run.join(path))? else {
            return Ok(None);
        };
        let raw = read_reference(&self.run, &included.raw_ref)?;
        let height = raw["l1_height"]
            .as_u64()
            .ok_or_else(|| invalid("inclusion height missing"))?;
        let inclusion_us = raw["inclusion_us"]
            .as_u64()
            .ok_or_else(|| invalid("inclusion tick missing"))?;
        if through < height {
            return Ok(None);
        }
        if finalize.finalized_height < through || finalize.reference_us < inclusion_us {
            return Err(invalid("inconsistent finality reply"));
        }
        self.stage_for_outbox(plan, job, DeliveryStage::Finalized, finalize.reference_us, &json!({
            "inclusion":included.raw_ref,"position":raw["position"],"block_hash":raw["block_hash"],
            "timestamp":raw["timestamp"],"tx_hash":raw["tx_hash"],"finalize_reply":finalize,
        }), next_event_id).map(Some)
    }

    fn stage_for_outbox(
        &self,
        plan: &Plan,
        job: &BatchJob,
        stage: DeliveryStage,
        tick: u64,
        body: &Value,
        next_event_id: &mut u64,
    ) -> Result<DeliveryEvent, ReadError> {
        let key = format!("{}-{}", stage_name(stage), gpos_hex(job.id().as_bytes()));
        record_stage(
            &self.run,
            &key,
            stage,
            tick,
            None,
            (plan.first, plan.last),
            body,
            next_event_id,
        )
    }

    fn active_outbox(&self) -> Result<Option<(&Plan, &BatchJob, &PreparedTransaction)>, ReadError> {
        let Some(plan) = &self.plan else {
            return Ok(None);
        };
        let Some(id) = plan.job else { return Ok(None) };
        let job = self
            .batcher
            .job(id)
            .ok_or_else(|| invalid("active batch absent from durable journal"))?;
        Ok(job.transaction().map(|tx| (plan, job, tx)))
    }

    /// Only the configured Batcher's complete sealed prefix can reconcile an issued job.
    pub(crate) fn reconcile(
        &mut self,
        event_seq: u64,
        prefix: &[FinalizedBlock],
    ) -> Result<Option<JobTerminal>, ReadError> {
        let Some((_, job, tx)) = self.active_outbox()? else {
            return Ok(None);
        };
        let id = job.id();
        let tx_hash = hex(tx.hash().as_bytes());
        let mut found = false;
        for block in prefix {
            for accepted in block
                .accepted()
                .iter()
                .filter(|record| record.request_id() == id)
            {
                if accepted.evidence().transaction["hash"] != tx_hash {
                    return Err(invalid("acceptance is from a different raw transaction"));
                }
            }
            found |= block
                .raw_receipts()
                .iter()
                .any(|receipt| receipt["transactionHash"] == tx_hash);
        }
        if !found {
            return Err(pending(
                "SubmittedUnknown: original receipt unavailable in the finalized reader prefix",
            ));
        }
        let terminal = self
            .batcher
            .reconcile(command_id(event_seq, 0)?, id, prefix)?;
        immutable_json(
            &self.run,
            &format!("{}/terminal.json", job_path(id)),
            &json!(terminal),
        )?;
        self.save_plan(None)?;
        Ok(Some(terminal))
    }
}

fn rpc_result(rpc: &[Value], method: &str, params: &Value, result: &Value) -> bool {
    rpc.iter().any(|exchange| {
        let (request, response) = (&exchange["request"], &exchange["response"]);
        request["method"] == method
            && request["params"] == *params
            && request["id"].is_u64()
            && request["id"] == response["id"]
            && response["result"] == *result
            && exchange["result"]["Ok"] == *result
    })
}

fn query_for<'a>(plan: &'a Plan, cursor: &CurrentCursor) -> SourceQuery<'a> {
    SourceQuery {
        gpos: &plan.gpos,
        first: plan.first,
        last: plan.last,
        cursor_written_at: cursor.written_at(),
        required_resume: cursor.latest_resume(),
    }
}

fn command_id(seq: u64, stage: u64) -> Result<u64, ReadError> {
    seq.checked_mul(16)
        .and_then(|id| id.checked_add(stage))
        .ok_or_else(|| invalid("delivery command id overflow"))
}

fn job_path(job: Hash32) -> String {
    format!("delivery/jobs/{}", gpos_hex(job.as_bytes()))
}

/// A separate actor. Its only progression inputs are named finalized L1, DA, config and DEP.
pub(crate) struct DeliveryReader {
    run: PathBuf,
    reader: String,
    config: DerivationConfig,
    genesis: ExecutionAnchor,
    dep: ValidatedDepFixture,
    source: GatewaySource,
    records: BTreeMap<L1Position, AcceptedRecord>,
    record_origins: BTreeMap<L1Position, Vec<u64>>,
    restore: Option<Checkpoint>,
    derivation: Option<Derivation>,
}

pub(crate) struct ReaderProgress {
    pub events: Vec<DeliveryEvent>,
    pub wait: Option<Wait>,
}

impl DeliveryReader {
    pub(crate) fn open(
        run: &Path,
        reader: &str,
        public: PublicConfig,
        genesis: ExecutionAnchor,
        dep: ValidatedDepFixture,
        driver: &Config,
        l1_genesis: Hash32,
    ) -> Result<Self, ReadError> {
        if reader.is_empty()
            || !reader
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"-_".contains(&ch))
        {
            return Err(invalid("invalid delivery reader identity"));
        }
        let config = DerivationConfig::new(public, SEQUENCE_WINDOW).map_err(invalid)?;
        let source =
            GatewaySource::new(&config, driver, reader.into(), l1_genesis).map_err(invalid)?;
        let restore = read_json(&run.join(format!("delivery/readers/{reader}/checkpoint.json")))?;
        Ok(Self {
            run: run.into(),
            reader: reader.into(),
            config,
            genesis,
            dep,
            source,
            records: BTreeMap::new(),
            record_origins: BTreeMap::new(),
            restore,
            derivation: None,
        })
    }

    /// On reopen the host replays verified inputs for this reader before advancing.
    pub(crate) fn receive_block(
        &mut self,
        block: &FinalizedBlock,
        visible_us: u64,
        next_event_id: &mut u64,
    ) -> Result<Vec<DeliveryEvent>, ReadError> {
        self.source.receive_block(block).map_err(invalid)?;
        let mut stages = Vec::new();
        for accepted in block.accepted() {
            let position = accepted.position();
            let event = self.accepted_stage(DeliveryStage::ReaderVisible, visible_us, accepted, &json!({
                "acceptance":accepted,"position":position,"block_hash":accepted.evidence().header["hash"],
                "timestamp":accepted.inclusion_timestamp_seconds(),"tx_hash":accepted.evidence().transaction["hash"],
                "rpc_log_index":accepted.rpc_log_index(),"visible_us":visible_us,
            }), next_event_id)?;
            if self.records.insert(position, accepted.clone()).is_none() {
                stages.push(event);
            }
        }
        Ok(stages)
    }

    pub(crate) fn offer_da(
        &mut self,
        position: L1Position,
        bytes: &[u8],
        tick_us: u64,
        next_event_id: &mut u64,
    ) -> Result<DeliveryEvent, ReadError> {
        let accepted = self
            .records
            .get(&position)
            .ok_or_else(|| pending("reader has not received the DA acceptance"))?;
        if commitment(bytes) != accepted.commitment() {
            return Err(invalid(
                "offered DA object has a different commitment; accepted position remains unresolved",
            ));
        }
        let payload = accepted.load_payload(Some(bytes))?;
        let origins = payload
            .frame()
            .records
            .iter()
            .map(|row| row.epoch_num)
            .collect();
        let stage = self.accepted_stage(DeliveryStage::DaRead, tick_us, accepted, &json!({
            "position":position,"commitment":hex(accepted.commitment().as_bytes()),
            "attestation":accepted.submission(),"frame_bytes":hex(bytes),"frame":payload.frame(),
        }), next_event_id)?;
        self.source.receive_payload(payload).map_err(invalid)?;
        self.record_origins.insert(position, origins);
        Ok(stage)
    }

    fn accepted_stage(
        &self,
        stage: DeliveryStage,
        tick: u64,
        accepted: &AcceptedRecord,
        raw: &Value,
        next_event_id: &mut u64,
    ) -> Result<DeliveryEvent, ReadError> {
        let position = accepted.position();
        let key = format!(
            "{}-{}-{}-{}-{}",
            stage_name(stage),
            self.reader,
            position.block,
            position.tx,
            position.log
        );
        let batch = accepted.submission();
        record_stage(
            &self.run,
            &key,
            stage,
            tick,
            Some(&self.reader),
            (batch.first_height, batch.last_height),
            raw,
            next_event_id,
        )
    }

    pub(crate) fn head(&self) -> Option<ExecutionAnchor> {
        self.derivation.as_ref().map(Derivation::head)
    }

    pub(crate) fn step(
        &mut self,
        tick_us: u64,
        next_event_id: &mut u64,
    ) -> Result<ReaderProgress, ReadError> {
        let inputs = self.source.inputs();
        if self.derivation.is_none() {
            let state = match &self.restore {
                Some(checkpoint) => Derivation::restore(
                    checkpoint,
                    self.config.clone(),
                    self.genesis.clone(),
                    self.dep.clone(),
                    &inputs,
                ),
                None => Derivation::init(
                    self.config.clone(),
                    self.genesis.clone(),
                    self.dep.clone(),
                    &inputs,
                ),
            };
            match state {
                Outcome::Ready(state) => {
                    self.derivation = Some(state);
                    self.restore = None;
                }
                Outcome::Wait(wait) => {
                    return Ok(ReaderProgress {
                        events: Vec::new(),
                        wait: Some(wait),
                    });
                }
                Outcome::Reject(error) => return Err(invalid(error)),
            }
        }
        let derivation = self.derivation.as_mut().expect("reader initialized");
        let head = derivation.head();
        let frontier = derivation.complete_frontier().cloned();
        let next = derivation.next_position();
        let advance = derivation.advance(&inputs);
        let mut parent = head.clone();
        let mut events = Vec::new();
        for row in advance.new_items {
            let height = row.virtual_block.metadata.height;
            let inclusion = match &row.cause {
                DerivationCause::AcceptedBatch {
                    position,
                    record_index,
                    ..
                } => {
                    let accepted = self
                        .records
                        .get(position)
                        .ok_or_else(|| invalid("derived batch missing named acceptance"))?;
                    let record_origin = self
                        .record_origins
                        .get(position)
                        .and_then(|origins| origins.get(usize::from(*record_index)))
                        .ok_or_else(|| {
                            invalid("derived record origin lacks authenticated frame")
                        })?;
                    json!({
                        "position":position,"record_index":record_index,
                        "block_hash":accepted.evidence().header["hash"],"inclusion_block":position.block,
                        "timestamp":accepted.inclusion_timestamp_seconds(),
                        "record_origin":record_origin,
                        "record_deadline":self.config.window_end(*record_origin).map_err(invalid)?,
                    })
                }
                _ => Value::Null,
            };
            let id = format!("d-executed-{}-{height}", self.reader);
            let parent_origin = parent.anchor.block.origin;
            let parent_deadline = self.config.window_end(parent_origin).map_err(invalid)?;
            let material = json!({
                "height":height,"parent":parent,"parent_origin":parent_origin,"parent_deadline":parent_deadline,
                "native_hash":row.native_hash,"post_root":row.native_block.post_state_root,"derived":row,
                "inclusion":inclusion,
            });
            events.push(record_stage(
                &self.run,
                &id,
                DeliveryStage::DExecuted,
                tick_us,
                Some(&self.reader),
                (height, height),
                &material,
                next_event_id,
            )?);
            parent = ExecutionAnchor {
                state: row.state.clone(),
                native_hash: row.native_hash,
                anchor: poc_types::domain::Anchor {
                    block: poc_types::domain::BlockRef {
                        height,
                        origin: row.virtual_block.metadata.origin,
                        block_id: poc_types::domain::derived_anchor_id(height, row.native_hash),
                    },
                    timestamp_us: row.virtual_block.metadata.timestamp_us,
                },
            };
        }
        if !events.is_empty()
            || frontier.as_ref() != derivation.complete_frontier()
            || next != derivation.next_position()
        {
            let path = self
                .run
                .join(format!("delivery/readers/{}/checkpoint.json", self.reader));
            write_atomic(
                &path,
                &serde_json::to_vec(&derivation.checkpoint()).map_err(infrastructure)?,
            )?;
        }
        match advance.status {
            Outcome::Ready(()) => Ok(ReaderProgress { events, wait: None }),
            Outcome::Wait(wait) => Ok(ReaderProgress {
                events,
                wait: Some(wait),
            }),
            Outcome::Reject(error) => Err(invalid(error)),
        }
    }
}

pub(crate) fn record_g(
    run: &Path,
    raw: &Value,
    next_event_id: &mut u64,
) -> Result<DeliveryEvent, ReadError> {
    let height = raw["height"]
        .as_u64()
        .ok_or_else(|| invalid("G evidence height missing"))?;
    let tick = raw["accepted_us"]
        .as_u64()
        .ok_or_else(|| invalid("G evidence acceptance tick missing"))?;
    record_stage(
        run,
        &format!("g-committed-{height}"),
        DeliveryStage::GCommitted,
        tick,
        None,
        (height, height),
        raw,
        next_event_id,
    )
}

fn event_path(key: &str) -> String {
    format!("delivery/events/{key}.json")
}

fn stage_name(stage: DeliveryStage) -> &'static str {
    match stage {
        DeliveryStage::GCommitted => "g-committed",
        DeliveryStage::Included => "included",
        DeliveryStage::Finalized => "finalized",
        DeliveryStage::ReaderVisible => "reader-visible",
        DeliveryStage::DaRead => "da-read",
        DeliveryStage::DExecuted => "d-executed",
    }
}

fn record_stage(
    run: &Path,
    key: &str,
    stage: DeliveryStage,
    tick_us: u64,
    reader: Option<&str>,
    (first, last): (u64, u64),
    raw: &Value,
    next_event_id: &mut u64,
) -> Result<DeliveryEvent, ReadError> {
    let mut event = DeliveryEvent {
        event_id: *next_event_id,
        stage,
        tick_us,
        reader: reader.map(str::to_owned),
        first,
        last,
        raw_ref: FileRef {
            path: format!("delivery/raw/{key}.json"),
            sha256: String::new(),
        },
    };
    let raw_path = &event.raw_ref.path;
    let mut material = raw.clone();
    material["_delivery_event"] = json!(event);
    if let Some(saved) = read_json::<Value>(&run.join(raw_path))? {
        if stable_stage(saved.clone(), stage) != stable_stage(material, stage)
            || (matches!(stage, DeliveryStage::GCommitted | DeliveryStage::Included)
                && saved["_delivery_event"]["tick_us"] != tick_us)
        {
            return Err(invalid("conflicting durable delivery stage"));
        }
        event = serde_json::from_value(saved["_delivery_event"].clone()).map_err(infrastructure)?;
        material = saved;
    }
    let next = event
        .event_id
        .checked_add(1)
        .filter(|_| event.event_id > 0)
        .ok_or_else(|| invalid("delivery event id exhausted or zero"))?;
    event.raw_ref = immutable_json(run, &event.raw_ref.path, &material)?;
    immutable_json(run, &event_path(key), &json!(event))?;
    *next_event_id = (*next_event_id).max(next);
    Ok(event)
}

fn stable_stage(mut material: Value, stage: DeliveryStage) -> Value {
    material["_delivery_event"]["event_id"] = Value::Null;
    material["_delivery_event"]["tick_us"] = Value::Null;
    match stage {
        DeliveryStage::GCommitted => material["batch_reader_visible_us"] = Value::Null,
        DeliveryStage::Included => material["observed_us"] = Value::Null,
        DeliveryStage::Finalized => material["finalize_reply"] = Value::Null,
        DeliveryStage::ReaderVisible => {
            material["visible_us"] = Value::Null;
            let accepted = &mut material["acceptance"];
            accepted["finalized_through"] = Value::Null;
            accepted["reader_visible_through"] = Value::Null;
            for field in ["command_id", "reference_us", "included_through"] {
                accepted["evidence"][field] = Value::Null;
            }
        }
        _ => {}
    }
    material
}

fn read_reference(run: &Path, reference: &FileRef) -> Result<Value, ReadError> {
    let data = fs::read(run.join(&reference.path)).map_err(infrastructure)?;
    if gpos_hex(&Sha256::digest(&data)) != reference.sha256 {
        return Err(invalid("delivery evidence digest mismatch"));
    }
    serde_json::from_slice(&data).map_err(infrastructure)
}

fn record_first(run: &Path, path: &str, body: &Value) -> Result<(), ReadError> {
    if !run.join(path).exists() {
        immutable_json(run, path, body)?;
    }
    Ok(())
}

fn immutable_json(run: &Path, path: &str, body: &Value) -> Result<FileRef, ReadError> {
    immutable_bytes(
        run,
        path,
        &serde_json::to_vec(body).map_err(infrastructure)?,
    )
}

fn immutable_bytes(run: &Path, path: &str, bytes: &[u8]) -> Result<FileRef, ReadError> {
    let full = run.join(path);
    match fs::read(&full) {
        Ok(past) if past == bytes => {}
        Ok(_) => return Err(invalid("conflicting durable delivery evidence")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => write_atomic(&full, bytes)?,
        Err(error) => return Err(infrastructure(error)),
    }
    let digest = Sha256::digest(bytes);
    Ok(FileRef {
        path: path.into(),
        sha256: gpos_hex(&digest),
    })
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<Option<T>, ReadError> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .map_err(infrastructure),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(infrastructure(error)),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ReadError> {
    let dir = path
        .parent()
        .ok_or_else(|| invalid("delivery file parent missing"))?;
    fs::create_dir_all(dir).map_err(infrastructure)?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("delivery file name missing"))?;
    let temporary = dir.join(format!(".{}.pending", name.to_string_lossy()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)
        .map_err(infrastructure)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(infrastructure)?;
    fs::rename(temporary, path).map_err(infrastructure)?;
    File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(infrastructure)
}

fn infrastructure(error: impl std::fmt::Display) -> ReadError {
    ReadError::Infrastructure(error.to_string())
}
