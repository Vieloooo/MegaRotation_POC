//! Connect already committed public replay and named L1 reads to RS03.
//! The caller schedules deliveries and releases any returned transaction intent.

use super::{
    super::{PortResult, api::*},
    ArtifactStore, Capabilities, Downstream, DownstreamConfig, GReplay, GRow, RowAcceptance,
    validate_delivery,
};
pub use crate::m1_smoke::force_suite::delivery::{BatcherBoundaryPhase, BatcherBoundaryTarget};
use crate::m1_smoke::{check, problem};
use batch_services::{
    accepted_view::{CurrentCursor, ReadError},
    transaction::LegacyTerms,
};
use l1_adapter::{Command, Reply};
use poc_core::fixture::ValidatedDepFixture;
use poc_derivation::{Derivation, DerivationConfig, VerifiedInputs};
use poc_publication_bridge::RecordDelivery;
use poc_types::domain::{ReplayIndex, ReplayKind};
use poc_viewer_gfr::{
    ChainEntry, ChainView, GlobalSource, InputRef, PublicReplayState, ReplayEffect, ReplayRecord,
    Tail, compare_positions,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[path = "capability.rs"]
pub mod capability;
#[path = "old_batch_drain.rs"]
pub mod old_batch_drain;

/// The actual source and ancestry for the ResultKey in a committed Append effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RegionalProvenance {
    pub key: ResultKey,
    pub source_ref: FileRef,
    pub physical_ancestry_ref: FileRef,
}

pub struct NativeGCommit<'a> {
    pub reader: ReaderId,
    pub before: ChainView<'a>,
    pub after: ChainView<'a>,
    pub before_branch: u64,
    pub after_branch: u64,
    pub cid: Option<Cid>,
    pub record: &'a ReplayRecord,
    pub replay_ref: FileRef,
    pub control_coverage: L1Position,
    pub regional: &'a [RegionalProvenance],
}

pub struct GStep {
    /// Absent while a required reader-local cut or regional provenance is missing.
    pub commit: Option<GCommit>,
    pub outputs: Vec<DownstreamOutput>,
}

