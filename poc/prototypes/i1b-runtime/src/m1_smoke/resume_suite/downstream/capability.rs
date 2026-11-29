//! Per-signer delivery of downstream recovery observations.

use super::old_batch_drain::DrainClosure;
use super::{
    Capabilities, Delivery, DeliveryView, FileRef, GChange, GCommit, LiveDelivery, PortResult,
    ReadError, ReaderId, ReplayEffect, ReplayRecord, Tail, check, json, problem, validate_delivery,
    wait,
};
use crate::m1_smoke::resume_suite::{
    api::{
        DeliveredBytes, DownstreamOutput, FinalizedL1Block, Hash32, L1BlockRef, L1Enqueue,
        L1EnqueueReceipt, L1Lane, L1Position, SubmissionBudget,
    },
    downstream::{ServiceFeed, inbox_block},
};
use batch_services::{
    accepted_view::{AcceptedRecord, CurrentCursor},
    batcher::BatchJob,
    crypto::{check_da, decode_fixed, decode_hex, hex},
    frame::{MAX_PAYLOAD, commitment, verify_payload},
};
use poc_types::domain::PublicConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// A snapshot from the sole driver, scoped to its exact finalized prefix.
/// Releases are the complete caller-nonce suffix after that prefix.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverQueueSnapshot {
    pub l1_prefix: L1BlockRef,
    pub observed_tick_us: u64,
    pub next_nonce: u64,
    pub through_block: u64,
    pub source_ref: FileRef,
    pub releases: Vec<ReleasedBatch>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleasedBatch {
    pub action: L1Enqueue,
    pub receipt: L1EnqueueReceipt,
}

/// Verified observations delivered by the existing driver owner.
#[derive(Clone, Debug, Serialize)]
pub struct DriverCapabilities {
    pub l1_prefix: L1BlockRef,
    pub budget: SubmissionBudget,
    pub write_ref: Option<FileRef>,
    pub queue_ref: Option<FileRef>,
}

/// Capture once, then deliver on each signer's own committed event.
pub struct CapabilitySample {
    evidence_ref: FileRef,
    at: Delivery,
    epoch: u64,
    prefix: L1BlockRef,
    valid_until_us: u64,
    horizon: Option<u64>,
    upper: Option<u64>,
    work: Option<FileRef>,
    write: Option<FileRef>,
    batcher: Option<FileRef>,
    certifier: Option<FileRef>,
    da: Option<FileRef>,
    drain: Option<DrainClosure>,
    missing: Vec<String>,
}

impl CapabilitySample {
    pub fn evidence_ref(&self) -> &FileRef {
        &self.evidence_ref
    }
}

pub(super) struct State {
    epoch: u64,
    public: PublicConfig,
    da_signer: [u8; 20],
    g: Option<GWork>,
    driver_sources: BTreeSet<String>,
    valid_until_us: Option<u64>,
}

#[derive(Clone, Serialize)]
struct GWork {
    height: u64,
    halted: bool,
    replay_ref: FileRef,
}

impl State {
    pub(super) fn new(public: PublicConfig, da_signer: [u8; 20]) -> Self {
        Self {
            epoch: 0,
            public,
            da_signer,
            g: None,
            driver_sources: BTreeSet::new(),
            valid_until_us: None,
        }
    }
}

impl LiveDelivery {
    /// Revoke samples after any driver-only write/nonce/budget change before more deliveries.
    pub fn invalidate_capabilities(&mut self) {
        self.capability_state.epoch = self
            .capability_state
            .epoch
            .checked_add(1)
            .expect("bounded capability events");
        self.capability_state.valid_until_us = None;
        for reader in self.port.readers.values_mut() {
            reader.invalidate_capabilities();
        }
    }

    /// Call at the sign or broadcast event before reading cached signer views.
    pub fn expire_capabilities(&mut self, now_us: u64) {
        if self
            .capability_state
            .valid_until_us
            .is_some_and(|until| now_us >= until)
        {
            self.invalidate_capabilities();
        }
    }

    pub(super) fn observe_capability_g(
        &mut self,
        commit: &GCommit,
        record: &ReplayRecord,
        height: u64,
    ) {
        let duty = record.effects.iter().rev().find_map(|effect| match effect {
            ReplayEffect::Duty { after, .. } => Some(matches!(after, Tail::Halt { .. })),
            _ => None,
        });
        if self.capability_state.g.is_none()
            || duty.is_some()
            || matches!(
                commit.change,
                GChange::Append { .. } | GChange::Replace { .. }
            )
        {
            self.invalidate_capabilities();
            self.capability_state.g = Some(GWork {
                height,
                halted: duty.unwrap_or(false),
                replay_ref: commit.replay_ref.clone(),
            });
        }
    }

