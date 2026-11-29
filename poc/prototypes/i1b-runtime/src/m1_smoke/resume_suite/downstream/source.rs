use super::{
    super::{PortResult, api::*},
    ArtifactStore,
};
pub use crate::m1_smoke::force_suite::delivery_source::RowAcceptance;
use crate::m1_smoke::{check, force_suite::delivery_source::CommittedGSource, problem};
use batch_services::accepted_view::ResumeRequirement;
use poc_core::merge::MergedBlock;
use poc_types::domain::{
    DepFixture, ExecutionState, NativeBlock, PublicConfig, ReplayIndex, ReplayKind, VirtualBlock,
};
use poc_viewer_gfr::{ChainEntry, ChainView, GlobalSource};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// This binding supplements a raw GFR replay record with finalized control coverage.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GReplay {
    pub raw_replay_ref: FileRef,
    pub control_coverage: L1Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GRowSource {
    Regional {
        key: ResultKey,
    },
    Derived {
        resume_position: L1Position,
        height: u64,
    },
}

/// A lossless projection of a committed GFR entry and its admission provenance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GRow {
    pub entry_position: ReplayPosition,
    pub source: GRowSource,
    pub virtual_block: VirtualBlock,
    pub physical_digest: Option<Hash32>,
    pub state: ExecutionState,
    pub native_block: NativeBlock,
    pub native_hash: Hash32,
    pub acceptance: RowAcceptance,
}

impl GRow {
    pub fn new(entry: &ChainEntry, acceptance: RowAcceptance) -> Self {
        let source = match &entry.source {
            GlobalSource::Regional(key) => GRowSource::Regional { key: key.clone() },
            GlobalSource::Derived {
                resume_position,
                height,
            } => GRowSource::Derived {
                resume_position: *resume_position,
                height: *height,
            },
        };
        Self {
            entry_position: entry.position.clone(),
            source,
            virtual_block: entry.block.virtual_block.clone(),
            physical_digest: entry.block.physical_digest,
            state: entry.block.state.clone(),
            native_block: entry.block.native_block.clone(),
            native_hash: entry.block.native_hash,
            acceptance,
        }
    }

    fn entry(&self) -> ChainEntry {
        let source = match &self.source {
            GRowSource::Regional { key } => GlobalSource::Regional(key.clone()),
            GRowSource::Derived {
                resume_position,
                height,
            } => GlobalSource::Derived {
                resume_position: *resume_position,
                height: *height,
            },
        };
        ChainEntry {
            block: MergedBlock {
                virtual_block: self.virtual_block.clone(),
                physical_digest: self.physical_digest,
                state: self.state.clone(),
                native_block: self.native_block.clone(),
                native_hash: self.native_hash,
            },
            source,
            position: self.entry_position.clone(),
        }
    }
}

struct CommitEvidence {
    binding: FileRef,
    execution: Option<FileRef>,
}

struct PendingAudit {
    position: Vec<u8>,
    reader: ReaderId,
    delivery: Delivery,
    raw: Vec<Value>,
}

pub(crate) struct GSource {
    pub(crate) source: CommittedGSource,
    genesis: ExecutionAnchor,
    branch: u64,
    position: Option<ReplayPosition>,
    applied_resumes: Vec<ResumeRequirement>,
    committed: BTreeMap<Vec<u8>, CommitEvidence>,
    pending_audit: Option<PendingAudit>,
    rows: Vec<GRow>,
    entries: Vec<ChainEntry>,
}

impl GSource {
    pub(crate) fn new(
        config: PublicConfig,
        genesis: ExecutionAnchor,
        dep: DepFixture,
    ) -> PortResult<Self> {
        Ok(Self {
            source: CommittedGSource::new(config, genesis.clone(), dep)?,
            genesis,
            branch: 0,
            position: None,
            applied_resumes: Vec::new(),
            committed: BTreeMap::new(),
            pending_audit: None,
            rows: Vec::new(),
            entries: Vec::new(),
        })
    }

