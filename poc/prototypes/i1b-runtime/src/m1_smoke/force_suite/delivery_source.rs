//! Project batch inputs from immutable, already committed GFR positions.

use super::types::FileRef;
use batch_services::{
    accepted_view::{ReadError, ResumeRequirement},
    crypto::hex,
    frame::{fitting_prefix_len, range_record_count},
    source::{BatchSource, FixtureSnapshot, SourceQuery},
};
use poc_core::{
    execution::apply_with_byte_limit,
    fixture::{DepProvider, ValidatedDepFixture},
};
use poc_types::domain::{
    DepFixture, ExecutionAnchor, Hash32, InputStatus, L1Position, PublicConfig, ReplayPosition,
};
use poc_viewer_gfr::{
    ChainEntry, ChainView, GlobalSource, ResumeBasis, compare_positions, decode_position,
    encode_position,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cmp::Ordering, collections::BTreeMap};

pub(crate) const SOURCE_ID: &str = "fs03-committed-gfr/v1";

/// Delivery metadata supplied by the host for each newly committed row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowAcceptance {
    pub height: u64,
    pub accept_seq: u64,
    pub accepted_us: u64,
    pub source_ref: FileRef,
    pub physical_ancestry_ref: FileRef,
}

#[derive(Clone, PartialEq, Eq)]
struct Capture {
    position: ReplayPosition,
    generation: usize,
    through: usize,
    control_coverage: L1Position,
    processed_resumes: Vec<ResumeRequirement>,
    visible_us: u64,
}

type AcceptedRows = Vec<(RowAcceptance, Vec<u8>)>;

struct RetiredPrefix {
    entries: Vec<ChainEntry>,
    acceptances: AcceptedRows,
}

pub(crate) struct CommittedGSource {
    config: PublicConfig,
    genesis: ExecutionAnchor,
    raw_dep: DepFixture,
    dep: ValidatedDepFixture,
    entries: Vec<ChainEntry>,
    acceptances: AcceptedRows,
    retired: Vec<RetiredPrefix>,
    captures: BTreeMap<Vec<u8>, Capture>,
    latest: Option<Vec<u8>>,
    resume_anchors: BTreeMap<L1Position, ExecutionAnchor>,
}

impl CommittedGSource {
    pub(crate) fn new(
        config: PublicConfig,
        genesis: ExecutionAnchor,
        raw_dep: DepFixture,
    ) -> Result<Self, ReadError> {
        config.validate().map_err(invalid)?;
        let root = genesis.state.root().map_err(invalid)?;
        if genesis.anchor != config.genesis
            || genesis.native_hash != config.genesis_native_hash
            || root != config.genesis_state_root
            || genesis.state.metadata.height != genesis.anchor.block.height
            || genesis.state.metadata.origin != genesis.anchor.block.origin
            || genesis.state.metadata.timestamp_us != genesis.anchor.timestamp_us
        {
            return Err(invalid("GFR genesis differs from delivery configuration"));
        }
        let dep = ValidatedDepFixture::load(&config, raw_dep.clone()).map_err(invalid)?;
        Ok(Self {
            config,
            genesis,
            raw_dep,
            dep,
            entries: Vec::new(),
            acceptances: Vec::new(),
            retired: Vec::new(),
            captures: BTreeMap::new(),
            latest: None,
            resume_anchors: BTreeMap::new(),
        })
    }

    /// Call at the reader's actual delivery tick. Re-delivery of the same commit is idempotent.
    pub(crate) fn capture(
        &mut self,
        chain: ChainView<'_>,
        control_coverage: L1Position,
        processed_resumes: &[ResumeRequirement],
        visible_us: u64,
        accepted: &[RowAcceptance],
    ) -> Result<Vec<Value>, ReadError> {
        self.capture_inner(
            chain,
            control_coverage,
            processed_resumes,
            visible_us,
            accepted,
            None,
        )
    }

