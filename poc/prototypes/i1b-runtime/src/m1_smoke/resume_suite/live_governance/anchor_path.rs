//! A read-only regional check of a signer's present state-preparation path.

use batch_services::frame;
use poc_derivation::DerivationCause;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{
    AnchorPath, ChainTip, Delivery, DeliveryView, FileRef, Hash32, HostState, L1Position, L1Tip,
    LiveGovernance, Pid, PortResult, ReaderId, RegionId, Signer, SignerInput, check, checked,
    force, probe, problem, reference_bytes, resume, signer_id,
};
use crate::m1_smoke::{m5::READY_US, resume_suite::api::DeliveredBytes};

const ONLINE_AGE_US: u64 = 2_300_000;

pub(crate) struct Request {
    reference: FileRef,
    snapshot: Snapshot,
}

impl Request {
    pub(crate) fn reference(&self) -> &FileRef {
        &self.reference
    }

    /// Give these exact bytes, plus the request reference, to the region's
    /// own reader in the service grant.
    pub(crate) fn materials(&self) -> impl Iterator<Item = &FileRef> {
        std::iter::once(&self.snapshot.tip.prefix_ref)
            .chain(self.snapshot.da.iter().map(|da| &da.raw_body_ref))
    }
}

#[derive(Serialize)]
struct Snapshot {
    run_id: Hash32,
    config_hash: Hash32,
    reader: ReaderId,
    region: RegionId,
    branch: u64,
    gfr_ref: FileRef,
    l1: L1Tip,
    tip: Tip,
    issued: Delivery,
    da: Option<NamedDa>,
}

#[derive(Serialize)]
struct Tip {
    height: u64,
    native_hash: Hash32,
    post_state_root: Hash32,
    origin: super::L1BlockRef,
    prefix_ref: FileRef,
}

