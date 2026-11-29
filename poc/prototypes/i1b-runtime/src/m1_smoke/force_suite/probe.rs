//! Authenticated reachability. A reply establishes only the reachability of its sender.

use commonware_codec::{Copying, DecodeExt, Encode};
use commonware_cryptography::{
    Signer, Verifier,
    ed25519::{PrivateKey, PublicKey, Signature},
};
use poc_types::{
    domain::{Hash32, Pid, RegionId, RegistryRecord},
    hash_parts,
};
use serde::{Deserialize, Serialize};

use super::types::{ProbeReply, ProbeRequest};

pub(super) const ROUND_US: u64 = 1_000_000;
pub(super) const REPLY_US: u64 = 300_000;
pub(super) const FRESH_US: u64 = 2_300_000;
pub(super) const LOG_US: u64 = 100_000;
const DOMAIN: &[u8] = b"PoC/ForceSuite/ProbeReply/v1";
const CHALLENGE: &[u8] = b"PoC/ForceSuite/ProbeChallenge/v1";

pub(super) fn interval(origin_us: u64, round: u64) -> Option<(u64, u64)> {
    let start_us = origin_us.checked_add(round.checked_mul(ROUND_US)?)?;
    Some((start_us, start_us.checked_add(REPLY_US)?))
}

/// Canonical challenge bytes and deterministic, per-identity nonce. The run id,
/// config, round, and recipient are stable across wall-clock pauses and replay.
pub(crate) fn challenge(
    run_id: Hash32,
    config_hash: Hash32,
    pid: Pid,
    round: u64,
    origin_us: u64,
) -> Option<ProbeRequest> {
    let (start_us, close_us) = interval(origin_us, round)?;
    let seed = hash_parts(
        "PoC/ForceSuite/ProbeNonce/v1",
        &[run_id.as_bytes(), config_hash.as_bytes()],
    );
    let base = u64::from_be_bytes(seed[..8].try_into().expect("eight byte prefix"));
    let nonce = base.wrapping_add(round.checked_mul(15)?.checked_add(u64::from(pid.get()))?);
    let region = pid.region();
    let challenge_bytes = [
        CHALLENGE,
        run_id.as_bytes(),
        config_hash.as_bytes(),
        &[region.get(), pid.get()],
        &round.to_be_bytes(),
        &start_us.to_be_bytes(),
        &close_us.to_be_bytes(),
        &nonce.to_be_bytes(),
    ]
    .concat();
    Some(ProbeRequest {
        region,
        pid,
        round,
        nonce,
        run_id,
        config_hash,
        start_us,
        close_us,
        challenge_bytes,
    })
}

pub(crate) fn sign(key: &PrivateKey, request: &ProbeRequest) -> Vec<u8> {
    key.sign(DOMAIN, &request.challenge_bytes).encode().to_vec()
}

/// Check the complete issued challenge set against the frozen registration and
/// run scope, then independently authenticate each received reply.
pub(crate) fn verify_round(
    run_id: Hash32,
    config_hash: Hash32,
    origin_us: u64,
    region: RegionId,
    number: u64,
    registry: &RegistryRecord,
    requests: &[ProbeRequest],
    replies: &[ProbeReply],
) -> Result<(Round, Vec<ReplyResult>), &'static str> {
    registry.validate().map_err(|_| "INVALID_PROBE_REGISTRY")?;
    let mut keys = std::collections::BTreeSet::new();
    if registry
        .entries
        .iter()
        .any(|entry| !keys.insert(entry.identity_key))
    {
        return Err("DUPLICATE_PROBE_REGISTRATION");
    }
    let mut round = Round::new(region, number, origin_us).ok_or("INVALID_ROUND_INTERVAL")?;
    let mut expected = [None; 5];
    for request in requests {
        if request.pid.region() != region
            || challenge(run_id, config_hash, request.pid, number, origin_us).as_ref()
                != Some(request)
        {
            return Err("INVALID_PROBE_CHALLENGE");
        }
        let member = request.pid.member().get() as usize;
        if expected[member].replace(request).is_some() {
            return Err("DUPLICATE_PROBE_CHALLENGE");
        }
    }
    if expected.iter().any(Option::is_none) {
        return Err("MISSING_PROBE_CHALLENGE");
    }
    let mut auth = Vec::with_capacity(replies.len());
    for reply in replies {
        let entry = registry
            .entries
            .get(reply.pid.get() as usize)
            .filter(|entry| entry.pid == reply.pid)
            .ok_or("MISSING_PROBE_REGISTRATION")?;
        let key = PublicKey::decode(Copying(&entry.identity_key))
            .map_err(|_| "INVALID_PROBE_REGISTRATION")?;
        auth.push(round.reply(
            reply,
            expected[reply.pid.member().get() as usize].expect("complete round"),
            &key,
        ));
    }
    Ok((round, auth))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum ReplyResult {
    Counted,
    OutsideRound,
    WrongRegion,
    WrongChallenge,
    BadSignature,
    DuplicateIdentity,
}

