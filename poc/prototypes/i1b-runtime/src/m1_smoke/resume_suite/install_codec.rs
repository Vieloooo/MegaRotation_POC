//! Transport encoding for a controlled N64 Launch or Install JSON body.
//!
//! The caller binds the N64 run and accounts for its existing frame prefix.
//! Decoded bytes still require the original worker-side validation.

use sha2::{Digest, Sha256};
use std::{borrow::Cow, fmt};

pub(crate) const FRAME_LIMIT: usize = crate::native_step_journal::LONG_M1_INSTALL_FRAME_LIMIT;
pub(crate) const RAW_LIMIT: usize = 64 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"N64I";
const VERSION: u8 = 1;
const LENGTH_OFFSET: usize = MAGIC.len() + 1;
const SHA_OFFSET: usize = LENGTH_OFFSET + size_of::<u32>();
const HEADER_LEN: usize = SHA_OFFSET + 32;
const ZSTD_MAGIC: &[u8; 4] = &[0x28, 0xb5, 0x2f, 0xfd];
const LEVEL: i32 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CodecError {
    FrameTooLarge { actual: usize },
    RawTooLarge { actual: usize },
    InvalidBody,
    InvalidHeader,
    UnsupportedVersion(u8),
    InvalidLength,
    InvalidZstd,
    DigestMismatch,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameTooLarge { actual } => {
                write!(
                    f,
                    "N64 installation frame has {actual} bytes (limit {FRAME_LIMIT})"
                )
            }
            Self::RawTooLarge { actual } => {
                write!(
                    f,
                    "N64 installation JSON has {actual} bytes (limit {RAW_LIMIT})"
                )
            }
            Self::InvalidBody => f.write_str("invalid N64 installation body"),
            Self::InvalidHeader => f.write_str("invalid N64 installation header"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported N64 installation encoding version {version}")
            }
            Self::InvalidLength => f.write_str("invalid N64 installation JSON length"),
            Self::InvalidZstd => f.write_str("invalid N64 installation zstd frame"),
            Self::DigestMismatch => f.write_str("N64 installation JSON SHA-256 mismatch"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Keep the exact old JSON when it fits. Only an oversized N64 frame uses v1.
pub(crate) fn encode(
    legacy_json: &[u8],
    frame_prefix_len: usize,
) -> Result<Cow<'_, [u8]>, CodecError> {
    check_frame(1, frame_prefix_len)?;
    check_raw_length(legacy_json.len())?;
    check_json_body(legacy_json)?;
    if check_frame(legacy_json.len(), frame_prefix_len).is_ok() {
        return Ok(Cow::Borrowed(legacy_json));
    }

    let payload = zstd::bulk::compress(legacy_json, LEVEL).map_err(|_| CodecError::InvalidZstd)?;
    check_frame(HEADER_LEN + payload.len(), frame_prefix_len)?;
    let mut envelope = Vec::with_capacity(HEADER_LEN + payload.len());
    envelope.extend_from_slice(MAGIC);
    envelope.push(VERSION);
    envelope.extend_from_slice(&(legacy_json.len() as u32).to_be_bytes());
    envelope.extend_from_slice(&Sha256::digest(legacy_json));
    envelope.extend_from_slice(&payload);
    Ok(Cow::Owned(envelope))
}

/// Accept a legacy object or a single exact v1 frame. The caller verifies the JSON.
pub(crate) fn decode(
    wire_body: &[u8],
    frame_prefix_len: usize,
) -> Result<Cow<'_, [u8]>, CodecError> {
    check_frame(wire_body.len(), frame_prefix_len)?;
    if !wire_body.starts_with(MAGIC) {
        check_json_body(wire_body)?;
        return Ok(Cow::Borrowed(wire_body));
    }
    if wire_body.len() <= HEADER_LEN {
        return Err(CodecError::InvalidHeader);
    }
    if wire_body[MAGIC.len()] != VERSION {
        return Err(CodecError::UnsupportedVersion(wire_body[MAGIC.len()]));
    }

    let raw_len = u32::from_be_bytes(
        wire_body[LENGTH_OFFSET..SHA_OFFSET]
            .try_into()
            .expect("fixed length field"),
    ) as usize;
    check_raw_length(raw_len)?;

    let payload = &wire_body[HEADER_LEN..];
    if !payload.starts_with(ZSTD_MAGIC)
        || zstd::zstd_safe::find_frame_compressed_size(payload) != Ok(payload.len())
    {
        return Err(CodecError::InvalidZstd);
    }
    let content_size =
        zstd::zstd_safe::get_frame_content_size(payload).map_err(|_| CodecError::InvalidZstd)?;
    if content_size != Some(raw_len as u64) {
        return Err(CodecError::InvalidLength);
    }

    // Single-pass decode uses a destination capped at the verified declared length.
    let decoded = zstd::bulk::decompress(payload, raw_len).map_err(|_| CodecError::InvalidZstd)?;
    if decoded.len() != raw_len {
        return Err(CodecError::InvalidLength);
    }
    if Sha256::digest(&decoded)[..] != wire_body[SHA_OFFSET..HEADER_LEN] {
        return Err(CodecError::DigestMismatch);
    }
    check_json_body(&decoded)?;
    Ok(Cow::Owned(decoded))
}

fn check_frame(body_len: usize, prefix_len: usize) -> Result<(), CodecError> {
    let actual = prefix_len.saturating_add(body_len);
    if actual > FRAME_LIMIT {
        return Err(CodecError::FrameTooLarge { actual });
    }
    Ok(())
}

fn check_raw_length(actual: usize) -> Result<(), CodecError> {
    if actual == 0 {
        return Err(CodecError::InvalidLength);
    }
    if actual > RAW_LIMIT {
        return Err(CodecError::RawTooLarge { actual });
    }
    Ok(())
}

fn check_json_body(bytes: &[u8]) -> Result<(), CodecError> {
    let start = bytes
        .iter()
        .copied()
        .find(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'));
    if start != Some(b'{') {
        return Err(CodecError::InvalidBody);
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod real_inputs;