impl From<&ChainTip> for Tip {
    fn from(tip: &ChainTip) -> Self {
        Self {
            height: tip.height,
            native_hash: tip.native_hash,
            post_state_root: tip.post_state_root,
            origin: tip.origin.clone(),
            prefix_ref: tip.prefix_ref.clone(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NamedDa {
    delivery: Delivery,
    request: NamedDaRequest,
    raw_body_ref: FileRef,
    /// Added by the producer after reading RS03's original delivery record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    evidence_ref: Option<FileRef>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NamedDaRequest {
    reader: ReaderId,
    position: L1Position,
    commitment: Hash32,
    source_ref: FileRef,
}

/// The committed service receipt must match these exact serialized bytes.
/// Only successful regional reads can construct this value.
#[derive(Serialize)]
pub(crate) struct Work {
    request_ref: FileRef,
    member: Pid,
    grant: Delivery,
    native_hash: Hash32,
    checked_root: Hash32,
}

impl Work {
    pub(crate) fn reply_bytes(&self) -> PortResult<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
}

/// Run this at the candidate service's actual work event, with its own
/// delivered-byte reader. Missing material or time returns WAIT. Corrupt
/// material and a wrong region reject the work.
pub(crate) fn retrieve_at_region(
    request: &Request,
    member: Pid,
    grant: Delivery,
    bytes: &dyn DeliveredBytes,
) -> PortResult<Option<Work>> {
    let snapshot = &request.snapshot;
    check(
        member.region() == snapshot.region,
        "retrieval used a different region",
    )?;
    check(
        snapshot.issued.delivered_tick_us <= grant.produced_tick_us
            && grant.produced_tick_us <= grant.delivered_tick_us,
        "regional work is outside its actual delivery interval",
    )?;
    if !timely(snapshot.issued.delivered_tick_us, grant.delivered_tick_us) {
        return Ok(None);
    }
    let Some(raw_request) = delivered(bytes, &request.reference)? else {
        return Ok(None);
    };
    check(
        raw_request == serde_json::to_vec(snapshot)?,
        "regional request differs from the named signer snapshot",
    )?;
    let Some(raw_state) = delivered(bytes, &snapshot.tip.prefix_ref)? else {
        return Ok(None);
    };
    let source = check_state(snapshot.reader, &snapshot.l1, &snapshot.tip, &raw_state)?;
    if let Some((position, commitment)) = batch_dependency(source.as_ref()) {
        let Some(da) = &snapshot.da else {
            return Ok(None);
        };
        check(
            position == da.request.position && commitment == da.request.commitment,
            "named DA dependency differs from current derived state",
        )?;
        let Some(body) = delivered(bytes, &da.raw_body_ref)? else {
            return Ok(None);
        };
        checked(frame::verify_payload(commitment, &body))?;
    }
    Ok(Some(Work {
        request_ref: request.reference.clone(),
        member,
        grant,
        native_hash: snapshot.tip.native_hash,
        checked_root: snapshot.tip.post_state_root,
    }))
}

fn delivered(bytes: &dyn DeliveredBytes, reference: &FileRef) -> PortResult<Option<Vec<u8>>> {
    let raw = match bytes.read(reference) {
        Ok(raw) => raw,
        Err(_) => return Ok(None),
    };
    check(
        reference.sha256 == poc_types::hex(&Sha256::digest(&raw)),
        "corrupt bytes received by the regional service",
    )?;
    Ok(Some(raw))
}

fn check_state(
    reader: ReaderId,
    l1: &L1Tip,
    tip: &Tip,
    raw: &[u8],
) -> PortResult<Option<DerivationCause>> {
    let prefix: resume::policy::prefix::DerivedPrefix = serde_json::from_slice(raw)?;
    check(
        prefix.reader == reader && tip.origin.height <= l1.block.height,
        "wrong named D/L1 basis",
    )?;
    if let Some(row) = prefix.rows.last() {
        let metadata = &row.state.metadata;
        let root = row.state.root()?;
        check(
            metadata.height == tip.height
                && metadata.origin == tip.origin.height
                && &row.native_block.metadata == metadata
                && row.native_hash == tip.native_hash
                && row.native_block.digest()? == tip.native_hash
                && row.native_block.post_state_root == root
                && root == tip.post_state_root,
            "native state or execution root differs from the named D tip",
        )?;
        return Ok(Some(row.cause.clone()));
    }
    let genesis = prefix
        .genesis
        .as_ref()
        .filter(|_| prefix.previous.is_none())
        .ok_or_else(|| problem("named D tip has no executable state"))?;
    genesis.validate()?;
    check(
        genesis.anchor.block.height == tip.height
            && genesis.anchor.block.origin == tip.origin.height
            && genesis.native_hash == tip.native_hash
            && genesis.state.root()? == tip.post_state_root,
        "genesis state differs from the named D tip",
    )?;
    Ok(None)
}

fn batch_dependency(source: Option<&DerivationCause>) -> Option<(L1Position, Hash32)> {
    match source {
        Some(DerivationCause::AcceptedBatch {
            position,
            commitment,
            ..
        }) => Some((*position, *commitment)),
        _ => None,
    }
}

impl LiveGovernance<'_> {
    pub(crate) fn plan_anchor_path(
        &self,
        at: Delivery,
        reader: ReaderId,
        region: RegionId,
        branch: u64,
        named_da_delivery: Option<&FileRef>,
    ) -> PortResult<Option<Request>> {
        let id = signer_id(reader)?;
        let slot = &self.readers[id];
        check_time(slot, at)?;
        let Some((observed_branch, gfr_ref)) = &slot.anchor_basis else {
            return Ok(None);
        };
        if *observed_branch != branch {
            return Ok(None);
        }
        let Some((l1, tip)) = slot.delivery.as_ref().and_then(current_tip) else {
            return Ok(None);
        };
        if slot
            .blocks
            .last_key_value()
            .is_none_or(|(_, block)| block.identity != l1.block)
        {
            return Ok(None);
        }
        let host = self.host.borrow();
        let raw = already_delivered(&host, id, &tip.prefix_ref)?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let tip = Tip::from(tip);
        let source = check_state(reader, l1, &tip, &raw)?;
        check(
            slot.blocks
                .get(&tip.origin.height)
                .is_some_and(|block| block.identity == tip.origin),
            "named D origin differs from this signer's own L1",
        )?;
        if let Some(DerivationCause::Fallback {
            window_end,
            frontier,
        }) = &source
        {
            check(
                *window_end <= frontier.height
                    && frontier.height <= l1.block.height
                    && slot
                        .blocks
                        .get(&frontier.height)
                        .is_some_and(|block| &block.identity == frontier),
                "fallback is missing this signer's verified frontier",
            )?;
        }
        let da = if let Some((position, commitment)) = batch_dependency(source.as_ref()) {
            let Some(reference) = named_da_delivery else {
                return Ok(None);
            };
            check(
                reference.path == format!("rs03/live-da-delivery/{}.json", reference.sha256),
                "anchor DA input is not an original RS03 delivery artifact",
            )?;
            let mut link: NamedDa = match reference_bytes(&host.root, reference) {
                Ok(raw) => serde_json::from_slice(&raw)?,
                Err(_) => return Ok(None),
            };
            check(
                link.request.reader == reader
                    && link.request.position == position
                    && link.request.commitment == commitment
                    && link.delivery.produced_tick_us <= link.delivery.delivered_tick_us
                    && link.delivery.delivered_tick_us <= at.delivered_tick_us
                    && slot
                        .blocks
                        .get(&position.block)
                        .is_some_and(|block| block.reference == link.request.source_ref),
                "DA delivery is not from this signer's actual accepted batch",
            )?;
            link.evidence_ref = Some(reference.clone());
            Some(link)
        } else {
            None
        };
        let snapshot = Snapshot {
            run_id: self.cfg.run_id,
            config_hash: self.config_hash,
            reader,
            region,
            branch,
            gfr_ref: gfr_ref.clone(),
            l1: l1.clone(),
            tip,
            issued: at,
            da,
        };
        let reference = host.save_artifact("anchor-request", &snapshot)?;
        Ok(Some(Request {
            reference,
            snapshot,
        }))
    }

    /// Commit a capability only after the Hub commits the region's reply.
    /// This produces an event for separate delivery by the Hub.
    pub(crate) fn finish_anchor_path(
        &mut self,
        at: Delivery,
        request: &Request,
        work: &Work,
        committed_reply_ref: &FileRef,
    ) -> PortResult<Option<SignerInput>> {
        let snapshot = &request.snapshot;
        let id = signer_id(snapshot.reader)?;
        let slot = &self.readers[id];
        check_time(slot, at)?;
        check(
            snapshot.run_id == self.cfg.run_id
                && snapshot.config_hash == self.config_hash
                && work.request_ref == request.reference
                && work.member.region() == snapshot.region
                && work.grant.delivered_tick_us <= at.produced_tick_us,
            "committed regional work does not belong to this anchor request",
        )?;
        if !timely(snapshot.issued.delivered_tick_us, at.delivered_tick_us)
            || slot
                .anchor_basis
                .as_ref()
                .is_none_or(|(branch, _)| *branch != snapshot.branch)
        {
            return Ok(None);
        }
        let host = self.host.borrow();
        check(
            reference_bytes(&host.root, &request.reference)? == serde_json::to_vec(snapshot)?
                && reference_bytes(&host.root, committed_reply_ref)? == work.reply_bytes()?,
            "committed retrieval bytes differ from the work receipt",
        )?;
        let Some((round, report_ref)) = &slot.probes[usize::from(snapshot.region.get())] else {
            return Ok(None);
        };
        let Some(raw) = already_delivered(&host, id, report_ref)? else {
            return Ok(None);
        };
        let Some(close) = corroborating_probe(self, snapshot.region, *round, work.member, &raw)?
        else {
            return Ok(None);
        };
        let Some(valid_until) = validity(at.delivered_tick_us, work.grant.delivered_tick_us, close)
        else {
            return Ok(None);
        };
        let evidence = host.save_artifact(
            "anchor-ready",
            &json!({
                "kind": "anchor_path_ready", "issued": snapshot.issued, "committed": at,
                "elapsed_through_commit_us": at.delivered_tick_us - snapshot.issued.delivered_tick_us,
                "request_ref": request.reference, "region_work_ref": committed_reply_ref,
                "probe_ref": report_ref, "probe_close_tick_us": close, "member": work.member,
                "native_hash": work.native_hash, "checked_root": work.checked_root,
            }),
        )?;
        drop(host);
        self.release_anchor(
            id,
            AnchorPath {
                reader: snapshot.reader,
                region: snapshot.region,
                branch: snapshot.branch,
                l1: snapshot.l1.block.clone(),
                observed_tick_us: work.grant.delivered_tick_us,
                valid_until_us: valid_until,
                ready: true,
                source_ref: evidence,
            },
        )
        .map(Some)
    }

    pub(crate) fn withdraw_anchor_path(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        region: RegionId,
        branch: u64,
    ) -> PortResult<Option<SignerInput>> {
        let id = signer_id(reader)?;
        let slot = &self.readers[id];
        check_time(slot, at)?;
        if slot
            .anchor_basis
            .as_ref()
            .is_none_or(|(current, _)| *current != branch)
        {
            return Ok(None);
        }
        let l1 = slot
            .delivery
            .as_ref()
            .and_then(|view| view.verified_l1.as_ref())
            .map(|l1| l1.block.clone())
            .or_else(|| {
                slot.anchor[usize::from(region.get())]
                    .as_ref()
                    .map(|(path, _)| path.l1.clone())
            });
        let Some(l1) = l1 else {
            return Ok(None);
        };
        let evidence = self.host.borrow().save_artifact("anchor-wait", &json!({
            "kind": "anchor_path_wait", "delivery": at, "reader": reader, "region": region, "branch": branch,
            "l1": l1,
        }))?;
        let valid_until_us = at
            .delivered_tick_us
            .checked_add(ONLINE_AGE_US)
            .ok_or_else(|| problem("anchor withdrawal time overflow"))?;
        self.release_anchor(
            id,
            AnchorPath {
                reader,
                region,
                branch,
                l1,
                observed_tick_us: at.delivered_tick_us,
                valid_until_us,
                ready: false,
                source_ref: evidence,
            },
        )
        .map(Some)
    }

    fn release_anchor(&mut self, id: usize, path: AnchorPath) -> PortResult<SignerInput> {
        let reference = self.host.borrow().save_artifact("anchor-path", &path)?;
        self.readers[id]
            .anchor_produced
            .insert(reference.path.clone(), reference.sha256.clone());
        Ok(SignerInput::AnchorPath(reference))
    }
}

fn check_time(slot: &Signer, at: Delivery) -> PortResult<()> {
    check(
        at.produced_tick_us <= at.delivered_tick_us && slot.last_receipt <= at.delivered_tick_us,
        "anchor capability precedes the actual signer receipt",
    )
}

fn current_tip(view: &DeliveryView) -> Option<(&L1Tip, &ChainTip)> {
    Some((view.verified_l1.as_ref()?, view.d.as_ref()?))
}

fn already_delivered(
    host: &HostState,
    id: usize,
    reference: &FileRef,
) -> PortResult<Option<Vec<u8>>> {
    if host.allowed[id].get(&reference.path) != Some(&reference.sha256) {
        return Ok(None);
    }
    reference_bytes(&host.root, reference).map(Some)
}

fn corroborating_probe(
    host: &LiveGovernance<'_>,
    region: RegionId,
    round: u64,
    member: Pid,
    raw: &[u8],
) -> PortResult<Option<u64>> {
    let report: force::ProbeReport = serde_json::from_slice(raw)?;
    check(
        report.region == region && report.round == round,
        "probe report is from another region or round",
    )?;
    let (round, outcomes) = checked(probe::verify_round(
        host.cfg.run_id,
        host.config_hash,
        host.cfg.probe_origin_us,
        region,
        round,
        host.cfg.registry,
        &report.requests,
        &report.replies,
    ))?;
    // The existing signed reply corroborates the service identity. Committee
    // still owns candidate eligibility and the independent 4/5 ONLINE check.
    Ok(report
        .replies
        .iter()
        .zip(outcomes)
        .any(|(reply, result)| reply.pid == member && result == probe::ReplyResult::Counted)
        .then_some(round.close_us))
}

fn timely(issued: u64, completed: u64) -> bool {
    completed
        .checked_sub(issued)
        .is_some_and(|elapsed| elapsed <= READY_US)
}

fn validity(now: u64, complete: u64, probe_close: u64) -> Option<u64> {
    if now < complete || now < probe_close {
        return None;
    }
    let deadline = complete
        .min(probe_close)
        .checked_add(ONLINE_AGE_US)?
        .checked_add(1)?;
    (now < deadline).then_some(deadline)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::m1_smoke::profile::PublicInputs;

    struct Memory(BTreeMap<String, Vec<u8>>);

    impl Memory {
        fn save(&mut self, path: &str, value: &impl Serialize) -> FileRef {
            let bytes = serde_json::to_vec(value).unwrap();
            let sha256 = poc_types::hex(&Sha256::digest(&bytes));
            self.0.insert(path.to_owned(), bytes);
            FileRef {
                path: path.to_owned(),
                sha256,
            }
        }
    }

    impl DeliveredBytes for Memory {
        fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
            self.0
                .get(&reference.path)
                .cloned()
                .ok_or_else(|| problem("material not delivered"))
        }
    }

    fn delivery(begin: u64, end: u64) -> Delivery {
        Delivery {
            event_id: end,
            producer_seq: end,
            produced_tick_us: begin,
            delivered_tick_us: end,
            causal_wave: 1,
        }
    }

    fn fixture(reader: ReaderId, accepted_batch: bool) -> (Request, Memory) {
        let inputs = PublicInputs::fixture().unwrap();
        let mut rows = resume::policy::prefix::fixture_rows(&inputs, 2, 4);
        let frontier = super::super::L1BlockRef {
            height: 31,
            hash: Hash32::new([31; 32]),
        };
        if !accepted_batch {
            rows[1].cause = DerivationCause::Fallback {
                window_end: 31,
                frontier: frontier.clone(),
            };
        }
        let tip = &rows[1];
        let mut service = Memory(BTreeMap::new());
        let prefix = resume::policy::prefix::DerivedPrefix {
            reader,
            previous: None,
            genesis: Some(inputs.genesis.clone()),
            rows: rows.clone(),
        };
        let prefix_ref = service.save("named-d", &prefix);
        let l1 = L1Tip {
            block: frontier,
            prefix_ref: service.save("named-l1", &json!("fixture prefix")),
        };
        let snapshot = Snapshot {
            run_id: Hash32::new([9; 32]),
            config_hash: Hash32::new(*inputs.config.reference().unwrap().as_bytes()),
            reader: ReaderId::Signer0,
            region: RegionId::new(2).unwrap(),
            branch: 0,
            gfr_ref: service.save("named-gfr", &json!("fixture replay")),
            l1,
            tip: Tip {
                height: 2,
                native_hash: tip.native_hash,
                post_state_root: tip.state.root().unwrap(),
                origin: super::super::L1BlockRef {
                    height: tip.state.metadata.origin,
                    hash: Hash32::new([4; 32]),
                },
                prefix_ref,
            },
            issued: delivery(60_000_000, 60_000_000),
            da: None,
        };
        let reference = service.save("request", &snapshot);
        (
            Request {
                reference,
                snapshot,
            },
            service,
        )
    }

    #[test]
    fn rs02_live_governance_anchor_path_same_region_checks_fallback_state() {
        let (request, bytes) = fixture(ReaderId::Signer0, false);
        let member = Pid::new(10).unwrap();
        let work = retrieve_at_region(&request, member, delivery(60_004_000, 60_009_000), &bytes)
            .unwrap()
            .unwrap();
        assert_eq!(work.member, member);
        assert_eq!(work.checked_root, request.snapshot.tip.post_state_root);
        assert_eq!(work.native_hash, request.snapshot.tip.native_hash);
        assert_eq!(request.materials().count(), 1);
    }

    #[test]
    fn rs02_live_governance_anchor_path_rejects_wrong_region_and_reader() {
        let (request, bytes) = fixture(ReaderId::Signer0, false);
        assert!(
            retrieve_at_region(
                &request,
                Pid::new(5).unwrap(),
                delivery(60_004_000, 60_009_000),
                &bytes
            )
            .is_err()
        );
        let (request, bytes) = fixture(ReaderId::Signer1, false);
        assert!(
            retrieve_at_region(
                &request,
                Pid::new(10).unwrap(),
                delivery(60_004_000, 60_009_000),
                &bytes
            )
            .is_err()
        );
    }

    #[test]
    fn rs02_live_governance_anchor_path_budget_and_expiry_boundaries() {
        let (request, bytes) = fixture(ReaderId::Signer0, false);
        let member = Pid::new(10).unwrap();
        let at_limit = 60_000_000 + READY_US;
        assert!(
            retrieve_at_region(&request, member, delivery(60_004_000, at_limit), &bytes)
                .unwrap()
                .is_some()
        );
        assert!(
            retrieve_at_region(&request, member, delivery(60_004_000, at_limit + 1), &bytes)
                .unwrap()
                .is_none()
        );
        assert!(timely(request.snapshot.issued.delivered_tick_us, at_limit));
        assert!(!timely(
            request.snapshot.issued.delivered_tick_us,
            at_limit + 1
        ));
        let valid_until = 60_000_000 + ONLINE_AGE_US + 1;
        assert_eq!(
            validity(valid_until - 1, 60_010_000, 60_000_000),
            Some(valid_until)
        );
        assert_eq!(validity(valid_until, 60_010_000, 60_000_000), None);
    }

    #[test]
    fn rs02_live_governance_anchor_path_damaged_bytes_and_missing_da() {
        let (request, mut bytes) = fixture(ReaderId::Signer0, false);
        let member = Pid::new(10).unwrap();
        let mutation = bytes
            .0
            .get_mut(&request.snapshot.tip.prefix_ref.path)
            .unwrap();
        mutation[0] ^= 1;
        assert!(
            retrieve_at_region(&request, member, delivery(60_004_000, 60_009_000), &bytes).is_err()
        );
        bytes.0.remove(&request.snapshot.tip.prefix_ref.path);
        assert!(
            retrieve_at_region(&request, member, delivery(60_004_000, 60_009_000), &bytes)
                .unwrap()
                .is_none()
        );

        let (mut wrong_root, mut bytes) = fixture(ReaderId::Signer0, false);
        wrong_root.snapshot.tip.post_state_root = Hash32::new([0x52; 32]);
        wrong_root.reference = bytes.save("request", &wrong_root.snapshot);
        assert!(
            retrieve_at_region(
                &wrong_root,
                member,
                delivery(60_004_000, 60_009_000),
                &bytes
            )
            .is_err()
        );

        let (request, bytes) = fixture(ReaderId::Signer0, true);
        assert!(
            retrieve_at_region(&request, member, delivery(60_004_000, 60_009_000), &bytes)
                .unwrap()
                .is_none()
        );
    }

    // Invocation check for the three separately scheduled Hub callbacks.
    #[allow(dead_code)]
    fn rs01_call_example(
        host: &mut LiveGovernance<'_>,
        ask: Delivery,
        run: Delivery,
        commit: Delivery,
        reader: ReaderId,
        member: Pid,
        branch: u64,
        named_da: Option<&FileRef>,
        service_bytes: &dyn DeliveredBytes,
        release_materials: impl FnOnce(&FileRef, Vec<&FileRef>) -> PortResult<()>,
        commit_service_reply: impl FnOnce(&[u8]) -> PortResult<FileRef>,
    ) -> PortResult<Option<SignerInput>> {
        let Some(request) =
            host.plan_anchor_path(ask, reader, member.region(), branch, named_da)?
        else {
            return host.withdraw_anchor_path(commit, reader, member.region(), branch);
        };
        release_materials(request.reference(), request.materials().collect())?;
        let Some(work) = retrieve_at_region(&request, member, run, service_bytes)? else {
            return host.withdraw_anchor_path(commit, reader, member.region(), branch);
        };
        let raw_ref = commit_service_reply(&work.reply_bytes()?)?;
        host.finish_anchor_path(commit, &request, &work, &raw_ref)
    }
}
