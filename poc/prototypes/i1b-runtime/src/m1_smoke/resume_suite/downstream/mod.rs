//! RESUME v1 batch delivery and independently fed derivation readers.

mod evidence;
pub mod live;
pub use live::capability;
mod reader;
mod source;

pub use evidence::ArtifactStore;
pub use reader::{Capabilities, DerivedPrefix};
pub use source::{GReplay, GRow, GRowSource, RowAcceptance};

use super::{PortResult, api::*};
use crate::m1_smoke::{
    check, checked,
    force_suite::{
        delivery::{
            BatchPreparation, BatcherBoundaryEvidence, Delivery as BatchDelivery, PreparedBatch,
        },
        delivery_source::SOURCE_ID,
        types::L1EnqueueStatus,
    },
    problem,
};
use batch_services::{
    ServiceConfig,
    accepted_view::{CurrentCursor, ReadError, VerifiedDaObject},
    batcher::JobTerminal,
    crypto::{SigningKey, hex},
    frame::MAX_BATCH_RECORDS,
    transaction::LegacyTerms,
};
use l1_adapter::Config;
use live::old_batch_drain::{MAX_OLD_BATCH_RECORDS, OldBatchDrain};
use live::{BatcherBoundary, BatcherBoundaryPhase, BatcherBoundaryTarget};
use poc_core::fixture::ValidatedDepFixture;
use poc_derivation::{Derivation, DerivationConfig, VerifiedInputs};
use poc_types::domain::{DepFixture, PublicConfig};
use reader::{Reader, hash};
use serde_json::{Value, json};
use source::GSource;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    rc::Rc,
};

pub struct DownstreamConfig {
    pub artifacts: ArtifactStore,
    pub driver: Config,
    pub l1_genesis: Hash32,
    pub config: PublicConfig,
    pub genesis: ExecutionAnchor,
    pub dep: DepFixture,
    /// The same frozen profile value passed to governance and the independent checker.
    pub sequence_window_blocks: u64,
    pub readers: BTreeMap<ReaderId, String>,
    pub batching: Option<BatchingConfig>,
}

pub struct BatchingConfig {
    pub service: ServiceConfig,
    pub batcher_reader: String,
    pub certifier_reader: String,
    pub batcher_g: ReaderId,
    pub certifier_g: ReaderId,
    pub submitter_key: SigningKey,
    pub certifier_key: SigningKey,
    pub da_key: SigningKey,
    pub initial_terms: LegacyTerms,
}

impl BatchingConfig {
    pub const SOURCE: &'static str = SOURCE_ID;
}

pub struct Downstream {
    artifacts: ArtifactStore,
    readers: BTreeMap<ReaderId, Reader>,
    inputs: BTreeMap<ReaderId, Rc<dyn DeliveredBytes>>,
    service_inputs: Rc<dyn DeliveredBytes>,
    sources: BTreeMap<ReaderId, GSource>,
    batch: Option<BatchPort>,
    sequence_window_blocks: u64,
}

impl Downstream {
    pub fn open(config: DownstreamConfig) -> PortResult<Self> {
        let DownstreamConfig {
            artifacts,
            driver,
            l1_genesis,
            config,
            genesis,
            dep,
            sequence_window_blocks,
            readers: names,
            batching,
        } = config;
        let required = [
            ReaderId::DA,
            ReaderId::DB,
            ReaderId::Signer0,
            ReaderId::Signer1,
            ReaderId::Signer2,
        ];
        let mut unique = BTreeSet::new();
        check(
            required.iter().all(|id| names.contains_key(id))
                && names.iter().all(|(id, name)| {
                    (*id == ReaderId::Certifier || required.contains(id))
                        && !name.is_empty()
                        && unique.insert(name.clone())
                }),
            "RS03 requires five independently named D readers",
        )?;
        let validated_dep = checked(ValidatedDepFixture::load(&config, dep.clone()))?;
        let derivation = checked(DerivationConfig::new(
            config.clone(),
            sequence_window_blocks,
        ))?;
        let readers = names
            .into_iter()
            .map(|(id, name)| {
                Ok((
                    id,
                    Reader::open(
                        id,
                        name,
                        derivation.clone(),
                        genesis.clone(),
                        validated_dep.clone(),
                        &driver,
                        l1_genesis,
                    )?,
                ))
            })
            .collect::<PortResult<BTreeMap<_, _>>>()?;
        let sources = [ReaderId::GfrA, ReaderId::GfrB, ReaderId::Certifier]
            .into_iter()
            .filter(|&id| id != ReaderId::Certifier || readers.contains_key(&id))
            .map(|id| {
                Ok((
                    id,
                    GSource::new(config.clone(), genesis.clone(), dep.clone())?,
                ))
            })
            .collect::<PortResult<BTreeMap<_, _>>>()?;
        let batch = if let Some(batch) = batching {
            check(
                batch.batcher_g != batch.certifier_g
                    && sources.contains_key(&batch.batcher_g)
                    && sources.contains_key(&batch.certifier_g)
                    && driver.readers.contains(&batch.batcher_reader)
                    && driver.readers.contains(&batch.certifier_reader),
                "invalid RS03 batch role routing",
            )?;
            Some(BatchPort::open(&artifacts, batch, l1_genesis)?)
        } else {
            None
        };
        let service_inputs: Rc<dyn DeliveredBytes> = Rc::new(artifacts.clone());
        let inputs = readers
            .keys()
            .map(|&id| (id, service_inputs.clone()))
            .collect();
        Ok(Self {
            artifacts,
            readers,
            inputs,
            service_inputs,
            sources,
            batch,
            sequence_window_blocks,
        })
    }

