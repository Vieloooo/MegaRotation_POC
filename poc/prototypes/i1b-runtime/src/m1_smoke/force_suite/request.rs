use std::collections::BTreeMap;

use poc_types::domain::{Hash32, L1Position, ReplayIndex, ReplayKind, ReplayPosition};
use serde::{Deserialize, Serialize};

pub(super) const THRESHOLD: usize = 2;
const PROPOSAL_US: u64 = 1_000_000;

/// Fields that can change the EIP-712 payload, independent of the two reserved
/// counters and the fixed caller and Authority domain. cid and G height are evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Intent {
    pub target_beta: u64,
    pub enabled_mask: u8,
    pub order: [u8; 3],
    pub signed_floor: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Payload<I = Intent> {
    pub request_id: u64,
    pub control_seq: u64,
    #[serde(flatten)]
    pub intent: I,
}

/// EIP-712 signature after recovering and checking the configured member through
/// the existing L1 codec. The governance reducer also checks digest and uniqueness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Signature {
    pub signer: u8,
    pub address: [u8; 20],
    pub digest: Hash32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PreparedTx {
    pub digest: Hash32,
    pub sender: [u8; 20],
    pub nonce: u64,
    pub hash: Hash32,
    pub raw: Vec<u8>,
    pub signers: [u8; THRESHOLD],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Inclusion {
    pub hash: Hash32,
    pub block_hash: Hash32,
    pub block: u64,
    pub tx: u64,
    pub timestamp_s: u64,
    pub succeeded: bool,
    pub control: Option<L1Position>,
}

impl Inclusion {
    pub fn act_us(self) -> Option<u64> {
        self.timestamp_s.checked_add(10)?.checked_mul(1_000_000)
    }

    fn valid(self) -> bool {
        self.act_us().is_some()
            && match (self.succeeded, self.control) {
                (true, Some(pos)) => pos.block == self.block && pos.tx == self.tx,
                (false, None) => true,
                _ => false,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Stage {
    Proposed,
    Signed,
    SubmittedUnknown,
    Included(Inclusion),
    Finalized(Inclusion),
    Applied(ReplayPosition),
    Noop(ReplayPosition),
    Failed,
    Abandoned(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Proposal<I = Intent> {
    pub payload: Payload<I>,
    pub digest: Hash32,
    pub proposed_us: u64,
    pub proposer: u8,
    pub stage: Stage,
    pub signatures: BTreeMap<u8, Signature>,
    pub prepared: Option<PreparedTx>,
    pub finalized: Option<Inclusion>,
    pub released: bool,
}

impl<I> Proposal<I> {
    pub fn expired(&self, now_us: u64) -> bool {
        now_us
            .checked_sub(self.proposed_us)
            .is_none_or(|age| age >= PROPOSAL_US)
    }

    pub fn sign(&mut self, proof: Signature) -> Result<bool, &'static str> {
        if !matches!(self.stage, Stage::Proposed | Stage::Signed) || self.released {
            return Err("STALE_SIGNATURE");
        }
        if proof.digest != self.digest || proof.signer >= 3 || proof.bytes.len() != 65 {
            return Err("WRONG_SIGNATURE_SUBJECT");
        }
        if let Some(previous) = self.signatures.get(&proof.signer) {
            return if previous == &proof {
                Ok(false)
            } else {
                Err("CONFLICTING_SIGNATURE")
            };
        }
        if self
            .signatures
            .values()
            .any(|signature| signature.address == proof.address)
        {
            return Err("DUPLICATE_GOVERNANCE_MEMBER");
        }
        self.signatures.insert(proof.signer, proof);
        if self.signatures.len() >= THRESHOLD {
            self.stage = Stage::Signed;
        }
        Ok(true)
    }

    pub fn record_prepared(&mut self, tx: PreparedTx) -> Result<(), &'static str> {
        if let Some(previous) = &self.prepared {
            return if previous == &tx {
                Ok(())
            } else {
                Err("CONFLICTING_PREPARED_TRANSACTION")
            };
        }
        if self.released
            || tx.digest != self.digest
            || tx.raw.is_empty()
            || !matches!(self.stage, Stage::Signed | Stage::Abandoned(_))
        {
            return Err("INVALID_PREPARED_TRANSACTION");
        }
        let [a, b] = tx.signers;
        let (Some(a), Some(b)) = (self.signatures.get(&a), self.signatures.get(&b)) else {
            return Err("INVALID_PREPARED_SIGNATURES");
        };
        if a.address >= b.address {
            return Err("INVALID_PREPARED_SIGNATURES");
        }
        self.prepared = Some(tx);
        Ok(())
    }

    pub fn release(&mut self) -> Result<(), &'static str> {
        if self.stage != Stage::Signed || self.released || self.prepared.is_none() {
            return Err("INVALID_TRANSACTION_RELEASE");
        }
        // This state and the pending submit are committed together before the Ack.
        // From that boundary onward an unobserved send is conservatively unknown.
        self.released = true;
        self.stage = Stage::SubmittedUnknown;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Requests<I = Intent> {
    pub active: Option<u64>,
    pub history: BTreeMap<u64, Proposal<I>>,
    pub last_request_id: u64,
    pub last_control_seq: u64,
    pub stopped: bool,
}

impl<I> Default for Requests<I> {
    fn default() -> Self {
        Self {
            active: None,
            history: BTreeMap::new(),
            last_request_id: 0,
            last_control_seq: 0,
            stopped: false,
        }
    }
}

impl<I> Requests<I> {
    pub fn validate(&self) -> Result<(), &'static str> {
        let invalid = self.history.iter().any(|(id, row)| {
            let open = matches!(
                row.stage,
                Stage::Proposed
                    | Stage::Signed
                    | Stage::SubmittedUnknown
                    | Stage::Included(_)
                    | Stage::Finalized(_)
            );
            *id != row.payload.request_id
                || *id > self.last_request_id
                || row.payload.control_seq > self.last_control_seq
                || row.proposer >= 3
                || open != (self.active == Some(*id))
                || (row.released && row.prepared.is_none())
                || row.signatures.iter().any(|(signer, proof)| {
                    *signer >= 3
                        || proof.signer != *signer
                        || proof.digest != row.digest
                        || proof.bytes.len() != 65
                })
        });
        if invalid
            || self
                .active
                .is_some_and(|id| !self.history.contains_key(&id))
        {
            return Err("INVALID_DURABLE_GOVERNANCE_REQUESTS");
        }
        Ok(())
    }

    pub fn next(&self, intent: I, on_chain_id: u64, on_chain_seq: u64) -> Option<Payload<I>> {
        if self.active.is_some() || self.stopped {
            return None;
        }
        Some(Payload {
            request_id: self.last_request_id.max(on_chain_id).checked_add(1)?,
            control_seq: self.last_control_seq.max(on_chain_seq).checked_add(1)?,
            intent,
        })
    }

    pub fn propose(&mut self, payload: Payload<I>, digest: Hash32, proposed_us: u64, proposer: u8) {
        debug_assert!(self.active.is_none() && !self.stopped);
        let request_id = payload.request_id;
        self.last_request_id = request_id;
        self.last_control_seq = payload.control_seq;
        self.active = Some(request_id);
        self.history.insert(
            request_id,
            Proposal {
                payload,
                digest,
                proposed_us,
                proposer,
                stage: Stage::Proposed,
                signatures: BTreeMap::new(),
                prepared: None,
                finalized: None,
                released: false,
            },
        );
    }

    pub fn abandon(&mut self, reason: &str) -> Result<(), &'static str> {
        let proposal = self.active_mut().ok_or("MISSING_REQUEST")?;
        if proposal.released {
            return Err("RELEASED_REQUEST");
        }
        proposal.stage = Stage::Abandoned(reason.into());
        self.active = None;
        Ok(())
    }

    pub fn active(&self) -> Option<&Proposal<I>> {
        self.history.get(&self.active?)
    }

    pub fn active_mut(&mut self) -> Option<&mut Proposal<I>> {
        self.history.get_mut(&self.active?)
    }

    pub fn include(
        &mut self,
        id: u64,
        inclusion: Inclusion,
        finalized: bool,
    ) -> Result<(), &'static str> {
        let proposal = self.history.get_mut(&id).ok_or("MISSING_REQUEST")?;
        if !inclusion.valid()
            || proposal.prepared.as_ref().map(|tx| tx.hash) != Some(inclusion.hash)
        {
            return Err("WRONG_RECEIPT");
        }
        if let Some(previous) = proposal.finalized {
            return if previous == inclusion {
                Ok(())
            } else {
                self.stopped = true;
                Err("FINALIZED_PREFIX_CONFLICT")
            };
        }
        if self.active != Some(id)
            || !matches!(proposal.stage, Stage::SubmittedUnknown | Stage::Included(_))
        {
            return Err("STALE_RECEIPT");
        }
        if matches!(proposal.stage, Stage::Included(previous) if previous != inclusion) {
            return Err("MISSING_CANONICAL_REMOVAL");
        }
        if finalized {
            proposal.finalized = Some(inclusion);
            proposal.stage = if inclusion.succeeded {
                Stage::Finalized(inclusion)
            } else {
                Stage::Failed
            };
            if !inclusion.succeeded {
                self.active = None;
            }
        } else {
            proposal.stage = Stage::Included(inclusion);
        }
        Ok(())
    }

    pub fn removed(&mut self, id: u64, block_hash: Hash32) -> Result<(), &'static str> {
        let proposal = self.history.get_mut(&id).ok_or("MISSING_REQUEST")?;
        if proposal
            .finalized
            .is_some_and(|row| row.block_hash == block_hash)
        {
            self.stopped = true;
            return Err("FINALIZED_PREFIX_CONFLICT");
        }
        if matches!(proposal.stage, Stage::Included(row) if row.block_hash == block_hash) {
            proposal.stage = Stage::SubmittedUnknown;
        }
        Ok(())
    }

    pub fn resolve_kind(
        &mut self,
        id: u64,
        position: ReplayPosition,
        kind: ReplayKind,
        applied: bool,
    ) -> Result<(), &'static str> {
        let proposal = self.history.get_mut(&id).ok_or("MISSING_REQUEST")?;
        let terminal = if applied {
            Stage::Applied(position.clone())
        } else {
            Stage::Noop(position.clone())
        };
        if proposal.stage == terminal {
            return Ok(());
        }
        if matches!(proposal.stage, Stage::Applied(_) | Stage::Noop(_)) {
            self.stopped = true;
            return Err("FINALIZED_PREFIX_CONFLICT");
        }
        let Stage::Finalized(inclusion) = proposal.stage else {
            return Err("CONTROL_NOT_FINALIZED");
        };
        let ReplayIndex::L1(actual) = position.index else {
            return Err("WRONG_CONTROL_POSITION");
        };
        if self.active != Some(id)
            || position.kind != kind
            || position.key_us != inclusion.act_us().ok_or("WRONG_CONTROL_POSITION")?
            || inclusion.control != Some(actual)
        {
            return Err("WRONG_CONTROL_POSITION");
        }
        proposal.stage = terminal;
        self.active = None;
        Ok(())
    }
}

impl Requests {
    pub fn resolve(
        &mut self,
        id: u64,
        position: ReplayPosition,
        applied: bool,
    ) -> Result<(), &'static str> {
        self.resolve_kind(id, position, ReplayKind::Force, applied)
    }
}
