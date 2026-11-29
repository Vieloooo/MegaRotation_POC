//! RESUME v1 ports. Hub transports released values between isolated roles.
pub use super::super::force_suite::types::{
    EspressoTip, FileRef, L1Enqueue, L1EnqueueReceipt, L1Lane, L1Tip, ProbeReply, ProbeRequest,
    SignerObservation, SubmissionBudget, TraceOutcome,
};
pub use batch_services::accepted_view::FinalizedBlock as FinalizedL1Block;
pub use poc_derivation::ResumeCut;
pub use poc_types::domain::{
    Cid, ExecutionAnchor, Hash32, L1BlockRef, L1Position, Pid, RegionId, ResultKey,
};
pub use poc_viewer_gfr::{ReplayPosition, ResumeBasis, decode_position, encode_position};
pub use sim_espresso::{EspressoPosition, FinalizedBlock as FinalizedEspressoBlock};

use serde::{Deserialize, Serialize};

pub const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderId {
    GfrA,
    GfrB,
    #[serde(rename = "d_a")]
    DA,
    #[serde(rename = "d_b")]
    DB,
    Signer0,
    Signer1,
    Signer2,
    Certifier,
}

/// Hub delivery coordinates. Redelivery keeps event_id and producer_seq.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub event_id: u64,
    pub producer_seq: u64,
    pub produced_tick_us: u64,
    pub delivered_tick_us: u64,
    pub causal_wave: u64,
}

