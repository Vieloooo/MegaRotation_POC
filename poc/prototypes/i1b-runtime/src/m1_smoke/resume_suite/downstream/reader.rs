use super::{
    super::{PortResult, api::*},
    ArtifactStore, inbox_block, inbox_position,
};
use crate::m1_smoke::{check, checked, m4, problem};
use batch_services::{accepted_view::AcceptedRecord, frame};
use l1_adapter::Config;
use poc_core::fixture::ValidatedDepFixture;
use poc_derivation::{
    Checkpoint, Derivation, DerivationCause, DerivationConfig, DerivedItem, GatewaySource,
    InputPoint, Outcome, Step, VerifiedInputs, WaitReason,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// A content-addressed D prefix. Following previous links yields rows back to genesis.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedPrefix {
    pub reader: ReaderId,
    pub previous: Option<FileRef>,
    pub genesis: Option<ExecutionAnchor>,
    pub rows: Vec<DerivedItem>,
}

struct ReceivedBlock {
    identity: L1BlockRef,
    parent: Hash32,
    reference: FileRef,
    block: FinalizedL1Block,
}

/// Jobs and capabilities are delivered independently of the D inputs. Bounds can be used
/// only against the L1 prefix named by the same observation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub reader: ReaderId,
    pub l1_prefix: L1BlockRef,
    pub pending_advance_bound: Option<u64>,
    pub pending_bound_through_block: Option<u64>,
    pub pending_jobs_ref: Option<FileRef>,
    pub l1_write_ready_ref: Option<FileRef>,
    pub batcher_ready_ref: Option<FileRef>,
    pub certifier_ready_ref: Option<FileRef>,
    pub da_ready_ref: Option<FileRef>,
}

enum ReaderOutput {
    View(DeliveryView),
    Cut(L1Position),
    Wait(Wait),
    Evidence(FileRef),
}

struct AppliedInput {
    identity: Hash32,
    producer_seq: u64,
    outputs: Vec<ReaderOutput>,
}

pub(crate) struct Reader {
    id: ReaderId,
    config: DerivationConfig,
    genesis: ExecutionAnchor,
    dep: ValidatedDepFixture,
    source: GatewaySource,
    d: Option<Derivation>,
    stopped: Option<Checkpoint>,
    before_cut: Option<L1Position>,
    before_cut_ready: bool,
    reopened_cut: bool,
    blocks: BTreeMap<u64, ReceivedBlock>,
    accepted: BTreeMap<Hash32, Vec<AcceptedRecord>>,
    da: BTreeMap<Hash32, FileRef>,
    paired: BTreeMap<L1Position, ResumePair>,
    cuts: BTreeMap<L1Position, HistoricalCut>,
    l1: Option<L1Tip>,
    cursor: Option<(u64, L1Position)>,
    d_tip: Option<ChainTip>,
    capabilities: Option<(u64, Capabilities)>,
    retry_da: BTreeSet<Hash32>,
    material_wait: Option<String>,
    applied: BTreeMap<u64, AppliedInput>,
}

impl Reader {
    pub(crate) fn open(
        id: ReaderId,
        name: String,
        config: DerivationConfig,
        genesis: ExecutionAnchor,
        dep: ValidatedDepFixture,
        driver: &Config,
        l1_genesis: Hash32,
    ) -> PortResult<Self> {
        let source = checked(GatewaySource::new(&config, driver, name, l1_genesis))?;
        Ok(Self {
            id,
            config,
            genesis,
            dep,
            source,
            d: None,
            stopped: None,
            before_cut: None,
            before_cut_ready: false,
            reopened_cut: false,
            blocks: BTreeMap::new(),
            accepted: BTreeMap::new(),
            da: BTreeMap::new(),
            paired: BTreeMap::new(),
            cuts: BTreeMap::new(),
            l1: None,
            cursor: None,
            d_tip: None,
            capabilities: None,
            retry_da: BTreeSet::new(),
            material_wait: None,
            applied: BTreeMap::new(),
        })
    }

