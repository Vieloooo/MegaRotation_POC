use super::*;
use commonware_cryptography::certificate::Signers;
use commonware_utils::Participant;
use poc_types::domain::{Cid, Hash32};
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(
        std::env::var_os("FS04_FINAL_009_ROOT").expect("explicit original archive required"),
    )
}

fn record(path: &Path) -> RegistryRecord {
    RegistryRecord::decode(&fs::read(path.join("runtime/registry.bin")).unwrap()).unwrap()
}

fn check(name: &str, outcome: StageResult<Value>, expect: &str) {
    assert_eq!(outcome.unwrap_err(), expect);
    println!(
        "{}",
        json!({"case": name, "stage": expect, "crypto_valid": false, "method": "shared typed verifier entry"})
    );
}

#[test]
fn sealed_009_and_seven_controls() {
    let root = fixture();
    let raw_registry = fs::read(root.join("runtime/registry.bin")).unwrap();
    let raw_config = fs::read(root.join("runtime/config.bin")).unwrap();
    let raw_result = fs::read(root.join("runtime/results/01.bin")).unwrap();
    let raw_pkg_registry = fs::read(root.join("inputs/package/inputs/registry.json")).unwrap();
    let raw_pkg_config = fs::read(root.join("inputs/package/inputs/public-config.json")).unwrap();
    let positive = verify(
        &raw_registry,
        &raw_config,
        &raw_result,
        &raw_pkg_registry,
        &raw_pkg_config,
    )
    .unwrap();
    assert_eq!(positive["signer_pids"], json!([4, 3, 1, 0]));
    println!(
        "{}",
        json!({"case": "sealed_009", "stage": "FINAL_VERIFIED", "crypto_valid": true, "context": positive})
    );
    let mut record = record(&root);
    let config = PublicConfig::decode(&raw_config).unwrap();
    let package: PackageConfig = serde_json::from_slice(&raw_pkg_config).unwrap();
    let result = decode_h3rs(&raw_result).unwrap();
    let participants = registry(&record).unwrap();
    let inspect = |value: &RegionalResult| {
        inspect_final(value, &record, &config, &participants, &package.genesis)
    };
    let mut wrong = result.clone();
    let mut cid = *wrong.descriptor.cid.as_bytes();
    cid[0] ^= 1;
    wrong.descriptor.cid = Cid::new(Hash32::new(cid));
    check("wrong_cid_context", inspect(&wrong), "CID_MISMATCH");

    let original = NativeFinal::decode_cfg(Copying(&result.final_proof), &5).unwrap();
    let mut changed = original.clone();
    changed.proposal.payload.0[0] ^= 1;
    wrong = result.clone();
    wrong.final_proof = changed.encode().to_vec();
    check(
        "changed_well_formed_proposal",
        inspect(&wrong),
        "FINAL_SUBJECT_MISMATCH",
    );

    for (name, indexes, stage) in [
        (
            "same_cardinality_bitmap_17",
            &[0, 1, 2, 4][..],
            "FINAL_SIGNATURE_INVALID",
        ),
        (
            "three_member_bitmap_07",
            &[0, 1, 2][..],
            "FINAL_QUORUM_INVALID",
        ),
    ] {
        let mut changed = original.clone();
        changed.certificate.signers =
            Signers::new(5, indexes.iter().copied().map(Participant::from_usize)).unwrap();
        wrong = result.clone();
        wrong.final_proof = changed.encode().to_vec();
        check(name, inspect(&wrong), stage);
    }

    // A real canonical G1 PoP is a different valid point, unsuited to the Final subject.
    let supplied = &record.entries[0].pop;
    let mut wrong = result.clone();
    let start = wrong.final_proof.len() - supplied.len();
    assert_ne!(&wrong.final_proof[start..], supplied);
    let point = G1::decode(Copying(supplied)).unwrap();
    assert_eq!(point.encode().as_ref(), supplied);
    wrong.final_proof[start..].copy_from_slice(supplied);
    let redecoded = NativeFinal::decode_cfg(Copying(&wrong.final_proof), &5).unwrap();
    assert_eq!(redecoded.encode().as_ref(), wrong.final_proof);
    check(
        "different_canonical_g1_signature",
        inspect(&wrong),
        "FINAL_SIGNATURE_INVALID",
    );

    wrong = result.clone();
    wrong.final_proof.push(0);
    check("appended_tail", inspect(&wrong), "FINAL_CODEC_INVALID");

    // Public fixture derivation appears only in tests. Confirm identical sealed key and modern PoP.
    let entry = &mut record.entries[0];
    let mut fixture_rng = ChaCha20Rng::seed_from_u64(303_100 + u64::from(entry.pid.get()));
    let (private, public) = ops::keypair::<_, MinSig>(&mut fixture_rng);
    assert_eq!(public.encode().as_ref(), entry.vote_key);
    assert_eq!(
        ops::sign_proof_of_possession::<MinSig>(&private, POP)
            .encode()
            .as_ref(),
        entry.pop
    );
    let old = b"I1b/storage/pop/v1";
    let pop = ops::sign_proof_of_possession::<MinSig>(&private, old);
    assert!(ops::verify_proof_of_possession::<MinSig>(&public, old, &pop).is_ok());
    assert_ne!(pop.encode().as_ref(), entry.pop);
    entry.pop.copy_from_slice(&pop.encode());
    assert_eq!(registry(&record).unwrap_err(), "POP_INVALID");
    println!(
        "{}",
        json!({"case": "same_key_old_domain_pop", "stage": "POP_INVALID", "crypto_valid": false,
                         "sealed_public_key_and_modern_pop_matched": true, "old_domain_pop_verified": true,
                         "method": "same fixed-domain registry verifier entry"})
    );
}