    /// Register role-specific resolvers when the Hub enforces delivery-level read permissions.
    pub fn bind_reader_bytes(
        &mut self,
        reader: ReaderId,
        bytes: Rc<dyn DeliveredBytes>,
    ) -> PortResult<()> {
        check(self.readers.contains_key(&reader), "unknown RS03 reader")?;
        self.inputs.insert(reader, bytes);
        Ok(())
    }

    pub fn bind_service_bytes(&mut self, bytes: Rc<dyn DeliveredBytes>) {
        self.service_inputs = bytes;
    }

    pub fn sequence_window_blocks(&self) -> u64 {
        self.sequence_window_blocks
    }

    pub fn historical_cut(&self, reader: ReaderId, position: L1Position) -> Option<&HistoricalCut> {
        self.readers.get(&reader)?.cut(position)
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
        self.readers
            .get_mut(&reader)
            .ok_or_else(|| problem("unknown named D reader"))?
            .recovery_context(operate)
    }

    pub fn native_hash_at(&self, reader: ReaderId, height: u64) -> Option<Hash32> {
        self.readers.get(&reader)?.native_hash_at(height)
    }

    pub fn observe_capabilities(
        &mut self,
        at: Delivery,
        input: Capabilities,
    ) -> PortResult<DeliveryView> {
        validate_delivery(at)?;
        let bytes = self
            .inputs
            .get(&input.reader)
            .ok_or_else(|| problem("unknown capability reader"))?;
        self.readers
            .get_mut(&input.reader)
            .expect("registered reader")
            .capabilities(at, input, bytes.as_ref())
    }

    /// Use the existing m4-driver executable as the isolated batch process. Start this
    /// before the first delivery poll. The key is sent only on a private child pipe.
    pub fn enable_batcher_process(
        &mut self,
        at: Delivery,
        m4_driver: PathBuf,
        submitter_key: [u8; 32],
    ) -> PortResult<FileRef> {
        validate_delivery(at)?;
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| problem("RS03 batching is not configured"))?;
        let receipt = batch
            .delivery
            .enable_batcher_process(m4_driver, submitter_key)?;
        self.artifacts
            .record("batcher-process", &json!({"delivery":at,"process":receipt}))
    }

    /// The sole L1 driver issues this sealed value from the reader's named finalized prefix.
    /// Its read commands and replies belong in the Hub's evidence streams.
    pub fn observe_current_cursor(&mut self, cursor: CurrentCursor) -> PortResult<()> {
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| problem("RS03 batching is not configured"))?;
        batch.cursor(cursor)
    }

    /// The Hub obtains the initial real submitter nonce and owns the L1 transaction queue.
    pub fn set_transaction_terms(&mut self, terms: LegacyTerms) -> PortResult<()> {
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| problem("RS03 batching is not configured"))?;
        check(
            batch
                .delivery
                .reserved_terms()
                .is_none_or(|saved| saved == terms),
            "RS03 active batch has different durable transaction terms",
        )?;
        batch.terms = Some(terms);
        Ok(())
    }

    /// Fetches a verified DA object for Hub scheduling. Readers see it only on DerivationInput.
    pub fn retrieve_da(
        &mut self,
        at: Delivery,
        commitment: Hash32,
    ) -> PortResult<VerifiedDaObject> {
        validate_delivery(at)?;
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| problem("RS03 DA is not configured"))?;
        Ok(batch.delivery.retrieve_da(at.event_id, commitment)?)
    }
}

