//! Independent RESUME decisions and the committee's durable control outbox.

pub(crate) mod driver;
pub(crate) mod policy;
#[cfg(test)]
mod tests;

use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use batch_services::crypto::{decode_fixed, decode_hex, hex, recover_signer};
use poc_types::domain::{Hash32, L1Position, ReplayIndex, ReplayKind, ReplayPosition};
use poc_viewer_gfr::compare_positions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::m1_smoke::{
    checked,
    force_suite::{
        governance::ForceAssessment,
        request::{
            Inclusion, Intent as ForceIntent, Payload, PreparedTx, Requests, Signature, Stage,
        },
    },
    problem,
    resume_suite::{
        PortResult,
        api::{
            DeliveredBytes, Delivery, FileRef, GovernanceInput, GovernanceOutput, GovernancePort,
            L1Lane, L1Stage, L1Transaction, TxIntent,
        },
    },
};

pub(crate) use policy::{Config, ResumeIntent};
use policy::{Decision, SignerState};

const SIGN_US: u64 = 10_000;
const BROADCAST_US: u64 = 10_000;
const POLL_US: u64 = 100_000;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum ControlIntent {
    Resume(ResumeIntent),
    Force(ForceIntent),
}

impl ControlIntent {
    fn kind(self) -> ReplayKind {
        match self {
            Self::Resume(_) => ReplayKind::Resume,
            Self::Force(_) => ReplayKind::Force,
        }
    }
}