    pub fn sample_capabilities(
        &mut self,
        at: Delivery,
        driver: DriverCapabilities,
    ) -> PortResult<CapabilitySample> {
        validate_delivery(at)?;
        self.invalidate_capabilities();
        let scope = self.capability_state.epoch;
        let mut sample = CapabilitySample {
            evidence_ref: FileRef {
                path: String::new(),
                sha256: String::new(),
            },
            at,
            epoch: scope,
            prefix: driver.l1_prefix.clone(),
            valid_until_us: driver.budget.valid_until_us,
            horizon: None,
            upper: None,
            work: None,
            write: None,
            batcher: None,
            certifier: None,
            da: None,
            drain: None,
            missing: Vec::new(),
        };
        self.collect_capability(at, &driver, &mut sample)?;
        self.capability_state.valid_until_us = Some(sample.valid_until_us);
        sample.evidence_ref = self.store.record(
            "live-capability-sample",
            &json!({
                "delivery":at,"epoch":scope,"driver":driver,"verified_write_ref":sample.write,
                "batcher_ref":sample.batcher,"certifier_ref":sample.certifier,"da_ref":sample.da,
                "pending_jobs_ref":sample.work,"through_block":sample.horizon,
                "pending_advance_bound":sample.upper,"missing":sample.missing,
            }),
        )?;
        Ok(sample)
    }