impl DownstreamPort for Downstream {
    fn delivery(
        &mut self,
        at: Delivery,
        input: DeliveryInput,
    ) -> PortResult<Vec<DownstreamOutput>> {
        validate_delivery(at)?;
        if let DeliveryInput::GCommitted(commit) = input {
            let support = match commit.reader {
                ReaderId::GfrA => ReaderId::DA,
                ReaderId::GfrB => ReaderId::DB,
                ReaderId::Certifier => ReaderId::Certifier,
                _ => return Err(problem("G commit does not come from a GFR delivery reader")),
            };
            let cut = match &commit.change {
                GChange::Replace {
                    resume_position, ..
                } => self
                    .readers
                    .get(&support)
                    .and_then(|reader| reader.cut(*resume_position)),
                _ => None,
            };
            if let GChange::Replace {
                resume_position, ..
            } = &commit.change
                && cut.is_none()
            {
                return Ok(vec![DownstreamOutput::Wait(Wait {
                    reader: commit.reader,
                    next_gfr_position: Some(commit.position),
                    l1_position: Some(*resume_position),
                    missing: vec!["independent_resume_cut".into()],
                })]);
            }
            return self
                .sources
                .get_mut(&commit.reader)
                .ok_or_else(|| problem("unregistered GFR delivery reader"))?
                .apply(
                    at,
                    commit,
                    cut,
                    &self.artifacts,
                    self.service_inputs.as_ref(),
                );
        }
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| problem("RS03 batching is not configured"))?;
        match input {
            DeliveryInput::GCommitted(_) => unreachable!("G commits handled above"),
            DeliveryInput::FinalizedL1 { block, block_ref } => {
                self.service_inputs.read(&block_ref)?;
                batch.receive(block)?;
                Ok(Vec::new())
            }
            DeliveryInput::EnqueueReceipt(receipt) => {
                batch.observe_enqueue(&receipt)?;
                Ok(vec![DownstreamOutput::Evidence(self.artifacts.record(
                    "batch-enqueue",
                    &json!({
                        "delivery":at,"receipt":receipt,
                    }),
                )?)])
            }
            DeliveryInput::Transaction(transaction) => {
                check(
                    transaction.lane == L1Lane::Batch,
                    "incorrect batch transaction lane",
                )?;
                self.service_inputs.read(&transaction.receipt_ref)?;
                Ok(vec![DownstreamOutput::Evidence(self.artifacts.record(
                    "batch-transaction",
                    &json!({
                        "delivery":at,"transaction":transaction,
                    }),
                )?)])
            }
            DeliveryInput::BatcherRunning(running) => {
                let reference = batch.change_process(at, running, &self.artifacts)?;
                Ok(vec![DownstreamOutput::Evidence(reference)])
            }
            DeliveryInput::CertifierRunning(running) => {
                batch.delivery.set_certifier_available(running);
                Ok(Vec::new())
            }
            DeliveryInput::DaWritable(writable) => {
                batch.delivery.set_da_writable(writable);
                Ok(Vec::new())
            }
            DeliveryInput::Poll => batch.poll(at, &self.sources, &self.artifacts),
        }
    }

    fn derive(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        input: DerivationInput,
    ) -> PortResult<Vec<DownstreamOutput>> {
        validate_delivery(at)?;
        let delivered = self
            .inputs
            .get(&reader)
            .ok_or_else(|| problem("unknown RS03 reader"))?;
        self.readers
            .get_mut(&reader)
            .expect("registered reader")
            .step(at, input, &self.artifacts, delivered.as_ref())
    }
}

struct ServiceFeed {
    name: String,
    prefix: Vec<FinalizedL1Block>,
    cursor: Option<CurrentCursor>,
}

struct BatchPort {
    delivery: BatchDelivery,
    batcher: ServiceFeed,
    certifier: ServiceFeed,
    batcher_g: ReaderId,
    certifier_g: ReaderId,
    terms: Option<LegacyTerms>,
    l1_genesis: Hash32,
    outbox: Option<PreparedBatch>,
    enqueue: Option<L1EnqueueReceipt>,
    boundary: Option<BatchBoundaryGate>,
    old_batch_drain: Option<OldBatchDrain>,
    pending_terminal: Option<PendingBatchTerminal>,
}

