//! Deterministic Espresso log and independently delivered reader prefixes.
#![forbid(unsafe_code)]

mod reader;
mod wire;

pub use reader::{
    BlockHeader, DeliveryError, FinalizedLogReader, MissingLog, ReadError, ReaderReceipt,
    ReaderState, SourceError, VerifiedPrefix,
};
pub use wire::{WireError, decode_finalized, encode_finalized};

/// Checks that this exact message list fits in one PELG block for this source.
pub fn validate_message_list(source_id: &[u8], messages: &[LogMessage]) -> Result<(), WireError> {
    wire::block_len(source_id, messages).map(|_| ())
}

pub const MAX_SOURCE_BYTES: usize = 256;
pub const MAX_MESSAGE_BYTES: usize = 65_536;
pub const MAX_MESSAGES: usize = 1_024;
pub const MAX_BLOCK_BYTES: usize = 1_048_576;

/// A finite component run retains its history up to these bounds.
pub const MAX_BLOCKS: usize = 4_096;
pub const MAX_LOG_BYTES: usize = 64 * 1024 * 1024;

/// Trusted capacity for a concrete log instance. This choice is not encoded
/// in PELG blocks or reader checkpoints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LogCapacity {
    block_limit: usize,
    byte_limit: usize,
    snapshot_limit: usize,
}

impl LogCapacity {
    pub const STANDARD: Self = Self {
        block_limit: MAX_BLOCKS,
        byte_limit: MAX_LOG_BYTES,
        snapshot_limit: 2 * MAX_LOG_BYTES,
    };
    pub const LONG: Self = Self {
        block_limit: 16_384,
        byte_limit: 128 * 1024 * 1024,
        // A PERS fragment adds a 12-byte index and receipt to each
        // wire message (which costs at least 8 bytes).
        snapshot_limit: 3 * 128 * 1024 * 1024,
    };

    pub const fn block_limit(self) -> usize {
        self.block_limit
    }