pub(crate) type ControlRequest = Payload<ControlIntent>;

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct ControlReplay {
    pub position: ReplayPosition,
    pub applied: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ControlCheck<'a> {
    Resume(Decision<'a>),
    Force(Option<ForceAssessment>),
    Offline { signer: u8, reason: &'static str },
}

impl ControlCheck<'_> {
    fn candidate(&self) -> (Option<ControlIntent>, u64, u64) {
        match self {
            Self::Resume(row) => (
                row.intent.map(ControlIntent::Resume),
                row.on_chain_request,
                row.on_chain_seq,
            ),
            Self::Force(Some(row)) => (
                row.decision.intent.map(ControlIntent::Force),
                row.on_chain_request,
                row.on_chain_seq,
            ),
            Self::Force(None) | Self::Offline { .. } => (None, 0, 0),
        }
    }

    fn supports(&self, request: ControlRequest) -> bool {
        let (candidate, id, seq) = self.candidate();
        candidate == Some(request.intent) && request.request_id > id && request.control_seq > seq
    }

    fn interval_us(&self) -> Option<[u64; 2]> {
        const SECOND: u64 = 1_000_000;
        match self {
            Self::Resume(row) => row.solution.map(|s| [s.t_l_min_us, s.t_l_max_us]),
            Self::Force(Some(row)) => Some([
                row.budget.inclusion_min_s.checked_mul(SECOND)?,
                row.budget.inclusion_max_s.checked_mul(SECOND)?,
            ]),
            Self::Force(None) | Self::Offline { .. } => None,
        }
    }
}

/// The Hub binds each call to its recipient or to the existing L1 and GFR drivers.
/// A signer cannot read evidence delivered only to another signer.
pub(crate) trait Host {
    fn read_signer(&self, signer: u8, reference: &FileRef) -> PortResult<Vec<u8>>;
    fn signer_running(&self, _signer: u8) -> bool { true }
    /// Command/value protocol implemented by ports/governance.py.
    fn authority(&mut self, command: Value) -> PortResult<Value>;
    /// Query the passive Force observer after applying this signer's released inputs.
    /// It uses the same original Force eligibility rules, including send-time guards.
    fn force_assessment(
        &self,
        signer: u8,
        tick_us: u64,
        send_in_us: u64,
    ) -> PortResult<Option<ForceAssessment>>;
    /// Return the current driver-resolved nonce only when the governance lane is available.
    fn nonce(&self) -> PortResult<Option<u64>>;
    /// Resolve the driver's authenticated receipt. For RESUME this checks the paired
    /// CursorSet and ResumeRecorded against the submitted payload and receipt identity.
    fn control_position(
        &self,
        transaction: &L1Transaction,
        request: ControlRequest,
    ) -> PortResult<Option<L1Position>>;
    /// Resolve a committed GFR receipt, including its actual replay key and control position.
    fn control_replay(&self, reference: &FileRef) -> PortResult<ControlReplay>;
}

struct SignerBytes<'a, H>(&'a H, u8);
impl<H: Host> DeliveredBytes for SignerBytes<'_, H> {
    fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
        self.0.read_signer(self.1, reference)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct AuthorityDomain {
    pub authority: [u8; 20],
    pub caller: [u8; 20],
    pub members: [[u8; 20]; 3],
    pub chain_id: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Binding {
    version: u8,
    run_id: Hash32,
    config_hash: Hash32,
    sequence_window_blocks: u64,
    domain: AuthorityDomain,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct State {
    last_tick: u64,
    #[serde(default)]
    applied_floor: Option<ReplayPosition>,
    signers: [SignerState; 3],
    requests: Requests<ControlIntent>,
    sign_at: [Option<u64>; 3],
    send_at: Option<u64>,
    eligible_at: Option<u64>,
    sign_refs: [Option<FileRef>; 3],
    outbox: Option<Outbox>,
    early_applications: Vec<AppliedControl>,
}

#[derive(Clone, Deserialize, Serialize)]
struct AppliedControl {
    replay: ControlReplay,
    reference: FileRef,
    delivery: Delivery,
}

#[derive(Clone, Deserialize, Serialize)]
struct Outbox {
    action_id: String,
    raw_tx_ref: FileRef,
    request_ref: FileRef,
    tx_hash: Hash32,
    nonce: u64,
    inclusion_interval_us: [u64; 2],
}

impl Outbox {
    fn intent(&self) -> TxIntent {
        TxIntent {
            lane: L1Lane::Governance,
            action_id: self.action_id.clone(),
            raw_tx_ref: self.raw_tx_ref.clone(),
            request_or_job_ref: self.request_ref.clone(),
            tx_hash: self.tx_hash,
            nonce: self.nonce,
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    binding: Binding,
    state: State,
}

pub(crate) struct Committee<'a, H> {
    config: Config<'a>,
    binding: Binding,
    host: H,
    root: PathBuf,
    state: State,
}

impl<'a, H: Host> Committee<'a, H> {
    pub(crate) fn open(
        config: Config<'a>,
        domain: AuthorityDomain,
        mut host: H,
        root: &Path,
    ) -> PortResult<Self> {
        if domain.chain_id == 0 || !domain.members.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(problem("invalid registered Authority members or chain ID"));
        }
        let identity = host.authority(json!({"op":"identity"}))?;
        if fixed::<20>(&identity["authority"])? != domain.authority
            || fixed::<20>(&identity["caller"])? != domain.caller
            || identity["chain_id"] != domain.chain_id
            || identity["config_ref"] != hex(config.config_hash.as_bytes())
            || identity["members"] != json!(domain.members.map(|member| hex(&member)))
        {
            return Err(problem(
                "Authority port domain differs from the registered run domain",
            ));
        }
        let binding = Binding {
            version: 1,
            run_id: config.run_id,
            config_hash: config.config_hash,
            sequence_window_blocks: config.sequence_window_blocks,
            domain,
        };
        fs::create_dir_all(root.join("rs04-governance"))?;
        File::open(root)?.sync_all()?;
        let mut runner = Self {
            config,
            binding,
            host,
            root: root.into(),
            state: State::default(),
        };
        match fs::read(runner.checkpoint_path()) {
            Ok(bytes) => {
                let Checkpoint {
                    binding: saved,
                    state,
                } = serde_json::from_slice(&bytes)?;
                if saved != binding {
                    return Err(problem("RS04 checkpoint belongs to another run or config"));
                }
                checked(state.requests.validate())?;
                if let Some(outbox) = state.outbox.as_ref() {
                    let active = state
                        .requests
                        .active()
                        .ok_or_else(|| problem("orphan governance outbox"))?;
                    let tx = active
                        .prepared
                        .as_ref()
                        .ok_or_else(|| problem("missing prepared transaction"))?;
                    if !active.released
                        || tx.hash != outbox.tx_hash
                        || tx.nonce != outbox.nonce
                        || runner.evidence(&tx.raw, "tx")? != outbox.raw_tx_ref
                    {
                        return Err(problem("governance outbox disagrees with durable request"));
                    }
                } else if state.requests.active().is_some_and(|p| p.released) {
                    return Err(problem("missing active governance outbox"));
                }
                runner.state = state;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(runner)
    }

    fn checkpoint_path(&self) -> PathBuf {
        self.root.join("rs04-governance/checkpoint.json")
    }

    fn persist(&mut self, state: State) -> PortResult<()> {
        let path = self.checkpoint_path();
        let staging = path.with_extension("next");
        let saved = Checkpoint {
            binding: self.binding,
            state,
        };
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&staging)?;
        serde_json::to_writer(&mut file, &saved)?;
        file.flush()?;
        file.sync_all()?;
        fs::rename(staging, &path)?;
        File::open(path.parent().expect("checkpoint directory"))?.sync_all()?;
        self.state = saved.state;
        Ok(())
    }

    fn evidence(&self, bytes: &[u8], extension: &str) -> PortResult<FileRef> {
        let sha256 = poc_types::hex(&Sha256::digest(bytes));
        let path = format!("rs04-governance/{sha256}.{extension}");
        let full_path = self.root.join(&path);
        if full_path.exists() {
            if fs::read(full_path)? != bytes {
                return Err(problem("governance evidence bytes changed"));
            }
        } else {
            let staged = full_path.with_extension(format!("{extension}.next"));
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&staged)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(staged, &full_path)?;
            File::open(full_path.parent().expect("evidence directory"))?.sync_all()?;
        }
        Ok(FileRef { path, sha256 })
    }

    fn record(&self, rows: &mut Vec<GovernanceOutput>, row: Value) -> PortResult<FileRef> {
        let reference = self.evidence(&serde_json::to_vec(&row)?, "json")?;
        rows.push(GovernanceOutput::Evidence(reference.clone()));
        Ok(reference)
    }

    fn sign(
        &mut self,
        signer: u8,
        request: ControlRequest,
        digest: Hash32,
    ) -> PortResult<Signature> {
        if !self.host.signer_running(signer) {
            return Err(problem("offline signer cannot receive an Authority sign command"));
        }
        let value = self
            .host
            .authority(json!({"op":"sign","signer":signer,"request":request}))?;
        let address = fixed(&value["address"])?;
        let bytes = fixed::<65>(&value["signature"])?;
        if value["signer"] != signer
            || value["request"] != json!(request)
            || Hash32::new(fixed(&value["digest"])?) != digest
            || self.binding.domain.members[usize::from(signer)] != address
            || recover_signer(digest, &bytes).ok() != Some(address)
        {
            return Err(problem(
                "signature does not authenticate the reserved signer and request",
            ));
        }
        Ok(Signature {
            signer,
            address,
            digest,
            bytes: bytes.to_vec(),
        })
    }

    fn prepare(
        &mut self,
        request: ControlRequest,
        digest: Hash32,
        signatures: [&Signature; 2],
        nonce: u64,
    ) -> PortResult<(PreparedTx, Value)> {
        let signers = signatures.map(|p| {
            json!({
                "signer":p.signer,"address":hex(&p.address),"digest":hex(p.digest.as_bytes()),
                "signature":hex(&p.bytes),"request":request
            })
        });
        let saved = self.host.authority(json!({
            "op":"prepare","request":request,"signatures":signers,"nonce":nonce
        }))?;
        let raw = decode_hex(
            saved["raw"]
                .as_str()
                .ok_or_else(|| problem("missing raw RESUME transaction"))?,
            1024 * 1024,
            "raw governance transaction",
        )?;
        let hash = Hash32::new(fixed(&saved["hash"])?);
        let sender = fixed(&saved["caller"])?;
        if batch_services::frame::commitment(&raw) != hash
            || Hash32::new(fixed(&saved["digest"])?) != digest
            || sender != self.binding.domain.caller
            || saved["request"] != json!(request)
            || saved["signers"] != json!(signers)
            || saved["nonce"] != nonce
        {
            return Err(problem(
                "prepared transaction disagrees with reserved request",
            ));
        }
        Ok((
            PreparedTx {
                digest,
                sender,
                nonce,
                raw,
                hash,
                signers: signatures.map(|p| p.signer),
            },
            saved,
        ))
    }

    fn decisions(
        &self,
        state: &mut State,
        at: Delivery,
        outputs: &mut Vec<GovernanceOutput>,
    ) -> PortResult<()> {
        let now = at.delivered_tick_us;
        for (signer, view) in state.signers.iter_mut().enumerate() {
            let check = view.decide(&self.config, now, 0);
            self.record(
                outputs,
                json!({
                    "kind":"signer_decision","phase":"observe","signer":signer,"delivery":at,
                    "decision":check
                }),
            )?;
        }
        Ok(())
    }

    fn current_force_assessment(
        &self,
        signer: u8,
        now: u64,
        send_in_us: u64,
        floor: Option<&ReplayPosition>,
    ) -> PortResult<Option<ForceAssessment>> {
        if !self.host.signer_running(signer) { return Ok(None); }
        let assessment = self.host.force_assessment(signer, now, send_in_us)?;
        Ok(
            assessment
                .filter(|row| floor.is_none_or(|floor| covers(row.replay_pc.as_ref(), floor))),
        )
    }

    fn check<'s>(
        &self,
        signer: &'s mut SignerState,
        id: u8,
        intent: ControlIntent,
        now: u64,
        send_in_us: u64,
        floor: Option<&ReplayPosition>,
    ) -> PortResult<ControlCheck<'s>> {
        if !self.host.signer_running(id) {
            return Ok(ControlCheck::Offline { signer: id, reason: "signer_offline" });
        }
        Ok(match intent {
            ControlIntent::Resume(_) => {
                ControlCheck::Resume(signer.decide(&self.config, now, send_in_us))
            }
            ControlIntent::Force(_) => {
                if signer.decide(&self.config, now, 0).reason.is_some() {
                    ControlCheck::Force(None)
                } else {
                    ControlCheck::Force(self.current_force_assessment(id, now, send_in_us, floor)?)
                }
            }
        })
    }

    fn candidate(
        &self,
        signers: &mut [SignerState; 3],
        now: u64,
        floor: Option<&ReplayPosition>,
    ) -> PortResult<Option<(u8, ControlIntent, u64, u64)>> {
        let mut id = 0;
        let mut seq = 0;
        let mut candidate = None;
        let mut resume_reason = false;
        for (index, signer) in signers.iter_mut().enumerate() {
            if !self.host.signer_running(index as u8) { continue; }
            let check = signer.decide(&self.config, now, SIGN_US + BROADCAST_US);
            id = id.max(check.on_chain_request);
            seq = seq.max(check.on_chain_seq);
            resume_reason |= check.reason.is_some();
            if let Some(intent) = check.intent {
                candidate.get_or_insert((index as u8, ControlIntent::Resume(intent)));
            }
        }
        // New Force proposals are arbitrated only on a Hub poll after all inputs
        // for this tick have been installed. A verified RESUME reason takes priority.
        if candidate.is_none() && !resume_reason {
            for index in 0..3u8 {
                if let Some(assessment) =
                    self.current_force_assessment(index, now, SIGN_US + BROADCAST_US, floor)?
                {
                    id = id.max(assessment.on_chain_request);
                    seq = seq.max(assessment.on_chain_seq);
                    if let Some(intent) = assessment.decision.intent {
                        candidate.get_or_insert((index, ControlIntent::Force(intent)));
                    }
                }
            }
        }
        Ok(candidate.map(|(proposer, intent)| (proposer, intent, id, seq)))
    }

    fn advance(
        &mut self,
        state: &mut State,
        at: Delivery,
        outputs: &mut Vec<GovernanceOutput>,
    ) -> PortResult<()> {
        let now = at.delivered_tick_us;
        if state.requests.stopped
            || state
                .requests
                .active()
                .is_some_and(|request| request.released)
        {
            return Ok(());
        }
        if state.requests.active().is_some_and(|p| p.expired(now)) {
            let request = state.requests.active().expect("expired proposal").payload;
            abandon(state, "PROPOSAL_EXPIRED")?;
            self.record(outputs, json!({"kind":"abandoned","tick_us":now,"request":request,"reason":"PROPOSAL_EXPIRED"}))?;
        }
        if let Some(proposal) = state.requests.active()
            && proposal.signatures.len() < 2
        {
            let request = proposal.payload;
            let proposer = proposal.proposer;
            let check = self.check(
                &mut state.signers[usize::from(proposer)],
                proposer,
                request.intent,
                now,
                0,
                state.applied_floor.as_ref(),
            )?;
            if !check.supports(request) {
                let decision = json!(check);
                abandon(state, "PROPOSER_GUARD_LOST")?;
                self.record(
                    outputs,
                    json!({
                        "kind":"abandoned","tick_us":now,"request":request,"signer":proposer,
                        "reason":"PROPOSER_GUARD_LOST","decision":decision
                    }),
                )?;
            }
        }
        if state.requests.active().is_none()
            && let Some((proposer, intent, id, seq)) =
                self.candidate(&mut state.signers, now, state.applied_floor.as_ref())?
            && let Some(request) = state.requests.next(intent, id, seq)
        {
            let result = self
                .host
                .authority(json!({"op":"digest","request":request}))?;
            let digest = Hash32::new(fixed(&result)?);
            state.requests.propose(request, digest, now, proposer);
            self.record(outputs, json!({
                "kind":"proposed","tick_us":now,"request":request,"digest":digest,"proposer":proposer
            }))?;
            if let Some(expiry) = now.checked_add(1_000_000) {
                outputs.push(GovernanceOutput::WakeAt(expiry));
            }
        }
        let Some(proposal) = state.requests.active() else {
            return Ok(());
        };
        let request = proposal.payload;
        let digest = proposal.digest;
        if proposal.signatures.len() < 2 {
            let mut eligible = 0;
            for signer in 0..3 {
                let has_signed = state
                    .requests
                    .active()
                    .expect("active proposal")
                    .signatures
                    .contains_key(&(signer as u8));
                let sign_at = state.sign_at[signer].unwrap_or(now.saturating_add(SIGN_US));
                let remaining = sign_at.saturating_sub(now).saturating_add(BROADCAST_US);
                let check = self.check(
                    &mut state.signers[signer],
                    signer as u8,
                    request.intent,
                    now,
                    remaining,
                    state.applied_floor.as_ref(),
                )?;
                if !check.supports(request) {
                    state.sign_at[signer] = None;
                    continue;
                }
                eligible += 1;
                if has_signed
                    || state
                        .requests
                        .active()
                        .expect("active proposal")
                        .signatures
                        .len()
                        >= 2
                {
                    continue;
                }
                if sign_at > now {
                    if state.sign_at[signer].replace(sign_at) != Some(sign_at) {
                        outputs.push(GovernanceOutput::WakeAt(sign_at));
                    }
                } else {
                    let proof = self.sign(signer as u8, request, digest)?;
                    state.sign_refs[signer] = Some(self.record(outputs, json!({
                        "kind":"signature","delivery":at,"request":request,"proof":proof,"decision":check
                    }))?);
                    checked(
                        state
                            .requests
                            .active_mut()
                            .expect("active proposal")
                            .sign(proof),
                    )?;
                }
            }
            if eligible >= 2 {
                state.eligible_at.get_or_insert(now);
            } else {
                state.eligible_at = None;
            }
        }
        let proposal = state.requests.active().expect("active proposal");
        if proposal.signatures.len() < 2 {
            return Ok(());
        }
        let mut signers: Vec<_> = proposal.signatures.values().cloned().collect();
        signers.sort_by_key(|p| p.address);
        let Some(send_at) = state.send_at else {
            state.send_at = now.checked_add(BROADCAST_US);
            if let Some(at) = state.send_at {
                outputs.push(GovernanceOutput::WakeAt(at));
            }
            return Ok(());
        };
        if send_at > now {
            return Ok(());
        }
        let mut checks = Vec::new();
        let mut valid = true;
        let mut interval = [0, u64::MAX];
        for proof in &signers {
            let check = self.check(
                &mut state.signers[usize::from(proof.signer)],
                proof.signer,
                request.intent,
                now,
                0,
                state.applied_floor.as_ref(),
            )?;
            valid &= check.supports(request);
            if let Some([lower, upper]) = check.interval_us() {
                interval[0] = interval[0].max(lower);
                interval[1] = interval[1].min(upper);
            } else {
                valid = false;
            }
            checks.push(self.record(
                outputs,
                json!({
                    "kind":"broadcast_recheck","delivery":at,"request":request,
                    "signer":proof.signer,"decision":check,"eligible_at":state.eligible_at
                }),
            )?);
        }
        if !valid || interval[0] > interval[1] {
            abandon(state, "SEND_GUARD_LOST")?;
            outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
            self.record(outputs, json!({
                "kind":"abandoned","tick_us":now,"request":request,"reason":"SEND_GUARD_LOST","checks":checks
            }))?;
            return Ok(());
        }
        let Some(nonce) = self.host.nonce()? else {
            outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
            return Ok(());
        };
        let previously_prepared = self.host.authority(json!({
            "op":"get","request_id":request.request_id,"digest":hex(digest.as_bytes())
        }))?;
        if !previously_prepared.is_null() && previously_prepared["nonce"] != nonce {
            // The signing port only prepares bytes. A persisted Signed proposal
            // with no release record can safely discard a prepared, unused nonce.
            abandon(state, "PREPARED_NONCE_NO_LONGER_AVAILABLE")?;
            self.record(
                outputs,
                json!({
                    "kind":"abandoned","tick_us":now,"request":request,
                    "reason":"PREPARED_NONCE_NO_LONGER_AVAILABLE","prior":previously_prepared
                }),
            )?;
            outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
            return Ok(());
        }
        let (tx, signed) = self.prepare(request, digest, [&signers[0], &signers[1]], nonce)?;
        let outbox = Outbox {
            action_id: format!("control/{}", request.request_id),
            raw_tx_ref: self.evidence(&tx.raw, "tx")?,
            request_ref: self.record(
                outputs,
                json!({
                    "kind":"release_intent","tick_us":now,"request":request,"signed":signed,
                    "eligible_at":state.eligible_at,"rechecks":checks,"signatures":state.sign_refs,
                    "domain":self.binding.domain,"config_ref":self.binding.config_hash,
                    "inclusion_interval_us":interval
                }),
            )?,
            tx_hash: tx.hash,
            nonce: tx.nonce,
            inclusion_interval_us: interval,
        };
        let proposal = state.requests.active_mut().expect("active proposal");
        checked(proposal.record_prepared(tx))?;
        checked(proposal.release())?;
        outputs.push(GovernanceOutput::Submit(outbox.intent()));
        outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
        state.outbox = Some(outbox);
        Ok(())
    }

    fn reconcile(&self, state: &State, now: u64, outputs: &mut Vec<GovernanceOutput>) {
        if !state.requests.stopped
            && let Some(item) = state.outbox.as_ref()
            && state
                .requests
                .active()
                .is_some_and(|p| matches!(p.stage, Stage::SubmittedUnknown | Stage::Included(_)))
        {
            outputs.push(GovernanceOutput::Reconcile(item.intent()));
            outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
        }
    }

    fn transaction(
        &self,
        state: &mut State,
        at: Delivery,
        tx: L1Transaction,
        outputs: &mut Vec<GovernanceOutput>,
    ) -> PortResult<()> {
        if tx.lane != L1Lane::Governance {
            return Ok(());
        }
        let Some(proposal) = state.requests.history.values().find(|p| {
            p.released
                && p.prepared
                    .as_ref()
                    .is_some_and(|prepared| prepared.hash == tx.tx_hash)
        }) else {
            return Ok(());
        };
        if proposal
            .prepared
            .as_ref()
            .is_none_or(|prepared| prepared.nonce != tx.nonce)
        {
            return Err(problem(
                "included governance transaction has a different nonce",
            ));
        }
        let request = proposal.payload;
        let control = self.host.control_position(&tx, request)?;
        let inclusion = Inclusion {
            hash: tx.tx_hash,
            block_hash: tx.block.hash,
            block: tx.block.height,
            tx: tx.transaction_index,
            timestamp_s: tx.timestamp_s,
            succeeded: tx.successful,
            control,
        };
        if let Err(reason) = state.requests.include(
            request.request_id,
            inclusion,
            tx.stage == L1Stage::Finalized,
        ) {
            if !state.requests.stopped {
                return Err(problem(reason));
            }
            self.record(
                outputs,
                json!({
                    "kind":"terminal_conflict","delivery":at,"request":request,
                    "transaction":tx,"reason":reason
                }),
            )?;
            return Ok(());
        }
        let interval = state
            .outbox
            .as_ref()
            .filter(|outbox| outbox.tx_hash == tx.tx_hash)
            .map(|outbox| outbox.inclusion_interval_us);
        let within_budget = interval
            .zip(tx.timestamp_s.checked_mul(1_000_000))
            .map(|([low, high], actual)| (low..=high).contains(&actual));
        self.record(
            outputs,
            json!({
                "kind":"transaction_observed","delivery":at,"request":request,"transaction":tx,
                "act_us":inclusion.act_us(),"control":control,"within_budget":within_budget
            }),
        )?;
        if state.requests.active.is_none() {
            reset_slot(state);
        } else if tx.stage == L1Stage::Finalized && tx.successful
            && let Some(proof) = state.early_applications.iter()
                .find(|proof| matches!(proof.replay.position.index, ReplayIndex::L1(pos) if Some(pos) == control))
                .cloned()
        {
            self.applied(state, outputs, request, proof)?;
        }
        Ok(())
    }

    fn applied(
        &self,
        state: &mut State,
        outputs: &mut Vec<GovernanceOutput>,
        request: ControlRequest,
        proof: AppliedControl,
    ) -> PortResult<()> {
        checked(state.requests.resolve_kind(
            request.request_id,
            proof.replay.position.clone(),
            request.intent.kind(),
            proof.replay.applied,
        ))?;
        if proof.replay.applied {
            state.applied_floor = Some(proof.replay.position.clone());
            for signer in &mut state.signers {
                if !covers(signer.replay_pc(), &proof.replay.position) {
                    *signer = SignerState::default();
                }
            }
        }
        reset_slot(state);
        self.record(
            outputs,
            json!({
                "kind":"control_applied","delivery":proof.delivery,"request":request,
                "position":proof.replay.position,"applied":proof.replay.applied,"replay_ref":proof.reference
            }),
        )?;
        Ok(())
    }
}