    fn collect_capability(
        &mut self,
        at: Delivery,
        driver: &DriverCapabilities,
        out: &mut CapabilitySample,
    ) -> PortResult<()> {
        let mut queue = self.driver_queue(at, driver, &mut out.missing)?;
        if driver.write_ref.is_none() {
            out.missing.push("driver_write_receipt_missing".into());
        }
        let gap = self.pending_blocks.values().any(|rows| !rows.is_empty());
        if !self.started || gap {
            out.missing
                .push("named_batch_service_prefix_incomplete".into());
            return Ok(());
        }
        let batch = self.port.batch.as_mut().expect("live batching");
        if let Some(drain) = &batch.old_batch_drain {
            out.work = Some(self.store.record(
                "old-batch-drain-pending",
                &json!({"delivery":at,
                "arm_ref":drain.arm_ref(),"prefix":driver.l1_prefix,"reason":drain.phase()}),
            )?);
        }
        if batch.held_boundary().is_some() {
            out.missing.push("batcher_boundary_held_for_restart".into());
            return Ok(());
        }
        let (Some(batcher), Some(certifier)) = (
            matching_cursor(&batch.batcher, &driver.l1_prefix)?,
            matching_cursor(&batch.certifier, &driver.l1_prefix)?,
        ) else {
            out.missing.push("named_service_cursor_incomplete".into());
            return Ok(());
        };
        check(
            batcher.cursor() == certifier.cursor()
                && batcher.written_at() == certifier.written_at(),
            "named service cursors disagree on the same finalized prefix",
        )?;
        if [(&batch.batcher, batcher), (&batch.certifier, certifier)]
            .iter()
            .any(|(feed, cursor)| {
                cursor.latest_resume().is_some_and(|requirement| {
                    let role = if feed.name == self.batcher {
                        ReaderId::GfrA
                    } else {
                        ReaderId::Certifier
                    };
                    !self.port.sources[&role].applied_resume(requirement)
                })
            })
        {
            out.missing.push("named_service_gfr_cut_not_applied".into());
            return Ok(());
        }
        if let Some(complete) = &queue {
            let original: Value = serde_json::from_slice(&self.store.read(&complete.source_ref)?)?;
            if !named_driver_read(
                &original,
                batcher,
                &driver.l1_prefix,
                complete.observed_tick_us,
            ) || !named_driver_read(
                &original,
                certifier,
                &driver.l1_prefix,
                complete.observed_tick_us,
            ) {
                out.missing
                    .push("driver_original_named_read_incomplete".into());
                queue = None;
            } else {
                out.write = driver.write_ref.clone();
            }
        }
        let Some((accepted, certified)) = previous_accepted(
            &batch.batcher.prefix,
            &batch.certifier.prefix,
            batcher.written_at(),
        ) else {
            out.missing.push("no_matching_verified_sample".into());
            return Ok(());
        };
        let observation = match batch.delivery.probe_recovery_services(
            at.event_id,
            batcher,
            certifier,
            &batch.batcher.prefix,
            accepted,
            certified,
        ) {
            Ok(probe) => probe,
            Err(ReadError::Wait(reason)) => {
                out.missing.push(reason);
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let probe = &observation.canonical;
        check(
            probe["batcher"]["cursor"] == json!(batcher)
                && probe["certifier"]["cursor"] == json!(certifier)
                && probe["certifier"]["attestation"] == json!(certified.submission())
                && probe["batcher"]["terminal"]["outcome"] == "accepted"
                && probe["batcher"]["journal_sha256"] == probe["pending"]["journal_sha256"],
            "service observations do not bind the current named work",
        )?;
        for (role, reference) in [
            ("batcher", &mut out.batcher),
            ("certifier", &mut out.certifier),
        ] {
            check(
                probe[role].is_object(),
                "service probe omitted original evidence",
            )?;
            *reference = Some(self.store.record(
                "live-service-probe",
                &json!({
                    "delivery":at,"prefix":driver.l1_prefix,"service":role,"probe":probe[role],
                }),
            )?);
        }
        // Keep physical lifecycle data in a reverse link to the canonical probe.
        // A recipient of the capability never inherits host-specific file digests.
        let batcher_probe = &probe["batcher"];
        let diagnostics = &observation.batcher_diagnostics;
        let open_receipt_ref = self
            .store
            .record("live-service-host-open", &diagnostics.open_receipt)?;
        self.store.record("live-service-probe-diagnostics", &json!({
            "delivery":at,"prefix":driver.l1_prefix,
            "canonical_probe_ref":out.batcher.as_ref().expect("recorded Batcher probe"),
            "service_identity":batcher_probe["service_identity"],"incarnation":batcher_probe["incarnation"],
            "journal_sha256":batcher_probe["journal_sha256"],"job_id":batcher_probe["request_id"],
            "tx_hash":batcher_probe["tx_hash"],"nonce":batcher_probe["nonce"],"position":batcher_probe["position"],
            "command_id":batcher_probe["command_id"],"child_pid":diagnostics.child_pid,
            "open_receipt_ref":open_receipt_ref,
        }))?;
        match fresh_da(probe, at, accepted, self.capability_state.da_signer)? {
            Some(write) => out.da=Some(self.store.record("live-service-probe",&json!({
                "delivery":at,"prefix":driver.l1_prefix,"service":"da","probe":probe["da"],"fresh_write":write,
            }))?),
            None => out.missing.push("da_fresh_write_readback_missing".into()),
        }
        let pending = &probe["pending"];
        let facts = queue
            .as_ref()
            .map(|queue| {
                bound_work(
                    &self.store,
                    &batch.batcher.prefix,
                    batcher,
                    pending,
                    queue,
                    self.capability_state.g.as_ref(),
                )
            })
            .transpose()?;
        let mut drain_evidence = None;
        if let Some(drain) = &batch.old_batch_drain {
            let status = drain.phase();
            match drain.closure(
                at,
                &self.store,
                &batch.batcher,
                &batch.certifier,
                batcher,
                certifier,
            )? {
                Some(closure) => match batch
                    .delivery
                    .retrieve_da(at.event_id, closure.accepted.commitment())
                {
                    Ok(object) => {
                        let attested = closure.accepted.load_payload(Some(object.payload()))?;
                        check(
                            attested.da_object().receipt() == object.receipt(),
                            "old batch drain actual DA differs from the accepted attestation",
                        )?;
                        let body_ref =
                            self.store
                                .record_bytes("live-da-body", "bin", object.payload())?;
                        drain_evidence = Some(
                            json!({"arm_ref":drain.arm_ref(),"closure_ref":closure.evidence,"da_body_ref":body_ref}),
                        );
                        out.drain = Some(closure);
                    }
                    Err(ReadError::Wait(_)) => {
                        out.missing.push("old_batch_drain_actual_da_missing".into())
                    }
                    Err(error) => return Err(error.into()),
                },
                None => out.missing.push(status.into()),
            }
            if drain_evidence.is_none() {
                drain_evidence =
                    Some(json!({"arm_ref":drain.arm_ref(),"reason":out.missing.last()}));
            }
        }
        if let Some(Ok(upper)) = &facts
            && (batch.old_batch_drain.is_none() || out.drain.is_some())
        {
            let queue = queue.as_ref().expect("proved queue");
            out.upper = Some(*upper);
            out.horizon = Some(queue.through_block);
        }
        if let Some(Err(reason)) = facts {
            out.missing.push(reason);
        }
        let mut work = json!({
            "delivery":at,"prefix":driver.l1_prefix,"named_cursor":batcher,"named_accepted":accepted,
            "durable_batch_state":pending,"driver_queue_ref":driver.queue_ref,
            "through_block":out.horizon,"pending_advance_bound":out.upper,"g":self.capability_state.g,
        });
        if let Some(drain) = drain_evidence {
            work["old_batch_drain"] = drain;
        }
        out.work = Some(self.store.record("live-pending-bound", &work)?);
        Ok(())
    }

    fn driver_queue(
        &mut self,
        at: Delivery,
        driver: &DriverCapabilities,
        missing: &mut Vec<String>,
    ) -> PortResult<Option<DriverQueueSnapshot>> {
        let budget = &driver.budget;
        let public = &self.capability_state.public;
        let slot = |seconds: u64| {
            seconds
                .checked_mul(1_000_000)
                .and_then(|t| t.checked_sub(public.l1_genesis_timestamp_us))
                .filter(|t| public.l1_block_us != 0 && t % public.l1_block_us == 0)
                .map(|t| t / public.l1_block_us)
        };
        let first = slot(budget.inclusion_min_s);
        let last = slot(budget.inclusion_max_s);
        if budget.as_of_tick_us != at.delivered_tick_us
            || budget.valid_until_us <= at.delivered_tick_us
            || budget.broadcast_by_us < at.delivered_tick_us
            || budget.inclusion_min_s > budget.inclusion_max_s
            || first.is_none_or(|height| height <= driver.l1_prefix.height)
            || last.is_none()
        {
            missing.push("driver_submission_budget_stale_or_unbound".into());
            return Ok(None);
        }
        let Some(reference) = &driver.queue_ref else {
            missing.push("driver_release_queue_missing".into());
            return Ok(None);
        };
        let Some(queue) = archived::<DriverQueueSnapshot>(&self.store, reference)? else {
            missing.push("driver_release_queue_missing".into());
            return Ok(None);
        };
        if queue.l1_prefix != driver.l1_prefix
            || queue.observed_tick_us != budget.as_of_tick_us
            || last.is_some_and(|height| height > queue.through_block)
        {
            missing.push("driver_release_queue_prefix_or_horizon_missing".into());
            return Ok(None);
        }
        let Some(original) = archived::<Value>(&self.store, &queue.source_ref)? else {
            missing.push("driver_original_queue_source_missing".into());
            return Ok(None);
        };
        let prefix = json!(driver.l1_prefix);
        let header = &original["actual_canonical_header"];
        let height = format!("0x{:x}", driver.l1_prefix.height);
        let hash = hex(driver.l1_prefix.hash.as_bytes());
        if original["finalized_prefix"] != prefix
            || original["observed_tick_us"] != queue.observed_tick_us
            || original["next_nonce"] != queue.next_nonce
            || original["through_block"] != queue.through_block
            || original["releases"] != json!(queue.releases)
            || header["number"] != height
            || header["hash"] != hash
            || self
                .capability_state
                .driver_sources
                .contains(&queue.source_ref.sha256)
        {
            missing.push("driver_original_queue_scope_conflicts_or_replays".into());
            return Ok(None);
        }
        let Some(quote) = archived::<Value>(&self.store, &budget.commitment_ref)? else {
            missing.push("driver_budget_receipt_missing".into());
            return Ok(None);
        };
        if quote["source_ref"] != json!(queue.source_ref)
            || quote["l1_prefix"] != prefix
            || quote["as_of_tick_us"] != budget.as_of_tick_us
            || quote["broadcast_by_us"] != budget.broadcast_by_us
            || quote["valid_until_us"] != budget.valid_until_us
            || quote["first_slot"] != json!(first)
            || quote["last_slot"] != json!(last)
        {
            missing.push("driver_original_budget_scope_disagrees".into());
            return Ok(None);
        }
        if let Some(reference) = &driver.write_ref {
            let Some(write) = archived::<Value>(&self.store, reference)? else {
                missing.push("driver_write_receipt_missing".into());
                return Ok(None);
            };
            if write["source_ref"] != json!(queue.source_ref)
                || write["l1_prefix"] != prefix
                || write["next_nonce"] != queue.next_nonce
                || write["observed_tick_us"] != queue.observed_tick_us
                || write["first_writable_slot"]
                    .as_u64()
                    .zip(first.zip(last))
                    .is_none_or(|(writable, (first, last))| writable < first || writable > last)
            {
                missing.push("driver_original_write_scope_disagrees".into());
                return Ok(None);
            }
        }
        if queue.releases.iter().any(|release| {
            release.receipt.status != crate::m1_smoke::force_suite::types::L1EnqueueStatus::Unknown
                && !original_submit(&original, release)
        }) {
            missing.push("driver_original_submit_receipt_missing".into());
            return Ok(None);
        }
        self.capability_state
            .driver_sources
            .insert(queue.source_ref.sha256.clone());
        Ok(Some(queue))
    }

    /// Direct replacement for the old single-reader capability call.
    pub fn capabilities_for(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        sample: &CapabilitySample,
    ) -> PortResult<Option<DeliveryView>> {
        Ok(self
            .deliver_capabilities(at, reader, sample)?
            .into_iter()
            .find_map(|output| match output {
                DownstreamOutput::View(view) => Some(view),
                _ => None,
            }))
    }

    pub fn deliver_capabilities(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        sample: &CapabilitySample,
    ) -> PortResult<Vec<DownstreamOutput>> {
        validate_delivery(at)?;
        self.expire_capabilities(at.delivered_tick_us);
        check(
            matches!(
                reader,
                ReaderId::Signer0 | ReaderId::Signer1 | ReaderId::Signer2
            ),
            "capability delivery requires the named signer",
        )?;
        let view = self
            .view(reader)
            .ok_or_else(|| problem("unknown signer reader"))?;
        let causal = sample.at.delivered_tick_us <= at.produced_tick_us;
        let scope = causal
            && sample.epoch == self.capability_state.epoch
            && at.delivered_tick_us < sample.valid_until_us;
        let Some(l1) = view.verified_l1.as_ref() else {
            return Ok(vec![
                wait(reader, None, None, "signer_l1_prefix_missing".into()),
                DownstreamOutput::View(view),
            ]);
        };
        if !scope || l1.block != sample.prefix {
            return Ok(vec![wait(
                reader,
                None,
                None,
                "stale_or_undelivered_capability_prefix".into(),
            )]);
        }
        let mut missing = sample.missing.clone();
        let mut work = sample.work.clone();
        let (mut upper, mut horizon) = (sample.upper, sample.horizon);
        if let Some(drain) = &sample.drain
            && upper.is_some()
        {
            let own =
                self.port.readers[&reader].old_batch_drain_inputs(&drain.block, &drain.accepted);
            let named = self
                .port
                .batch
                .as_ref()
                .and_then(|batch| batch.old_batch_drain.as_ref())
                .and_then(|scope| scope.named_da(reader, drain.accepted.position()));
            if let (Some((source_ref, installed)), Some((da_ref, da_delivery_ref))) = (own, named)
                && installed.sha256 == da_ref.sha256
                && super::material(self.port.inputs[&reader].as_ref(), source_ref)?
                && super::material(self.port.inputs[&reader].as_ref(), da_ref)?
            {
                let bytes = self.port.inputs[&reader].read(da_ref)?;
                drain.accepted.load_payload(Some(&bytes))?;
                work = Some(self.store.record("old-batch-drain-reader", &json!({"delivery":at,"reader":reader,
                    "scope_ref":drain.evidence,"pending_bound_ref":sample.work,"l1_source_ref":source_ref,
                    "da_body_ref":da_ref,"da_delivery_ref":da_delivery_ref,
                    "position":drain.accepted.position(),"prefix":l1.block}))?);
            } else {
                missing.push("old_batch_drain_named_receipt_or_da_missing".into());
                upper = None;
                horizon = None;
            }
        }
        let evidence = Capabilities {
            reader,
            l1_prefix: l1.block.clone(),
            pending_advance_bound: upper,
            pending_bound_through_block: horizon,
            pending_jobs_ref: work,
            l1_write_ready_ref: sample.write.clone(),
            batcher_ready_ref: sample.batcher.clone(),
            certifier_ready_ref: sample.certifier.clone(),
            da_ready_ref: sample.da.clone(),
        };
        let reference = self.store.record(
            "live-capability-delivery",
            &json!({
                "delivery":at,"reader":reader,"named_l1":l1,"sample_ref":sample.evidence_ref,
                "evidence":evidence,"missing":missing,
            }),
        )?;
        let view = self.port.observe_capabilities(at, evidence)?;
        let mut outputs = vec![DownstreamOutput::Evidence(reference)];
        if !missing.is_empty() || !view.missing.is_empty() {
            missing.extend(view.missing.clone());
            outputs.push(DownstreamOutput::Wait(super::Wait {
                reader,
                next_gfr_position: None,
                l1_position: None,
                missing,
            }));
        }
        outputs.push(DownstreamOutput::View(view));
        Ok(outputs)
    }
}

fn archived<T: serde::de::DeserializeOwned>(
    store: &super::ArtifactStore,
    reference: &FileRef,
) -> PortResult<Option<T>> {
    if !super::material(store, reference)? {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&store.read(reference)?)?))
}