pub struct BatcherProcess {
    pub program: PathBuf,
    pub submitter_key: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchService {
    Batcher,
    Certifier,
}

pub enum BatchFeedback {
    Enqueue(L1EnqueueReceipt),
    Transaction(L1Transaction),
    BatcherRunning(bool),
    CertifierRunning(bool),
    DaWritable(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BatcherBoundary {
    pub target: BatcherBoundaryTarget,
    pub pid: u32,
    pub job_id: Option<Hash32>,
    pub tx_hash: Option<Hash32>,
    pub nonce: u64,
    pub evidence_ref: FileRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DaRequest {
    pub reader: ReaderId,
    pub position: L1Position,
    pub commitment: Hash32,
    pub source_ref: FileRef,
}

pub enum DaFetch {
    Ready(FileRef),
    Wait(Vec<DownstreamOutput>),
}

/// Original named inputs and the executed first child at the X05 batch boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FirstRecoveredBatch {
    pub reader: ReaderId,
    pub resume_position: L1Position,
    pub position: L1Position,
    pub transaction_hash: Hash32,
    pub commitment: Hash32,
    pub first_height: u64,
    pub last_height: u64,
    pub parent_native_hash: Hash32,
    pub native_hash: Hash32,
    pub l1_source_ref: FileRef,
    pub da_body_ref: FileRef,
    pub receipt_ref: FileRef,
}

pub struct FinalizedStep {
    pub source_ref: FileRef,
    pub outputs: Vec<DownstreamOutput>,
    /// Schedule each request as a separate delivery to its own reader.
    pub da_requests: Vec<DaRequest>,
}

pub struct BatchPoll {
    pub intent: Option<TxIntent>,
    /// Mirror this into the existing single submitter nonce reservation.
    pub reserved_terms: Option<LegacyTerms>,
    pub outputs: Vec<DownstreamOutput>,
}

type Outputs = Vec<DownstreamOutput>;

struct Projection {
    binding: Vec<u8>,
    record: ReplayRecord,
    commit: GCommit,
}

struct PendingBlock {
    at: Delivery,
    block: FinalizedL1Block,
    source_ref: FileRef,
}

pub struct LiveDelivery {
    port: Downstream,
    store: ArtifactStore,
    readers: BTreeMap<String, ReaderId>,
    batcher: String,
    certifier: String,
    pending_blocks: BTreeMap<String, BTreeMap<u64, PendingBlock>>,
    started: bool,
    capability_state: capability::State,
    da_requests: BTreeMap<(ReaderId, L1Position), DaRequest>,
    projections: BTreeMap<(ReaderId, Vec<u8>), Projection>,
}

impl LiveDelivery {
    pub fn open(
        config: DownstreamConfig,
        at: Delivery,
        process: BatcherProcess,
    ) -> PortResult<(Self, FileRef)> {
        let mut live = Self::configure(config)?;
        let opened = live.start_batcher(at, process)?;
        Ok((live, opened))
    }

    /// Configure before the Hub's committed process-start event.
    pub fn configure(config: DownstreamConfig) -> PortResult<Self> {
        let routes = config
            .batching
            .as_ref()
            .ok_or_else(|| problem("RS03 live batching is required"))?;
        let batcher = routes.batcher_reader.clone();
        let certifier = routes.certifier_reader.clone();
        let readers: BTreeMap<_, _> = config
            .readers
            .iter()
            .map(|(&role, name)| (name.clone(), role))
            .collect();
        check(
            batcher != certifier
                && !readers.contains_key(&batcher)
                && readers.get(&certifier) == Some(&ReaderId::Certifier)
                && routes.batcher_g == ReaderId::GfrA
                && routes.certifier_g == ReaderId::Certifier,
            "live batch services require their own named L1 reads and Certifier GFR",
        )?;
        let store = config.artifacts.clone();
        let capability_state =
            capability::State::new(config.config.clone(), routes.service.signers.da);
        Ok(Self {
            port: Downstream::open(config)?,
            store,
            readers,
            batcher,
            certifier,
            started: false,
            capability_state,
            pending_blocks: BTreeMap::new(),
            da_requests: BTreeMap::new(),
            projections: BTreeMap::new(),
        })
    }

    pub fn start_batcher(&mut self, at: Delivery, process: BatcherProcess) -> PortResult<FileRef> {
        let opened =
            self.port
                .enable_batcher_process(at, process.program, process.submitter_key)?;
        self.started = true;
        self.invalidate_capabilities();
        Ok(opened)
    }

    /// Arm one X02 observation before the named range reaches the selected step.
    pub fn arm_batcher_boundary(
        &mut self,
        at: Delivery,
        target: BatcherBoundaryTarget,
    ) -> PortResult<()> {
        validate_delivery(at)?;
        check(
            self.started && target.first_height != 0,
            "X02 requires a started Batcher and a positive height",
        )?;
        self.port
            .batch
            .as_mut()
            .expect("live batching")
            .arm_boundary(at, target)
    }

    /// Available after the exact step; the original job is held until explicit continuation.
    pub fn batcher_boundary(&self) -> Option<&BatcherBoundary> {
        self.port
            .batch
            .as_ref()?
            .boundary
            .as_ref()?
            .reached
            .as_ref()
            .and_then(|hit| hit.output.as_ref())
    }

    /// Offer the actual Submit or Mine result from the single driver before its named deliveries.
    pub fn observe_batcher_l1_boundary(
        &mut self,
        at: Delivery,
        command: &Command,
        reply: &Reply,
        command_ref: &FileRef,
        rpc_ref: &FileRef,
    ) -> PortResult<Option<BatcherBoundary>> {
        validate_delivery(at)?;
        let batch = self.port.batch.as_mut().expect("live batching");
        let Some(target) = batch.pending_boundary() else {
            batch.persist_boundary(&self.store)?;
            return Ok(None);
        };
        let (Some(outbox), Some(enqueue)) = (&batch.outbox, &batch.enqueue) else {
            return Ok(None);
        };
        let armed_at = batch
            .boundary
            .as_ref()
            .expect("armed X02 boundary")
            .armed_at;
        if reply.reference_us < armed_at.delivered_tick_us
            || reply.reference_us != at.delivered_tick_us
        {
            return Ok(None);
        }
        let command_name = format!("{:08}-command.json", command.id);
        let rpc_name = format!("{:08}-rpc.json", command.id);
        let command_path = Path::new(&command_ref.path);
        let rpc_path = Path::new(&rpc_ref.path);
        check(
            command_path.parent() == rpc_path.parent()
                && command_path.file_name().and_then(|part| part.to_str())
                    == Some(command_name.as_str())
                && rpc_path.file_name().and_then(|part| part.to_str()) == Some(rpc_name.as_str()),
            "X02 driver archive files do not bind the same command ID",
        )?;
        let archived: Value = serde_json::from_slice(&self.store.read(command_ref)?)?;
        check(
            archived == json!({"command":command,"reply":reply}),
            "X02 driver archive differs from the observed command and reply",
        )?;
        let rpc: Vec<Value> = serde_json::from_slice(&self.store.read(rpc_ref)?)?;
        let Some(evidence) = batch.delivery.driver_boundary(
            target,
            command,
            reply,
            at.delivered_tick_us,
            &batch.batcher.prefix,
            &rpc,
            [command_ref, rpc_ref],
        )?
        else {
            return Ok(None);
        };
        check(
            evidence.job_id == Some(outbox.job_id)
                && evidence.tx_hash == Some(enqueue.tx_hash)
                && evidence.tx_hash == Some(outbox.tx_hash)
                && evidence.nonce == outbox.nonce,
            "X02 driver step differs from the released outbox",
        )?;
        let reached = batch.reach_boundary(at, evidence, &self.store)?;
        self.invalidate_capabilities();
        Ok(Some(reached))
    }

    /// Resume normal polling after the matched process has exited and reopened its original journal.
    pub fn resume_batcher_boundary(&mut self, at: Delivery) -> PortResult<FileRef> {
        validate_delivery(at)?;
        let reference = self
            .port
            .batch
            .as_mut()
            .expect("live batching")
            .resume_boundary(at, &self.store)?;
        self.invalidate_capabilities();
        Ok(reference)
    }

    /// Freeze this reader immediately before the exact verified CursorSet.
    pub fn finalized_before_cut(
        &mut self,
        at: Delivery,
        block: FinalizedL1Block,
        commands: [u64; 2],
        set: L1Position,
    ) -> PortResult<FinalizedStep> {
        validate_delivery(at)?;
        check(
            commands[0] != 0
                && commands[0] < commands[1]
                && block.accepted().iter().all(|row| {
                    row.evidence().command_id == commands[1]
                        && row.evidence().reader == block.reader()
                }),
            "finalized block and named driver commands disagree",
        )?;
        let reader = *self
            .readers
            .get(block.reader())
            .ok_or_else(|| problem("unknown named D reader"))?;
        check(
            matches!(reader, ReaderId::DA | ReaderId::DB)
                && block.overrides()?.iter().any(|control| control.set == set),
            "before-cut boundary lacks the named verified control pair",
        )?;
        self.port
            .readers
            .get_mut(&reader)
            .expect("named D reader")
            .stage_before_cut(set)?;
        self.finalized(at, block, commands)
    }

    pub fn reader_recovering(&self, reader: ReaderId) -> bool {
        self.port
            .readers
            .get(&reader)
            .is_some_and(super::Reader::dispatch_held)
    }

    pub fn reader_recovery_context<T>(
        &mut self,
        reader: ReaderId,
        operate: impl FnOnce(
            &mut Option<Derivation>,
            &DerivationConfig,
            &ExecutionAnchor,
            &ValidatedDepFixture,
            &VerifiedInputs<'_>,
        ) -> PortResult<T>,
    ) -> PortResult<T> {
        self.port.reader_recovery_context(reader, operate)
    }

    /// Offer X05 context after this actual named batch and DA have executed.
    /// A still-pending or substituted first child offers no checkpoint.
    pub fn reader_recovery_after_first_batch<T>(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        resume: L1Position,
        request: &DaRequest,
        operate: impl FnOnce(
            &FirstRecoveredBatch,
            &mut Option<Derivation>,
            &DerivationConfig,
            &ExecutionAnchor,
            &ValidatedDepFixture,
            &VerifiedInputs<'_>,
        ) -> PortResult<T>,
    ) -> PortResult<Option<T>> {
        validate_delivery(at)?;
        check(
            request.reader == reader && matches!(reader, ReaderId::DA | ReaderId::DB),
            "first batch belongs to a different D reader",
        )?;
        self.check_da(request)?;
        if self.reader_recovering(reader) {
            return Ok(None);
        }
        let source = self
            .port
            .readers
            .get(&reader)
            .ok_or_else(|| problem("unknown named D reader"))?;
        let Some((accepted, item, body_ref)) =
            source.first_recovered_batch(resume, request.position, request.commitment)?
        else {
            return Ok(None);
        };
        let receipt_ref = self
            .store
            .record("x05-first-batch-receipt", &accepted.evidence().receipt)?;
        let ready = FirstRecoveredBatch {
            reader,
            resume_position: resume,
            position: request.position,
            commitment: request.commitment,
            transaction_hash: accepted.identity().transaction_hash,
            first_height: accepted.submission().first_height,
            last_height: accepted.submission().last_height,
            parent_native_hash: item.native_block.parent,
            native_hash: item.native_hash,
            l1_source_ref: request.source_ref.clone(),
            da_body_ref: body_ref.clone(),
            receipt_ref,
        };
        self.reader_recovery_context(reader, |d, config, genesis, dep, inputs| {
            operate(&ready, d, config, genesis, dep, inputs)
        })
        .map(Some)
    }

    /// Only the committed reopen handler can release the held derivation step.
    pub fn resume_reader_after_cut_boundary(
        &mut self,
        at: Delivery,
        reader: ReaderId,
    ) -> PortResult<Outputs> {
        validate_delivery(at)?;
        self.port
            .readers
            .get_mut(&reader)
            .ok_or_else(|| problem("unknown named D reader"))?
            .resume_after_cut_boundary(&self.store)
    }

    /// A successful sealed Read and its two actual Deliver/Read command IDs.
    pub fn finalized(
        &mut self,
        at: Delivery,
        block: FinalizedL1Block,
        commands: [u64; 2],
    ) -> PortResult<FinalizedStep> {
        validate_delivery(at)?;
        let name = block.reader().to_owned();
        let derivation = self.readers.get(&name).copied();
        let service = name == self.batcher || name == self.certifier;
        check(
            derivation.is_some() || service,
            "unregistered RS03 finalized reader",
        )?;
        check(
            commands[0] != 0
                && commands[0] < commands[1]
                && block.accepted().iter().all(|row| {
                    row.evidence().command_id == commands[1] && row.evidence().reader == name
                }),
            "finalized block and named driver commands disagree",
        )?;
        let source_ref = self.store.record(
            "live-l1",
            &json!({
                "gateway_reader":name,"height":block.height(),
                "deliver_command":commands[0],"read_command":commands[1],
                "verified_block":block.verified_block(),"accepted":block.accepted(),
            }),
        )?;
        let mut outputs = vec![DownstreamOutput::Evidence(source_ref.clone())];
        let mut da_requests = Vec::new();
        if let Some(reader) = derivation {
            let recovering = self.reader_recovering(reader);
            let own = self.port.derive(
                at,
                reader,
                DerivationInput::FinalizedL1 {
                    block: block.clone(),
                    block_ref: source_ref.clone(),
                },
            )?;
            for row in block.accepted().iter().filter(|_| !recovering) {
                let request = DaRequest {
                    reader,
                    position: row.position(),
                    commitment: row.commitment(),
                    source_ref: source_ref.clone(),
                };
                let saved = self
                    .da_requests
                    .entry((reader, request.position))
                    .or_insert_with(|| request.clone());
                check(
                    saved.commitment == request.commitment,
                    "contradictory named DA obligation",
                )?;
                da_requests.push(saved.clone());
            }
            outputs.extend(own);
        }
        if service {
            let prior = self
                .port
                .batch
                .as_mut()
                .expect("live batching")
                .feed(&name)?
                .prefix
                .len();
            let gap_was_known = self
                .pending_blocks
                .get(&name)
                .is_some_and(|rows| !rows.is_empty());
            self.deliver_service_blocks(at, block, &source_ref, &mut outputs)?;
            let updated = self
                .port
                .batch
                .as_mut()
                .expect("live batching")
                .feed(&name)?
                .prefix
                .len();
            let gap_is_known = self
                .pending_blocks
                .get(&name)
                .is_some_and(|rows| !rows.is_empty());
            if prior != updated || gap_was_known != gap_is_known {
                self.invalidate_capabilities();
            }
        }
        Ok(FinalizedStep {
            source_ref,
            outputs,
            da_requests,
        })
    }

    fn deliver_service_blocks(
        &mut self,
        at: Delivery,
        block: FinalizedL1Block,
        source_ref: &FileRef,
        outputs: &mut Outputs,
    ) -> PortResult<()> {
        let name = block.reader().to_owned();
        let role = if name == self.batcher {
            BatchService::Batcher
        } else {
            BatchService::Certifier
        };
        let height = block.height();
        let batch = self.port.batch.as_mut().expect("live batching");
        let feed = batch.feed(&name)?;
        let next = feed.prefix.len() as u64;
        if height < next {
            // Replay is checked by the existing sealed prefix reducer.
            self.port.delivery(
                at,
                DeliveryInput::FinalizedL1 {
                    block,
                    block_ref: source_ref.clone(),
                },
            )?;
            return Ok(());
        }
        let pending = self.pending_blocks.entry(name.clone()).or_default();
        if let Some(old) = pending.get(&height) {
            check(
                old.block.verified_block() == block.verified_block(),
                "conflicting buffered finalized block",
            )?;
        } else {
            pending.insert(
                height,
                PendingBlock {
                    at,
                    block,
                    source_ref: source_ref.clone(),
                },
            );
        }
        let mut next = next;
        while let Some(read) = pending.get(&next) {
            self.port.delivery(
                read.at,
                DeliveryInput::FinalizedL1 {
                    block: read.block.clone(),
                    block_ref: read.source_ref.clone(),
                },
            )?;
            pending.remove(&next);
            next += 1;
        }
        if !pending.is_empty() {
            outputs.push(service_wait(
                role,
                format!("finalized_history_missing/b{next}"),
            ));
        }
        Ok(())
    }

    /// Acquire the DA body at this scheduled delivery. Withhold by leaving this event pending.
    pub fn da(&mut self, at: Delivery, request: &DaRequest) -> PortResult<Outputs> {
        match self.fetch_da(at, request)? {
            DaFetch::Ready(body_ref) => self.deliver_da(at, request, body_ref),
            DaFetch::Wait(outputs) => Ok(outputs),
        }
    }

    /// Fetch and persist the real service result before the Hub releases it to the named reader.
    pub fn fetch_da(&mut self, at: Delivery, request: &DaRequest) -> PortResult<DaFetch> {
        validate_delivery(at)?;
        self.check_da(request)?;
        if self.reader_recovering(request.reader) {
            return Ok(DaFetch::Wait(vec![wait(
                request.reader,
                None,
                Some(request.position),
                "named_d_recovery_in_progress".into(),
            )]));
        }
        match self.port.retrieve_da(at, request.commitment) {
            Ok(object) => {
                let body_ref = self
                    .store
                    .record_bytes("live-da-body", "bin", object.payload())?;
                Ok(DaFetch::Ready(body_ref))
            }
            Err(error) => match error.downcast::<ReadError>() {
                Ok(error) => match *error {
                    ReadError::Wait(reason) => {
                        let reference = self.store.record(
                            "live-da-wait",
                            &json!({
                                "delivery":at,"request":request,"reason":reason,
                            }),
                        )?;
                        Ok(DaFetch::Wait(vec![
                            DownstreamOutput::Evidence(reference),
                            wait(
                                request.reader,
                                None,
                                Some(request.position),
                                format!("accepted_da_missing:{:?}", request.commitment),
                            ),
                        ]))
                    }
                    other => Err(other.into()),
                },
                Err(error) => Err(error),
            },
        }
    }

    /// Deliver an independently archived body to the reader that received the acceptance.
    pub fn deliver_da(
        &mut self,
        at: Delivery,
        request: &DaRequest,
        body_ref: FileRef,
    ) -> PortResult<Outputs> {
        validate_delivery(at)?;
        self.check_da(request)?;
        if self.reader_recovering(request.reader) {
            return Ok(vec![wait(
                request.reader,
                None,
                Some(request.position),
                "named_d_recovery_in_progress".into(),
            )]);
        }
        if !material(self.port.inputs[&request.reader].as_ref(), &body_ref)? {
            return Ok(vec![wait(
                request.reader,
                None,
                Some(request.position),
                "accepted_da_body_missing".into(),
            )]);
        }
        let binding = self.store.record(
            "live-da-delivery",
            &json!({
                "delivery":at,"request":request,"raw_body_ref":body_ref,
            }),
        )?;
        let mut outputs = self.port.derive(
            at,
            request.reader,
            DerivationInput::DaBody {
                commitment: request.commitment,
                body_ref: body_ref.clone(),
            },
        )?;
        if let Some(drain) = self
            .port
            .batch
            .as_mut()
            .and_then(|batch| batch.old_batch_drain.as_mut())
            && self.port.readers[&request.reader]
                .verified_da_ref(request.commitment)
                .is_some_and(|installed| installed.sha256 == body_ref.sha256)
        {
            drain.note_da(request, body_ref, binding.clone());
        }
        outputs.insert(0, DownstreamOutput::Evidence(binding));
        Ok(outputs)
    }

    fn check_da(&self, request: &DaRequest) -> PortResult<()> {
        check(
            self.da_requests.get(&(request.reader, request.position)) == Some(request),
            "DA delivery has no matching named finalized acceptance",
        )
    }

    /// Handle the existing driver's sealed cursor, or report that role's actual WAIT.
    pub fn cursor(
        &mut self,
        at: Delivery,
        service: BatchService,
        received: Result<CurrentCursor, ReadError>,
    ) -> PortResult<Outputs> {
        validate_delivery(at)?;
        let name = match service {
            BatchService::Batcher => &self.batcher,
            BatchService::Certifier => &self.certifier,
        };
        let cursor = match received {
            Ok(cursor) => cursor,
            Err(ReadError::Wait(reason)) => return Ok(vec![service_wait(service, reason)]),
            Err(error) => return Err(error.into()),
        };
        check(
            cursor.reader() == name,
            "cursor belongs to a different live batch role",
        )?;
        let batch = self.port.batch.as_mut().expect("live batching");
        let feed = batch.feed(name)?;
        let Some(last) = feed.prefix.last() else {
            return Ok(vec![service_wait(
                service,
                "finalized_history_missing/b0".into(),
            )]);
        };
        if cursor.as_of() > last.height() {
            return Ok(vec![service_wait(
                service,
                format!("finalized_history_missing/b{}", last.height() + 1),
            )]);
        }
        if cursor.as_of() < last.height() {
            return Ok(vec![service_wait(
                service,
                format!("current_cursor_missing/b{}", last.height()),
            )]);
        }
        let evidence = self
            .store
            .record("live-cursor", &json!({"delivery":at,"cursor":cursor}))?;
        self.port.observe_current_cursor(cursor)?;
        Ok(vec![DownstreamOutput::Evidence(evidence)])
    }

    /// Run reconciliation first. Supply new terms only when the driver can offer its nonce.
    pub fn poll(
        &mut self,
        at: Delivery,
        fresh_terms: Option<LegacyTerms>,
    ) -> PortResult<BatchPoll> {
        validate_delivery(at)?;
        self.expire_capabilities(at.delivered_tick_us);
        let batch = self.port.batch.as_mut().expect("live batching");
        if !self.started {
            return Ok(BatchPoll {
                intent: None,
                reserved_terms: None,
                outputs: vec![service_wait(
                    BatchService::Batcher,
                    "batcher_process_not_started".into(),
                )],
            });
        }
        batch.persist_boundary(&self.store)?;
        let mut gaps = [&batch.batcher, &batch.certifier]
            .into_iter()
            .zip([BatchService::Batcher, BatchService::Certifier])
            .filter(|(feed, _)| {
                self.pending_blocks
                    .get(&feed.name)
                    .is_some_and(|blocks| !blocks.is_empty())
            })
            .map(|(feed, role)| {
                service_wait(
                    role,
                    format!("finalized_history_missing/b{}", feed.prefix.len()),
                )
            })
            .collect::<Outputs>();
        if !gaps.is_empty() {
            // Before the missing read arrives, only reconcile the original against the delivered prefix.
            gaps.extend(batch.reconcile_outbox(at, &self.store)?);
            return Ok(BatchPoll {
                intent: None,
                reserved_terms: self.reserved_terms(),
                outputs: gaps,
            });
        }
        if batch.delivery.reserved_terms().is_none() {
            batch.terms = fresh_terms;
        }
        let prior_reservation = batch.delivery.reserved_terms();
        let prior_raw = batch.outbox.as_ref().map(|tx| tx.tx_hash);
        let mut intent = None;
        let mut outputs = Vec::new();
        for output in self.port.delivery(at, DeliveryInput::Poll)? {
            match output {
                DownstreamOutput::Batch(tx) => {
                    check(
                        intent.replace(tx).is_none(),
                        "one poll produced multiple batch intents",
                    )?;
                }
                other => outputs.push(other),
            }
        }
        let batch = self.port.batch.as_ref().expect("live batching");
        if prior_reservation != batch.delivery.reserved_terms()
            || prior_raw != batch.outbox.as_ref().map(|tx| tx.tx_hash)
            || self.batcher_boundary().is_some()
        {
            self.invalidate_capabilities();
        }
        if intent.is_none() && outputs.is_empty() {
            let batch = self.port.batch.as_ref().expect("live batching");
            if batch.batcher.cursor.as_ref().map(CurrentCursor::as_of)
                != batch.batcher.prefix.last().map(FinalizedL1Block::height)
                || batch.batcher.cursor.is_none()
            {
                outputs.push(service_wait(
                    BatchService::Batcher,
                    "batcher_current_cursor_missing".into(),
                ));
            }
        }
        Ok(BatchPoll {
            intent,
            reserved_terms: self.reserved_terms(),
            outputs,
        })
    }

    pub fn reserved_terms(&self) -> Option<LegacyTerms> {
        self.port
            .batch
            .as_ref()
            .expect("live batching")
            .delivery
            .reserved_terms()
    }

    pub fn feedback(&mut self, at: Delivery, feedback: BatchFeedback) -> PortResult<Outputs> {
        validate_delivery(at)?;
        if !self.started && matches!(feedback, BatchFeedback::BatcherRunning(_)) {
            return Ok(vec![service_wait(
                BatchService::Batcher,
                "batcher_process_not_started".into(),
            )]);
        }
        let outputs = self.port.delivery(
            at,
            match feedback {
                BatchFeedback::Enqueue(receipt) => DeliveryInput::EnqueueReceipt(receipt),
                BatchFeedback::Transaction(transaction) => DeliveryInput::Transaction(transaction),
                BatchFeedback::BatcherRunning(running) => DeliveryInput::BatcherRunning(running),
                BatchFeedback::CertifierRunning(running) => {
                    DeliveryInput::CertifierRunning(running)
                }
                BatchFeedback::DaWritable(writable) => DeliveryInput::DaWritable(writable),
            },
        )?;
        self.invalidate_capabilities();
        Ok(outputs)
    }

    pub fn historical_cut(&self, reader: ReaderId, position: L1Position) -> Option<&HistoricalCut> {
        self.port.historical_cut(reader, position)
    }

    pub fn native_hash_at(&self, reader: ReaderId, height: u64) -> Option<Hash32> {
        self.port.native_hash_at(reader, height)
    }

    pub fn view(&self, reader: ReaderId) -> Option<DeliveryView> {
        self.port.readers.get(&reader).map(super::Reader::view)
    }

    pub fn observe_capabilities(
        &mut self,
        at: Delivery,
        evidence: Capabilities,
    ) -> PortResult<DeliveryView> {
        check(
            evidence.pending_advance_bound.is_none()
                || self
                    .port
                    .batch
                    .as_ref()
                    .is_none_or(|batch| batch.old_batch_drain.is_none()),
            "scoped old batch bounds require named capability delivery",
        )?;
        self.port.observe_capabilities(at, evidence)
    }

    /// Direct adapter for the native replay record already owned by RS01.
    #[allow(clippy::too_many_arguments)]
    pub fn committed_record(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        before: &PublicReplayState,
        after: &PublicReplayState,
        delivery: &RecordDelivery,
        control_coverage: L1Position,
        regional: &[RegionalProvenance],
    ) -> PortResult<GStep> {
        let record = delivery.record();
        check(
            after.records.len().checked_sub(1) == Some(before.records.len())
                && after.records.last() == Some(record)
                && after.records.starts_with(&before.records)
                && before.records.last().map(|r| &r.position) == before.pc.as_ref(),
            "sealed native record is not this committed replay step",
        )?;
        let replay_ref = self.store.record("live-native-record", &json!({
            "record_id":delivery.id(),"event_ids":delivery.event_ids(),"record":record_value(record),
        }))?;
        let cid = match &after.tail {
            Tail::Next(descriptor) => Some(descriptor.cid),
            _ => None,
        };
        self.committed_g(
            at,
            NativeGCommit {
                reader,
                before: ChainView {
                    genesis: &before.genesis,
                    entries: &before.entries,
                    pc: before.pc.as_ref(),
                },
                after: ChainView {
                    genesis: &after.genesis,
                    entries: &after.entries,
                    pc: after.pc.as_ref(),
                },
                before_branch: before.branch,
                after_branch: after.branch,
                cid,
                record,
                replay_ref,
                control_coverage,
                regional,
            },
        )
    }

    /// Call after the native public step is committed, with that step's actual snapshots.
    pub fn committed_g(&mut self, at: Delivery, native: NativeGCommit<'_>) -> PortResult<GStep> {
        validate_delivery(at)?;
        let read = self
            .port
            .sources
            .get(&native.reader)
            .ok_or_else(|| problem("unknown batch GFR source"))?;
        let position = &native.record.position;
        let (genesis, branch, previous, entries, rows) = read.selected();
        check(
            native.before.genesis == genesis
                && native.after.genesis == genesis
                && native.after.pc == Some(position),
            "native public snapshots disagree with the committed record",
        )?;
        let key = (native.reader, encode_position(position)?);
        check(
            at.producer_seq != 0,
            "native G commit requires a nonzero committed producer sequence",
        )?;
        let binding = commit_binding(at, &native)?;
        if let Some(saved) = self.projections.get(&key) {
            check(
                saved.binding == binding
                    && &saved.record == native.record
                    && read.source.prefix_at(native.before.pc)? == Some(native.before.entries)
                    && read.source.prefix_at(native.after.pc)? == Some(native.after.entries),
                "conflicting native G commit redelivery",
            )?;
            let commit = saved.commit.clone();
            let outputs = self
                .port
                .delivery(at, DeliveryInput::GCommitted(commit.clone()))?;
            return Ok(GStep {
                commit: Some(commit),
                outputs,
            });
        }
        if let Some(required) = native.before.pc
            && !match previous {
                Some(previous) => {
                    compare_positions(previous, required)? != std::cmp::Ordering::Less
                }
                None => false,
            }
        {
            return Ok(g_wait(
                native.reader,
                position,
                None,
                "previous_g_commit_missing".into(),
            ));
        }
        check(
            branch == native.before_branch
                && previous == native.before.pc
                && entries == native.before.entries,
            "native old G prefix is not the selected prefix for this reader",
        )?;
        // Resolve the actual replay artifact before projecting any accepted row.
        if !material(self.port.service_inputs.as_ref(), &native.replay_ref)? {
            return Ok(g_wait(
                native.reader,
                position,
                None,
                "raw_gfr_replay_missing".into(),
            ));
        }
        let changes = chain_change(&native)?;
        let change = match changes {
            ChainChange::Lifecycle => GChange::Lifecycle,
            ChainChange::Append => {
                let added = &native.after.entries[entries.len()..];
                let mut projected = Vec::with_capacity(added.len());
                for entry in added {
                    let GlobalSource::Regional(key) = &entry.source else {
                        return Err(problem("ordinary Append contains a derived row"));
                    };
                    let provenance = native.regional.iter().find(|p| &p.key == key);
                    let Some(provenance) = provenance else {
                        return Ok(GStep {
                            commit: None,
                            outputs: vec![wait(
                                native.reader,
                                Some(position.clone()),
                                None,
                                format!("regional_provenance_missing:{key:?}"),
                            )],
                        });
                    };
                    if !material(self.port.service_inputs.as_ref(), &provenance.source_ref)?
                        || !material(
                            self.port.service_inputs.as_ref(),
                            &provenance.physical_ancestry_ref,
                        )?
                    {
                        return Ok(g_wait(
                            native.reader,
                            position,
                            None,
                            format!("regional_artifact_missing:{key:?}"),
                        ));
                    }
                    projected.push(make_row(
                        at,
                        entry,
                        &provenance.source_ref,
                        &provenance.physical_ancestry_ref,
                    ));
                }
                GChange::Append {
                    first_height: height(&added[0]),
                    last_height: height(added.last().unwrap()),
                    rows_ref: self.store.record("live-g-rows", &projected)?,
                }
            }
            ChainChange::Replace {
                position: resume,
                target,
                digest,
            } => {
                let support = match native.reader {
                    ReaderId::GfrA => ReaderId::DA,
                    ReaderId::GfrB => ReaderId::DB,
                    ReaderId::Certifier => ReaderId::Certifier,
                    _ => unreachable!("registered batch GFR source"),
                };
                let Some(cut) = self.port.historical_cut(support, resume) else {
                    return Ok(GStep {
                        commit: None,
                        outputs: vec![wait(
                            native.reader,
                            Some(position.clone()),
                            Some(resume),
                            "independent_resume_cut".into(),
                        )],
                    });
                };
                if !material(self.port.service_inputs.as_ref(), &cut.cut_ref)? {
                    return Ok(g_wait(
                        native.reader,
                        position,
                        Some(resume),
                        "raw_resume_cut_missing".into(),
                    ));
                }
                let InputRef::L1(control) = &native.record.input_ref else {
                    unreachable!("Reset validates the native input kind");
                };
                let detail = control
                    .resume_control()
                    .ok_or_else(|| problem("invalid native RESUME input"))?;
                check(
                    control.control_seq == cut.pair.control_seq
                        && detail.transaction_hash == cut.pair.tx_hash
                        && detail.set_log == cut.pair.cursor_set.log
                        && detail.signed_origin == cut.pair.signed_origin
                        && detail.target_height == cut.pair.target_height,
                    "native RESUME input differs from the named L1 pair",
                )?;
                let basis = &cut.basis;
                check(
                    basis.digest == digest
                        && basis.target.anchor.block.height == target
                        && basis.genesis == *native.before.genesis
                        && basis.blocks.len() == native.after.entries.len(),
                    "committed Reset differs from the exact named derivation cut",
                )?;
                let common = entries
                    .iter()
                    .zip(&basis.blocks)
                    .take_while(|(old, new)| old.block.native_hash == new.native_hash)
                    .count();
                check(
                    entries[..common] == native.after.entries[..common]
                        && native.after.entries[common..]
                            .iter()
                            .zip(&basis.blocks[common..])
                            .all(|(entry, block)| {
                                entry.block == *block
                                    && entry.position == *position
                                    && entry.source
                                        == (GlobalSource::Derived {
                                            resume_position: resume,
                                            height: height(entry),
                                        })
                            }),
                    "native Reset changed common provenance or differs from the new cut suffix",
                )?;
                let mut projected = rows[..common].to_vec();
                projected.extend(
                    native.after.entries[common..]
                        .iter()
                        .map(|entry| make_row(at, entry, &cut.cut_ref, &cut.cut_ref)),
                );
                GChange::Replace {
                    resume_position: resume,
                    cut_ref: cut.cut_ref.clone(),
                    old_prefix_ref: self.store.record("live-g-prefix", &rows)?,
                    new_prefix_ref: self.store.record("live-g-prefix", &projected)?,
                }
            }
        };
        let replay_ref = self.store.record(
            "live-g-replay",
            &GReplay {
                raw_replay_ref: self.store.record(
                    "live-g-record-binding",
                    &json!({
                        "native_ref":native.replay_ref,"record":record_value(native.record),
                    }),
                )?,
                control_coverage: native.control_coverage,
            },
        )?;
        let commit = GCommit {
            reader: native.reader,
            previous: native.before.pc.cloned(),
            position: position.clone(),
            before_branch: native.before_branch,
            after_branch: native.after_branch,
            cid: native.cid,
            change,
            replay_ref,
        };
        let outputs = self
            .port
            .delivery(at, DeliveryInput::GCommitted(commit.clone()));
        if let Err(error) = &outputs
            && let Some(ReadError::Wait(reason)) = error.downcast_ref::<ReadError>()
        {
            return Ok(g_wait(native.reader, position, None, reason.clone()));
        }
        // If an audit write failed after application, replay the same projection on retry.
        if outputs.is_ok() || self.port.sources[&native.reader].selected().2 == Some(position) {
            self.projections.insert(
                key,
                Projection {
                    binding,
                    record: native.record.clone(),
                    commit: commit.clone(),
                },
            );
        }
        let outputs = outputs?;
        if native.reader == ReaderId::GfrA {
            self.observe_capability_g(
                &commit,
                native.record,
                native
                    .after
                    .entries
                    .last()
                    .map_or(native.after.genesis.anchor.block.height, height),
            );
        }
        Ok(GStep {
            commit: Some(commit),
            outputs,
        })
    }
}

enum ChainChange {
    Lifecycle,
    Append,
    Replace {
        position: L1Position,
        target: u64,
        digest: Hash32,
    },
}

fn chain_change(native: &NativeGCommit<'_>) -> PortResult<ChainChange> {
    let position = &native.record.position;
    check(
        match (&native.record.input_ref, &position.index, position.kind) {
            (
                InputRef::L1(control),
                ReplayIndex::L1(at),
                ReplayKind::Force | ReplayKind::Resume,
            ) => {
                control.position == *at
                    && control.kind == position.kind
                    && *at <= native.control_coverage
            }
            (InputRef::Expire(h), ReplayIndex::Height(idx), ReplayKind::Expire) => h == idx,
            (InputRef::SessionEnd(session), ReplayIndex::Session(idx), ReplayKind::SessionEnd) => {
                session == idx
            }
            (InputRef::Espresso(q), ReplayIndex::Espresso(idx), ReplayKind::Espresso) => q == idx,
            _ => false,
        },
        "native replay input and actual position disagree",
    )?;
    let before = native.before.entries;
    let after = native.after.entries;
    let mut appended = 0;
    let mut reset = None;
    for effect in &native.record.effects {
        match effect {
            ReplayEffect::Append {
                first,
                last,
                source,
            } => {
                let count = last
                    .checked_sub(*first)
                    .and_then(|delta| delta.checked_add(1))
                    .ok_or_else(|| problem("invalid native Append range"))?;
                let start = before.len() + appended;
                let end = start
                    .checked_add(usize::try_from(count)?)
                    .ok_or_else(|| problem("Append range overflow"))?;
                let rows = after
                    .get(start..end)
                    .ok_or_else(|| problem("native Append range outside selected prefix"))?;
                check(
                    height(&rows[0]) == *first
                        && height(rows.last().unwrap()) == *last
                        && rows
                            .iter()
                            .all(|row| &row.source == source && row.position == *position),
                    "native committed Append effects and entries differ",
                )?;
                appended += rows.len();
            }
            ReplayEffect::Reset {
                resume_position,
                target_height,
                cut_digest,
            } => {
                check(
                    reset.is_none()
                        && position.kind == ReplayKind::Resume
                        && position.index == ReplayIndex::L1(*resume_position)
                        && matches!(&native.record.input_ref, InputRef::L1(control)
                        if control.position == *resume_position && control.kind == ReplayKind::Resume)
                        && *resume_position <= native.control_coverage,
                    "native Reset is not backed by this committed L1 control",
                )?;
                reset = Some(ChainChange::Replace {
                    position: *resume_position,
                    target: *target_height,
                    digest: *cut_digest,
                });
            }
            ReplayEffect::Duty { .. } => {}
        }
    }
    if let Some(reset) = reset {
        check(
            appended == 0 && native.regional.is_empty(),
            "native Reset carries unexpected Append provenance",
        )?;
        return Ok(reset);
    }
    check(
        before.len() + appended == after.len() && after.starts_with(before),
        "native non-reset step changed previously selected rows",
    )?;
    check(
        native.regional.iter().enumerate().all(|(idx, item)| {
            native.regional[..idx].iter().all(|old| old.key != item.key)
                && after[before.len()..]
                    .iter()
                    .any(|row| row.source == GlobalSource::Regional(item.key.clone()))
        }),
        "duplicate or unrelated regional admission provenance",
    )?;
    Ok(if appended == 0 {
        ChainChange::Lifecycle
    } else {
        ChainChange::Append
    })
}

fn record_value(record: &ReplayRecord) -> Value {
    let input = match &record.input_ref {
        InputRef::L1(control) => {
            json!({"l1":control.position,"kind":control.kind,"seq":control.control_seq,"bytes":control.source_bytes})
        }
        InputRef::Espresso(q) => json!({"espresso":q}),
        InputRef::Expire(h) => json!({"expire":h}),
        InputRef::SessionEnd(session) => json!({"session_end":session}),
    };
    let effects = record.effects.iter().map(|effect| match effect {
        ReplayEffect::Append {first,last,source} =>
            json!({"append":[first,last],"source":match source {
                GlobalSource::Regional(key) => json!({"regional":key}),
                GlobalSource::Derived {resume_position,height} => json!({"derived":resume_position,"height":height}),
            }}),
        ReplayEffect::Reset {resume_position,target_height,cut_digest} =>
            json!({"reset":resume_position,"target_height":target_height,"cut_digest":cut_digest}),
        ReplayEffect::Duty {before,after} => json!({"duty":[tail_value(before),tail_value(after)]}),
    }).collect::<Vec<_>>();
    json!({"position":record.position,"input":input,"effects":effects,"events":record.events})
}

fn tail_value(tail: &Tail) -> Value {
    match tail {
        Tail::Next(descriptor) => json!({"next":descriptor}),
        Tail::Pending(boundary) => json!({"pending":boundary}),
        Tail::Halt { boundary, anchor } => json!({"halt":boundary,"anchor":anchor}),
    }
}

fn material(bytes: &dyn DeliveredBytes, reference: &FileRef) -> PortResult<bool> {
    match bytes.read(reference) {
        Ok(_) => Ok(true),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn g_wait(
    reader: ReaderId,
    position: &ReplayPosition,
    l1: Option<L1Position>,
    reason: String,
) -> GStep {
    GStep {
        commit: None,
        outputs: vec![wait(reader, Some(position.clone()), l1, reason)],
    }
}

fn commit_binding(at: Delivery, native: &NativeGCommit<'_>) -> PortResult<Vec<u8>> {
    // A native hash links the full verified prefix; the raw replay ref binds its provenance.
    let chain = |view: &ChainView<'_>| {
        (
            view.entries.len(),
            view.entries.last().map(|e| e.block.native_hash),
            view.genesis.native_hash,
        )
    };
    Ok(serde_json::to_vec(&json!({
        "event_id":at.event_id,"producer_seq":at.producer_seq,"produced_tick_us":at.produced_tick_us,
        "before":chain(&native.before),"after":chain(&native.after),"previous":native.before.pc,
        "before_branch":native.before_branch,"after_branch":native.after_branch,"cid":native.cid,
        "replay_ref":native.replay_ref,"coverage":native.control_coverage,"regional":native.regional,
    }))?)
}

fn make_row(at: Delivery, entry: &ChainEntry, source: &FileRef, ancestry: &FileRef) -> GRow {
    GRow::new(
        entry,
        RowAcceptance {
            height: height(entry),
            accept_seq: at.producer_seq,
            accepted_us: at.produced_tick_us,
            source_ref: source.clone(),
            physical_ancestry_ref: ancestry.clone(),
        },
    )
}

fn height(entry: &ChainEntry) -> u64 {
    entry.block.virtual_block.metadata.height
}

fn service_wait(role: BatchService, reason: String) -> DownstreamOutput {
    let reader = match role {
        BatchService::Batcher => ReaderId::GfrA,
        BatchService::Certifier => ReaderId::Certifier,
    };
    wait(reader, None, None, reason)
}

fn wait(
    reader: ReaderId,
    g: Option<ReplayPosition>,
    l1: Option<L1Position>,
    reason: String,
) -> DownstreamOutput {
    DownstreamOutput::Wait(Wait {
        reader,
        next_gfr_position: g,
        l1_position: l1,
        missing: vec![reason],
    })
}