    /// A committed RESUME may replace the suffix exactly at its independently verified cut.
    pub(crate) fn replace(
        &mut self,
        chain: ChainView<'_>,
        control_coverage: L1Position,
        processed_resumes: &[ResumeRequirement],
        visible_us: u64,
        accepted: &[RowAcceptance],
        basis: &ResumeBasis,
    ) -> Result<Vec<Value>, ReadError> {
        use poc_types::domain::{ReplayIndex, ReplayKind};

        let pc = chain
            .pc
            .ok_or_else(|| pending("GFR commit position unavailable"))?;
        let target = basis
            .blocks
            .last()
            .map_or(&basis.genesis.state, |row| &row.state);
        basis.target.validate().map_err(invalid)?;
        if pc.kind != ReplayKind::Resume
            || pc.index != ReplayIndex::L1(basis.position)
            || basis.target.state != *target
            || basis.target.anchor.block.block_id
                != poc_types::domain::derived_anchor_id(
                    basis.target.anchor.block.height,
                    basis.target.native_hash,
                )
            || basis.genesis != self.genesis
            || basis.config_ref != self.config.reference().map_err(invalid)?
            || !processed_resumes
                .iter()
                .any(|item| item.set == basis.set_position && item.resume == basis.position)
            || chain.entries.len() != basis.blocks.len()
            || chain
                .entries
                .last()
                .map_or(self.genesis.native_hash, |entry| entry.block.native_hash)
                != basis.target.native_hash
        {
            return Err(invalid("RESUME source does not match the verified cut"));
        }
        let gpos = encode_position(pc).map_err(invalid)?;
        let previous = self
            .captures
            .get(&gpos)
            .map_or(self.entries.as_slice(), |capture| {
                let (entries, _) = self.rows(capture.generation.saturating_sub(1));
                entries
            });
        let common = previous
            .iter()
            .zip(&basis.blocks)
            .take_while(|(old, new)| old.block.native_hash == new.native_hash)
            .count();
        if previous[..common] != chain.entries[..common]
            || chain.entries[common..]
                .iter()
                .zip(&basis.blocks[common..])
                .any(|(entry, row)| {
                    entry.block != *row
                        || entry.position != *pc
                        || entry.source
                            != (GlobalSource::Derived {
                                resume_position: basis.position,
                                height: row.state.metadata.height,
                            })
                })
        {
            return Err(invalid(
                "RESUME does not preserve the common prefix and install the cut",
            ));
        }
        let evidence = self.capture_inner(
            chain,
            control_coverage,
            processed_resumes,
            visible_us,
            accepted,
            Some(common),
        )?;
        self.resume_anchors
            .insert(basis.position, basis.target.clone());
        Ok(evidence)
    }

    pub(crate) fn prefix_at(
        &self,
        position: Option<&ReplayPosition>,
    ) -> Result<Option<&[ChainEntry]>, ReadError> {
        let Some(position) = position else {
            return Ok(Some(&[]));
        };
        let encoded = encode_position(position).map_err(invalid)?;
        Ok(self
            .captures
            .get(&encoded)
            .map(|capture| &self.rows(capture.generation).0[..capture.through]))
    }

    fn rows(&self, generation: usize) -> (&[ChainEntry], &[(RowAcceptance, Vec<u8>)]) {
        match self.retired.get(generation) {
            Some(old) => (&old.entries, &old.acceptances),
            None => (&self.entries, &self.acceptances),
        }
    }