fn original_submit(original: &Value, release: &ReleasedBatch) -> bool {
    let hash = hex(release.action.tx_hash.as_bytes());
    original["owned_submit_replies"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| {
            let (command, reply) = (&row["command"], &row["reply"]);
            command["op"] == "submit"
                && command["id"] == reply["id"]
                && reply["status"] == "ready"
                && reply["result"]["submitted_tx_hash"] == hash
                && command["raw"]
                    .as_str()
                    .and_then(|raw| decode_hex(raw, 16 * 1024, "released transaction").ok())
                    .is_some_and(|raw| commitment(&raw) == release.action.tx_hash)
        })
}

fn named_driver_read(
    original: &Value,
    cursor: &CurrentCursor,
    prefix: &L1BlockRef,
    tick: u64,
) -> bool {
    original["named_cursor_reads"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|reader| reader.as_array().into_iter().flatten())
        .any(|row| {
            let (command, reply) = (&row[0], &row[1]);
            command["op"] == "read"
                && command["reader"] == cursor.reader()
                && command["query"]["kind"] == "cursor"
                && command["query"]["height"] == prefix.height
                && command["id"] == reply["id"]
                && reply["status"] == "ready"
                && reply["reference_us"] == tick
                && reply["finalized_height"] == prefix.height
                && reply["visible_heights"][cursor.reader()] == prefix.height
                && &reply["result"] == cursor.evidence()
        })
}

