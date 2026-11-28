//! Shared Force suite input and port values. References identify original material.

pub use crate::ClockSample;
pub use batch_services::source::{
    BatchSource, BatchSource as CommittedGSource, FixtureSnapshot, SourceQuery,
};
pub use poc_types::domain::{
    Cid, Hash32, L1BlockRef, L1Position, MemberId, Pid, RegionId, ReplayPosition,
};
pub use poc_viewer_gfr::{compare_positions, decode_position, encode_position};

use crate::{
    Error,
    native_wire::{Ack, Grant},
};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRef {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioInput {
    pub version: String,
    pub provenance: ScenarioProvenance,
    pub case_id: String,
    pub run_id: String,
    pub profile: SuiteProfile,
    pub seeds: Seeds,
    pub grace_us: u64,
    pub fault_batches: Vec<FaultBatch>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub schedule: Option<FrozenSchedule>,
    pub end: EndCondition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioProvenance {
    Scenario,
    Synthetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seeds {
    pub fault: u64,
    pub scheduler: u64,
    pub workload: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteProfile {
    pub id: String,
    pub backend_kind: BackendKind,
    pub registry: FileRef,
    pub public_config: FileRef,
    pub policy_history: FileRef,
    pub dep: FileRef,
    pub workload: FileRef,
    pub clock_and_links: FileRef,
    pub sequence_window_blocks: u64,
    pub window_heights: u64,
    pub clock_error_us: u64,
    pub rpc_one_way_us: u64,
    pub l1_slot_us: u64,
    pub l2_slot_us: u64,
    pub limits: Limits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendKind {
    #[serde(rename = "native-15")]
    Native15,
    #[serde(rename = "region-model")]
    RegionModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_events: u64,
    pub max_evidence_bytes: u64,
    pub dep_through_height: u64,
    pub l1_through_block: u64,
    pub payer_initial_balance: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaultBatch {
    pub batch_id: u64,
    pub tick_us: u64,
    pub operations: Vec<FaultOperation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaultOperation {
    Reachability {
        region: RegionId,
        mask: u8,
    },
    Participation {
        region: RegionId,
        mask: u8,
    },
    Production {
        region: RegionId,
        enabled: bool,
    },
    Publication {
        region: RegionId,
        enabled: bool,
    },
    ReaderMaterial {
        reader: String,
        stream: ReaderStream,
        object_key: String,
        available: bool,
    },
    Service {
        service: Service,
        available: bool,
    },
    LoseBroadcastReply {
        lane: L1Lane,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderStream {
    L1Control,
    L1Batch,
    Espresso,
    Da,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Probe,
    Publisher,
    Ordering,
    Batcher,
    Certifier,
    Da,
    L1Reader,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenSchedule {
    pub format: String,
    pub file: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndCondition {
    pub freeze: Freeze,
    pub stop: StopCondition,
    pub hard_end_us: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Freeze {
    AtTick { tick_us: u64 },
    FirstGCovering { height: u64 },
    None {},
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopCondition {
    AtHardEnd,
    BothDCoverFrozenPrefix,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeRequest {
    pub region: RegionId,
    pub pid: Pid,
    pub round: u64,
    pub nonce: u64,
    pub run_id: Hash32,
    pub config_hash: Hash32,
    pub start_us: u64,
    pub close_us: u64,
    pub challenge_bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeReply {
    pub challenge_bytes: Vec<u8>,
    pub pid: Pid,
    pub signature: Vec<u8>,
    pub received_us: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionStep {
    pub pid: Pid,
    pub cid: Cid,
    pub grant: Grant,
    /// On Create, this resolves to the existing Install and its preparation material.
    pub install_ref: Option<FileRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionStepOutput {
    pub ack: Ack,
    pub events: Vec<RegionEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionEvent {
    pub pid: Pid,
    pub cid: Cid,
    pub branch: u64,
    pub r: u64,
    pub stage: RegionStage,
    pub tick_us: u64,
    pub subject: RegionSubject,
    pub raw_ref: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegionStage {
    Ready,
    Entered,
    ProgressObserved,
    ProofObserved,
    RegionalDelivered,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RegionSubject {
    Lifecycle {},
    Notarize { subject_bytes: Vec<u8> },
    Nullify { subject_bytes: Vec<u8> },
    Final { subject_bytes: Vec<u8> },
    Block { digest: Hash32 },
}

pub trait RegionPort {
    fn probe(&mut self, request: ProbeRequest) -> Result<Option<ProbeReply>, Error>;
    fn step(&mut self, step: RegionStep) -> Result<RegionStepOutput, Error>;
}

/// A0 trace row. `raw_ref` resolves to the exact input delivered to `recipient`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveredEvent {
    pub seq: u64,
    pub run_id: String,
    pub event_id: u64,
    pub source: String,
    pub source_seq: u64,
    pub produced_us: u64,
    pub delivered_us: u64,
    pub recipient: String,
    pub kind: String,
    pub raw_ref: FileRef,
    pub outcome: TraceOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TraceOutcome {
    Committed,
    Wait,
    Reject,
    Replay,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct L1Tip {
    pub block: L1BlockRef,
    pub prefix_ref: FileRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EspressoTip {
    pub q: u64,
    pub theta_us: u64,
    pub prefix_ref: FileRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerObservation {
    pub signer_id: u8,
    pub delivered_event: DeliveredEvent,
    /// Raw delivery and lease evidence for the signer's existing ClockSample.
    pub clock_sample_and_lease_ref: FileRef,
    pub l1_advertised: Option<L1Tip>,
    pub l1_verified: Option<L1Tip>,
    pub espresso_advertised: Option<EspressoTip>,
    pub espresso_verified: Option<EspressoTip>,
    #[serde(with = "optional_replay_position")]
    pub replay_pc: Option<ReplayPosition>,
    pub tail_ref: FileRef,
    pub branch: u64,
    pub cid: Option<Cid>,
    pub g_head_ref: FileRef,
    pub gprime_head_ref: FileRef,
    pub d_head_ref: FileRef,
    pub q: Option<u64>,
    pub theta_us: Option<u64>,
    pub x_begin_us: Option<u64>,
    pub x_progress_us: Option<u64>,
    pub probe_round_refs: Vec<FileRef>,
    pub history_policy_ref: FileRef,
    pub submission_budget_ref: Option<FileRef>,
    pub missing: Vec<String>,
}

mod optional_replay_position {
    use super::{ReplayPosition, decode_position, encode_position};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        position: &Option<ReplayPosition>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let bytes = position
            .as_ref()
            .map(encode_position)
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        bytes.as_deref().map(poc_types::hex).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ReplayPosition>, D::Error> {
        let encoded = Option::<String>::deserialize(deserializer)?;
        let Some(encoded) = encoded else {
            return Ok(None);
        };
        if encoded.len() > 70 || encoded.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return Err(serde::de::Error::custom("invalid replay position hex"));
        }
        let bytes = batch_services::crypto::decode_hex(&format!("0x{encoded}"), 35, "replay_pc")
            .map_err(serde::de::Error::custom)?;
        decode_position(&bytes)
            .map(Some)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GovernanceAction {
    Propose(GovernanceIntent),
    Sign(GovernanceIntent),
    Submit(GovernanceTransaction),
    Reconcile(GovernanceTransaction),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceIntent {
    pub request_id: u64,
    pub control_seq: u64,
    pub payload_ref: FileRef,
    pub digest: Hash32,
    pub signer_or_sender: String,
    pub proof_ref: FileRef,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceTransaction {
    pub request_id: u64,
    pub control_seq: u64,
    pub payload_ref: FileRef,
    pub digest: Hash32,
    pub signer_or_sender: String,
    pub proof_ref: FileRef,
    pub raw_tx_ref: FileRef,
    pub tx_hash: Hash32,
    pub nonce: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignerStepOutput<State, DecisionLog> {
    pub new_state: State,
    pub decision_log: DecisionLog,
    /// Ordered intents for release after the controlled Ack is verified.
    pub pending_actions: Vec<GovernanceAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmissionBudget {
    pub as_of_tick_us: u64,
    pub broadcast_by_us: u64,
    pub inclusion_min_s: u64,
    pub inclusion_max_s: u64,
    pub valid_until_us: u64,
    pub commitment_ref: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum L1Lane {
    Governance,
    Batch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct L1Enqueue {
    pub lane: L1Lane,
    pub action_id: String,
    pub raw_tx_ref: FileRef,
    pub tx_hash: Hash32,
    pub nonce: u64,
    pub request_or_job_ref: FileRef,
    pub release_seq: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct L1EnqueueReceipt {
    pub queue_seq: u64,
    pub tx_hash: Hash32,
    pub status: L1EnqueueStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum L1EnqueueStatus {
    Queued,
    Unknown,
    Included,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct L1Inclusion {
    pub block_hash: Hash32,
    pub number: u64,
    /// L1 block timestamp in seconds, as in the original header.
    pub timestamp: u64,
    pub tx_index: u64,
    /// Index within the unfiltered transaction receipt.
    pub log_index: u64,
    pub receipt_ref: FileRef,
}

impl L1Inclusion {
    pub fn position(&self) -> L1Position {
        L1Position {
            block: self.number,
            tx: self.tx_index,
            log: self.log_index,
        }
    }
}

pub trait L1Port {
    /// A missing delivered commitment means WAIT.
    fn submission_budget(&self, signer_id: u8) -> Result<Option<SubmissionBudget>, Error>;
    /// Reconciliation uses the same released action or original transaction.
    fn enqueue(&mut self, action: L1Enqueue) -> Result<L1EnqueueReceipt, Error>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryEvent {
    pub event_id: u64,
    pub stage: DeliveryStage,
    pub tick_us: u64,
    pub reader: Option<String>,
    pub first: u64,
    pub last: u64,
    pub raw_ref: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DeliveryStage {
    GCommitted,
    Included,
    Finalized,
    ReaderVisible,
    DaRead,
    DExecuted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventPoint {
    pub seq: u64,
    pub tick_us: u64,
    /// SHA-256 of the complete COMMITTED trace line, including its final LF.
    pub event_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub version: u64,
    pub scope: SnapshotScope,
    pub run_id: String,
    pub config_hash: String,
    pub through: EventPoint,
    pub components: SnapshotComponents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapshotScope {
    GovernanceReplay,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotComponents {
    pub governance: FileRef,
    pub region_journals: FileRef,
    pub public_readers: FileRef,
    #[serde(
        default,
        deserialize_with = "present_file_ref",
        skip_serializing_if = "Option::is_none"
    )]
    pub hub: Option<FileRef>,
    #[serde(
        default,
        deserialize_with = "present_file_ref",
        skip_serializing_if = "Option::is_none"
    )]
    pub l1: Option<FileRef>,
    #[serde(
        default,
        deserialize_with = "present_file_ref",
        skip_serializing_if = "Option::is_none"
    )]
    pub delivery_readers: Option<FileRef>,
}

fn present_file_ref<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FileRef>, D::Error> {
    FileRef::deserialize(deserializer).map(Some)
}