    pub(crate) fn step(
        &mut self,
        at: Delivery,
        input: DerivationInput,
        store: &ArtifactStore,
        delivered: &dyn DeliveredBytes,
    ) -> PortResult<Vec<DownstreamOutput>> {
        if self.dispatch_held() {
            return Ok(vec![
                self.recovery_wait(
                    self.before_cut.filter(|_| {
                        self.before_cut_ready && !self.recovering() && !self.reopened_cut
                    }),
                ),
                DownstreamOutput::View(self.view()),
            ]);
        }
        use sha2::{Digest, Sha256};

        let binding = match &input {
            DerivationInput::FinalizedL1 { block, block_ref } => {
                json!(["l1", block.reader(), block.verified_block(), block_ref])
            }
            DerivationInput::DaBody {
                commitment,
                body_ref,
            } => json!(["da", commitment, body_ref]),
        };
        let identity = Hash32::new(Sha256::digest(serde_json::to_vec(&binding)?).into());
        if let Some(old) = self.applied.get(&at.event_id) {
            check(
                old.identity == identity && old.producer_seq == at.producer_seq,
                "same reader event id has conflicting inputs",
            )?;
            return Ok(old
                .outputs
                .iter()
                .map(|out| match out {
                    ReaderOutput::View(view) => DownstreamOutput::View(view.clone()),
                    ReaderOutput::Cut(position) => {
                        DownstreamOutput::Cut(Box::new(self.cuts[position].clone()))
                    }
                    ReaderOutput::Wait(wait) => DownstreamOutput::Wait(wait.clone()),
                    ReaderOutput::Evidence(reference) => {
                        DownstreamOutput::Evidence(reference.clone())
                    }
                })
                .collect());
        }
        let mut output = Vec::new();
        match input {
            DerivationInput::FinalizedL1 { block, block_ref } => {
                delivered.read(&block_ref)?;
                let (identity, parent) = inbox_block(&block)?;
                checked(self.source.receive_block(&block))?;
                if let Some(old) = self.blocks.get(&block.height()) {
                    check(
                        old.identity == identity,
                        "different sealed L1 block for reader",
                    )?;
                } else {
                    for accepted in block.accepted() {
                        self.accepted
                            .entry(accepted.commitment())
                            .or_default()
                            .push(accepted.clone());
                        self.retry_da.insert(accepted.commitment());
                    }
                    self.blocks.insert(
                        block.height(),
                        ReceivedBlock {
                            identity,
                            parent,
                            reference: block_ref,
                            block,
                        },
                    );
                }
            }
            DerivationInput::DaBody {
                commitment,
                body_ref,
            } => {
                let bytes = delivered.read(&body_ref)?;
                if let Err(error) = frame::verify_payload(commitment, &bytes) {
                    output.push(DownstreamOutput::Evidence(store.record(
                        "da-rejected",
                        &json!({
                            "reader":self.id,"commitment":commitment,"body_ref":body_ref,
                            "reason":error.to_string(),
                        }),
                    )?));
                } else {
                    if let Some(old) = self.da.get(&commitment) {
                        check(delivered.read(old)? == bytes, "conflicting DA body")?;
                    } else {
                        self.da.insert(commitment, body_ref);
                    }
                    self.retry_da.insert(commitment);
                }
            }
        }
        for key in self.retry_da.clone() {
            if let (Some(reference), Some(acceptances)) =
                (self.da.get(&key), self.accepted.get(&key))
            {
                let bytes = delivered.read(reference)?;
                for acceptance in acceptances {
                    let payload = acceptance.load_payload(Some(&bytes))?;
                    checked(self.source.receive_payload(payload))?;
                }
            }
            self.retry_da.remove(&key);
        }
        self.update_l1(store)?;
        self.advance(store, &mut output)?;
        output.push(DownstreamOutput::View(self.view()));
        let outputs = output
            .iter()
            .map(|out| match out {
                DownstreamOutput::View(view) => ReaderOutput::View(view.clone()),
                DownstreamOutput::Cut(cut) => ReaderOutput::Cut(cut.pair.resume_recorded),
                DownstreamOutput::Wait(wait) => ReaderOutput::Wait(wait.clone()),
                DownstreamOutput::Evidence(reference) => ReaderOutput::Evidence(reference.clone()),
                _ => unreachable!("derivation emits only views, cuts, waits and evidence"),
            })
            .collect();
        self.applied.insert(
            at.event_id,
            AppliedInput {
                identity,
                producer_seq: at.producer_seq,
                outputs,
            },
        );
        Ok(output)
    }