fn matching_cursor<'a>(
    feed: &'a ServiceFeed,
    expected: &L1BlockRef,
) -> PortResult<Option<&'a CurrentCursor>> {
    let (Some(cursor), Some(last)) = (feed.cursor.as_ref(), feed.prefix.last()) else {
        return Ok(None);
    };
    let (actual, _) = inbox_block(last)?;
    Ok(
        (&actual == expected && cursor.as_of() == expected.height && cursor.reader() == feed.name)
            .then_some(cursor),
    )
}

fn previous_accepted<'a>(
    batch: &'a [FinalizedL1Block],
    certifier: &'a [FinalizedL1Block],
    through: L1Position,
) -> Option<(&'a AcceptedRecord, &'a AcceptedRecord)> {
    let accepted = batch
        .iter()
        .rev()
        .flat_map(|b| b.accepted().iter().rev())
        .find(|a| a.position() <= through)?;
    let certified = certifier
        .get(usize::try_from(accepted.position().block).ok()?)?
        .accepted()
        .iter()
        .find(|a| a.position() == accepted.position() && a.identity() == accepted.identity())?;
    Some((accepted, certified))
}

// A replay of an immutable old blob alone proves retained readability.
fn fresh_da(
    probe: &Value,
    at: Delivery,
    accepted: &AcceptedRecord,
    signer: [u8; 20],
) -> PortResult<Option<Value>> {
    let write = &probe["da"];
    if write["kind"] == "da_verified_redispersal" {
        return Ok(None);
    }
    check(
        write["kind"] == "da_verified_fresh_write",
        "unknown DA capability evidence",
    )?;
    let bytes: Vec<u8> = serde_json::from_value(write["probe_bytes"].clone())?;
    let challenge = bytes
        .strip_prefix(b"PoC/RESUME/DA-fresh-probe/v1\0")
        .ok_or_else(|| problem("DA probe challenge domain missing"))?;
    let challenge: Value = serde_json::from_slice(challenge)?;
    let digest: Hash32 = serde_json::from_value(write["commitment"].clone())?;
    let signature = decode_fixed::<65>(
        write["receipt"]
            .as_str()
            .ok_or_else(|| problem("DA receipt missing"))?,
        "DA capability receipt",
    )?;
    let written = write["write_command"]
        .as_u64()
        .ok_or_else(|| problem("fresh DA write id missing"))?;
    let read = write["read_command"]
        .as_u64()
        .ok_or_else(|| problem("fresh DA read id missing"))?;
    check(
        bytes.len() <= MAX_PAYLOAD
            && written < read
            && written / 16 == at.event_id
            && read / 16 == at.event_id
            && challenge["event_id"] == at.event_id
            && challenge["batcher_cursor"] == probe["batcher"]["cursor"]
            && challenge["certifier_cursor"] == probe["certifier"]["cursor"]
            && challenge["accepted_position"] == json!(accepted.position())
            && challenge["accepted_commitment"] == json!(accepted.commitment())
            && write["payload_sha256"] == poc_types::hex(Sha256::digest(&bytes).as_ref())
            && digest != accepted.commitment()
            && commitment(&bytes) == digest,
        "DA probe does not contain distinct matching write and read evidence",
    )?;
    check_da(digest, &signature, &accepted.domain(), signer)?;
    Ok(Some(write.clone()))
}