struct PendingBatchTerminal {
    at: Delivery,
    terminal: JobTerminal,
    tx: Option<Hash32>,
}

struct BatchBoundaryGate {
    target: BatcherBoundaryTarget,
    armed_at: Delivery,
    reached: Option<BatchBoundaryHit>,
}

struct BatchBoundaryHit {
    output: Option<BatcherBoundary>,
    at: Delivery,
    evidence: BatcherBoundaryEvidence,
    enqueue: Option<L1EnqueueReceipt>,
    stopped: Option<BoundaryProcess>,
    reopened: Option<BoundaryProcess>,
}

struct BoundaryProcess {
    at: Delivery,
    receipt: Value,
    reference: Option<FileRef>,
}

impl BoundaryProcess {
    fn record(&mut self, store: &ArtifactStore, running: bool) -> PortResult<FileRef> {
        if self.reference.is_none() {
            self.reference = Some(store.record(
                "batcher-process",
                &json!({"delivery":self.at,
                "available":running,"process":self.receipt}),
            )?);
        }
        Ok(self
            .reference
            .as_ref()
            .expect("archived Batcher transition")
            .clone())
    }
}

fn boundary_order(at: Delivery) -> (u64, u64, u64) {
    (at.delivered_tick_us, at.causal_wave, at.event_id)
}

impl BatchPort {
    fn open(store: &ArtifactStore, config: BatchingConfig, l1_genesis: Hash32) -> PortResult<Self> {
        let delivery = BatchDelivery::open(
            store.root(),
            config.service,
            &config.batcher_reader,
            &config.certifier_reader,
            config.submitter_key,
            config.certifier_key,
            config.da_key,
        )?;
        let feed = |name| ServiceFeed {
            name,
            prefix: Vec::new(),
            cursor: None,
        };
        Ok(Self {
            delivery,
            batcher: feed(config.batcher_reader),
            certifier: feed(config.certifier_reader),
            terms: Some(config.initial_terms),
            l1_genesis,
            batcher_g: config.batcher_g,
            certifier_g: config.certifier_g,
            outbox: None,
            enqueue: None,
            boundary: None,
            old_batch_drain: None,
            pending_terminal: None,
        })
    }

    fn arm_boundary(&mut self, at: Delivery, target: BatcherBoundaryTarget) -> PortResult<()> {
        if let Some(gate) = &self.boundary {
            return check(
                gate.target == target,
                "another X02 boundary is already armed",
            );
        }
        self.boundary = Some(BatchBoundaryGate {
            target,
            armed_at: at,
            reached: None,
        });
        Ok(())
    }

    fn pending_boundary(&self) -> Option<BatcherBoundaryTarget> {
        self.boundary
            .as_ref()
            .filter(|gate| gate.reached.is_none())
            .map(|gate| gate.target)
    }

    fn held_boundary(&self) -> Option<&BatchBoundaryHit> {
        self.boundary.as_ref()?.reached.as_ref()
    }

    fn reach_boundary(
        &mut self,
        at: Delivery,
        evidence: BatcherBoundaryEvidence,
        store: &ArtifactStore,
    ) -> PortResult<BatcherBoundary> {
        let gate = self.boundary.as_mut().expect("armed X02 boundary");
        check(
            gate.reached.is_none() && boundary_order(at) > boundary_order(gate.armed_at),
            "X02 boundary was already reached or predates its request",
        )?;
        gate.reached = Some(BatchBoundaryHit {
            output: None,
            at,
            evidence,
            enqueue: self.enqueue.clone(),
            stopped: None,
            reopened: None,
        });
        Ok(self
            .persist_boundary(store)?
            .expect("newly reached X02 boundary")
            .clone())
    }

    fn persist_boundary(&mut self, store: &ArtifactStore) -> PortResult<Option<&BatcherBoundary>> {
        let Some(gate) = self.boundary.as_mut() else {
            return Ok(None);
        };
        let Some(hit) = gate.reached.as_mut() else {
            return Ok(None);
        };
        if hit.output.is_none() {
            let evidence = &hit.evidence;
            let journal_ref =
                store.record_bytes("x02-batcher-journal", "json", &evidence.journal_bytes)?;
            let reference = store.record("x02-batcher-boundary", &json!({"armed_at":gate.armed_at,
                "delivery":hit.at,"target":gate.target,"batcher":evidence,"journal_ref":journal_ref,"enqueue":hit.enqueue}))?;
            hit.output = Some(BatcherBoundary {
                target: gate.target,
                pid: evidence.pid,
                job_id: evidence.job_id,
                tx_hash: evidence.tx_hash,
                nonce: evidence.nonce,
                evidence_ref: reference,
            });
        }
        Ok(hit.output.as_ref())
    }