    fn update_l1(&mut self, store: &ArtifactStore) -> PortResult<()> {
        let mut next = match &self.l1 {
            Some(l1) => l1
                .block
                .height
                .checked_add(1)
                .ok_or_else(|| problem("L1 height overflow"))?,
            None => 0,
        };
        while let Some(received) = self.blocks.get(&next) {
            check(
                self.l1
                    .as_ref()
                    .is_none_or(|prev| received.parent == prev.block.hash),
                "noncontiguous named finalized L1 history",
            )?;
            let block = &received.block;
            let mut pairs = Vec::new();
            let events = block.verified_block()["events"]
                .as_array()
                .ok_or_else(|| problem("missing verified L1 events"))?;
            let mut cursor = self.cursor;
            for event in events {
                let write = match event["event"].as_str() {
                    Some("cursor_initialized") => &event["cursor"],
                    Some("cursor_advanced") => &event["batch"]["next"],
                    Some("cursor_set") => &event["next"],
                    _ => continue,
                };
                let height = number(&write["height"])?;
                cursor = Some((height, inbox_position(&event["position"])?));
            }
            for pair in block.overrides()? {
                let event = |kind: &str, position: L1Position| {
                    events
                        .iter()
                        .find(|event| {
                            event["event"] == kind
                                && inbox_position(&event["position"]).ok() == Some(position)
                        })
                        .ok_or_else(|| problem("exact RESUME event missing"))
                };
                let set = event("cursor_set", pair.set)?;
                let resume = event("resume", pair.resume)?;
                let receipt = block
                    .raw_receipts()
                    .get(usize::try_from(pair.set.tx)?)
                    .ok_or_else(|| problem("exact RESUME receipt missing"))?;
                let tx_hash = hash(&resume["position"]["tx_hash"])?;
                check(
                    hash(&set["position"]["tx_hash"])? == tx_hash
                        && hash(&receipt["transactionHash"])? == tx_hash
                        && hash(&receipt["blockHash"])? == received.identity.hash
                        && receipt["status"] == "0x1",
                    "RESUME and raw receipt identity differ",
                )?;
                let receipt_ref = store.record("receipts", receipt)?;
                pairs.push(ResumePair {
                    block: received.identity.clone(),
                    timestamp_s: number(&block.verified_block()["timestamp"])?,
                    tx_hash,
                    request_id: hash(&resume["request_id"])?,
                    control_seq: pair.control_seq,
                    cursor_set: pair.set,
                    resume_recorded: pair.resume,
                    cursor_set_rpc_log_index: number(&set["position"]["rpc_log_index"])?,
                    resume_rpc_log_index: number(&resume["position"]["rpc_log_index"])?,
                    prev_cursor: number(&set["old"]["height"])?,
                    target_height: number(&resume["height"])?,
                    signed_origin: number(&resume["origin"])?,
                    receipt_ref,
                });
            }
            let prefix_ref = store.record(
                "l1-prefix",
                &json!({
                    "reader":self.id,"block":received.identity,"input_ref":received.reference,
                    "previous":self.l1.as_ref().map(|tip| &tip.prefix_ref),"cursor":cursor,
                    "resume_pairs":pairs,
                }),
            )?;
            self.paired
                .extend(pairs.into_iter().map(|pair| (pair.resume_recorded, pair)));
            self.cursor = cursor;
            self.l1 = Some(L1Tip {
                block: received.identity.clone(),
                prefix_ref,
            });
            next = next
                .checked_add(1)
                .ok_or_else(|| problem("L1 height overflow"))?;
        }
        Ok(())
    }

