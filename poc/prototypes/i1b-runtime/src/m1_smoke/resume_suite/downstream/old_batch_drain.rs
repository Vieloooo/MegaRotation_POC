//! Evidence for an explicitly authorized release of one old FIFO batch.

use super::super::{ArtifactStore, ServiceFeed, inbox_block, inbox_position, source::GSource};
use super::{LiveDelivery, validate_delivery};
use crate::m1_smoke::force_suite::delivery::PreparedBatch;
use crate::m1_smoke::{
    check, problem,
    resume_suite::{PortResult, api::*},
};
use batch_services::{
    accepted_view::{AcceptedRecord, CurrentCursor},
    batcher::{BatchJob, JobTerminal},
    crypto::hex,
    frame::{commitment, verify_payload},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
struct BoundaryPlan {
    schema_version: u64,
    old_batch_drain: OldBatchDrainAuthorization,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OldBatchDrainAuthorization {
    kind: OldBatchDrainKind,
    reopen_batch_id: u64,
    service: OldBatchDrainService,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum OldBatchDrainKind {
    FirstCommittedFifoRange,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum OldBatchDrainService {
    Batcher,
    Certifier,
}

pub(crate) const MAX_OLD_BATCH_RECORDS: usize = 2;

pub(crate) struct OldBatchDrain {
    authorization_ref: FileRef,
    binding: FileRef,
    prev: CurrentCursor,
    branch: u64,
    selected: Option<Selected>,
    enqueue: Option<L1EnqueueReceipt>,
    release: Option<FileRef>,
    terminal: Option<(JobTerminal, FileRef)>,
    named_da: BTreeMap<(ReaderId, L1Position), (FileRef, FileRef)>,
}

struct Selected {
    job: Hash32,
    tx: Hash32,
    nonce: u64,
    raw: FileRef,
    job_ref: FileRef,
    evidence: FileRef,
    commitment: Hash32,
    first: u64,
    last: u64,
}

pub(crate) struct DrainClosure {
    pub accepted: AcceptedRecord,
    pub block: L1BlockRef,
    pub evidence: FileRef,
}

impl LiveDelivery {
    /// The Hub can use this to archive release originals and reoffer named DA evidence.
    pub fn old_batch_drain_armed(&self) -> bool {
        self.port
            .batch
            .as_ref()
            .is_some_and(|batch| batch.old_batch_drain.is_some())
    }

    /// Install an external, content-addressed authorization for one old range.
    pub fn arm_old_batch_drain(
        &mut self,
        at: Delivery,
        authorization_ref: FileRef,
    ) -> PortResult<FileRef> {
        validate_delivery(at)?;
        check(
            self.started,
            "old batch drain requires a started live Batcher",
        )?;
        let authorization: BoundaryPlan = read(&self.store, &authorization_ref)?;
        check(
            authorization.schema_version == 1 && authorization.old_batch_drain.reopen_batch_id != 0,
            "unsupported old batch drain authorization",
        )?;
        let batch = self.port.batch.as_mut().expect("live batching");
        if let Some(armed) = &batch.old_batch_drain {
            check(
                armed.authorization_ref == authorization_ref,
                "conflicting old batch drain authorization",
            )?;
            return Ok(armed.binding.clone());
        }
        let prev = batch
            .batcher
            .cursor
            .as_ref()
            .ok_or_else(|| problem("old batch drain needs the named accepted cursor"))?;
        let source = &self.port.sources[&batch.batcher_g];
        let branch = source.selected().1;
        check(
            batch
                .batcher
                .prefix
                .last()
                .is_some_and(|block| block.height() == prev.as_of()),
            "old batch drain authorization needs a current named cursor",
        )?;
        let accepted = acceptance(&batch.batcher, prev.written_at())
            .filter(|accepted| &accepted.submission().next == prev.cursor())
            .ok_or_else(|| problem("old batch drain original cursor lacks a named acceptance"))?;
        let binding = self.store.record(
            "old-batch-drain-arm",
            &json!({"delivery":at,
                "authorization_ref":authorization_ref,"authorization":authorization.old_batch_drain,
                "old_branch":branch,"old_cursor":prev,"prior_acceptance":accepted}),
        )?;
        let mut drain = OldBatchDrain {
            authorization_ref,
            binding: binding.clone(),
            prev: prev.clone(),
            branch,
            selected: None,
            enqueue: None,
            release: None,
            terminal: None,
            named_da: BTreeMap::new(),
        };
        if let Some(outbox) = &batch.outbox
            && outbox.prev_written_at == prev.written_at()
        {
            drain.note_prepared(at, outbox, source, &self.store)?;
            if let Some(receipt) = &batch.enqueue {
                drain.note_enqueue(receipt);
            }
        }
        batch.old_batch_drain = Some(drain);
        self.invalidate_capabilities();
        Ok(binding)
    }

    /// Bind the existing Hub release archive after actual Enqueue feedback.
    pub fn observe_old_batch_drain_release(
        &mut self,
        at: Delivery,
        release_ref: FileRef,
    ) -> PortResult<Option<FileRef>> {
        validate_delivery(at)?;
        let batch = self.port.batch.as_mut().expect("live batching");
        let Some(drain) = batch.old_batch_drain.as_mut() else {
            return Ok(None);
        };
        let Some(selected) = &drain.selected else {
            return Ok(None);
        };
        if drain.release.as_ref() == Some(&release_ref) {
            return Ok(Some(release_ref));
        }
        if !super::material(&self.store, &release_ref)? {
            return Ok(None);
        }
        let release: Value = read(&self.store, &release_ref)?;
        if release["tx_hash"] != json!(selected.tx) {
            return Ok(None);
        }
        let receipt = drain
            .enqueue
            .as_ref()
            .filter(|receipt| receipt.tx_hash == selected.tx)
            .ok_or_else(|| {
                problem("old batch drain release precedes its original Enqueue receipt")
            })?;
        let driver = &release["driver"];
        check(
            release["lane"] == "batch"
                && release["nonce"] == selected.nonce
                && release["raw_tx_ref"] == json!(selected.raw)
                && release["request_or_job_ref"] == json!(selected.job_ref)
                && release["action_id"] == hex(selected.job.as_bytes()).trim_start_matches("0x")
                && release["release_seq"].as_u64().is_some_and(|seq| seq != 0)
                && release["release_seq"] == release["delivery"]["event_id"]
                && release["delivery"]["delivered_tick_us"]
                    .as_u64()
                    .is_some_and(|tick| tick <= at.delivered_tick_us)
                && driver["queue_receipt"] == json!(receipt),
            "old batch drain release differs from the selected outbox",
        )?;
        if !release_driver(&self.store, driver, &selected.raw, selected.tx)? {
            return Ok(None);
        }
        check(
            drain
                .release
                .as_ref()
                .is_none_or(|prior| prior == &release_ref),
            "old batch drain original release changed",
        )?;
        let new = drain.release.is_none();
        drain.release = Some(release_ref.clone());
        if new {
            self.invalidate_capabilities();
        }
        Ok(Some(release_ref))
    }
}

impl OldBatchDrain {
    pub(crate) fn note_enqueue(&mut self, receipt: &L1EnqueueReceipt) {
        if self.enqueue.is_none()
            && self
                .selected
                .as_ref()
                .is_some_and(|selected| selected.tx == receipt.tx_hash)
        {
            self.enqueue = Some(receipt.clone());
        }
    }

    pub(crate) fn note_da(&mut self, request: &super::DaRequest, body: FileRef, delivery: FileRef) {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.commitment == request.commitment)
        {
            self.named_da
                .entry((request.reader, request.position))
                .or_insert((body, delivery));
        }
    }

    pub(crate) fn named_da(
        &self,
        reader: ReaderId,
        position: L1Position,
    ) -> Option<&(FileRef, FileRef)> {
        self.named_da.get(&(reader, position))
    }

    pub(crate) fn can_prepare(
        &self,
        cursor: &CurrentCursor,
        batcher: &GSource,
        certifier: &GSource,
        outbox: Option<&PreparedBatch>,
    ) -> PortResult<Result<bool, &'static str>> {
        let branch = batcher.selected().1;
        if branch != self.branch {
            let next = self
                .terminal
                .as_ref()
                .and_then(|(terminal, _)| match terminal {
                    JobTerminal::Accepted { evidence } => {
                        inbox_position(&evidence["position"]).ok()
                    }
                    _ => None,
                });
            if let Some(required) = cursor.latest_resume()
                && self.release.is_some()
                && next.is_some_and(|accepted| accepted < required.set)
                && batcher.applied_resume(required)
                && certifier.applied_resume(required)
            {
                return Ok(Ok(false));
            }
            return Ok(Err("old_batch_drain_new_branch_unverified"));
        }
        if self.terminal.is_some() {
            return Ok(Err("old_batch_drain_old_branch_reconcile_only"));
        }
        if cursor.written_at() != self.prev.written_at()
            || cursor.cursor() != self.prev.cursor()
            || outbox.is_some_and(|work| {
                self.selected
                    .as_ref()
                    .is_none_or(|selected| selected.tx != work.tx_hash)
            })
        {
            return Ok(Err("old_batch_drain_prior_work_not_reconciled"));
        }
        match batcher.source.next_range(cursor.cursor().height, MAX_OLD_BATCH_RECORDS)? {
            Some(_) => Ok(Ok(true)),
            _ => Ok(Err("old_batch_drain_authorized_fifo_range_missing")),
        }
    }

    pub(crate) fn note_prepared(
        &mut self,
        at: Delivery,
        prepared: &PreparedBatch,
        source: &GSource,
        store: &ArtifactStore,
    ) -> PortResult<Option<FileRef>> {
        if let Some(old) = &self.selected {
            check(
                old.job == prepared.job_id
                    && old.tx == prepared.tx_hash
                    && old.nonce == prepared.nonce,
                "old batch drain changed its selected job",
            )?;
            return Ok(None);
        }
        let witness: Value = read(store, &prepared.job_ref)?;
        let job: BatchJob = serde_json::from_value(witness["job"].clone())?;
        let frame = verify_payload(job.commitment(), job.payload())?;
        let raw = store.read(&prepared.raw_tx_ref)?;
        let first = witness["first"]
            .as_u64()
            .ok_or_else(|| problem("old batch drain missing first height"))?;
        let last = witness["last"]
            .as_u64()
            .ok_or_else(|| problem("old batch drain missing last height"))?;
        let (_, branch, _, _, rows) = source.selected();
        let chosen = rows
            .iter()
            .filter(|row| {
                let height = row.state.metadata.height;
                (first..=last).contains(&height)
            })
            .collect::<Vec<_>>();
        check(
            branch == self.branch
                && prepared.prev_written_at == self.prev.written_at()
                && self.prev.cursor().height.checked_add(1) == Some(first)
                && last.checked_sub(first).is_some_and(|width| width < MAX_OLD_BATCH_RECORDS as u64)
                && witness["job"]["prev"] == json!(self.prev.cursor())
                && job.id() == prepared.job_id
                && commitment(&raw) == prepared.tx_hash
                && job
                    .transaction()
                    .is_some_and(|tx| tx.raw() == raw && tx.nonce() == prepared.nonce)
                && frame
                    .records
                    .iter()
                    .map(|row| row.block_number)
                    .eq(first..=last)
                && job
                    .execution_audit()
                    .iter()
                    .map(|row| row.native_hash)
                    .eq(chosen.iter().map(|row| row.native_hash)),
            "old batch drain prepared work differs from the authorized original G rows",
        )?;
        let evidence = store.record("old-batch-drain-selected", &json!({"delivery":at,"arm_ref":self.binding,
            "gpos":witness["gpos"],"g_rows":chosen,"job_id":prepared.job_id,"raw_tx_ref":prepared.raw_tx_ref,
            "job_ref":prepared.job_ref,"tx_hash":prepared.tx_hash,"nonce":prepared.nonce,
            "commitment":job.commitment()}))?;
        self.selected = Some(Selected {
            job: prepared.job_id,
            tx: prepared.tx_hash,
            nonce: prepared.nonce,
            raw: prepared.raw_tx_ref.clone(),
            job_ref: prepared.job_ref.clone(),
            evidence: evidence.clone(),
            commitment: job.commitment(),
            first,
            last,
        });
        Ok(Some(evidence))
    }

    pub(crate) fn note_terminal(
        &mut self,
        tx: Option<Hash32>,
        terminal: JobTerminal,
        reference: FileRef,
    ) {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| Some(selected.tx) == tx)
        {
            self.terminal = Some((terminal, reference));
        }
    }

    pub(crate) fn phase(&self) -> &'static str {
        match (&self.selected, &self.release, &self.terminal) {
            (None, _, _) => "old_batch_drain_fifo_not_selected",
            (_, None, _) => "old_batch_drain_original_release_missing",
            (_, _, None) => "old_batch_drain_finalized_terminal_missing",
            (_, _, Some((JobTerminal::Accepted { .. }, _))) => {
                "old_batch_drain_named_receipt_pending"
            }
            _ => "old_batch_drain_original_acceptance_failed",
        }
    }

    pub(crate) fn arm_ref(&self) -> &FileRef {
        &self.binding
    }

    pub(crate) fn closure(
        &self,
        at: Delivery,
        store: &ArtifactStore,
        batcher: &ServiceFeed,
        certifier: &ServiceFeed,
        cursor: &CurrentCursor,
        cert_cursor: &CurrentCursor,
    ) -> PortResult<Option<DrainClosure>> {
        let (Some(selected), Some(release), Some((JobTerminal::Accepted { evidence }, terminal))) =
            (&self.selected, &self.release, &self.terminal)
        else {
            return Ok(None);
        };
        let position = inbox_position(&evidence["position"])?;
        let (Some(a), Some(b)) = (
            acceptance(batcher, position),
            acceptance(certifier, position),
        ) else {
            return Ok(None);
        };
        let block = inbox_block(&batcher.prefix[position.block as usize])?.0;
        check(
            a.identity() == b.identity()
                && a.submission() == b.submission()
                && a.identity().transaction_hash == selected.tx
                && a.request_id() == selected.job
                && a.commitment() == selected.commitment
                && a.submission().prev == *self.prev.cursor()
                && a.submission().first_height == selected.first
                && a.submission().last_height == selected.last
                && a.evidence().transaction["nonce"] == format!("0x{:x}", selected.nonce)
                && json!(a)["identity"] == evidence["identity"],
            "old batch drain named acceptance differs from original transaction",
        )?;
        if cursor.written_at() < position || cert_cursor.written_at() < position {
            return Ok(None);
        }
        let reference = store.record(
            "old-batch-drain-closed",
            &json!({"delivery":at,"arm_ref":self.binding,
            "selection_ref":selected.evidence,"release_ref":release,"terminal_ref":terminal,
            "included_block":block,"batcher_acceptance":a,"certifier_acceptance":b,
            "batcher_current_cursor":cursor,"certifier_current_cursor":cert_cursor}),
        )?;
        Ok(Some(DrainClosure {
            accepted: a.clone(),
            block,
            evidence: reference,
        }))
    }
}