    pub(super) fn selected(
        &self,
    ) -> (
        &ExecutionAnchor,
        u64,
        Option<&ReplayPosition>,
        &[ChainEntry],
        &[GRow],
    ) {
        (
            &self.genesis,
            self.branch,
            self.position.as_ref(),
            &self.entries,
            &self.rows,
        )
    }

    pub(super) fn applied_resume(&self, required: ResumeRequirement) -> bool {
        self.applied_resumes.contains(&required)
    }

    pub(crate) fn apply(
        &mut self,
        at: Delivery,
        commit: GCommit,
        cut: Option<&HistoricalCut>,
        store: &ArtifactStore,
        delivered: &dyn DeliveredBytes,
    ) -> PortResult<Vec<DownstreamOutput>> {
        self.finish_audit(store)?;
        let GCommit {
            reader,
            previous,
            position,
            before_branch,
            after_branch,
            cid,
            change,
            replay_ref,
        } = commit;
        let replay: GReplay = serde_json::from_slice(&delivered.read(&replay_ref)?)?;
        delivered.read(&replay.raw_replay_ref)?;
        let changes = match &change {
            GChange::Lifecycle => json!({"kind":"lifecycle"}),
            GChange::Append {
                first_height,
                last_height,
                rows_ref,
            } => {
                json!({"kind":"append","first_height":first_height,"last_height":last_height,"rows_ref":rows_ref})
            }
            GChange::Replace {
                resume_position,
                old_prefix_ref,
                new_prefix_ref,
                cut_ref,
            } => {
                json!({"kind":"replace","resume_position":resume_position,"old_prefix_ref":old_prefix_ref,
                    "new_prefix_ref":new_prefix_ref,"cut_ref":cut_ref})
            }
        };
        let evidence_ref = store.record("g-commit", &json!({
            "reader":reader,"previous":previous,"position":position,"before_branch":before_branch,
            "after_branch":after_branch,"cid":cid,"change":changes,"replay_ref":replay_ref,
        }))?;
        let position_bytes = encode_position(&position)?;
        if let Some(saved) = self.committed.get(&position_bytes) {
            check(
                saved.binding == evidence_ref,
                "conflicting G commit redelivery",
            )?;
            return Ok(Self::outputs(saved));
        }
        check(
            previous == self.position && before_branch == self.branch,
            "G commit predecessor differs",
        )?;
        let one_step = before_branch.checked_add(1) == Some(after_branch);
        let same_branch = before_branch == after_branch;
        check(
            match position.kind {
                ReplayKind::Resume => one_step,
                ReplayKind::Force => same_branch || one_step,
                _ => same_branch,
            },
            "invalid committed G branch transition",
        )?;
        let is_resume = position.kind == ReplayKind::Resume;
        check(
            is_resume == matches!(change, GChange::Replace { .. }),
            "RESUME requires a distinct G Replace commit",
        )?;

        let mut requirements = self.applied_resumes.clone();
        let selected = match &change {
            GChange::Lifecycle => Vec::new(),
            GChange::Append {
                first_height,
                last_height,
                rows_ref,
            } => {
                let rows = read_rows(delivered, rows_ref)?;
                let start = self
                    .rows
                    .last()
                    .map_or(self.genesis.anchor.block.height, |row| {
                        row.state.metadata.height
                    });
                check(
                    start.checked_add(1) == Some(*first_height)
                        && rows
                            .first()
                            .is_some_and(|row| row.state.metadata.height == *first_height)
                        && rows
                            .last()
                            .is_some_and(|row| row.state.metadata.height == *last_height)
                        && rows
                            .iter()
                            .all(|row| matches!(row.source, GRowSource::Regional { .. })),
                    "G Append has wrong range or origin",
                )?;
                rows
            }
            GChange::Replace {
                resume_position,
                old_prefix_ref,
                new_prefix_ref,
                cut_ref,
            } => {
                let cut =
                    cut.ok_or_else(|| problem("G Replace without this reader's independent cut"))?;
                let bytes = delivered.read(cut_ref)?;
                check(
                    position.index == ReplayIndex::L1(*resume_position)
                        && *resume_position == cut.pair.resume_recorded
                        && bytes == serde_json::to_vec(&cut.cut)?,
                    "G Replace cut reference conflicts",
                )?;
                check(
                    read_rows(delivered, old_prefix_ref)? == self.rows,
                    "G Replace old prefix conflicts",
                )?;
                requirements.push(ResumeRequirement {
                    set: cut.pair.cursor_set,
                    resume: cut.pair.resume_recorded,
                    control_seq: cut.pair.control_seq,
                });
                read_rows(delivered, new_prefix_ref)?
            }
        };
        let common = if is_resume {
            self.rows
                .iter()
                .zip(&selected)
                .take_while(|(old, new)| old.native_hash == new.native_hash)
                .count()
        } else {
            0
        };
        if is_resume {
            check(
                self.rows[..common] == selected[..common],
                "G Replace changed common row provenance",
            )?;
        }
        let acceptances = selected[common..]
            .iter()
            .map(|row| row.acceptance.clone())
            .collect::<Vec<_>>();
        for acceptance in &acceptances {
            delivered.read(&acceptance.source_ref)?;
            delivered.read(&acceptance.physical_ancestry_ref)?;
        }

        let raw = if let Some(cut) = cut.filter(|_| is_resume) {
            let entries = selected.iter().map(GRow::entry).collect::<Vec<_>>();
            let chain = ChainView {
                genesis: &self.genesis,
                entries: &entries,
                pc: Some(&position),
            };
            let raw = self.source.replace(
                chain,
                replay.control_coverage,
                &requirements,
                at.delivered_tick_us,
                &acceptances,
                &cut.basis,
            )?;
            self.entries = entries;
            self.rows = selected;
            raw
        } else {
            let len = self.entries.len();
            self.entries.extend(selected.iter().map(GRow::entry));
            let chain = ChainView {
                genesis: &self.genesis,
                entries: &self.entries,
                pc: Some(&position),
            };
            let receipt = self.source.capture(
                chain,
                replay.control_coverage,
                &requirements,
                at.delivered_tick_us,
                &acceptances,
            );
            if receipt.is_err() {
                self.entries.truncate(len);
            }
            let raw = receipt?;
            self.rows.extend(selected);
            raw
        };
        self.position = Some(position);
        self.branch = after_branch;
        self.applied_resumes = requirements;
        self.committed.insert(
            position_bytes.clone(),
            CommitEvidence {
                binding: evidence_ref,
                execution: None,
            },
        );
        if !raw.is_empty() {
            self.pending_audit = Some(PendingAudit {
                position: position_bytes.clone(),
                reader,
                delivery: at,
                raw,
            });
            self.finish_audit(store)?;
        }
        Ok(Self::outputs(&self.committed[&position_bytes]))
    }

    fn finish_audit(&mut self, store: &ArtifactStore) -> PortResult<()> {
        if let Some(audit) = &self.pending_audit {
            let execution = store.record(
                "g-execution",
                &json!({
                    "reader":audit.reader,"delivery":audit.delivery,"rows":audit.raw,
                }),
            )?;
            self.committed
                .get_mut(&audit.position)
                .expect("registered G commit")
                .execution = Some(execution);
            self.pending_audit = None;
        }
        Ok(())
    }

    fn outputs(receipt: &CommitEvidence) -> Vec<DownstreamOutput> {
        std::iter::once(&receipt.binding)
            .chain(receipt.execution.iter())
            .cloned()
            .map(DownstreamOutput::Evidence)
            .collect()
    }
}

fn read_rows(delivered: &dyn DeliveredBytes, reference: &FileRef) -> PortResult<Vec<GRow>> {
    Ok(serde_json::from_slice(&delivered.read(reference)?)?)
}