    fn change_process(
        &mut self,
        at: Delivery,
        running: bool,
        store: &ArtifactStore,
    ) -> PortResult<FileRef> {
        let Some(hit) = self
            .boundary
            .as_mut()
            .and_then(|gate| gate.reached.as_mut())
        else {
            let receipt = self.delivery.set_batcher_running(running)?;
            return store.record(
                "batcher-process",
                &json!({"delivery":at,"available":running,"process":receipt}),
            );
        };
        check(
            hit.output.is_some(),
            "X02 boundary evidence is not yet durable",
        )?;
        let after = if running {
            let stopped = hit
                .stopped
                .as_mut()
                .ok_or_else(|| problem("X02 requires exit before reopen"))?;
            stopped.record(store, false)?;
            stopped.at
        } else {
            check(
                hit.reopened.is_none(),
                "X02 must continue before another exit",
            )?;
            hit.at
        };
        check(
            boundary_order(at) > boundary_order(after),
            "X02 process action is out of order",
        )?;
        let slot = if running {
            &mut hit.reopened
        } else {
            &mut hit.stopped
        };
        if let Some(saved) = slot {
            return saved.record(store, running);
        }
        let receipt = self.delivery.set_batcher_running(running)?;
        match receipt["event"].as_str() {
            Some("exited") if !running => {
                check(
                    receipt["pid"] == hit.evidence.pid
                        && receipt["journal_hash"] == json!(hit.evidence.journal_hash)
                        && receipt["stopped_by_request"] == true,
                    "X02 exit differs from the matched live child and journal",
                )?;
            }
            Some("opened") if running => {
                check(
                    receipt["pid"]
                        .as_u64()
                        .is_some_and(|pid| pid != u64::from(hit.evidence.pid))
                        && receipt["journal_hash"] == json!(hit.evidence.journal_hash),
                    "X02 child did not reopen the matched journal after exit",
                )?;
            }
            _ => {
                return Err(problem(
                    "X02 process did not perform the requested transition",
                ));
            }
        }
        slot.insert(BoundaryProcess {
            at,
            receipt,
            reference: None,
        })
        .record(store, running)
    }

    fn resume_boundary(&mut self, at: Delivery, store: &ArtifactStore) -> PortResult<FileRef> {
        let hit = self
            .held_boundary()
            .ok_or_else(|| problem("no reached X02 boundary"))?;
        let (Some(stopped), Some(reopened)) = (&hit.stopped, &hit.reopened) else {
            return Err(problem(
                "X02 resume requires the verified child exit and reopen",
            ));
        };
        check(
            boundary_order(at) > boundary_order(reopened.at),
            "X02 continuation must follow reopen",
        )?;
        let (Some(stopped), Some(reopened)) = (&stopped.reference, &reopened.reference) else {
            return Err(problem(
                "X02 process transition evidence has not been archived",
            ));
        };
        let reference = store.record(
            "x02-batcher-continued",
            &json!({"delivery":at,
            "boundary":hit.output.as_ref().expect("recorded X02 boundary").evidence_ref,"stopped":stopped,"opened":reopened}),
        )?;
        self.boundary = None;
        Ok(reference)
    }

    fn feed(&mut self, name: &str) -> PortResult<&mut ServiceFeed> {
        if name == self.batcher.name {
            return Ok(&mut self.batcher);
        }
        check(name == self.certifier.name, "unknown batch service reader")?;
        Ok(&mut self.certifier)
    }

    fn receive(&mut self, finalized: FinalizedL1Block) -> PortResult<()> {
        let (block, parent) = inbox_block(&finalized)?;
        let l1_genesis = self.l1_genesis;
        let feed = self.feed(finalized.reader())?;
        let index = usize::try_from(block.height)?;
        match feed.prefix.get(index) {
            Some(old) => check(
                old.verified_block() == finalized.verified_block(),
                "batch service L1 prefix conflicts",
            ),
            None => {
                check(
                    index == feed.prefix.len(),
                    "batch service L1 prefix has a gap",
                )?;
                check(
                    match feed.prefix.last() {
                        Some(prev) => inbox_block(prev)?.0.hash == parent,
                        None => block.hash == l1_genesis,
                    },
                    "batch service finalized parent mismatch",
                )?;
                feed.prefix.push(finalized);
                Ok(())
            }
        }
    }

