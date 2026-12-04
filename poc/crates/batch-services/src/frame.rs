//! P0 closed channel frames shared with derivation.

pub use l1_adapter::{MAX_BATCH_RECORDS, batch_range_record_count as range_record_count};
use poc_types::domain::{Hash32, MAX_TRANSACTION_BYTES, MAX_TRANSACTIONS, validate_transactions};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};

const MAGIC: &[u8; 4] = b"P0B1";
const VERSION_V1: u16 = 1;
const VERSION_V2: u16 = 2;
const TRANSFER_LEN: usize = 19;
const RECORD_HEADER_LEN: usize = 20;
const TX_FIELD_LEN: usize = 4 + TRANSFER_LEN;
const FRAME_WRAPPER_LEN: usize = 29;
const FRAME_OVERHEAD: usize = FRAME_WRAPPER_LEN + 2;
const MAX_V1_PAYLOAD: usize =
    FRAME_OVERHEAD + 2 * (RECORD_HEADER_LEN + MAX_TRANSACTIONS * TX_FIELD_LEN);
pub const MAX_PAYLOAD: usize = 1_048_576;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRecord {
    pub block_number: u64,
    pub epoch_num: u64,
    pub transactions: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClosedFrame {
    pub channel_id: [u8; 16],
    pub records: Vec<BlockRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    UnsupportedVersion(u16),
    Malformed(&'static str),
    LimitExceeded,
    Overflow,
    CommitmentMismatch,
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for CodecError {}

pub fn commitment(payload: &[u8]) -> Hash32 {
    Hash32::new(keccak(payload))
}

pub(crate) fn keccak(bytes: &[u8]) -> [u8; 32] {
    Keccak256::digest(bytes).into()
}

fn channel_id(data: &[u8]) -> [u8; 16] {
    keccak(data)[..16].try_into().expect("fixed hash width")
}

fn record_len(transaction_count: usize) -> Result<usize, CodecError> {
    if transaction_count > MAX_TRANSACTIONS {
        return Err(CodecError::LimitExceeded);
    }
    Ok(RECORD_HEADER_LEN + transaction_count * TX_FIELD_LEN)
}

/// Size the contiguous prefix from the executed transaction counts in wire order.
pub fn fitting_prefix_len(
    transaction_counts: impl IntoIterator<Item = usize>,
) -> Result<usize, CodecError> {
    let mut len = FRAME_OVERHEAD;
    let mut count = 0;
    for transaction_count in transaction_counts.into_iter().take(MAX_BATCH_RECORDS) {
        len += record_len(transaction_count)?;
        if len > MAX_PAYLOAD {
            break;
        }
        count += 1;
    }
    Ok(count)
}

fn check_record(record: &BlockRecord, previous: Option<u64>) -> Result<(), CodecError> {
    if let Some(previous) = previous {
        let expected = previous.checked_add(1).ok_or(CodecError::Overflow)?;
        if expected != record.block_number {
            return Err(CodecError::Malformed("noncontiguous heights"));
        }
    }
    if record.transactions.len() > MAX_TRANSACTIONS {
        return Err(CodecError::LimitExceeded);
    }
    if record
        .transactions
        .iter()
        .any(|tx| tx.len() != TRANSFER_LEN)
    {
        return Err(CodecError::Malformed("ordinary transaction width"));
    }
    validate_transactions(&record.transactions, MAX_TRANSACTION_BYTES)
        .map_err(|_| CodecError::Malformed("ordinary transaction"))
}

pub fn encode_closed(records: &[BlockRecord]) -> Result<Vec<u8>, CodecError> {
    let version = match records.len() {
        1 | 2 => VERSION_V1,
        3..=MAX_BATCH_RECORDS => VERSION_V2,
        _ => return Err(CodecError::Malformed("record count")),
    };
    let mut data = Vec::new();
    data.extend((records.len() as u16).to_be_bytes());
    let mut previous = None;
    for record in records {
        if FRAME_WRAPPER_LEN + data.len() + record_len(record.transactions.len())? > MAX_PAYLOAD {
            return Err(CodecError::LimitExceeded);
        }
        check_record(record, previous)?;
        previous = Some(record.block_number);
        data.extend(record.block_number.to_be_bytes());
        data.extend(record.epoch_num.to_be_bytes());
        data.extend((record.transactions.len() as u32).to_be_bytes());
        for tx in &record.transactions {
            data.extend((TRANSFER_LEN as u32).to_be_bytes());
            data.extend(tx);
        }
    }
    let mut payload = Vec::with_capacity(FRAME_WRAPPER_LEN + data.len());
    payload.extend(MAGIC);
    payload.extend(version.to_be_bytes());
    payload.extend(channel_id(&data));
    payload.extend(0u16.to_be_bytes());
    payload.extend((data.len() as u32).to_be_bytes());
    payload.extend(data);
    payload.push(1);
    Ok(payload)
}

/// Decode one exact frame. A format error never returns a partial record list.
pub fn decode_closed(payload: &[u8]) -> Result<ClosedFrame, CodecError> {
    if payload.len() > MAX_PAYLOAD {
        return Err(CodecError::LimitExceeded);
    }
    let mut payload = payload;
    if take::<4>(&mut payload)? != *MAGIC {
        return Err(CodecError::Malformed("magic"));
    }
    let version = u16::from_be_bytes(take(&mut payload)?);
    let max_len = match version {
        VERSION_V1 => MAX_V1_PAYLOAD,
        VERSION_V2 => MAX_PAYLOAD,
        _ => return Err(CodecError::UnsupportedVersion(version)),
    };
    let id = take::<16>(&mut payload)?;
    if take::<2>(&mut payload)? != [0; 2] {
        return Err(CodecError::Malformed("nonzero frame number"));
    }
    let len = u32::from_be_bytes(take(&mut payload)?) as usize;
    if len > max_len - FRAME_WRAPPER_LEN {
        return Err(CodecError::LimitExceeded);
    }
    let (mut data, trailer) = payload
        .split_at_checked(len)
        .ok_or(CodecError::Malformed("frame data length"))?;
    if trailer != [1] || channel_id(data) != id {
        return Err(CodecError::Malformed("frame trailer or channel id"));
    }
    let count = u16::from_be_bytes(take(&mut data)?) as usize;
    match (version, count) {
        (VERSION_V1, 1 | 2) | (VERSION_V2, 3..=MAX_BATCH_RECORDS) => {}
        _ => return Err(CodecError::Malformed("record count")),
    }
    if count > data.len() / RECORD_HEADER_LEN {
        return Err(CodecError::Malformed("truncated records"));
    }
    let mut records = Vec::<BlockRecord>::with_capacity(count);
    for _ in 0..count {
        let block_number = u64::from_be_bytes(take(&mut data)?);
        let epoch_num = u64::from_be_bytes(take(&mut data)?);
        let tx_count = u32::from_be_bytes(take(&mut data)?) as usize;
        if tx_count > MAX_TRANSACTIONS {
            return Err(CodecError::LimitExceeded);
        }
        if data.len() < tx_count * (4 + TRANSFER_LEN) {
            return Err(CodecError::Malformed("truncated transactions"));
        }
        let mut transactions = Vec::with_capacity(tx_count);
        for _ in 0..tx_count {
            if u32::from_be_bytes(take(&mut data)?) as usize != TRANSFER_LEN {
                return Err(CodecError::Malformed("ordinary transaction width"));
            }
            transactions.push(take::<TRANSFER_LEN>(&mut data)?.to_vec());
        }
        let record = BlockRecord {
            block_number,
            epoch_num,
            transactions,
        };
        check_record(&record, records.last().map(|r| r.block_number))?;
        records.push(record);
    }
    if !data.is_empty() {
        return Err(CodecError::Malformed("trailing frame data"));
    }
    Ok(ClosedFrame {
        channel_id: id,
        records,
    })
}

pub fn verify_payload(expected: Hash32, payload: &[u8]) -> Result<ClosedFrame, CodecError> {
    if payload.len() > MAX_PAYLOAD {
        return Err(CodecError::LimitExceeded);
    }
    if commitment(payload) != expected {
        return Err(CodecError::CommitmentMismatch);
    }
    decode_closed(payload)
}

fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], CodecError> {
    let (part, remainder) = data
        .split_at_checked(N)
        .ok_or(CodecError::Malformed("truncated frame"))?;
    *data = remainder;
    Ok(part.try_into().expect("fixed field width"))
}