    fn advance(
        &mut self,
        store: &ArtifactStore,
        output: &mut Vec<DownstreamOutput>,
    ) -> PortResult<()> {
        self.material_wait = None;
        let inputs = self.source.inputs();
        if self.d.is_none() {
            match Derivation::init(
                self.config.clone(),
                self.genesis.clone(),
                self.dep.clone(),
                &inputs,
            ) {
                Outcome::Ready(d) => self.d = Some(d),
                Outcome::Wait(wait) => {
                    output.push(DownstreamOutput::Wait(self.note_wait(wait)));
                    return Ok(());
                }
                Outcome::Reject(error) => return Err(problem(format!("{error:?}"))),
            }
        }
        let d = self.d.as_mut().expect("initialized D");

        let status = if let Some(set) = self.before_cut {
            loop {
                let next = d.next_position();
                if next == InputPoint::Log(set) {
                    if d.pending_batches_empty() {
                        break Outcome::Ready(());
                    }
                    // The native cursor names the next L1 log, but an earlier
                    // accepted record may still be the next executable action.
                    let probe = match Derivation::restore(
                        &d.checkpoint(),
                        self.config.clone(),
                        self.genesis.clone(),
                        self.dep.clone(),
                        &inputs,
                    ) {
                        Outcome::Ready(mut shadow) => shadow.step(&inputs),
                        Outcome::Wait(wait) => Outcome::Wait(wait),
                        Outcome::Reject(error) => Outcome::Reject(error),
                    };
                    match probe {
                        Outcome::Ready(Step::AcceptedRecord { .. }) => {}
                        Outcome::Ready(Step::CursorSet { position, .. }) if position == set => {
                            break Outcome::Ready(());
                        }
                        Outcome::Wait(wait) if wait.position == InputPoint::Log(set) => {
                            break Outcome::Ready(());
                        }
                        Outcome::Wait(wait) => break Outcome::Wait(wait),
                        Outcome::Reject(error) => break Outcome::Reject(error),
                        _ => {
                            return Err(problem(
                                "named D preview did not reach the selected CursorSet",
                            ));
                        }
                    }
                }
                if matches!(next, InputPoint::Log(later) if later > set)
                    || d.last_log().is_some_and(|last| last >= set)
                    || d.complete_frontier()
                        .is_some_and(|prior| prior.height >= set.block)
                {
                    return Err(problem("named D replay passed the selected CursorSet"));
                }
                match d.step(&inputs) {
                    Outcome::Ready(_) => {}
                    Outcome::Wait(wait) => break Outcome::Wait(wait),
                    Outcome::Reject(error) => break Outcome::Reject(error),
                }
            }
        } else {
            d.advance(&inputs).status
        };
        if let Outcome::Reject(error) = status {
            return Err(problem(format!("{error:?}")));
        }

        // Use the last published tip and cut positions rather than advance's transient delta.
        // A failed evidence write can be retried without dropping an already executed row.
        let begin = self
            .d_tip
            .as_ref()
            .map_or(0, |tip| tip.height - self.genesis.anchor.block.height);
        let rows = &d.derived_prefix()[usize::try_from(begin)?..];
        let mut next_tip = None;
        if self.d_tip.is_none() || !rows.is_empty() {
            let prefix_ref = store.record(
                "d-prefix",
                &DerivedPrefix {
                    reader: self.id,
                    previous: self.d_tip.as_ref().map(|tip| tip.prefix_ref.clone()),
                    genesis: self.d_tip.is_none().then(|| self.genesis.clone()),
                    rows: rows.to_vec(),
                },
            )?;
            let head = d.head();
            let origin = self
                .blocks
                .get(&head.anchor.block.origin)
                .ok_or_else(|| problem("derived head is missing its actual origin"))?;
            next_tip = Some(ChainTip {
                height: head.anchor.block.height,
                native_hash: head.native_hash,
                origin: origin.identity.clone(),
                post_state_root: head.state.root()?,
                prefix_ref,
            });
        }
        let mut next_cuts = Vec::new();
        for (&position, pair) in &self.paired {
            if self.cuts.contains_key(&position) {
                continue;
            }
            match d.derive_at_resume(position) {
                Outcome::Ready(cut) => {
                    let evidence = &cut.evidence;
                    check(
                        cut.cursor_set_position == pair.cursor_set
                            && cut.resume_position == pair.resume_recorded
                            && cut.target_height == pair.target_height
                            && evidence.including_block == pair.block
                            && evidence.transaction_hash == pair.tx_hash
                            && evidence.request_id == pair.request_id
                            && evidence.sequence == pair.control_seq
                            && evidence.cursor_set_rpc_log_index == pair.cursor_set_rpc_log_index
                            && evidence.resume_rpc_log_index == pair.resume_rpc_log_index,
                        "native D cut and exact RESUME receipt disagree",
                    )?;
                    let cut_ref = store.record("cuts", &cut)?;
                    let basis = m4::project_cut(&serde_json::to_vec(&cut)?)?;
                    next_cuts.push(HistoricalCut {
                        reader: self.id,
                        pair: pair.clone(),
                        cut,
                        basis,
                        cut_ref,
                    });
                }
                Outcome::Wait(_) => break,
                Outcome::Reject(error) => return Err(problem(format!("{error:?}"))),
            }
        }
        for cut in next_cuts {
            self.cuts.insert(cut.pair.resume_recorded, cut.clone());
            output.push(DownstreamOutput::Cut(Box::new(cut)));
        }
        if let Some(tip) = next_tip {
            self.d_tip = Some(tip);
        }
        if let Outcome::Wait(wait) = status {
            output.push(DownstreamOutput::Wait(self.note_wait(wait)));
        } else if let Some(set) = self.before_cut {
            self.before_cut_ready = true;
            self.material_wait = Some("named_d_before_cursor_set".into());
            output.push(self.recovery_wait(Some(set)));
        }
        Ok(())
    }