/// One delivery attempt. Position hex uses the existing GFR position codec.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRecord {
    pub schema_version: u16,
    pub run_id: String,
    pub seq: u64,
    pub producer: String,
    pub recipient: String,
    pub kind: String,
    pub delivery: Delivery,
    pub tie_rank: String,
    pub public_key_us: Option<u64>,
    pub replay_position: Option<String>,
    pub l1_position: Option<L1Position>,
    pub local_clock: Option<LocalClockUse>,
    pub raw_ref: FileRef,
    pub committed_ack_ref: Option<FileRef>,
    pub outcome: TraceOutcome,
    pub outcome_ref: Option<FileRef>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalClockUse {
    pub local_us: i64,
    pub sample_seq: u64,
    pub lease_end_tick_us: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultStatus {
    Committed,
    Replay,
    Unhit,
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaultReceipt {
    pub run_id: String,
    pub batch_id: u64,
    pub trigger: super::config::Trigger,
    pub resolved_tick_us: u64,
    pub status: FaultStatus,
    pub operations_ref: FileRef,
    pub hit_ref: Option<FileRef>,
    pub before_after_ref: Option<FileRef>,
}

/// A role resolves only material delivered to it in its own committed prefix.
pub trait DeliveredBytes {
    fn read(&self, reference: &FileRef) -> super::PortResult<Vec<u8>>;
}

/// All references identify source bytes. The region leaves through a committed native Ack.
#[derive(Clone, Debug)]
pub struct RegionalResult {
    pub key: ResultKey,
    pub height: u64,
    pub delivered_by: Pid,
    pub final_ref: FileRef,
    pub body_ref: FileRef,
    pub ancestry_ref: FileRef,
    pub ack_ref: FileRef,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublisherStage {
    Queued,
    Submitted,
    Recorded,
    Rejected,
}

#[derive(Clone, Debug)]
pub struct PublisherProgress {
    pub key: ResultKey,
    pub height: u64,
    pub stage: PublisherStage,
    pub attempt: Option<u64>,
    pub position: Option<EspressoPosition>,
    pub raw_ref: FileRef,
}

/// Completeness means all proof/body/ancestry are publicly available at this log position.
#[derive(Clone, Debug)]
pub struct PublicComplete {
    pub key: ResultKey,
    pub first_complete: EspressoPosition,
    pub theta_us: u64,
    pub provenance_ref: FileRef,
}

#[derive(Clone, Debug)]
pub struct PublisherPath {
    pub region: RegionId,
    pub publisher_id: String,
    pub endpoint_id: String,
    pub ready: bool,
    pub observed_tick_us: u64,
    pub evidence_ref: FileRef,
}

#[derive(Debug)]
pub enum UpstreamInput {
    Regional(RegionalResult),
    OrderingMode(super::config::EspressoMode),
    PublisherRunning(bool),
    Poll,
}

#[derive(Debug)]
pub enum UpstreamOutput {
    Publication(PublisherProgress),
    Finalized(FinalizedEspressoBlock, FileRef),
    Complete(PublicComplete),
    Path(PublisherPath),
    WakeAt(u64),
}

/// One transaction can pair logs whose normalized indexes differ from RPC logIndex.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumePair {
    pub block: L1BlockRef,
    pub timestamp_s: u64,
    pub tx_hash: Hash32,
    pub request_id: Hash32,
    pub control_seq: u64,
    pub cursor_set: L1Position,
    pub resume_recorded: L1Position,
    pub cursor_set_rpc_log_index: u64,
    pub resume_rpc_log_index: u64,
    pub prev_cursor: u64,
    pub target_height: u64,
    pub signed_origin: u64,
    pub receipt_ref: FileRef,
}

#[derive(Clone, Debug)]
pub struct HistoricalCut {
    pub reader: ReaderId,
    pub pair: ResumePair,
    pub cut: ResumeCut,
    pub basis: ResumeBasis,
    pub cut_ref: FileRef,
}

/// A single GFR commit. The range in Append is contiguous. Replace saves both prefixes.
#[derive(Clone, Debug)]
pub struct GCommit {
    pub reader: ReaderId,
    pub previous: Option<ReplayPosition>,
    pub position: ReplayPosition,
    pub before_branch: u64,
    pub after_branch: u64,
    pub cid: Option<Cid>,
    pub change: GChange,
    pub replay_ref: FileRef,
}

#[derive(Clone, Debug)]
pub enum GChange {
    Lifecycle,
    Append {
        first_height: u64,
        last_height: u64,
        rows_ref: FileRef,
    },
    Replace {
        resume_position: L1Position,
        old_prefix_ref: FileRef,
        new_prefix_ref: FileRef,
        cut_ref: FileRef,
    },
}

#[derive(Debug)]
pub enum DerivationInput {
    FinalizedL1 {
        block: FinalizedL1Block,
        block_ref: FileRef,
    },
    DaBody {
        commitment: Hash32,
        body_ref: FileRef,
    },
}

#[derive(Debug)]
pub enum DeliveryInput {
    GCommitted(GCommit),
    FinalizedL1 {
        block: FinalizedL1Block,
        block_ref: FileRef,
    },
    EnqueueReceipt(L1EnqueueReceipt),
    Transaction(L1Transaction),
    BatcherRunning(bool),
    CertifierRunning(bool),
    DaWritable(bool),
    Poll,
}

#[derive(Clone, Debug)]
pub struct ChainTip {
    pub height: u64,
    pub native_hash: Hash32,
    pub origin: L1BlockRef,
    pub post_state_root: Hash32,
    pub prefix_ref: FileRef,
}

#[derive(Clone, Debug)]
pub struct DeliveryView {
    pub reader: ReaderId,
    pub verified_l1: Option<L1Tip>,
    pub d: Option<ChainTip>,
    pub inbox_cursor: Option<u64>,
    pub cursor_written_at: Option<L1Position>,
    pub pending_advance_bound: Option<u64>,
    pub pending_bound_through_block: Option<u64>,
    pub pending_jobs_ref: Option<FileRef>,
    pub l1_write_ready_ref: Option<FileRef>,
    pub batcher_ready_ref: Option<FileRef>,
    pub certifier_ready_ref: Option<FileRef>,
    pub da_ready_ref: Option<FileRef>,
    pub missing: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Wait {
    pub reader: ReaderId,
    pub next_gfr_position: Option<ReplayPosition>,
    pub l1_position: Option<L1Position>,
    pub missing: Vec<String>,
}

/// Returned to Hub only. A reducer cannot assign the Hub release sequence.
#[derive(Clone, Debug)]
pub struct TxIntent {
    pub lane: L1Lane,
    pub action_id: String,
    pub raw_tx_ref: FileRef,
    pub tx_hash: Hash32,
    pub nonce: u64,
    pub request_or_job_ref: FileRef,
}

/// Stage and actual transaction position are retained even for a reverted transaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct L1Transaction {
    pub lane: L1Lane,
    pub tx_hash: Hash32,
    pub nonce: u64,
    pub block: L1BlockRef,
    pub timestamp_s: u64,
    pub transaction_index: u64,
    pub successful: bool,
    pub stage: L1Stage,
    pub receipt_ref: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum L1Stage {
    Included,
    Finalized,
}

#[derive(Debug)]
pub enum DownstreamOutput {
    View(DeliveryView),
    Cut(Box<HistoricalCut>),
    Wait(Wait),
    Batch(TxIntent),
    Evidence(FileRef),
    WakeAt(u64),
}

#[derive(Debug)]
pub enum GovernanceInput {
    Signer {
        observation: Box<SignerObservation>,
        delivery: Option<Box<DeliveryView>>,
        publisher_paths: Vec<PublisherPath>,
    },
    Probe(ProbeReply),
    EnqueueReceipt(L1EnqueueReceipt),
    Transaction(L1Transaction),
    ControlApplied {
        position: L1Position,
        replay_ref: FileRef,
    },
    Poll,
}

#[derive(Debug)]
pub enum GovernanceOutput {
    Probe(ProbeRequest),
    Evidence(FileRef),
    Submit(TxIntent),
    Reconcile(TxIntent),
    WakeAt(u64),
}

/// Reducers run synchronously on delivery and persist state before the Hub commits a release.
pub trait UpstreamPort {
    fn step(
        &mut self,
        at: Delivery,
        input: UpstreamInput,
    ) -> super::PortResult<Vec<UpstreamOutput>>;
}

pub trait DownstreamPort {
    fn delivery(
        &mut self,
        at: Delivery,
        input: DeliveryInput,
    ) -> super::PortResult<Vec<DownstreamOutput>>;
    fn derive(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        input: DerivationInput,
    ) -> super::PortResult<Vec<DownstreamOutput>>;
}

pub trait GovernancePort {
    fn step(
        &mut self,
        at: Delivery,
        input: GovernanceInput,
    ) -> super::PortResult<Vec<GovernanceOutput>>;
}
