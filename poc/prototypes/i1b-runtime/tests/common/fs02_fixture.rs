use commonware_codec::Encode;
use commonware_cryptography::{Signer, ed25519::PrivateKey};
use poc_types::domain::{
    Anchor, BlockRef, Cid, Hash32, L1BlockRef, MemberId, Pid, PublicConfig, RegionId,
    RegistryEntry, RegistryRecord, ReplayIndex, ReplayKind, ReplayPosition,
};
use sha2::{Digest, Sha256};

use super::{
    governance::{AuthorityCodec, Config, Duty, Observed},
    policy, probe,
    request::{Payload, PreparedTx, Signature},
    types::{
        ClockSample, DeliveredEvent, EspressoTip, FileRef, L1Tip, ProbeRequest, SignerObservation,
        TraceOutcome,
    },
};

pub(super) const RUN: Hash32 = Hash32::new([42; 32]);
pub(super) const PROFILE: Hash32 = Hash32::new([17; 32]);
pub(super) const HEAD: Hash32 = Hash32::new([1; 32]);
pub(super) const CID: Cid = Cid::new(Hash32::new([11; 32]));
pub(super) const SECOND: u64 = 1_000_000;

pub(super) fn reference(path: &str, bytes: &[u8]) -> FileRef {
    FileRef {
        path: path.into(),
        sha256: poc_types::hex(&Sha256::digest(bytes)),
    }
}

pub(super) fn envelope(seq: u64, tick: u64, signer: Option<u8>, raw: FileRef) -> DeliveredEvent {
    DeliveredEvent {
        seq,
        run_id: poc_types::hex(RUN.as_bytes()),
        event_id: seq,
        source: "fixture".into(),
        source_seq: seq,
        produced_us: tick,
        delivered_us: tick,
        recipient: signer.map_or_else(|| "committee".into(), |id| format!("signer{id}")),
        kind: "fixture".into(),
        raw_ref: raw,
        outcome: TraceOutcome::Committed,
    }
}

pub(super) fn config() -> PublicConfig {
    PublicConfig {
        chain_id: 31337,
        rule_version: 1,
        verifier_version: 1,
        registry_hash: HEAD,
        dep_fixture_hash: HEAD,
        l1_fixture_hash: HEAD,
        genesis_state_root: HEAD,
        genesis_native_hash: HEAD,
        genesis: Anchor {
            block: BlockRef {
                height: 0,
                origin: 0,
                block_id: HEAD,
            },
            timestamp_us: 10 * SECOND,
        },
        l2_slot_us: SECOND,
        l1_genesis_timestamp_us: 0,
        l1_block_us: 2 * SECOND,
        t_dep_us: 5 * SECOND,
        t_drift_us: 15 * SECOND,
        metadata_window_us: 1_000,
        byte_limit: 1024,
    }
}

pub(super) fn params(public: &PublicConfig) -> Config<'_> {
    Config {
        public,
        expiry_us: 30 * SECOND,
        grace_us: 8 * SECOND,
    }
}

// The reducer's cryptographic boundary is exercised separately with real M3
// EIP-712 signatures in test_governance_port.py. These are deterministic fixtures.
pub(super) struct FixtureAuthority;

impl AuthorityCodec for FixtureAuthority {
    fn digest(&self, payload: Payload) -> Result<Hash32, &'static str> {
        Ok(Hash32::new(
            Sha256::digest(serde_json::to_vec(&payload).unwrap()).into(),
        ))
    }
    fn sign(&self, signer: u8, payload: Payload) -> Result<Signature, &'static str> {
        Ok(Signature {
            signer,
            address: [signer + 1; 20],
            digest: self.digest(payload)?,
            bytes: vec![signer + 1; 65],
        })
    }
    fn verify_signature(&self, payload: Payload, proof: &Signature) -> bool {
        self.sign(proof.signer, payload).as_ref() == Ok(proof)
    }
    fn verify_prepared(
        &self,
        payload: Payload,
        signatures: [&Signature; 2],
        tx: &PreparedTx,
    ) -> bool {
        tx.digest == self.digest(payload).unwrap()
            && tx.hash == HEAD
            && tx.raw == [24]
            && tx.signers == signatures.map(|proof| proof.signer)
    }
}