fn acceptance(feed: &ServiceFeed, position: L1Position) -> Option<&AcceptedRecord> {
    feed.prefix
        .get(usize::try_from(position.block).ok()?)?
        .accepted()
        .iter()
        .find(|a| a.position() == position)
}

fn read<T: serde::de::DeserializeOwned>(
    store: &ArtifactStore,
    reference: &FileRef,
) -> PortResult<T> {
    Ok(serde_json::from_slice(&store.read(reference)?)?)
}

fn release_driver(
    store: &ArtifactStore,
    driver: &Value,
    raw_ref: &FileRef,
    hash: Hash32,
) -> PortResult<bool> {
    let id = driver["command_id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| problem("old batch drain release lacks original driver command"))?;
    let command_ref: FileRef = serde_json::from_value(driver["command_reply_ref"].clone())?;
    let rpc_ref: FileRef = serde_json::from_value(driver["rpc_ref"].clone())?;
    let cmd_path = Path::new(&command_ref.path);
    let rpc_path = Path::new(&rpc_ref.path);
    check(
        cmd_path.parent() == rpc_path.parent()
            && cmd_path.file_name().and_then(|s| s.to_str())
                == Some(format!("{id:08}-command.json").as_str())
            && rpc_path.file_name().and_then(|s| s.to_str())
                == Some(format!("{id:08}-rpc.json").as_str()),
        "old batch drain original command and RPC files disagree",
    )?;
    if !super::material(store, &command_ref)? || !super::material(store, &rpc_ref)? {
        return Ok(false);
    }
    let original: Value = read(store, &command_ref)?;
    let rpc: Vec<Value> = read(store, &rpc_ref)?;
    let raw = hex(&store.read(raw_ref)?);
    let reply = &original["reply"];
    let recheck = reply["status"] == "wait";
    let hash = hex(hash.as_bytes());
    check(
        original["command"] == json!({"id":id,"op":"submit","raw":raw})
            && reply["id"] == id
            && (recheck
                || (reply["status"] == "ready" && reply["result"]["submitted_tx_hash"] == hash)),
        "old batch drain send command differs from the original raw transaction",
    )?;
    Ok(rpc.iter().any(|exchange| {
        exchange["request"]["method"] == "eth_sendRawTransaction"
            && exchange["request"]["params"] == json!([raw])
            && (recheck
                || (exchange["request"]["id"] == exchange["response"]["id"]
                    && exchange["response"]["result"] == hash
                    && exchange["result"]["Ok"] == hash))
    }))
}
