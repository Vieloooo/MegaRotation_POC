//! Offline Final-only verifier for a bound canonical H3RS result.

use commonware_codec::{Copying, Decode, DecodeExt, Encode};
use commonware_consensus::simplex::{scheme::bls12381_multisig::Scheme, types::Finalization};
use commonware_cryptography::{
    bls12381::primitives::{
        group::{G1, G2},
        ops,
        variant::MinSig,
    },
    certificate::Verifier,
    ed25519::PublicKey,
    sha256::Digest,
};
use commonware_parallel::Sequential;
use commonware_utils::ordered::BiMap;
use curve25519_dalek::edwards::CompressedEdwardsY;
use poc_types::domain::{
    AnchorEvidence, AnchorEvidenceSource, Canonical, CanonicalObject, ConfigRef, Descriptor,
    ExecutionAnchor, L1Position, PhysicalBlock, ProgramConfig, PublicConfig, RegionalResult,
    RegistryRecord, ResultKey, regional_cid,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

type NativeScheme = Scheme<PublicKey, MinSig>;
type NativeFinal = Finalization<NativeScheme, Digest>;
type ParticipantMap = BiMap<PublicKey, G2>;
type StageResult<T> = Result<T, &'static str>;
const POP: &[u8] = b"PoC/Registry/PoP/v1";
const MAX_PROOF: usize = 32_768;

#[derive(Debug)]
struct Registry {
    participants: [ParticipantMap; 3],
    sorted_pids: [Vec<u8>; 3],
}

#[derive(Deserialize)]
struct PackageRegistry {
    format: String,
    registry: RegistryRecord,
    signer_index_by_pid: [u8; 15],
}

#[derive(Deserialize)]
struct PackageConfig {
    format: String,
    config: PublicConfig,
    genesis: ExecutionAnchor,
}

struct H3rs<'a>(&'a [u8]);

impl<'a> H3rs<'a> {
    fn take(&mut self, length: usize) -> StageResult<&'a [u8]> {
        let (value, tail) = self
            .0
            .split_at_checked(length)
            .ok_or("H3RS_CODEC_INVALID")?;
        self.0 = tail;
        Ok(value)
    }

    fn count(&mut self, bound: usize) -> StageResult<usize> {
        let value = u32::from_be_bytes(self.take(4)?.try_into().unwrap()) as usize;
        require(value <= bound, "H3RS_CODEC_INVALID")?;
        Ok(value)
    }

    fn frame(&mut self, bound: usize) -> StageResult<&'a [u8]> {
        let length = self.count(bound)?;
        self.take(length)
    }

    fn typed<T: CanonicalObject>(&mut self, bound: usize) -> StageResult<T> {
        T::decode(self.frame(bound)?).map_err(|_| "H3RS_CODEC_INVALID")
    }
}

fn decode_h3rs(store: &[u8]) -> StageResult<RegionalResult> {
    require(store.len() <= 128 * 1024, "H3RS_CODEC_INVALID")?;
    let mut input = H3rs(
        store
            .strip_prefix(b"H3RS\0\x01")
            .ok_or("H3RS_CODEC_INVALID")?,
    );
    let descriptor: Descriptor = input.typed(16_384)?;
    let block: PhysicalBlock = input.typed(186)?;
    let final_proof = input.frame(MAX_PROOF)?.to_vec();
    let chain = (0..input.count(10)?)
        .map(|_| input.typed(186))
        .collect::<StageResult<_>>()?;
    let source = match input.take(1)?[0] {
        0 => AnchorEvidenceSource::Genesis(
            ConfigRef::decode(input.frame(34)?).map_err(|_| "H3RS_CODEC_INVALID")?,
        ),
        1 => AnchorEvidenceSource::Regional(
            ResultKey::decode(input.frame(66)?).map_err(|_| "H3RS_CODEC_INVALID")?,
        ),
        2 => AnchorEvidenceSource::Resume(
            L1Position::decode(input.frame(26)?).map_err(|_| "H3RS_CODEC_INVALID")?,
        ),
        _ => return Err("H3RS_CODEC_INVALID"),
    };
    let source_objects = (0..input.count(16)?)
        .map(|_| input.frame(4096).map(Vec::from))
        .collect::<StageResult<_>>()?;
    require(input.0.is_empty(), "H3RS_CODEC_INVALID")?;
    Ok(RegionalResult {
        descriptor,
        block,
        final_proof,
        chain,
        anchor_evidence: AnchorEvidence {
            source,
            source_objects,
        },
    })
}