impl<H: Host> GovernancePort for Committee<'_, H> {
    fn step(&mut self, at: Delivery, input: GovernanceInput) -> PortResult<Vec<GovernanceOutput>> {
        let now = at.delivered_tick_us;
        if at.produced_tick_us > now || now < self.state.last_tick {
            return Err(problem("out-of-order governance delivery"));
        }
        let mut state = self.state.clone();
        state.last_tick = now;
        let mut outputs = Vec::new();
        match input {
            GovernanceInput::Signer {
                observation,
                delivery,
                publisher_paths,
            } => {
                let signer = observation.signer_id;
                let current = state
                    .applied_floor
                    .as_ref()
                    .is_none_or(|floor| covers(observation.replay_pc.as_ref(), floor));
                if !current {
                    self.record(
                        &mut outputs,
                        json!({
                            "kind":"signer_before_control_floor","signer":signer,"delivery":at,
                            "observation":observation,"applied_floor":state.applied_floor
                        }),
                    )?;
                    self.persist(state)?;
                    return Ok(outputs);
                }
                let view = state
                    .signers
                    .get_mut(usize::from(signer))
                    .ok_or_else(|| problem("unknown signer"))?;
                view.observe(
                    &self.config,
                    at,
                    *observation,
                    delivery.as_deref(),
                    publisher_paths,
                    &SignerBytes(&self.host, signer),
                )?;
                self.decisions(&mut state, at, &mut outputs)?;
                // Hub runs this poll after this tick's reader inputs are installed.
                outputs.push(GovernanceOutput::WakeAt(now));
            }
            GovernanceInput::Poll => {
                self.advance(&mut state, at, &mut outputs)?;
                // Absence of a reply is treated as unknown, including after a restart
                // between durable outbox preparation and Hub release.
                if !outputs
                    .iter()
                    .any(|r| matches!(r, GovernanceOutput::Submit(_)))
                {
                    self.reconcile(&state, now, &mut outputs);
                }
            }
            GovernanceInput::EnqueueReceipt(receipt) => {
                if state
                    .outbox
                    .as_ref()
                    .is_some_and(|item| item.tx_hash == receipt.tx_hash)
                {
                    self.record(
                        &mut outputs,
                        json!({"kind":"enqueue_receipt","delivery":at,"receipt":receipt}),
                    )?;
                    outputs.push(GovernanceOutput::WakeAt(now.saturating_add(POLL_US)));
                }
            }
            GovernanceInput::Transaction(tx) => {
                self.transaction(&mut state, at, tx, &mut outputs)?
            }
            GovernanceInput::ControlApplied {
                position,
                replay_ref,
            } => {
                if !state.requests.stopped
                    && let Some(proposal) = state.requests.active()
                    && proposal.released
                {
                    let request = proposal.payload;
                    let replay = self.host.control_replay(&replay_ref)?;
                    if replay.position.kind == request.intent.kind()
                        && replay.position.index == ReplayIndex::L1(position)
                    {
                        let proof = AppliedControl {
                            replay,
                            reference: replay_ref,
                            delivery: at,
                        };
                        if matches!(proposal.stage, Stage::Finalized(included) if included.control == Some(position))
                        {
                            self.applied(&mut state, &mut outputs, request, proof)?;
                        } else if proposal.finalized.is_none()
                            && !state
                                .early_applications
                                .iter()
                                .any(|prior| prior.replay == proof.replay)
                        {
                            self.record(
                                &mut outputs,
                                json!({
                                    "kind":"control_application_waiting_receipt","delivery":at,
                                    "replay":proof.replay,"reference":proof.reference
                                }),
                            )?;
                            state.early_applications.push(proof);
                        }
                    }
                }
            }
            GovernanceInput::Probe(_) => {
                // Independent closed signed rounds are consumed on each Signer observation.
            }
        }
        self.persist(state)?;
        Ok(outputs)
    }
}

fn abandon(state: &mut State, reason: &str) -> PortResult<()> {
    checked(state.requests.abandon(reason))?;
    reset_slot(state);
    Ok(())
}

fn reset_slot(state: &mut State) {
    state.sign_at = [None; 3];
    state.send_at = None;
    state.eligible_at = None;
    state.sign_refs = [None, None, None];
    state.outbox = None;
    state.early_applications.clear();
}

fn covers(observed: Option<&ReplayPosition>, floor: &ReplayPosition) -> bool {
    observed.is_some_and(|position| {
        compare_positions(position, floor).is_ok_and(|order| !order.is_lt())
    })
}

fn fixed<const N: usize>(value: &Value) -> PortResult<[u8; N]> {
    let text = value
        .as_str()
        .ok_or_else(|| problem("Authority response missing hexadecimal field"))?;
    Ok(decode_fixed(text, "Authority response")?)
}