    fn cursor(&mut self, cursor: CurrentCursor) -> PortResult<()> {
        let feed = self.feed(cursor.reader())?;
        let block = feed
            .prefix
            .last()
            .ok_or_else(|| problem("sealed cursor precedes L1 delivery"))?;
        let write = &block.verified_block()["cursor_at_end"];
        check(
            block.height() == cursor.as_of()
                && block.domain() == cursor.domain()
                && write["cursor"] == serde_json::to_value(cursor.cursor())?
                && inbox_position(&write["written_at"])? == cursor.written_at(),
            "sealed cursor disagrees with delivered finalized block",
        )?;
        feed.cursor = Some(cursor);
        Ok(())
    }

    fn observe_enqueue(&mut self, receipt: &L1EnqueueReceipt) -> PortResult<()> {
        check(
            self.outbox
                .as_ref()
                .is_some_and(|outbox| outbox.tx_hash == receipt.tx_hash),
            "batch enqueue receipt does not name current outbox",
        )?;
        if let Some(old) = &self.enqueue {
            check(
                old.queue_seq == receipt.queue_seq,
                "same batch obtained another queue sequence",
            )?;
        }
        if let Some(drain) = &mut self.old_batch_drain {
            drain.note_enqueue(receipt);
        }
        self.enqueue = Some(receipt.clone());
        Ok(())
    }