    fn note_wait(&mut self, wait: poc_derivation::Wait) -> Wait {
        let missing = match &wait.reason {
            WaitReason::Feature11AcceptedPayloadRequired { commitment } => {
                format!("accepted_da_missing:{commitment:?}")
            }
            other => format!("{other:?}"),
        };
        // Waiting for the first unseen future block is ordinary, passing no current
        // material failure to governance. Accepted DA and partial inputs bind the wait.
        let waiting_for_next = matches!(wait.position, InputPoint::BlockStart(height)
            if self.l1.as_ref().is_some_and(|tip| tip.block.height.checked_add(1) == Some(height))
                && self.blocks.last_key_value().is_some_and(|(&latest, _)| latest < height))
            && matches!(
                wait.reason,
                WaitReason::CompleteBlock(_)
                    | WaitReason::L1Header(_)
                    | WaitReason::CompleteWindow { .. }
            );
        if !waiting_for_next {
            self.material_wait = Some(missing.clone());
        }
        Wait {
            reader: self.id,
            next_gfr_position: None,
            l1_position: match wait.position {
                InputPoint::Log(position) => Some(position),
                _ => None,
            },
            missing: vec![missing],
        }
    }

    pub(crate) fn recovering(&self) -> bool {
        self.stopped.is_some()
    }

    pub(crate) fn dispatch_held(&self) -> bool {
        self.recovering() || self.reopened_cut || self.before_cut_ready
    }

    fn recovery_wait(&self, position: Option<L1Position>) -> DownstreamOutput {
        DownstreamOutput::Wait(Wait {
            reader: self.id,
            next_gfr_position: None,
            l1_position: position,
            missing: vec![
                if position.is_some() {
                    "named_d_before_cursor_set"
                } else {
                    "named_d_recovery_in_progress"
                }
                .into(),
            ],
        })
    }

    pub(crate) fn stage_before_cut(&mut self, set: L1Position) -> PortResult<()> {
        if self.before_cut == Some(set)
            && self.before_cut_ready
            && !self.recovering()
            && !self.reopened_cut
        {
            return Ok(());
        }
        check(
            !self.dispatch_held()
                && self.before_cut.is_none_or(|old| old == set)
                && !self.cuts.values().any(|cut| cut.pair.cursor_set == set)
                && self.d.as_ref().is_none_or(|d| {
                    d.last_log().is_none_or(|last| last < set)
                        && d.complete_frontier()
                            .is_none_or(|prior| prior.height < set.block)
                }),
            "D before-cut boundary conflicts with the named reader frontier",
        )?;
        self.before_cut = Some(set);
        self.before_cut_ready = false;
        Ok(())
    }

    pub(crate) fn resume_after_cut_boundary(
        &mut self,
        store: &ArtifactStore,
    ) -> PortResult<Vec<DownstreamOutput>> {
        check(
            self.reopened_cut && !self.recovering(),
            "D before-cut continuation requires an actually reopened engine",
        )?;
        self.before_cut = None;
        self.before_cut_ready = false;
        let mut output = Vec::new();
        // Preserve the continuation phase on failure so already executed Set work can flush.
        self.advance(store, &mut output)?;
        self.reopened_cut = false;
        output.push(DownstreamOutput::View(self.view()));
        Ok(output)
    }

