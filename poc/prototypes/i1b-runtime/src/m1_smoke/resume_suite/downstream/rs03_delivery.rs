use super::{FileRef, RowAcceptance, encode_position};
use crate::m1_smoke::{force_suite::delivery_source::CommittedGSource, profile::PublicInputs};
use batch_services::{
    accepted_view::{ReadError, ResumeRequirement},
    source::{BatchSource, SourceQuery},
};
use poc_core::{
    execution::apply_with_byte_limit,
    fixture::{DepProvider, ValidatedDepFixture},
    merge::MergedBlock,
    metadata::l2_timestamp_us,
};
use poc_types::domain::*;
use poc_viewer_gfr::{ChainEntry, ChainView, GlobalSource, ResumeBasis};

fn make_row(
    f: &PublicInputs,
    parent: (&ExecutionState, Hash32),
    origin: u64,
    ordinary: bool,
) -> MergedBlock {
    let height = parent.0.metadata.height + 1;
    let metadata = Metadata {
        height,
        origin,
        timestamp_us: l2_timestamp_us(&f.config, height).unwrap(),
    };
    let dep = ValidatedDepFixture::load(&f.config, f.dep.clone()).unwrap();
    let InputStatus::Ready(dep) = dep.at(&metadata) else {
        panic!("fixture must cover row");
    };
    let transactions = if ordinary {
        vec![
            Transfer {
                from: 1,
                to: 2,
                amount: 1,
                nonce: parent.0.accounts[&1].nonce,
            }
            .encode_raw(),
        ]
    } else {
        Vec::new()
    };
    let next = apply_with_byte_limit(
        parent.0,
        &metadata,
        &dep,
        &transactions,
        f.config.byte_limit as usize,
    )
    .unwrap();
    let native_block = NativeBlock {
        parent: parent.1,
        metadata: metadata.clone(),
        dep: dep.clone(),
        kept: next.kept,
        post_state_root: next.state.root().unwrap(),
    };
    MergedBlock {
        native_hash: native_block.digest().unwrap(),
        native_block,
        state: next.state,
        physical_digest: ordinary.then_some(Hash32::new([1; 32])),
        virtual_block: VirtualBlock {
            metadata,
            dep,
            transactions,
            pre_state_root: parent.0.root().unwrap(),
        },
    }
}

fn accept(height: u64, seq: u64) -> RowAcceptance {
    let reference = FileRef {
        path: "fixture.json".into(),
        sha256: "a".repeat(64),
    };
    RowAcceptance {
        height,
        accept_seq: seq,
        accepted_us: seq,
        source_ref: reference.clone(),
        physical_ancestry_ref: reference,
    }
}

fn region(block: MergedBlock, position: &ReplayPosition) -> ChainEntry {
    ChainEntry {
        block,
        position: position.clone(),
        source: GlobalSource::Regional(ResultKey {
            cid: Cid::new(Hash32::new([2; 32])),
            block_hash: Hash32::new([3; 32]),
        }),
    }
}