    pub const fn byte_limit(self) -> usize {
        self.byte_limit
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct TickUs(pub u64);

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct PublicTimeUs(pub u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EspressoPosition {
    pub q: u64,
    pub message_index: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogMessage {
    pub codec: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposedBlock {
    pub q: u64,
    pub theta_us: PublicTimeUs,
    pub proposed_at_us: TickUs,
    pub live_at_proposal: bool,
    pub messages: Vec<LogMessage>,
}

impl ProposedBlock {
    pub fn assess_timestamp(&self, delta_ts_us: u64) -> TimestampAssessment {
        if !self.live_at_proposal {
            return TimestampAssessment::NotAssumedNonLive;
        }
        let deviation_us = self.theta_us.0.abs_diff(self.proposed_at_us.0);
        if deviation_us <= delta_ts_us {
            TimestampAssessment::WithinBound
        } else {
            TimestampAssessment::OutsideBound {
                deviation_us,
                bound_us: delta_ts_us,
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinalizedBlock {
    pub proposal: ProposedBlock,
    pub finalized_at_us: TickUs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimestampPolicy {
    Offset { offset_us: i64, quantum_us: u64 },
    Fixed { theta_us: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimestampAssessment {
    WithinBound,
    OutsideBound { deviation_us: u64, bound_us: u64 },
    NotAssumedNonLive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimestampError {
    InvalidQuantum,
    ArithmeticRange,
    Regressed,
}

impl TimestampPolicy {
    pub fn theta(
        self,
        proposed_at: TickUs,
        previous: Option<PublicTimeUs>,
    ) -> Result<PublicTimeUs, TimestampError> {
        let theta = PublicTimeUs(match self {
            Self::Fixed { theta_us } => theta_us,
            Self::Offset {
                offset_us,
                quantum_us,
            } => {
                if quantum_us == 0 {
                    return Err(TimestampError::InvalidQuantum);
                }
                let base = u64::try_from(i128::from(proposed_at.0) + i128::from(offset_us))
                    .map_err(|_| TimestampError::ArithmeticRange)?;
                (base / quantum_us) * quantum_us
            }
        });
        if previous.is_some_and(|last| theta < last) {
            return Err(TimestampError::Regressed);
        }
        Ok(theta)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LogError {
    InvalidStructure(WireError),
    Timestamp(TimestampError),
    TickRegressed,
    UnknownProposal { q: u64 },
    FinalizeOutOfOrder { next_q: u64 },
    Capacity,
}

/// In-memory producer driven exclusively by explicit proposal and finalize inputs.
pub struct SimEspresso {
    source_id: Vec<u8>,
    policy: TimestampPolicy,
    proposed: std::collections::VecDeque<ProposedBlock>,
    finalized: Vec<FinalizedBlock>,
    last_tick: Option<TickUs>,
    retained_bytes: usize,
    capacity: LogCapacity,
}

impl SimEspresso {
    pub fn new(source_id: Vec<u8>, policy: TimestampPolicy) -> Result<Self, LogError> {
        Self::with_capacity(source_id, policy, LogCapacity::STANDARD)
    }

    pub fn with_capacity(
        source_id: Vec<u8>,
        policy: TimestampPolicy,
        capacity: LogCapacity,
    ) -> Result<Self, LogError> {
        wire::validate_source(&source_id).map_err(LogError::InvalidStructure)?;
        Ok(Self {
            source_id,
            policy,
            proposed: Default::default(),
            finalized: Vec::new(),
            last_tick: None,
            retained_bytes: 0,
            capacity,
        })
    }

    pub fn capacity(&self) -> LogCapacity {
        self.capacity
    }

    pub fn source_id(&self) -> &[u8] {
        &self.source_id
    }

    pub fn set_policy(&mut self, policy: TimestampPolicy) {
        self.policy = policy;
    }

    pub fn propose(
        &mut self,
        tick: TickUs,
        live_at_proposal: bool,
        messages: Vec<LogMessage>,
    ) -> Result<&ProposedBlock, LogError> {
        let (q, retained_bytes, theta_us) = self.proposal_terms(tick, &messages)?;
        self.proposed.push_back(ProposedBlock {
            q,
            theta_us,
            proposed_at_us: tick,
            live_at_proposal,
            messages,
        });
        self.retained_bytes = retained_bytes;
        self.last_tick = Some(tick);
        Ok(self.proposed.back().expect("just inserted"))
    }

    /// Name the next q without changing history. A caller retaining a
    /// separate proposal record can preflight the exact payload before commit.
    pub fn check_proposal(&self, tick: TickUs, messages: &[LogMessage]) -> Result<u64, LogError> {
        self.proposal_terms(tick, messages).map(|(q, _, _)| q)
    }

    fn proposal_terms(
        &self,
        tick: TickUs,
        messages: &[LogMessage],
    ) -> Result<(u64, usize, PublicTimeUs), LogError> {
        self.check_tick(tick)?;
        let q = self
            .finalized
            .len()
            .checked_add(self.proposed.len())
            .ok_or(LogError::Capacity)?;
        let bytes =
            wire::block_len(&self.source_id, messages).map_err(LogError::InvalidStructure)?;
        let retained_bytes = self
            .retained_bytes
            .checked_add(bytes)
            .ok_or(LogError::Capacity)?;
        if q >= self.capacity.block_limit || retained_bytes > self.capacity.byte_limit {
            return Err(LogError::Capacity);
        }
        let previous = self
            .proposed
            .back()
            .or_else(|| self.finalized.last().map(|block| &block.proposal));
        let theta = self
            .policy
            .theta(tick, previous.map(|block| block.theta_us))
            .map_err(LogError::Timestamp)?;
        Ok((q as u64, retained_bytes, theta))
    }

    /// The exact finalization an owner can validate before its own commit.
    pub fn preview_finalize(&self, q: u64, tick: TickUs) -> Result<FinalizedBlock, LogError> {
        self.check_finalize(q, tick)?;
        if let Some(old) = self.finalized(q) {
            return Ok(old.clone());
        }
        Ok(FinalizedBlock {
            proposal: self.proposed.front().expect("known proposal").clone(),
            finalized_at_us: tick,
        })
    }

    fn check_finalize(&self, q: u64, tick: TickUs) -> Result<(), LogError> {
        let next_q = self.finalized.len() as u64;
        if q < next_q {
            return Ok(());
        }
        if q >= next_q + self.proposed.len() as u64 {
            return Err(LogError::UnknownProposal { q });
        }
        if q != next_q {
            return Err(LogError::FinalizeOutOfOrder { next_q });
        }
        self.check_tick(tick)
    }

    pub fn finalize(&mut self, q: u64, tick: TickUs) -> Result<&FinalizedBlock, LogError> {
        self.check_finalize(q, tick)?;
        if q < self.finalized.len() as u64 {
            return Ok(&self.finalized[q as usize]);
        }
        let proposal = self.proposed.pop_front().expect("known proposal");
        self.finalized.push(FinalizedBlock {
            proposal,
            finalized_at_us: tick,
        });
        self.last_tick = Some(tick);
        Ok(self.finalized.last().expect("just inserted"))
    }

    /// Producer-side lookup. Consumers query their own delivered reader instead.
    pub fn finalized(&self, q: u64) -> Option<&FinalizedBlock> {
        usize::try_from(q).ok().and_then(|q| self.finalized.get(q))
    }

    fn check_tick(&self, tick: TickUs) -> Result<(), LogError> {
        if self.last_tick.is_some_and(|last| tick < last) {
            Err(LogError::TickRegressed)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;

    #[test]
    fn long_capacity_writer_keeps_q_and_finalization_boundaries() {
        let source = b"capacity-test";
        let policy = TimestampPolicy::Fixed { theta_us: 7 };
        let mut standard = SimEspresso::new(source.to_vec(), policy).unwrap();
        let mut long =
            SimEspresso::with_capacity(source.to_vec(), policy, LogCapacity::LONG).unwrap();
        assert_eq!(standard.capacity().block_limit(), 4096);
        assert_eq!(standard.capacity().byte_limit(), 64 * 1024 * 1024);
        assert_eq!(long.capacity().block_limit(), 16384);
        assert_eq!(long.capacity().byte_limit(), 128 * 1024 * 1024);
        for q in 0..long.capacity().block_limit() as u64 {
            let tick = TickUs(q);
            assert_eq!(long.check_proposal(tick, &[]), Ok(q));
            assert_eq!(long.propose(tick, true, vec![]).unwrap().q, q);
            // The most recent row counts even before it has been finalized.
            if q + 1 == long.capacity().block_limit() as u64 {
                assert_eq!(long.propose(tick, true, vec![]), Err(LogError::Capacity));
            }
            let actual = long.finalize(q, tick).unwrap().clone();
            if q < standard.capacity().block_limit() as u64 {
                assert_eq!(standard.propose(tick, true, vec![]).unwrap().q, q);
                let row = standard.finalize(q, tick).unwrap();
                assert_eq!(
                    encode_finalized(source, row),
                    encode_finalized(source, &actual)
                );
            }
        }
        assert_eq!(
            standard.propose(TickUs(4096), true, vec![]),
            Err(LogError::Capacity)
        );
        assert_eq!(
            long.check_proposal(TickUs(16384), &[]),
            Err(LogError::Capacity)
        );
        assert_eq!(
            long.finalize(4096, TickUs(90_000)).unwrap().finalized_at_us,
            TickUs(4096)
        );
        assert_eq!(long.finalized(9250).unwrap().proposal.q, 9250);
        let bytes = encode_finalized(source, long.finalized(0).unwrap())
            .unwrap()
            .len();
        assert_eq!(long.retained_bytes, bytes * long.capacity().block_limit());
    }
}
