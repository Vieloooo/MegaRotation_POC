//! Read the content-addressed prefix emitted by the named downstream reader.

use poc_derivation::DerivedItem;
use poc_types::domain::PublicConfig;
use serde::{Deserialize, Serialize};

use crate::m1_smoke::resume_suite::api::{
    ChainTip, DeliveredBytes, ExecutionAnchor, FileRef, Hash32, L1BlockRef, L1Tip, ReaderId,
};

use super::{checked_bytes, read};

/// Matches RS03's DerivedPrefix encoding. The leaf can compile independently
/// of the downstream runtime while checking the same domain objects.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DerivedPrefix {
    pub reader: ReaderId,
    pub previous: Option<FileRef>,
    pub genesis: Option<ExecutionAnchor>,
    pub rows: Vec<DerivedItem>,
}

#[derive(Deserialize)]
struct L1PrefixRecord {
    reader: ReaderId,
    block: L1BlockRef,
    input_ref: FileRef,
    previous: Option<FileRef>,
}

pub(super) fn verified_hashes(
    config: &PublicConfig,
    reader: ReaderId,
    l1: &L1Tip,
    tip: &ChainTip,
    bytes: &impl DeliveredBytes,
) -> Option<Vec<Hash32>> {
    let mut remaining = tip.height.checked_sub(config.genesis.block.height)?;
    let mut link = tip.prefix_ref.clone();
    let mut chunks = Vec::new();
    let genesis = loop {
        let prefix = read::<DerivedPrefix>(bytes, &link)?;
        if prefix.reader != reader {
            return None;
        }
        let count = u64::try_from(prefix.rows.len()).ok()?;
        remaining = remaining.checked_sub(count)?;
        chunks.push(prefix.rows);
        match (prefix.previous, prefix.genesis) {
            (Some(previous), None) if count > 0 => link = previous,
            (None, Some(genesis)) if remaining == 0 => break genesis,
            _ => return None,
        }
    };
    genesis.validate().ok()?;
    let mut state_root = genesis.state.root().ok()?;
    if genesis.anchor != config.genesis
        || genesis.native_hash != config.genesis_native_hash
        || state_root != config.genesis_state_root
    {
        return None;
    }

    let mut metadata = &genesis.state.metadata;
    let mut native_hash = genesis.native_hash;
    let mut physical_hash = genesis.anchor.block.block_id;
    let mut hashes = vec![native_hash];
    for row in chunks.iter().rev().flatten() {
        let next = &row.state.metadata;
        let native = &row.native_block;
        let physical = &row.physical_block;
        let virtual_block = &row.virtual_block;
        let post_root = row.state.root().ok()?;
        if metadata.height.checked_add(1)? != next.height
            || metadata.timestamp_us.checked_add(config.l2_slot_us)? != next.timestamp_us
            || next.origin < metadata.origin
            || next.origin > l1.block.height
            || &native.metadata != next
            || &physical.metadata != next
            || &virtual_block.metadata != next
            || native.parent != native_hash
            || physical.parent != physical_hash
            || virtual_block.pre_state_root != state_root
            || physical.pre_state_root != state_root
            || virtual_block.dep != native.dep
            || virtual_block.transactions != native.kept
            || physical.transactions != native.kept
            || native.post_state_root != post_root
            || native.digest().ok()? != row.native_hash
        {
            return None;
        }
        metadata = next;
        native_hash = row.native_hash;
        physical_hash = physical.digest().ok()?;
        state_root = post_root;
        hashes.push(native_hash);
    }

    if metadata.height != tip.height
        || metadata.origin != tip.origin.height
        || native_hash != tip.native_hash
        || state_root != tip.post_state_root
        || !l1_origin(bytes, reader, l1, tip.origin)?
    {
        return None;
    }
    Some(hashes)
}

fn l1_origin(
    bytes: &impl DeliveredBytes,
    reader: ReaderId,
    l1: &L1Tip,
    origin: L1BlockRef,
) -> Option<bool> {
    let mut height = l1.block.height;
    let mut link = l1.prefix_ref.clone();
    while height >= origin.height {
        let record = read::<L1PrefixRecord>(bytes, &link)?;
        if record.reader != reader
            || record.block.height != height
            || (height == l1.block.height && record.block != l1.block)
        {
            return None;
        }
        if height == origin.height {
            checked_bytes(bytes, &record.input_ref)?;
            return Some(record.block == origin);
        }
        link = record.previous?;
        height = height.checked_sub(1)?;
    }
    None
}

#[cfg(test)]
pub(crate) fn fixture_rows(
    fixture: &crate::m1_smoke::profile::PublicInputs,
    height: u64,
    later_origin: u64,
) -> Vec<DerivedItem> {
    use poc_core::{
        execution::apply_with_byte_limit, fixture::DepProvider, metadata::l2_timestamp_us,
    };
    use poc_derivation::DerivationCause;
    use poc_types::domain::{
        InputStatus, L1Position, Metadata, NativeBlock, PhysicalBlock, VirtualBlock,
    };

    let genesis = &fixture.genesis;
    let setup = fixture.setup().unwrap();
    let mut state = genesis.state.clone();
    let mut native_parent = genesis.native_hash;
    let mut physical_parent = genesis.anchor.block.block_id;
    let mut rows = Vec::new();
    for next_height in genesis.anchor.block.height + 1..=height {
        let origin = if next_height == genesis.anchor.block.height + 1 {
            genesis.anchor.block.origin
        } else {
            later_origin
        };
        let metadata = Metadata {
            height: next_height,
            timestamp_us: l2_timestamp_us(&fixture.config, next_height).unwrap(),
            origin,
        };
        let InputStatus::Ready(dep) = setup.dep().at(&metadata) else {
            panic!("missing fixture deposit input");
        };
        let pre_state_root = state.root().unwrap();
        let applied = apply_with_byte_limit(
            &state,
            &metadata,
            &dep,
            &[],
            fixture.config.byte_limit as usize,
        )
        .unwrap();
        let physical_block = PhysicalBlock {
            parent: physical_parent,
            metadata: metadata.clone(),
            pre_state_root,
            transactions: applied.kept.clone(),
        };
        let native_block = NativeBlock {
            parent: native_parent,
            metadata: metadata.clone(),
            dep: dep.clone(),
            kept: applied.kept.clone(),
            post_state_root: applied.state.root().unwrap(),
        };
        native_parent = native_block.digest().unwrap();
        physical_parent = physical_block.digest().unwrap();
        state = applied.state;
        rows.push(DerivedItem {
            physical_block,
            native_block,
            virtual_block: VirtualBlock {
                metadata,
                dep,
                pre_state_root,
                transactions: applied.kept,
            },
            native_hash: native_parent,
            state: state.clone(),
            cause: DerivationCause::AcceptedBatch {
                position: L1Position {
                    block: origin + 1,
                    tx: 0,
                    log: 0,
                },
                commitment: Hash32::new([origin as u8; 32]),
                record_index: 0,
                substituted: false,
            },
        });
    }
    rows
}