/// The progress of validating one raw round. Store this with the event log
/// when a round is being collected rather than delivered as a complete report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Round {
    pub region: RegionId,
    pub number: u64,
    pub start_us: u64,
    pub close_us: u64,
    responsive_mask: u8,
}

impl Round {
    fn new(region: RegionId, number: u64, origin_us: u64) -> Option<Self> {
        let (start_us, close_us) = interval(origin_us, number)?;
        Some(Self {
            region,
            number,
            start_us,
            close_us,
            responsive_mask: 0,
        })
    }

    pub fn count(&self) -> u32 {
        self.responsive_mask.count_ones()
    }

    fn reply(
        &mut self,
        reply: &ProbeReply,
        request: &ProbeRequest,
        key: &PublicKey,
    ) -> ReplyResult {
        if reply.received_us < self.start_us || reply.received_us > self.close_us {
            return ReplyResult::OutsideRound;
        }
        if reply.pid.region() != self.region {
            return ReplyResult::WrongRegion;
        }
        if reply.challenge_bytes != request.challenge_bytes {
            return ReplyResult::WrongChallenge;
        }
        if !Signature::decode(Copying(&reply.signature))
            .is_ok_and(|sig| key.verify(DOMAIN, &reply.challenge_bytes, &sig))
        {
            return ReplyResult::BadSignature;
        }
        let bit = 1 << reply.pid.member().get();
        if self.responsive_mask & bit != 0 {
            return ReplyResult::DuplicateIdentity;
        }
        self.responsive_mask |= bit;
        ReplyResult::Counted
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Reachability {
    #[default]
    Unknown,
    Online,
    Suspect,
    Unreachable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Region {
    pub state: Reachability,
    pub last_round: Option<Round>,
    pub last_report: Option<Hash32>,
    pub failed_rounds: u64,
    unavailable_round: Option<u64>,
}

impl Region {
    pub fn close(
        &mut self,
        round: Round,
        report: Hash32,
        now_us: u64,
    ) -> Result<Option<Reachability>, &'static str> {
        let age = now_us
            .checked_sub(round.close_us)
            .ok_or("EARLY_PROBE_CLOSURE")?;
        if self
            .unavailable_round
            .is_some_and(|missing| round.number <= missing)
        {
            return Ok(None);
        }
        let contiguous = if let Some(previous) = &self.last_round {
            if round.number < previous.number {
                return Ok(None);
            }
            if round.number == previous.number {
                return if self.last_report == Some(report) && *previous == round {
                    Ok(None)
                } else {
                    Err("CONFLICTING_PROBE_REPORT")
                };
            }
            previous.number.checked_add(1) == Some(round.number)
        } else {
            false
        };
        let previous = self.state;
        if age > FRESH_US {
            self.state = Reachability::Unknown;
            self.failed_rounds = 0;
        } else if round.count() >= 4 {
            self.state = Reachability::Online;
            self.failed_rounds = 0;
        } else {
            self.failed_rounds = if contiguous {
                self.failed_rounds.saturating_add(1)
            } else {
                1
            };
            self.state = if self.failed_rounds == 1 {
                Reachability::Suspect
            } else {
                Reachability::Unreachable
            };
        }
        self.last_report = Some(report);
        self.last_round = Some(round);
        Ok((previous != self.state).then_some(previous))
    }

    pub fn unavailable(&mut self, round: Option<u64>) -> Option<Reachability> {
        if round
            .zip(self.last_round.as_ref())
            .is_some_and(|(missing, last)| missing < last.number)
        {
            return None;
        }
        self.unavailable_round = self.unavailable_round.max(round);
        let previous = std::mem::take(&mut self.state);
        self.failed_rounds = 0;
        (previous != Reachability::Unknown).then_some(previous)
    }

    pub fn expire(&mut self, now_us: u64) -> Option<Reachability> {
        if self
            .last_round
            .as_ref()
            .is_some_and(|r| now_us.saturating_sub(r.close_us) > FRESH_US)
        {
            self.unavailable(None)
        } else {
            None
        }
    }

    pub fn fresh_online(&self, now_us: u64) -> bool {
        self.state == Reachability::Online
            && self.last_round.as_ref().is_some_and(|r| {
                r.count() >= 4
                    && now_us
                        .checked_sub(r.close_us)
                        .is_some_and(|age| age <= FRESH_US)
            })
    }
}