#[allow(clippy::type_complexity)]
fn finalized_nonces(
    prefix: &[FinalizedL1Block],
    submitter: &str,
) -> PortResult<BTreeMap<u64, (Hash32, bool, Option<Hash32>)>> {
    let mut known = BTreeMap::new();
    for block in prefix {
        let txs = block.raw_block()["transactions"]
            .as_array()
            .ok_or_else(|| problem("finalized transactions missing"))?;
        for (tx, receipt) in txs.iter().zip(block.raw_receipts()) {
            if tx["from"].as_str() != Some(submitter) {
                continue;
            }
            let nonce = tx["nonce"]
                .as_str()
                .and_then(|s| s.strip_prefix("0x"))
                .and_then(|s| u64::from_str_radix(s, 16).ok())
                .ok_or_else(|| problem("finalized caller nonce missing"))?;
            let raw = tx["hash"]
                .as_str()
                .ok_or_else(|| problem("finalized caller hash missing"))?;
            let hash = Hash32::new(decode_fixed(raw, "caller transaction")?);
            let accepted = block
                .accepted()
                .iter()
                .find(|a| a.identity().transaction_hash == hash)
                .map(AcceptedRecord::request_id);
            check(
                nonce == known.len() as u64 && receipt["transactionHash"] == tx["hash"],
                "caller finalized nonce history is incomplete",
            )?;
            known.insert(nonce, (hash, receipt["status"] == "0x1", accepted));
        }
    }
    Ok(known)
}

