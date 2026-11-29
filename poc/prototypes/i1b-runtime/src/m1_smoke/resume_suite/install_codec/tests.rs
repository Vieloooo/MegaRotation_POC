use super::*;

fn json_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![b'x'; len];
    bytes[..6].copy_from_slice(br#"{"x":""#);
    bytes[len - 2..].copy_from_slice(br#""}"#);
    bytes
}

#[test]
fn n64_install_keeps_legacy_at_the_exact_frame_limit() {
    let short = b" \n\t { \"install\": {} }\r\n";
    assert!(matches!(encode(short, 0), Ok(Cow::Borrowed(bytes)) if bytes == short));
    assert!(matches!(decode(short, 0), Ok(Cow::Borrowed(bytes)) if bytes == short));

    // Use a hot frame budget here. The pipe length word is outside this limit.
    let prefix = 37 + 512;
    let exact = json_bytes(FRAME_LIMIT - prefix);
    assert!(matches!(encode(&exact, prefix), Ok(Cow::Borrowed(bytes)) if bytes == exact));
    assert!(matches!(decode(&exact, prefix), Ok(Cow::Borrowed(bytes)) if bytes == exact));
    let too_large = Err(CodecError::FrameTooLarge {
        actual: FRAME_LIMIT + 1,
    });
    assert_eq!(decode(&exact, prefix + 1), too_large);
    let packed = encode(&exact, prefix + 1).expect("compress at limit + 1");
    assert!(packed.starts_with(MAGIC));
    assert_eq!(decode(&packed, prefix + 1).unwrap(), exact);
    assert_eq!(encode(&exact, prefix + 1).unwrap(), packed);
    assert_eq!(encode(short, FRAME_LIMIT), too_large);
}

#[test]
fn n64_install_checks_profile_independent_byte_boundaries() {
    let body = b"{\"payload\":\"this can't fit in the remaining frame\"}";
    let prefix = FRAME_LIMIT - 14;
    assert!(matches!(
        encode(body, prefix),
        Err(CodecError::FrameTooLarge { actual }) if actual > FRAME_LIMIT
    ));
    assert_eq!(
        decode(body, usize::MAX),
        Err(CodecError::FrameTooLarge { actual: usize::MAX })
    );
    assert_eq!(check_raw_length(RAW_LIMIT), Ok(()));
    assert_eq!(encode(b"", 0), Err(CodecError::InvalidLength));
    for malformed in [b"".as_slice(), b"\n", b"[]", b"Q64I", b"N64"] {
        assert_eq!(decode(malformed, 0), Err(CodecError::InvalidBody));
    }
}

#[test]
fn n64_install_rejects_wrong_header_lengths_and_digest() {
    let raw = json_bytes(FRAME_LIMIT + 1);
    let packed = encode(&raw, 0).unwrap().into_owned();
    assert_eq!(packed[..MAGIC.len()], *MAGIC);
    assert_eq!(decode(&packed, 0).unwrap(), raw);

    let mut other = packed.clone();
    other[MAGIC.len()] = 2;
    assert_eq!(decode(&other, 0), Err(CodecError::UnsupportedVersion(2)));
    assert_eq!(
        decode(&packed[..HEADER_LEN], 0),
        Err(CodecError::InvalidHeader)
    );

    for raw_len in [0, raw.len() - 1, raw.len() + 1] {
        let mut bad_length = packed.clone();
        bad_length[LENGTH_OFFSET..SHA_OFFSET].copy_from_slice(&(raw_len as u32).to_be_bytes());
        assert_eq!(decode(&bad_length, 0), Err(CodecError::InvalidLength));
    }
    let oversized = RAW_LIMIT + 1;
    let mut bad_length = packed.clone();
    bad_length[LENGTH_OFFSET..SHA_OFFSET].copy_from_slice(&(oversized as u32).to_be_bytes());
    assert_eq!(
        decode(&bad_length, 0),
        Err(CodecError::RawTooLarge { actual: oversized })
    );

    let mut bad_sha = packed.clone();
    bad_sha[SHA_OFFSET] ^= 1;
    assert_eq!(decode(&bad_sha, 0), Err(CodecError::DigestMismatch));

    // A valid zstd frame of the same length but different JSON cannot replace it.
    let mut changed = raw;
    changed[6] = b'y';
    let mut bad_data = packed[..HEADER_LEN].to_vec();
    bad_data.extend_from_slice(&zstd::bulk::compress(&changed, LEVEL).unwrap());
    assert_eq!(decode(&bad_data, 0), Err(CodecError::DigestMismatch));
}

#[test]
fn n64_install_rejects_invalid_zstd_and_trailing_bytes() {
    let packed = encode(&json_bytes(FRAME_LIMIT + 1), 0)
        .unwrap()
        .into_owned();
    let mut bad_magic = packed.clone();
    bad_magic[HEADER_LEN] ^= 1;
    assert_eq!(decode(&bad_magic, 0), Err(CodecError::InvalidZstd));
    assert_eq!(
        decode(&packed[..packed.len() - 1], 0),
        Err(CodecError::InvalidZstd)
    );
    let mut trailing = packed.clone();
    trailing.push(0);
    assert_eq!(decode(&trailing, 0), Err(CodecError::InvalidZstd));
    let mut concatenated = packed.clone();
    concatenated.extend_from_slice(&packed[HEADER_LEN..]);
    assert_eq!(decode(&concatenated, 0), Err(CodecError::InvalidZstd));
    let mut skippable = packed[..HEADER_LEN].to_vec();
    skippable.extend_from_slice(&[0x50, 0x2a, 0x4d, 0x18, 0, 0, 0, 0]);
    skippable.extend_from_slice(&packed[HEADER_LEN..]);
    assert_eq!(decode(&skippable, 0), Err(CodecError::InvalidZstd));
    let mut bad_block = packed;
    // Corrupt compressed bytes while retaining the envelope and zstd magic.
    let last = bad_block.len() - 1;
    bad_block[last] ^= 0xff;
    assert!(decode(&bad_block, 0).is_err());
}