fn require(ok: bool, reason: &'static str) -> StageResult<()> {
    if ok { Ok(()) } else { Err(reason) }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn framed_sha(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

fn registry(record: &RegistryRecord) -> StageResult<Registry> {
    record.validate().map_err(|_| "REGISTRY_INVALID")?;
    let mut by_region: [Vec<(PublicKey, G2)>; 3] = std::array::from_fn(|_| Vec::new());
    let mut ids = BTreeMap::new();
    let mut votes = BTreeSet::new();
    for entry in &record.entries {
        let point = CompressedEdwardsY(entry.identity_key)
            .decompress()
            .ok_or("IDENTITY_KEY_INVALID")?;
        require(
            point.compress().to_bytes() == entry.identity_key
                && !point.is_small_order()
                && point.is_torsion_free(),
            "IDENTITY_KEY_INVALID",
        )?;
        let identity =
            PublicKey::decode(Copying(&entry.identity_key)).map_err(|_| "IDENTITY_KEY_INVALID")?;
        require(
            ids.insert(identity.clone(), entry.pid.get()).is_none() && votes.insert(entry.vote_key),
            "REGISTRY_DUPLICATE_KEY",
        )?;
        let key = G2::decode(Copying(&entry.vote_key)).map_err(|_| "VOTING_KEY_INVALID")?;
        let proof = G1::decode(Copying(&entry.pop)).map_err(|_| "POP_INVALID")?;
        ops::verify_proof_of_possession::<MinSig>(&key, POP, &proof).map_err(|_| "POP_INVALID")?;
        by_region[usize::from(entry.pid.region().get())].push((identity, key));
    }
    let participants =
        by_region.map(|keys| ParticipantMap::try_from(keys).map_err(|_| "COMMITTEE_KEYS_INVALID"));
    let [a, b, c] = participants;
    let participants = [a?, b?, c?];
    let sorted_pids = participants
        .each_ref()
        .map(|committee| committee.keys().iter().map(|key| ids[key]).collect());
    Ok(Registry {
        participants,
        sorted_pids,
    })
}

fn inspect_final(
    result: &RegionalResult,
    record: &RegistryRecord,
    config: &PublicConfig,
    keys: &Registry,
    expected_genesis: &ExecutionAnchor,
) -> StageResult<Value> {
    let desc = &result.descriptor;
    desc.validate().map_err(|_| "DESCRIPTOR_INVALID")?;
    let plan = &desc.plan;
    let region = usize::from(plan.region.get());
    let config_ref = config.reference().map_err(|_| "CONFIG_INVALID")?;
    require(
        config_ref == plan.config_ref
            && record.digest().map_err(|_| "REGISTRY_INVALID")? == config.registry_hash,
        "CONFIG_REGISTRY_MISMATCH",
    )?;
    let entries = &record.entries[region * 5..region * 5 + 5];
    require(
        plan.committee.len() == entries.len()
            && plan.committee.iter().zip(entries).all(|(member, entry)| {
                member.pid == entry.pid
                    && member.weight == 1
                    && member.identity_key == entry.identity_key
                    && member.vote_key == entry.vote_key
            }),
        "COMMITTEE_REGISTRY_MISMATCH",
    )?;
    let program = ProgramConfig::from_plan(config, plan).map_err(|_| "PROGRAM_CONFIG_INVALID")?;
    let cid = regional_cid(&plan.session, desc.anchor.block.block_id, &program)
        .map_err(|_| "CID_INVALID")?;
    require(desc.cid == cid, "CID_MISMATCH")?;
    if let AnchorEvidenceSource::Genesis(reference) = result.anchor_evidence.source {
        let source = &result.anchor_evidence.source_objects;
        require(source.len() == 1, "GENESIS_ANCHOR_MISMATCH")?;
        let original =
            ExecutionAnchor::decode(&source[0]).map_err(|_| "GENESIS_ANCHOR_MISMATCH")?;
        require(
            reference == config_ref
                && desc.anchor == config.genesis
                && &original == expected_genesis
                && original.anchor == config.genesis
                && original.native_hash == config.genesis_native_hash
                && original
                    .state
                    .root()
                    .map_err(|_| "GENESIS_ANCHOR_MISMATCH")?
                    == config.genesis_state_root,
            "GENESIS_ANCHOR_MISMATCH",
        )?;
    }
    let mut parent = desc.anchor.block.block_id;
    let mut height = desc.anchor.block.height;
    let mut origin = desc.anchor.block.origin;
    require(
        result.chain.last() == Some(&result.block),
        "ANCESTRY_TARGET_MISMATCH",
    )?;
    for block in &result.chain {
        let meta = &block.metadata;
        let timestamp = meta
            .height
            .checked_sub(config.genesis.block.height)
            .and_then(|h| h.checked_mul(config.l2_slot_us))
            .and_then(|delta| config.genesis.timestamp_us.checked_add(delta));
        require(
            block.parent == parent
                && meta.height > height
                && meta.origin >= origin
                && (plan.window.h_min..=plan.window.h_max).contains(&meta.height)
                && timestamp == Some(meta.timestamp_us),
            "PHYSICAL_ANCESTRY_OR_METADATA_INVALID",
        )?;
        parent = block.digest().map_err(|_| "PHYSICAL_CODEC_INVALID")?;
        height = meta.height;
        origin = meta.origin;
    }
    let subject = result
        .block
        .digest()
        .map_err(|_| "PHYSICAL_CODEC_INVALID")?;
    require(subject == parent, "ANCESTRY_TARGET_MISMATCH")?;
    let base = framed_sha(&[
        b"PoC/RegionalBFT/Simplex/v1",
        config_ref.as_bytes(),
        cid.as_bytes(),
        &1u64.to_be_bytes(),
        &config.rule_version.to_be_bytes(),
        &config.verifier_version.to_be_bytes(),
    ]);
    let scheme = NativeScheme::verifier(&base, keys.participants[region].clone());
    let proof = &result.final_proof;
    require(
        !proof.is_empty() && proof.len() <= MAX_PROOF,
        "FINAL_CODEC_INVALID",
    )?;
    let parsed = NativeFinal::decode_cfg(Copying(proof), &scheme.certificate_codec_config())
        .map_err(|_| "FINAL_CODEC_INVALID")?;
    require(parsed.encode().as_ref() == proof, "FINAL_CODEC_INVALID")?;
    let epoch = parsed.round().epoch().get();
    let view = parsed.round().view().get();
    require(
        epoch == 1 && (1..=128).contains(&view) && parsed.proposal.parent < parsed.round().view(),
        "FINAL_ROUND_INVALID",
    )?;
    require(
        parsed.proposal.payload.0 == *subject.as_bytes(),
        "FINAL_SUBJECT_MISMATCH",
    )?;
    let signers = &parsed.certificate.signers;
    require(
        signers.len() == 5 && (4..=5).contains(&signers.count()),
        "FINAL_QUORUM_INVALID",
    )?;
    let indices: Vec<_> = signers.iter().map(|index| index.get()).collect();
    let pids: Vec<_> = indices
        .iter()
        .map(|index| keys.sorted_pids[region][*index as usize])
        .collect();
    let mut rng = ChaCha20Rng::from_seed(base);
    require(
        parsed.verify(&mut rng, &scheme, &Sequential),
        "FINAL_SIGNATURE_INVALID",
    )?;
    Ok(json!({
        "config_ref": hex(config_ref.as_bytes()), "registry_digest": hex(config.registry_hash.as_bytes()),
        "cid": hex(cid.as_bytes()), "computed_subject": hex(subject.as_bytes()), "namespace_base": hex(&base),
        "epoch": epoch, "view": view, "parent_view": parsed.proposal.parent.get(), "height": height,
        "sorted_pids": keys.sorted_pids[region], "signer_indices": indices, "signer_pids": pids,
        "proof_bytes": proof.len(), "proof_sha256": sha(proof), "physical_bytes_sha256": sha(&result.block.encode_checked().map_err(|_| "PHYSICAL_CODEC_INVALID")?),
        "descriptor_bytes_sha256": sha(&desc.encode_checked().map_err(|_| "DESCRIPTOR_INVALID")?)
    }))
}

fn bounded(path: &Path, maximum: usize) -> StageResult<Vec<u8>> {
    let file = fs::File::open(path).map_err(|_| "INPUT_IO_ERROR")?;
    let mut bytes = Vec::new();
    file.take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "INPUT_IO_ERROR")?;
    require(
        !bytes.is_empty() && bytes.len() <= maximum,
        "INPUT_SIZE_INVALID",
    )?;
    Ok(bytes)
}

fn verify(
    registry_bytes: &[u8],
    config_bytes: &[u8],
    store: &[u8],
    registry_json: &[u8],
    config_json: &[u8],
) -> StageResult<Value> {
    let record = RegistryRecord::decode(registry_bytes).map_err(|_| "REGISTRY_CODEC_INVALID")?;
    let config = PublicConfig::decode(config_bytes).map_err(|_| "CONFIG_CODEC_INVALID")?;
    let package_registry: PackageRegistry =
        serde_json::from_slice(registry_json).map_err(|_| "PACKAGE_REGISTRY_INVALID")?;
    let package_config: PackageConfig =
        serde_json::from_slice(config_json).map_err(|_| "PACKAGE_CONFIG_INVALID")?;
    require(
        package_registry.format == "force-registry-v1"
            && package_registry.registry == record
            && package_config.format == "force-public-v1"
            && package_config.config == config,
        "PACKAGE_BYTES_MISMATCH",
    )?;
    let keys = registry(&record)?;
    require(
        keys.sorted_pids.iter().all(|region| {
            region.iter().enumerate().all(|(index, pid)| {
                package_registry.signer_index_by_pid[usize::from(*pid)] == index as u8
            })
        }),
        "PACKAGE_SIGNER_MAP_MISMATCH",
    )?;
    let result = decode_h3rs(store)?;
    inspect_final(&result, &record, &config, &keys, &package_config.genesis)
}

fn command() -> StageResult<Value> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    require(
        args.len() == 5,
        "USAGE_REGISTRY_CONFIG_H3RS_PACKAGE_REGISTRY_PACKAGE_CONFIG",
    )?;
    let registry_bytes = bounded(Path::new(&args[0]), 16_384)?;
    let config_bytes = bounded(Path::new(&args[1]), 4096)?;
    let result_bytes = bounded(Path::new(&args[2]), 128 * 1024)?;
    let registry_json = bounded(Path::new(&args[3]), 128 * 1024)?;
    let config_json = bounded(Path::new(&args[4]), 1024 * 1024)?;
    let input_sha256 = json!({"registry": sha(&registry_bytes), "config": sha(&config_bytes), "result": sha(&result_bytes),
                               "package_registry": sha(&registry_json), "package_config": sha(&config_json)});
    let verified = verify(
        &registry_bytes,
        &config_bytes,
        &result_bytes,
        &registry_json,
        &config_json,
    );
    Ok(match verified {
        Ok(context) => {
            json!({"version": "fs04-final-crypto-v1", "crypto_valid": true, "reason": "FINAL_VERIFIED",
                              "input_sha256": input_sha256, "context": context})
        }
        Err(reason) => {
            json!({"version": "fs04-final-crypto-v1", "crypto_valid": false, "reason": reason,
                              "input_sha256": input_sha256})
        }
    })
}

fn main() -> std::process::ExitCode {
    let output = command().unwrap_or_else(|reason| json!({"version": "fs04-final-crypto-v1", "crypto_valid": false, "reason": reason}));
    println!("{output}");
    if output["crypto_valid"] == true {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests;