    /// The exact accepted batch and opened DA used by the first recovered native child.
    pub(crate) fn first_recovered_batch(
        &self,
        resume: L1Position,
        position: L1Position,
        commitment: Hash32,
    ) -> PortResult<Option<(&AcceptedRecord, &DerivedItem, &FileRef)>> {
        let Some(cut) = self.cuts.get(&resume) else {
            return Ok(None);
        };
        let first = cut
            .pair
            .target_height
            .checked_add(1)
            .ok_or_else(|| problem("first recovered height overflow"))?;
        let accepted = self
            .blocks
            .get(&position.block)
            .and_then(|block| {
                block
                    .block
                    .accepted()
                    .iter()
                    .find(|row| row.position() == position)
            })
            .ok_or_else(|| problem("first batch lacks the named verified acceptance"))?;
        let set = self
            .blocks
            .get(&cut.pair.cursor_set.block)
            .and_then(|block| block.block.verified_block()["events"].as_array())
            .and_then(|events| {
                events.iter().find(|event| {
                    event["event"] == "cursor_set"
                        && inbox_position(&event["position"]).ok() == Some(cut.pair.cursor_set)
                })
            })
            .ok_or_else(|| problem("first batch lacks the named CursorSet source"))?;
        check(
            position > resume
                && accepted.commitment() == commitment
                && accepted.submission().first_height == first
                && accepted.submission().prev.height == cut.pair.target_height
                && serde_json::to_value(&accepted.submission().prev)? == set["next"],
            "first batch acceptance does not follow the named cut",
        )?;
        let (Some(d), Some(body_ref)) = (self.d.as_ref(), self.da.get(&commitment)) else {
            return Ok(None);
        };
        if self.d_tip.as_ref().is_none_or(|tip| tip.height < first) {
            return Ok(None);
        }
        let Some(item) = d
            .derived_prefix()
            .iter()
            .find(|row| row.state.metadata.height == first)
        else {
            return Ok(None);
        };
        if !matches!(item.cause, DerivationCause::AcceptedBatch {
            position: applied, commitment: applied_da, record_index: 0, substituted: false,
        } if applied == position && applied_da == commitment)
            || item.native_block.parent != cut.basis.target.native_hash
        {
            return Ok(None);
        }
        Ok(Some((accepted, item, body_ref)))
    }

    pub(crate) fn recovery_context<T>(
        &mut self,
        operate: impl FnOnce(
            &mut Option<Derivation>,
            &DerivationConfig,
            &ExecutionAnchor,
            &ValidatedDepFixture,
            &VerifiedInputs<'_>,
        ) -> PortResult<T>,
    ) -> PortResult<T> {
        let was_stopped = self.recovering();
        if let Some(set) = self.before_cut
            && !was_stopped
            && !self.reopened_cut
        {
            check(
                self.before_cut_ready
                    && self
                        .d
                        .as_ref()
                        .is_some_and(|d| d.next_position() == InputPoint::Log(set)),
                "named D has not reached the selected CursorSet",
            )?;
        }
        let expected = self
            .stopped
            .clone()
            .or_else(|| self.d.as_ref().map(Derivation::checkpoint))
            .ok_or_else(|| problem("the named D has no verified checkpoint"))?;
        let result = operate(
            &mut self.d,
            &self.config,
            &self.genesis,
            &self.dep,
            &self.source.inputs(),
        );
        if was_stopped && result.is_err() {
            self.d = None;
            return result;
        }
        match self.d.as_ref() {
            Some(restored) => {
                if restored.checkpoint() != expected {
                    self.d = None;
                    self.stopped = Some(expected);
                    self.invalidate_capabilities();
                    return Err(problem(
                        "restored D differs from the stopped named checkpoint",
                    ));
                }
                self.stopped = None;
                self.reopened_cut |= was_stopped && self.before_cut.is_some();
            }
            None => {
                self.stopped = Some(expected);
                self.reopened_cut = false;
                self.invalidate_capabilities();
            }
        }
        result
    }

    pub(crate) fn invalidate_capabilities(&mut self) {
        self.capabilities = None;
    }

    pub(crate) fn old_batch_drain_inputs(
        &self,
        block: &L1BlockRef,
        accepted: &AcceptedRecord,
    ) -> Option<(&FileRef, &FileRef)> {
        let own = self.blocks.get(&block.height)?;
        if &own.identity != block
            || !own.block.accepted().iter().any(|row| {
                row.position() == accepted.position()
                    && row.identity() == accepted.identity()
                    && row.submission() == accepted.submission()
            })
        {
            return None;
        }
        Some((&own.reference, self.da.get(&accepted.commitment())?))
    }

    pub(crate) fn verified_da_ref(&self, commitment: Hash32) -> Option<&FileRef> {
        self.da.get(&commitment)
    }