pub(super) fn identity_key(pid: Pid) -> PrivateKey {
    PrivateKey::from_seed(303_000 + u64::from(pid.get()))
}

pub(super) fn identity_keys() -> [PrivateKey; 15] {
    std::array::from_fn(|id| identity_key(Pid::new(id as u8).unwrap()))
}

pub(super) fn registry(keys: &[PrivateKey; 15]) -> RegistryRecord {
    RegistryRecord {
        entries: keys
            .iter()
            .enumerate()
            .map(|(id, key)| RegistryEntry {
                pid: Pid::new(id as u8).unwrap(),
                identity_key: key.public_key().encode().as_ref().try_into().unwrap(),
                vote_key: [0; 96],
                pop: [0; 48],
            })
            .collect(),
    }
}

pub(super) fn probe_requests(region: RegionId, round: u64) -> Option<Vec<ProbeRequest>> {
    (0..5)
        .map(|member| {
            let pid = Pid::from_region_member(region, MemberId::new(member).unwrap());
            probe::challenge(RUN, PROFILE, pid, round, 0)
        })
        .collect()
}

pub(super) fn observation_parts(
    delivered: DeliveredEvent,
    signer: u8,
    q: u64,
    theta_us: u64,
    lease_end: u64,
    region: RegionId,
) -> (SignerObservation, Observed) {
    let seq = delivered.seq;
    let tick = delivered.delivered_us;
    let raw = delivered.raw_ref.clone();
    let espresso = EspressoTip {
        q,
        theta_us,
        prefix_ref: raw.clone(),
    };
    let l1 = L1Tip {
        block: L1BlockRef {
            height: 6,
            hash: HEAD,
        },
        prefix_ref: raw.clone(),
    };
    let pc = ReplayPosition {
        key_us: theta_us,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(q),
    };
    (
        SignerObservation {
            signer_id: signer,
            delivered_event: delivered,
            clock_sample_and_lease_ref: raw.clone(),
            l1_advertised: Some(l1.clone()),
            l1_verified: Some(l1),
            espresso_advertised: Some(espresso.clone()),
            espresso_verified: Some(espresso),
            replay_pc: Some(pc),
            tail_ref: raw.clone(),
            branch: 0,
            cid: Some(CID),
            g_head_ref: raw.clone(),
            gprime_head_ref: raw.clone(),
            d_head_ref: raw.clone(),
            q: Some(q),
            theta_us: Some(theta_us),
            x_begin_us: Some(11 * SECOND),
            x_progress_us: Some(11 * SECOND),
            probe_round_refs: Vec::new(),
            history_policy_ref: raw.clone(),
            submission_budget_ref: None,
            missing: Vec::new(),
        },
        Observed {
            duty: Duty::Next {
                cid: CID,
                region,
                h_min: 1,
                h_max: 10,
                assignment_key_us: 0,
            },
            next_height: 2,
            history: Some((
                HEAD,
                policy::PolicyBasis {
                    authorized_mask: 7,
                    proposer_mask: 7,
                    active_mask: 7,
                    order: [0, 1, 2],
                    floor: 3,
                },
            )),
            on_chain_request: 0,
            on_chain_seq: 0,
            public_control_pending: false,
            resume_reason: false,
            clock: Some((
                ClockSample {
                    run_id: RUN.into_bytes(),
                    node: u32::from(signer),
                    incarnation: 1,
                    clock_domain: [0; 32],
                    rate_profile: [0; 32],
                    request_id: seq,
                    sequence: seq,
                    as_of_tick_us: tick,
                    node_time_at_as_of_us: tick as i64,
                    uncertainty_us: 0,
                    lease_end_tick_us: lease_end,
                },
                tick,
            )),
            budget: None,
            physical: Vec::new(),
        },
    )
}