    fn reconcile_outbox(
        &mut self,
        at: Delivery,
        store: &ArtifactStore,
    ) -> PortResult<Option<DownstreamOutput>> {
        if self.held_boundary().is_some() {
            return Ok(None);
        }
        if self.pending_terminal.is_none() {
            match self.delivery.reconcile(at.event_id, &self.batcher.prefix) {
                Ok(Some(terminal)) => {
                    self.pending_terminal = Some(PendingBatchTerminal {
                        at,
                        terminal,
                        tx: self.outbox.as_ref().map(|outbox| outbox.tx_hash),
                    })
                }
                Ok(None) | Err(ReadError::Wait(_)) => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
        let pending = self
            .pending_terminal
            .as_ref()
            .expect("observed Batcher terminal");
        let reference = store.record(
            "batch-terminal",
            &json!({
                "delivery":pending.at,"terminal":pending.terminal,"tx_hash":pending.tx,
            }),
        )?;
        let pending = self
            .pending_terminal
            .take()
            .expect("archived Batcher terminal");
        if let Some(drain) = &mut self.old_batch_drain {
            drain.note_terminal(pending.tx, pending.terminal, reference.clone());
        }
        self.outbox = None;
        self.enqueue = None;
        self.terms = None;
        Ok(Some(DownstreamOutput::Evidence(reference)))
    }

    fn poll(
        &mut self,
        at: Delivery,
        sources: &BTreeMap<ReaderId, GSource>,
        store: &ArtifactStore,
    ) -> PortResult<Vec<DownstreamOutput>> {
        let mut output = Vec::new();
        if self.held_boundary().is_some() {
            return Ok(vec![DownstreamOutput::Wait(Wait {
                reader: self.batcher_g,
                next_gfr_position: None,
                l1_position: None,
                missing: vec!["batcher_boundary_held_for_restart".into()],
            })]);
        }
        if let Some(gate) = &self.boundary {
            check(
                boundary_order(at) > boundary_order(gate.armed_at),
                "X02 poll predates its arm",
            )?;
        }
        if let Some(terminal) = self.reconcile_outbox(at, store)? {
            return Ok(vec![terminal]);
        }
        let Some(batch_cursor) = self.batcher.cursor.as_ref().filter(|cursor| {
            self.batcher
                .prefix
                .last()
                .is_some_and(|block| block.height() == cursor.as_of())
        }) else {
            return Ok(output);
        };
        let cert_cursor = self.certifier.cursor.as_ref().filter(|cursor| {
            self.certifier
                .prefix
                .last()
                .is_some_and(|block| block.height() == cursor.as_of())
        });
        let old_selected = if let Some(drain) = &self.old_batch_drain {
            match drain.can_prepare(
                batch_cursor,
                &sources[&self.batcher_g],
                &sources[&self.certifier_g],
                self.outbox.as_ref(),
            )? {
                Ok(selected) => selected,
                Err(reason) => {
                    return Ok(vec![DownstreamOutput::Wait(Wait {
                        reader: self.batcher_g,
                        next_gfr_position: None,
                        l1_position: Some(batch_cursor.written_at()),
                        missing: vec![reason.into()],
                    })]);
                }
            }
        } else {
            false
        };
        let Some(terms) = self.delivery.reserved_terms().or(self.terms) else {
            return Ok(output);
        };
        let target = self.pending_boundary().filter(|target| {
            target.phase != BatcherBoundaryPhase::SignedUnsent || self.outbox.is_none()
        });
        match self.delivery.prepare_until(
            at.event_id,
            at.delivered_tick_us,
            batch_cursor,
            cert_cursor,
            &sources[&self.batcher_g].source,
            &sources[&self.certifier_g].source,
            terms,
            target,
            if old_selected {
                MAX_OLD_BATCH_RECORDS
            } else {
                MAX_BATCH_RECORDS
            },
        ) {
            Ok(BatchPreparation::Boundary(evidence)) => {
                let hit = self.reach_boundary(at, evidence, store)?;
                output.push(DownstreamOutput::Evidence(hit.evidence_ref));
            }
            Ok(BatchPreparation::Progress(Some(batch))) => {
                if old_selected
                    && let Some(reference) = self
                        .old_batch_drain
                        .as_mut()
                        .expect("authorized old batch")
                        .note_prepared(at, &batch, &sources[&self.batcher_g], store)?
                {
                    output.push(DownstreamOutput::Evidence(reference));
                }
                if batch.prev_written_at != batch_cursor.written_at() {
                    self.outbox = Some(batch);
                    output.push(DownstreamOutput::Evidence(store.record(
                        "batch-wait",
                        &json!({
                            "delivery":at,"reason":"superseded_prev_reconcile_original",
                            "batcher_cursor":batch_cursor,"enqueue":self.enqueue,
                        }),
                    )?));
                    return Ok(output);
                }
                let release = self.outbox.as_ref() != Some(&batch)
                    || self
                        .enqueue
                        .as_ref()
                        .is_none_or(|r| r.status == L1EnqueueStatus::Unknown);
                if release {
                    output.push(DownstreamOutput::Batch(TxIntent {
                        lane: L1Lane::Batch,
                        action_id: hex(batch.job_id.as_bytes()).trim_start_matches("0x").into(),
                        raw_tx_ref: batch.raw_tx_ref.clone(),
                        tx_hash: batch.tx_hash,
                        nonce: batch.nonce,
                        request_or_job_ref: batch.job_ref.clone(),
                    }));
                }
                self.outbox = Some(batch);
            }
            Ok(BatchPreparation::Progress(None)) => {}
            Err(ReadError::Wait(reason)) => {
                output.push(DownstreamOutput::Wait(Wait {
                    reader: self.batcher_g,
                    next_gfr_position: None,
                    l1_position: None,
                    missing: vec![reason.clone()],
                }));
                output.push(DownstreamOutput::Evidence(store.record(
                    "batch-wait",
                    &json!({
                        "delivery":at,"reason":reason,"batcher_cursor":batch_cursor,
                    }),
                )?));
            }
            Err(error) => return Err(error.into()),
        }
        Ok(output)
    }
}

fn validate_delivery(at: Delivery) -> PortResult<()> {
    check(
        at.event_id != 0 && at.delivered_tick_us >= at.produced_tick_us,
        "invalid Hub delivery coordinate",
    )
}

fn inbox_block(block: &FinalizedL1Block) -> PortResult<(L1BlockRef, Hash32)> {
    Ok((
        L1BlockRef {
            height: block.height(),
            hash: hash(&block.raw_block()["hash"])?,
        },
        hash(&block.raw_block()["parentHash"])?,
    ))
}

fn inbox_position(value: &Value) -> PortResult<L1Position> {
    let field = |key| {
        value[key]
            .as_u64()
            .ok_or_else(|| problem("invalid position in verified L1 material"))
    };
    Ok(L1Position {
        block: field("block")?,
        tx: field("tx")?,
        log: field("log")?,
    })
}

#[cfg(test)]
mod rs03_delivery;

#[cfg(test)]
mod rs03_t11;