fn bound_work(
    store: &super::ArtifactStore,
    prefix: &[FinalizedL1Block],
    cursor: &CurrentCursor,
    durable: &Value,
    queue: &DriverQueueSnapshot,
    g: Option<&GWork>,
) -> PortResult<Result<u64, String>> {
    let Some(g) = g else {
        return Ok(Err("committed_g_bound_source_missing".into()));
    };
    let Some(jobs) = durable["jobs"].as_array() else {
        return Ok(Err("durable_job_inventory_missing".into()));
    };
    if durable["all_accounted"] != true {
        return Ok(Err("durable_job_inventory_unaccounted".into()));
    }
    let sender = cursor.evidence()["read_evidence"]["submitter"]
        .as_str()
        .or_else(|| {
            prefix
                .iter()
                .flat_map(|b| b.accepted())
                .next()
                .and_then(|a| a.evidence().transaction["from"].as_str())
        })
        .ok_or_else(|| problem("missing actual Inbox caller identity"))?;
    let finalized = finalized_nonces(prefix, sender)?;
    let start = finalized.len() as u64;
    if queue.next_nonce.checked_sub(start) != Some(queue.releases.len() as u64)
        || !queue.releases.windows(2).all(|pair| {
            pair[0].action.release_seq < pair[1].action.release_seq
                && pair[0].receipt.queue_seq < pair[1].receipt.queue_seq
        })
    {
        return Ok(Err("driver_release_nonce_coverage_incomplete".into()));
    }
    let mut identified = BTreeMap::new();
    for (offset, release) in queue.releases.iter().enumerate() {
        let action = &release.action;
        if action.nonce != start + offset as u64
            || action.tx_hash != release.receipt.tx_hash
            || release.receipt.queue_seq == 0
            || action.release_seq == 0
            || action.lane != L1Lane::Batch
            || serde_json::to_value(release.receipt.status)? == "unknown"
            || identified.insert(action.tx_hash, action).is_some()
        {
            return Ok(Err("driver_release_unknown_or_disputed".into()));
        }
    }
    let active = &durable["plan"];
    let mut known_end = cursor.cursor().height;
    for job in jobs {
        let id: Hash32 = serde_json::from_value(job["id"].clone())?;
        let tx: Option<Hash32> = serde_json::from_value(job["tx_hash"].clone())?;
        let nonce = job["nonce"].as_u64();
        match job["terminal"]["outcome"].as_str() {
            Some("stale_prev") if tx.is_none() && nonce.is_none() => continue,
            Some(outcome @ ("accepted" | "reverted")) => {
                let covered =
                    nonce
                        .and_then(|n| finalized.get(&n))
                        .is_some_and(|(hash, ok, accepted)| {
                            Some(*hash) == tx
                                && if outcome == "accepted" {
                                    *ok && *accepted == Some(id)
                                } else {
                                    !*ok
                                }
                        });
                if !covered {
                    return Ok(Err("terminal_job_outside_verified_prefix".into()));
                }
                continue;
            }
            Some(_) => return Ok(Err("durable_job_terminal_unresolved".into())),
            None => {}
        }
        let Some(action) = tx.and_then(|hash| identified.remove(&hash)) else {
            return Ok(Err("unfinished_or_unreleased_batch_work".into()));
        };
        if nonce != Some(action.nonce)
            || active["job"] != job["id"]
            || job["active_plan"] != true
            || action.action_id.trim_start_matches("0x")
                != hex(id.as_bytes()).trim_start_matches("0x")
        {
            return Ok(Err("pending_batch_does_not_match_release".into()));
        }
        if !super::material(store, &action.request_or_job_ref)?
            || !super::material(store, &action.raw_tx_ref)?
        {
            return Ok(Err("released_batch_original_artifact_missing".into()));
        }
        let witness: Value = serde_json::from_slice(&store.read(&action.request_or_job_ref)?)?;
        let durable_job: BatchJob = serde_json::from_value(witness["job"].clone())?;
        let Some(signed) = durable_job.transaction() else {
            return Ok(Err("released_batch_raw_witness_missing".into()));
        };
        let raw = store.read(&action.raw_tx_ref)?;
        let frame = verify_payload(durable_job.commitment(), durable_job.payload())
            .map_err(|e| problem(e.to_string()))?;
        let first = frame.records.first().expect("verified frame").block_number;
        let last = frame.records.last().expect("verified frame").block_number;
        if durable_job.id() != id
            || signed.nonce() != action.nonce
            || signed.hash() != action.tx_hash
            || signed.raw() != raw
            || commitment(&raw) != action.tx_hash
            || active["first"] != first
            || active["last"] != last
            || job["first_height"] != first
            || job["last_height"] != last
            || job["gpos"] != active["gpos"]
            || job["commitment"] != json!(durable_job.commitment())
        {
            return Ok(Err("released_batch_raw_or_height_disagrees".into()));
        }
        known_end = known_end.max(last);
    }
    if !identified.is_empty()
        || (!active.is_null()
            && !jobs.iter().any(|job| {
                job["id"] == active["job"] && job["terminal"].is_null() && job["tx_hash"].is_array()
            }))
    {
        return Ok(Err("driver_or_plan_work_unaccounted".into()));
    }
    let slots = queue
        .through_block
        .checked_sub(queue.l1_prefix.height)
        .ok_or_else(|| problem("bound predates finalized prefix"))?;
    let by_lane = cursor
        .cursor()
        .height
        .checked_add(
            slots
                .checked_mul(2)
                .ok_or_else(|| problem("batch horizon overflow"))?,
        )
        .ok_or_else(|| problem("batch height overflow"))?
        .max(known_end);
    Ok(Ok(if g.halted {
        by_lane.min(g.height.max(known_end))
    } else {
        by_lane
    }))
}