    pub(crate) fn capabilities(
        &mut self,
        at: Delivery,
        next: Capabilities,
        delivered: &dyn DeliveredBytes,
    ) -> PortResult<DeliveryView> {
        check(
            next.reader == self.id,
            "capability evidence delivered to a different reader",
        )?;
        let bound = next.pending_advance_bound.is_some();
        check(
            bound == next.pending_bound_through_block.is_some()
                && (!bound || next.pending_jobs_ref.is_some())
                && next
                    .pending_bound_through_block
                    .is_none_or(|through| through >= next.l1_prefix.height),
            "incomplete pending bound evidence",
        )?;
        check(
            self.blocks
                .get(&next.l1_prefix.height)
                .is_some_and(|block| block.identity == next.l1_prefix)
                && self
                    .l1
                    .as_ref()
                    .is_some_and(|tip| tip.block.height >= next.l1_prefix.height),
            "capability bound uses an unverified reader L1 prefix",
        )?;
        for reference in [
            &next.pending_jobs_ref,
            &next.l1_write_ready_ref,
            &next.batcher_ready_ref,
            &next.certifier_ready_ref,
            &next.da_ready_ref,
        ]
        .into_iter()
        .flatten()
        {
            delivered.read(reference)?;
        }
        if let Some((seq, prior)) = &self.capabilities
            && *seq == at.producer_seq
        {
            check(
                prior == &next,
                "same capability observation has conflicting evidence",
            )?;
        }
        if self
            .capabilities
            .as_ref()
            .is_none_or(|(seq, _)| *seq < at.producer_seq)
        {
            self.capabilities = Some((at.producer_seq, next));
        }
        Ok(self.view())
    }

    pub(crate) fn view(&self) -> DeliveryView {
        let mut missing = Vec::new();
        if self.dispatch_held() {
            missing.push("named_d_recovery_in_progress".into());
        }
        let capability = self
            .capabilities
            .as_ref()
            .map(|(_, cap)| cap)
            .filter(|cap| self.l1.as_ref().is_some_and(|l1| l1.block == cap.l1_prefix));
        let bound = capability
            .filter(|_| self.material_wait.is_none() && !self.dispatch_held())
            .and_then(|cap| cap.pending_advance_bound);
        if bound.is_none() {
            missing.push("pending_advance_bound".into());
        }
        if let Some(reason) = &self.material_wait {
            missing.push(reason.clone());
        }
        let capability_ref = |get: fn(&Capabilities) -> &Option<FileRef>| {
            capability.and_then(|cap| get(cap).clone())
        };
        let l1_write_ready_ref = capability_ref(|cap| &cap.l1_write_ready_ref);
        let batcher_ready_ref = capability_ref(|cap| &cap.batcher_ready_ref);
        let certifier_ready_ref = capability_ref(|cap| &cap.certifier_ready_ref);
        let da_ready_ref = capability_ref(|cap| &cap.da_ready_ref);
        for (name, reference) in [
            ("l1_write_ready", &l1_write_ready_ref),
            ("batcher_ready", &batcher_ready_ref),
            ("certifier_ready", &certifier_ready_ref),
            ("da_ready", &da_ready_ref),
        ] {
            if reference.is_none() {
                missing.push(name.into());
            }
        }
        DeliveryView {
            reader: self.id,
            verified_l1: self.l1.clone(),
            d: self.d_tip.clone(),
            inbox_cursor: self.cursor.map(|(height, _)| height),
            cursor_written_at: self.cursor.map(|(_, position)| position),
            pending_advance_bound: bound,
            pending_bound_through_block: bound
                .and(capability.and_then(|cap| cap.pending_bound_through_block)),
            pending_jobs_ref: capability_ref(|cap| &cap.pending_jobs_ref),
            l1_write_ready_ref,
            batcher_ready_ref,
            certifier_ready_ref,
            da_ready_ref,
            missing,
        }
    }

    pub(crate) fn cut(&self, position: L1Position) -> Option<&HistoricalCut> {
        self.cuts.get(&position)
    }

    pub(crate) fn native_hash_at(&self, height: u64) -> Option<Hash32> {
        self.d.as_ref().and_then(|d| d.native_hash_at(height))
    }
}

fn number(value: &Value) -> PortResult<u64> {
    value
        .as_u64()
        .ok_or_else(|| problem("invalid number in verified L1 material"))
}

pub(crate) fn hash(value: &Value) -> PortResult<Hash32> {
    let encoded = value
        .as_str()
        .ok_or_else(|| problem("missing hash in verified L1 material"))?;
    Ok(Hash32::new(batch_services::crypto::decode_fixed(
        encoded,
        "verified L1 hash",
    )?))
}