    fn capture_inner(
        &mut self,
        chain: ChainView<'_>,
        control_coverage: L1Position,
        processed_resumes: &[ResumeRequirement],
        visible_us: u64,
        accepted: &[RowAcceptance],
        replace_common: Option<usize>,
    ) -> Result<Vec<Value>, ReadError> {
        let pc = chain
            .pc
            .ok_or_else(|| pending("GFR commit position unavailable"))?;
        let gpos = encode_position(pc).map_err(invalid)?;
        let capture = Capture {
            position: pc.clone(),
            generation: self.retired.len() + usize::from(replace_common.is_some()),
            through: chain.entries.len(),
            control_coverage,
            processed_resumes: processed_resumes.into(),
            visible_us,
        };
        if chain.genesis != &self.genesis {
            return Err(invalid("committed chain genesis differs"));
        }
        if let Some(saved) = self.captures.get(&gpos) {
            let (entries, acceptances) = self.rows(saved.generation);
            let expected = acceptances[..saved.through]
                .iter()
                .rev()
                .take_while(|(_, first_gpos)| *first_gpos == gpos)
                .map(|(row, _)| row)
                .collect::<Vec<_>>();
            if saved.through != capture.through
                || saved.control_coverage != control_coverage
                || saved.processed_resumes != processed_resumes
                || chain.entries != &entries[..saved.through]
                || expected.into_iter().rev().ne(accepted)
            {
                return Err(invalid("conflicting immutable GFR commit"));
            }
            return Ok(Vec::new());
        }
        if let Some(latest) = &self.latest {
            let old = &self.captures[latest];
            if compare_positions(&old.position, pc).map_err(invalid)? != Ordering::Less
                || old.visible_us > visible_us
                || old.control_coverage > control_coverage
                || !old
                    .processed_resumes
                    .iter()
                    .all(|r| processed_resumes.contains(r))
            {
                return Err(invalid("committed source moved backwards"));
            }
        }
        let retained = replace_common.unwrap_or(self.entries.len());
        if processed_resumes
            .iter()
            .any(|item| item.resume > control_coverage)
            || !chain.entries.starts_with(&self.entries[..retained])
        {
            return Err(invalid("committed prefix or control coverage conflicts"));
        }
        let new = &chain.entries[retained..];
        if new.len() != accepted.len() {
            return Err(pending("acceptance evidence is incomplete for this commit"));
        }
        let mut parent = &self.genesis.state;
        let mut parent_hash = self.genesis.native_hash;
        let mut previous = self.acceptances[..retained].last().map(|(row, _)| row);
        let mut previous_position = self.entries[..retained].last().map(|entry| &entry.position);
        if let Some(last) = self.entries[..retained].last() {
            parent = &last.block.state;
            parent_hash = last.block.native_hash;
        }
        let mut evidence = Vec::with_capacity(new.len());
        for (entry, row) in new.iter().zip(accepted) {
            let block = &entry.block;
            let virtual_block = &block.virtual_block;
            let native = &block.native_block;
            let position_ordered = match previous_position {
                Some(previous) => {
                    compare_positions(previous, &entry.position).map_err(invalid)?
                        != Ordering::Greater
                }
                None => true,
            };
            if !position_ordered
                || compare_positions(&entry.position, pc).map_err(invalid)? == Ordering::Greater
                || row.accepted_us > visible_us
                || row.accept_seq == 0
                || previous.is_some_and(|old| {
                    old.accept_seq > row.accept_seq || old.accepted_us > row.accepted_us
                })
                || row.height != virtual_block.metadata.height
                || parent.metadata.height.checked_add(1) != Some(row.height)
                || native.parent != parent_hash
                || virtual_block.pre_state_root != parent.root().map_err(invalid)?
                || native.metadata != virtual_block.metadata
                || native.dep != virtual_block.dep
                || native.digest().map_err(invalid)? != block.native_hash
            {
                return Err(invalid("inconsistent committed virtual row or provenance"));
            }
            if matches!(entry.source, GlobalSource::Regional(_))
                && block.physical_digest.is_none()
                && !virtual_block.transactions.is_empty()
            {
                return Err(invalid("padding contains ordinary transactions"));
            }
            match self.dep.at(&virtual_block.metadata) {
                InputStatus::Ready(expected) if expected == virtual_block.dep => {}
                InputStatus::Ready(_) => return Err(invalid("committed row has different DEP")),
                InputStatus::Wait(missing) => return Err(pending(format!("DEP {missing:?}"))),
                InputStatus::Reject(error) => return Err(invalid(error)),
            }
            let output = apply_with_byte_limit(
                parent,
                &virtual_block.metadata,
                &virtual_block.dep,
                &virtual_block.transactions,
                self.config.byte_limit as usize,
            )
            .map_err(invalid)?;
            if output.state != block.state
                || output.kept != native.kept
                || output.state.root().map_err(invalid)? != native.post_state_root
            {
                return Err(invalid("committed row disagrees with execution"));
            }
            let source = match &entry.source {
                GlobalSource::Regional(key) => json!({"regional":key}),
                GlobalSource::Derived {
                    resume_position,
                    height,
                } => json!({"resume_position":resume_position,"height":height}),
            };
            evidence.push(json!({
                "height":row.height,"gpos":gpos_hex(&gpos),"key_us":entry.position.key_us,
                "entry_gpos":gpos_hex(&encode_position(&entry.position).map_err(invalid)?),
                "accepted_us":row.accepted_us,"accept_seq":row.accept_seq,"batch_reader_visible_us":visible_us,
                "source":source,"source_ref":row.source_ref,"physical_ancestry_ref":row.physical_ancestry_ref,
                "physical_digest":block.physical_digest,"padding":matches!(entry.source, GlobalSource::Regional(_)) && block.physical_digest.is_none(),
                "virtual_block":virtual_block,"origin":virtual_block.metadata.origin,"native_block":native,
                "native_parent_hash":parent_hash,"parent_origin":parent.metadata.origin,
                "native_hash":block.native_hash,"post_root":native.post_state_root,"state":block.state,
            }));
            parent = &block.state;
            parent_hash = block.native_hash;
            previous = Some(row);
            previous_position = Some(&entry.position);
        }
        if replace_common.is_some() {
            let retired = RetiredPrefix {
                entries: std::mem::replace(&mut self.entries, chain.entries[..retained].to_vec()),
                acceptances: self.acceptances.clone(),
            };
            self.acceptances.truncate(retained);
            self.retired.push(retired);
        }
        self.entries.extend_from_slice(new);
        self.acceptances
            .extend(accepted.iter().cloned().map(|row| (row, gpos.clone())));
        self.captures.insert(gpos.clone(), capture);
        self.latest = Some(gpos);
        Ok(evidence)
    }