#[test]
fn rs03_replace_archives_late_branch_and_reads_new_parent() {
    let f = PublicInputs::fixture().unwrap();
    let mut source =
        CommittedGSource::new(f.config.clone(), f.genesis.clone(), f.dep.clone()).unwrap();
    let mut certifier =
        CommittedGSource::new(f.config.clone(), f.genesis.clone(), f.dep.clone()).unwrap();
    let one = make_row(&f, (&f.genesis.state, f.genesis.native_hash), 3, false);
    let old_two = make_row(&f, (&one.state, one.native_hash), 3, true);
    let new_two = make_row(&f, (&one.state, one.native_hash), 4, false);
    let three = make_row(&f, (&new_two.state, new_two.native_hash), 4, true);
    assert_ne!(old_two.native_hash, new_two.native_hash);
    assert_eq!(three.native_block.kept.len(), 1);
    let old_position = ReplayPosition {
        key_us: 12_000_000,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(1),
    };
    let set = L1Position {
        block: 34,
        tx: 3,
        log: 0,
    };
    let resume = L1Position { log: 1, ..set };
    let cut_position = ReplayPosition {
        key_us: 78_000_000,
        kind: ReplayKind::Resume,
        index: ReplayIndex::L1(resume),
    };
    let next_position = ReplayPosition {
        key_us: 81_000_000,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(2),
    };
    let old = [
        region(one.clone(), &old_position),
        region(old_two.clone(), &old_position),
    ];
    for s in [&mut source, &mut certifier] {
        s.capture(
            ChainView {
                genesis: &f.genesis,
                entries: &old,
                pc: Some(&old_position),
            },
            L1Position {
                block: 0,
                tx: 0,
                log: 0,
            },
            &[],
            12_000_000,
            &[accept(1, 1), accept(2, 1)],
        )
        .unwrap();
    }
    let mut newer = vec![
        old[0].clone(),
        ChainEntry {
            block: new_two.clone(),
            position: cut_position.clone(),
            source: GlobalSource::Derived {
                resume_position: resume,
                height: 2,
            },
        },
    ];
    let requirement = ResumeRequirement {
        set,
        resume,
        control_seq: 1,
    };
    let anchor = ExecutionAnchor {
        anchor: Anchor {
            block: BlockRef {
                height: 2,
                origin: 4,
                block_id: derived_anchor_id(2, new_two.native_hash),
            },
            timestamp_us: new_two.state.metadata.timestamp_us,
        },
        native_hash: new_two.native_hash,
        state: new_two.state.clone(),
    };
    let cut = ResumeBasis {
        position: resume,
        set_position: set,
        config_ref: f.config.reference().unwrap(),
        including_block: L1BlockRef {
            height: set.block,
            hash: Hash32::new([4; 32]),
        },
        transaction_hash: Hash32::new([5; 32]),
        digest: Hash32::new([6; 32]),
        genesis: f.genesis.clone(),
        target: anchor,
        blocks: vec![one, new_two.clone()],
    };
    let replace = |source: &mut CommittedGSource, rows: &[ChainEntry]| {
        source.replace(
            ChainView {
                genesis: &f.genesis,
                entries: rows,
                pc: Some(&cut_position),
            },
            resume,
            &[requirement],
            78_000_000,
            &[accept(2, 2)],
            &cut,
        )
    };
    assert!(
        source
            .capture(
                ChainView {
                    genesis: &f.genesis,
                    entries: &newer,
                    pc: Some(&cut_position)
                },
                resume,
                &[requirement],
                78_000_000,
                &[accept(2, 2)]
            )
            .is_err()
    );
    assert_eq!(replace(&mut source, &newer).unwrap().len(), 1);
    assert!(replace(&mut source, &newer).unwrap().is_empty());
    let old_query = SourceQuery {
        gpos: &encode_position(&old_position).unwrap(),
        first: 2,
        last: 2,
        cursor_written_at: L1Position {
            block: 0,
            tx: 0,
            log: 0,
        },
        required_resume: None,
    };
    assert_eq!(
        source.read(&old_query).unwrap().native_hashes,
        [old_two.native_hash]
    );
    let exact = encode_position(&next_position).unwrap();
    let fresh = SourceQuery {
        gpos: &exact,
        first: 3,
        last: 3,
        cursor_written_at: set,
        required_resume: Some(requirement),
    };
    assert!(matches!(certifier.read(&fresh), Err(ReadError::Wait(_))));
    replace(&mut certifier, &newer).unwrap();
    newer.push(region(three.clone(), &next_position));
    for s in [&mut source, &mut certifier] {
        s.capture(
            ChainView {
                genesis: &f.genesis,
                entries: &newer,
                pc: Some(&next_position),
            },
            resume,
            &[requirement],
            81_000_000,
            &[accept(3, 3)],
        )
        .unwrap();
        let range = s.read(&fresh).unwrap();
        assert_eq!(range.snapshot.native_parent, new_two.native_hash);
        assert_eq!(range.native_hashes, [three.native_hash]);
        assert_eq!(range.resume_anchor(&fresh), Some(&cut.target));
    }
}