    pub(crate) fn next_range(
        &self,
        after: u64,
        max_records: usize,
    ) -> Result<Option<(&[u8], u64, u64)>, ReadError> {
        let base = self.genesis.anchor.block.height;
        let offset = after
            .checked_sub(base)
            .ok_or_else(|| invalid("cursor before committed genesis"))?;
        if offset >= self.entries.len() as u64 {
            return Ok(None);
        }
        let entries = &self.entries[offset as usize..];
        let count = fitting_prefix_len(
            entries
                .iter()
                .take(max_records)
                .map(|entry| entry.block.native_block.kept.len()),
        )
        .map_err(invalid)?;
        let first = after
            .checked_add(1)
            .ok_or_else(|| invalid("next batch height overflow"))?;
        let last = after
            .checked_add(count as u64)
            .filter(|last| *last >= first)
            .ok_or_else(|| invalid("invalid batch terminal height"))?;
        Ok(Some((
            self.latest
                .as_deref()
                .expect("rows have a committed position"),
            first,
            last,
        )))
    }

    pub(crate) fn read(&self, query: &SourceQuery<'_>) -> Result<CommittedRange, ReadError> {
        let position = decode_position(query.gpos).map_err(invalid)?;
        if encode_position(&position).map_err(invalid)? != query.gpos {
            return Err(invalid("noncanonical GFR position"));
        }
        let base = self.genesis.anchor.block.height;
        if range_record_count(query.first, query.last).is_none() || query.first <= base {
            return Err(invalid("invalid source range"));
        }
        let capture = self
            .captures
            .get(query.gpos)
            .ok_or_else(|| pending("exact committed GFR position unavailable"))?;
        let first = usize::try_from(query.first - base - 1).map_err(invalid)?;
        let last = usize::try_from(query.last - base).map_err(invalid)?;
        if last > capture.through {
            return Err(invalid(
                "range extends past the supplied committed GFR position",
            ));
        }
        if query.required_resume.is_some_and(|resume| {
            resume.set > query.cursor_written_at
                || resume.resume > capture.control_coverage
                || !capture.processed_resumes.contains(&resume)
        }) {
            return Err(pending(
                "required RESUME missing from committed GFR position",
            ));
        }
        let (entries, _) = self.rows(capture.generation);
        let (parent, native_parent) = if first == 0 {
            (&self.genesis.state, self.genesis.native_hash)
        } else {
            let block = &entries[first - 1].block;
            (&block.state, block.native_hash)
        };
        Ok(CommittedRange {
            snapshot: FixtureSnapshot {
                source_fixture: SOURCE_ID.into(),
                gpos: query.gpos.into(),
                position,
                config: self.config.clone(),
                dep: self.raw_dep.clone(),
                parent: parent.clone(),
                native_parent,
                blocks: entries[first..last]
                    .iter()
                    .map(|e| e.block.virtual_block.clone())
                    .collect(),
                control_coverage: capture.control_coverage,
                processed_resumes: capture.processed_resumes.clone(),
            },
            first: query.first,
            last: query.last,
            resume_anchor: query
                .required_resume
                .filter(|control| control.set == query.cursor_written_at)
                .and_then(|control| self.resume_anchors.get(&control.resume))
                .cloned(),
            native_hashes: entries[first..last]
                .iter()
                .map(|e| e.block.native_hash)
                .collect(),
        })
    }
}

pub(crate) struct CommittedRange {
    pub snapshot: FixtureSnapshot,
    pub native_hashes: Vec<Hash32>,
    resume_anchor: Option<ExecutionAnchor>,
    first: u64,
    last: u64,
}

impl BatchSource for CommittedRange {
    fn checked_snapshot(&self, query: &SourceQuery<'_>) -> Result<&FixtureSnapshot, ReadError> {
        if query.gpos != self.snapshot.gpos || (query.first, query.last) != (self.first, self.last)
        {
            return Err(invalid("query differs from the projected source range"));
        }
        Ok(&self.snapshot)
    }

    fn resume_anchor(&self, _query: &SourceQuery<'_>) -> Option<&ExecutionAnchor> {
        self.resume_anchor.as_ref()
    }
}

pub(super) fn invalid(error: impl std::fmt::Debug) -> ReadError {
    ReadError::Reject(format!("{error:?}"))
}

pub(super) fn pending(reason: impl Into<String>) -> ReadError {
    ReadError::Wait(reason.into())
}

pub(super) fn gpos_hex(gpos: &[u8]) -> String {
    hex(gpos).trim_start_matches("0x").to_owned()
}
