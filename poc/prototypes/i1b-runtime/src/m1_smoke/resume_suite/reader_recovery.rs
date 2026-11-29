//! X05 reader engine replacement against the same named released input frontier.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    fs::File,
    path::Path,
};

use poc_core::fixture::ValidatedDepFixture;
use poc_derivation::{
    Checkpoint, Derivation, DerivationCause, DerivationConfig, Outcome, VerifiedInputs,
};
use poc_types::domain::{
    CanonicalObject, ExecutionAnchor, Hash32, L1Position, ReplayIndex, ReplayKind,
};
use poc_viewer_gfr::{
    self as gfr, GlobalCheckpoint, InitInput, Missing, PublicReplayState, ReplayEffect,
    ReplayPosition, ReplayReads, ReplayServices, ReplayState, ReplayStatus, Tail,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    PortResult,
    api::{Delivery, FileRef, ReaderId},
    runtime::l1_reader_name,
};
use crate::m1_smoke::{
    check, checked, force_suite::config::reference_bytes, problem, worker::durable_file,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    BeforeCut,
    AfterApply,
    AfterRecoveredBatch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InputKind {
    Espresso,
    L1,
    Cut,
    Da,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReleasedInput {
    pub reader: ReaderId,
    pub kind: InputKind,
    pub delivery: Delivery,
    pub raw_ref: FileRef,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoveredBatch {
    pub position: L1Position,
    pub first_height: u64,
    pub receipt_ref: FileRef,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoveryPoint {
    pub id: String,
    pub stage: Stage,
    pub reader: ReaderId,
    pub resume: ReplayPosition,
    pub recovered_batch: Option<RecoveredBatch>,
    pub trigger_ref: FileRef,
}

impl RecoveryPoint {
    fn control(&self) -> PortResult<L1Position> {
        match self.resume.index {
            ReplayIndex::L1(position) if self.resume.kind == ReplayKind::Resume => Ok(position),
            _ => Err(problem("X05 requires the actual positioned RESUME")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Engine {
    Gfr,
    D,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seal {
    point: RecoveryPoint,
    engine: Engine,
    checkpoint_at: Delivery,
    stop: Delivery,
    sources: Vec<ReleasedInput>,
    checkpoint_ref: FileRef,
}

pub(crate) struct PreparedGfr {
    seal: Seal,
    typed: GlobalCheckpoint,
}

pub(crate) struct PreparedD {
    seal: Seal,
    typed: Checkpoint,
}

impl PreparedGfr {
    pub(crate) fn checkpoint_ref(&self) -> &FileRef {
        &self.seal.checkpoint_ref
    }
}

impl PreparedD {
    pub(crate) fn checkpoint_ref(&self) -> &FileRef {
        &self.seal.checkpoint_ref
    }
}

pub(crate) struct StoppedGfr {
    seal: Seal,
    sealed_ref: FileRef,
    /// GFR has a native in-process checkpoint. Its full claim and all of the
    /// named inputs needed to recreate it are also written durably.
    typed: GlobalCheckpoint,
}

pub(crate) struct StoppedD {
    seal: Seal,
    sealed_ref: FileRef,
}

pub(crate) enum Reopened<T> {
    Ready { instance: T, evidence: FileRef },
    Wait { evidence: FileRef },
}

impl StoppedGfr {
    pub(crate) fn stop_ref(&self) -> &FileRef {
        &self.sealed_ref
    }

    pub(crate) fn checkpoint_ref(&self) -> &FileRef {
        &self.seal.checkpoint_ref
    }
}
impl StoppedD {
    pub(crate) fn stop_ref(&self) -> &FileRef {
        &self.sealed_ref
    }

    pub(crate) fn checkpoint_ref(&self) -> &FileRef {
        &self.seal.checkpoint_ref
    }
}

/// Stop exactly the engine owned by the target live reader, after persisting
/// its claim. The Hub holds future deliveries until the replacement is installed.
pub(crate) fn stop_gfr(
    root: &Path,
    at: Delivery,
    point: RecoveryPoint,
    live: &mut Option<ReplayState>,
    inputs: &[ReleasedInput],
) -> PortResult<StoppedGfr> {
    let old = live
        .as_ref()
        .ok_or_else(|| problem("the named GFR instance is already stopped"))?;
    let prepared = prepare_gfr(root, at, point, old, inputs)?;
    retire_gfr(root, at, prepared, live)
}

/// Persist the actual position before the external plan selects a restart.
pub(crate) fn prepare_gfr(
    root: &Path,
    at: Delivery,
    point: RecoveryPoint,
    old: &ReplayState,
    inputs: &[ReleasedInput],
) -> PortResult<PreparedGfr> {
    let typed = old.checkpoint();
    check_gfr_stage(&point, &typed.state)?;
    let original = validate_ledger(root, at, &point, Engine::Gfr, inputs)?;
    for row in &typed.cuts.espresso {
        let q = row.proposal.q;
        check(
            original.espresso.get(&q).is_some_and(|(source, decoded)| {
                source == &typed.state.espresso_source && decoded == row.as_ref()
            }),
            format!("GFR checkpoint depends on an unreleased PELG row q{q}"),
        )?;
    }
    for header in &typed.cuts.l1_headers {
        check(
            original.l1.get(&header.height) == Some(&header.hash),
            format!(
                "GFR checkpoint depends on an unreleased named header b{}",
                header.height
            ),
        )?;
    }
    for (position, basis) in &typed.state.resumes {
        check(
            original.cuts.get(position) == Some(&basis.digest),
            "GFR checkpoint depends on a cut outside its released named ledger",
        )?;
    }
    let checkpoint_ref = record(root, "gfr-checkpoint", &gfr_claim(&typed)?)?;
    let seal = Seal {
        point,
        engine: Engine::Gfr,
        checkpoint_at: at,
        stop: at,
        sources: inputs.to_vec(),
        checkpoint_ref,
    };
    Ok(PreparedGfr { seal, typed })
}

pub(crate) fn retire_gfr(
    root: &Path,
    at: Delivery,
    mut ready: PreparedGfr,
    live: &mut Option<ReplayState>,
) -> PortResult<StoppedGfr> {
    let old = live
        .as_ref()
        .ok_or_else(|| problem("the named GFR instance is already stopped"))?;
    check(
        old.checkpoint() == ready.typed,
        "GFR moved after the selected checkpoint",
    )?;
    close_stop(&mut ready.seal, at)?;
    let sealed_ref = record(root, "stopped", &ready.seal)?;
    drop(live.take().expect("verified running GFR"));
    Ok(StoppedGfr {
        seal: ready.seal,
        sealed_ref,
        typed: ready.typed,
    })
}

fn close_stop(seal: &mut Seal, at: Delivery) -> PortResult<()> {
    check(
        at.produced_tick_us <= at.delivered_tick_us
            && (at.delivered_tick_us, at.causal_wave)
                >= (
                    seal.checkpoint_at.delivered_tick_us,
                    seal.checkpoint_at.causal_wave,
                ),
        "X05 stop precedes its durable checkpoint",
    )?;
    seal.stop = at;
    Ok(())
}

/// The two contexts can use rebuilt, independently scoped handles. Both
/// handles are over the same committed recipient frontier, never global latest.
pub(crate) struct GfrInputs<'a, 'data> {
    pub reads: &'a ReplayReads<'data>,
    pub services: &'a ReplayServices<'data>,
}

/// Recreate the typed GFR checkpoint from a durable stop receipt and original
/// named readers when the stopped handle itself is no longer in memory.
pub(crate) fn materialize_stopped_gfr(
    root: &Path,
    at: Delivery,
    stop_ref: &FileRef,
    genesis: &InitInput,
    inputs: GfrInputs<'_, '_>,
) -> PortResult<Reopened<StoppedGfr>> {
    let seal: Seal = read_json(root, stop_ref)?;
    check(
        seal.engine == Engine::Gfr
            && matches!(genesis, InitInput::Genesis { .. })
            && named_gfr(seal.point.reader, inputs.reads),
        "wrong engine or role for durable GFR reconstruction",
    )?;
    validate_reopen(root, at, &seal, stop_ref)?;
    let expected: Value = read_json(root, &seal.checkpoint_ref)?;
    let pc = serde_json::from_value::<Option<String>>(expected["pc"].clone())?
        .map(|encoded| -> PortResult<ReplayPosition> {
            let bytes =
                batch_services::crypto::decode_hex(&format!("0x{encoded}"), 35, "checkpoint pc")?;
            checked(gfr::decode_position(&bytes))
        })
        .transpose()?;
    let initial = gfr::init(genesis, inputs.reads, inputs.services)?;
    if matches!(initial.status, ReplayStatus::Wait { .. }) {
        return Ok(Reopened::Wait {
            evidence: record(
                root,
                "restore-wait",
                &json!({
                    "engine": Engine::Gfr, "actual": at, "stop_ref": stop_ref,
                    "wait": gfr_status(&initial.status),
                }),
            )?,
        });
    }
    let start = ready_gfr(initial, "durable GFR genesis")?;
    let state = if let Some(pc) = &pc {
        let replay = gfr::advance_global(&start, inputs.reads, inputs.services, Some(pc));
        if matches!(replay.status, ReplayStatus::Wait { .. }) {
            return Ok(Reopened::Wait {
                evidence: record(
                    root,
                    "restore-wait",
                    &json!({
                        "engine": Engine::Gfr, "actual": at, "stop_ref": stop_ref,
                        "wait": gfr_status(&replay.status),
                    }),
                )?,
            });
        }
        check(
            replay.status == ReplayStatus::Ready,
            format!("checkpoint witness replay: {:?}", replay.status),
        )?;
        replay.state
    } else {
        start
    };
    let typed = state.checkpoint();
    check(
        expected == gfr_claim(&typed)?,
        "reconstructed GFR checkpoint differs from disk",
    )?;
    Ok(Reopened::Ready {
        instance: StoppedGfr {
            seal,
            sealed_ref: stop_ref.clone(),
            typed,
        },
        evidence: stop_ref.clone(),
    })
}

pub(crate) fn reopen_gfr(
    root: &Path,
    at: Delivery,
    stopped: &StoppedGfr,
    restored_inputs: GfrInputs<'_, '_>,
    genesis_inputs: GfrInputs<'_, '_>,
) -> PortResult<Reopened<ReplayState>> {
    validate_reopen(root, at, &stopped.seal, &stopped.sealed_ref)?;
    let expected = &stopped.typed;
    for context in [&restored_inputs, &genesis_inputs] {
        check(
            named_gfr(stopped.seal.point.reader, context.reads),
            "wrong named Espresso reader in recovery context",
        )?;
    }
    check(
        read_json::<Value>(root, &stopped.seal.checkpoint_ref)? == gfr_claim(expected)?,
        "persisted GFR claim differs from the stopped engine",
    )?;
    let loaded = gfr::init(
        &InitInput::Checkpoint(expected.clone()),
        restored_inputs.reads,
        restored_inputs.services,
    )?;
    if matches!(loaded.status, ReplayStatus::Wait { .. }) {
        return Ok(Reopened::Wait {
            evidence: record(
                root,
                "restore-wait",
                &json!({
                    "engine": Engine::Gfr, "actual": at, "stop_ref": stopped.sealed_ref,
                    "wait": gfr_status(&loaded.status),
                }),
            )?,
        });
    }
    let restored = ready_gfr(loaded, "checkpoint")?;
    let original = validate_ledger(
        root,
        stopped.seal.checkpoint_at,
        &stopped.seal.point,
        Engine::Gfr,
        &stopped.seal.sources,
    )?;
    for context in [&restored_inputs, &genesis_inputs] {
        check_gfr_frontier(context.reads, &original)?;
    }
    let genesis = InitInput::Genesis {
        config: expected.state.config.clone(),
        genesis: expected.state.genesis.clone(),
        parameters: expected.state.parameters,
        expected_verification: expected.state.verification.clone(),
    };
    let initial = gfr::init(&genesis, genesis_inputs.reads, genesis_inputs.services)?;
    let oracle = ready_gfr(initial, "genesis")?;
    let oracle = if let Some(pc) = &expected.state.pc {
        let result = gfr::advance_global(
            &oracle,
            genesis_inputs.reads,
            genesis_inputs.services,
            Some(pc),
        );
        check(
            result.status == ReplayStatus::Ready,
            format!("raw GFR replay to saved pc: {:?}", result.status),
        )?;
        result.state
    } else {
        oracle
    };
    let res = restored.checkpoint();
    check(
        res == *expected && res == oracle.checkpoint(),
        "GFR replacement and genesis replay differ at the saved position",
    )?;
    let boundary_wait = if stopped.seal.point.stage == Stage::BeforeCut {
        let a = gfr::advance_global(
            &restored,
            restored_inputs.reads,
            restored_inputs.services,
            Some(&stopped.seal.point.resume),
        );
        let b = gfr::advance_global(
            &oracle,
            genesis_inputs.reads,
            genesis_inputs.services,
            Some(&stopped.seal.point.resume),
        );
        let control = stopped.seal.point.control()?;
        check(
            a.state == restored
                && b.state == oracle
                && a.status == b.status
                && matches!(&a.status, ReplayStatus::Wait { next_position: Some(position), missing }
                    if position == &stopped.seal.point.resume && missing.contains(&Missing::ResumeCut { position: control })),
            "pre-cut replacement did not reproduce the original uncommitted cut WAIT",
        )?;
        Some(gfr_status(&a.status))
    } else {
        None
    };
    let genesis_ref = record(
        root,
        "gfr-genesis-replay",
        &gfr_claim(&oracle.checkpoint())?,
    )?;
    let evidence = record(
        root,
        "reopened",
        &json!({
            "engine": Engine::Gfr, "point": stopped.seal.point, "actual": at,
            "stop_ref": stopped.sealed_ref, "checkpoint_ref": stopped.seal.checkpoint_ref,
            "comparison": "exact_checkpoint_and_supporting_cuts", "genesis_ref": genesis_ref,
            "pc": position_json(res.state.pc.as_ref())?, "branch":res.state.branch, "cid": cid(&res.state),
            "resume_applications": resume_applications(&res.state, stopped.seal.point.control()?),
            "next_wait": boundary_wait,
        }),
    )?;
    Ok(Reopened::Ready {
        instance: restored,
        evidence,
    })
}

fn ready_gfr(result: gfr::InitResult, label: &str) -> PortResult<ReplayState> {
    check(
        result.status == ReplayStatus::Ready,
        format!("{label} init: {:?}", result.status),
    )?;
    result
        .state
        .ok_or_else(|| problem("ready GFR has no engine"))
}

/// Must be called with the selected RS03 Reader.d slot, never a copy of D.
pub(crate) fn stop_d(
    root: &Path,
    at: Delivery,
    point: RecoveryPoint,
    live: &mut Option<Derivation>,
    inputs: &[ReleasedInput],
) -> PortResult<StoppedD> {
    let old = live
        .as_ref()
        .ok_or_else(|| problem("the named D instance is already stopped"))?;
    let prepared = prepare_d(root, at, point, old, inputs)?;
    retire_d(root, at, prepared, live)
}

pub(crate) fn prepare_d(
    root: &Path,
    at: Delivery,
    point: RecoveryPoint,
    old: &Derivation,
    inputs: &[ReleasedInput],
) -> PortResult<PreparedD> {
    check_d_stage(&point, old)?;
    let original = validate_ledger(root, at, &point, Engine::D, inputs)?;
    let cp = validate_d_checkpoint_sources(old, &original)?;
    let checkpoint_ref = record(root, "d-checkpoint", &cp)?;
    let seal = Seal {
        point,
        engine: Engine::D,
        checkpoint_at: at,
        stop: at,
        sources: inputs.to_vec(),
        checkpoint_ref,
    };
    Ok(PreparedD { seal, typed: cp })
}

fn validate_d_checkpoint_sources(old: &Derivation, original: &Originals) -> PortResult<Checkpoint> {
    let cp = old.checkpoint();
    let encoded = serde_json::to_value(&cp)?;
    for stamp in encoded["covered"]
        .as_array()
        .ok_or_else(|| problem("D checkpoint has no coverage"))?
    {
        let header: super::api::L1BlockRef = serde_json::from_value(stamp["reference"].clone())?;
        check(
            original.l1.get(&header.height) == Some(&header.hash),
            format!(
                "D checkpoint depends on an unreleased named header b{}",
                header.height
            ),
        )?;
    }
    let origin: poc_types::domain::L1Header =
        serde_json::from_value(encoded["genesis_origin"].clone())?;
    check(
        original.l1.get(&origin.height) == Some(&origin.hash),
        "D checkpoint depends on an unreleased genesis origin",
    )?;
    if encoded["cursor"]["kind"] == "open" {
        let header: super::api::L1BlockRef =
            serde_json::from_value(encoded["cursor"]["block"]["reference"].clone())?;
        check(
            original.l1.get(&header.height) == Some(&header.hash),
            "D open cursor depends on an unreleased named header",
        )?;
    }
    if let Some(pending) = encoded["pending"].as_array() {
        for item in pending {
            let position: L1Position = serde_json::from_value(item["position"].clone())?;
            let commitment: Hash32 = serde_json::from_value(item["commitment"].clone())?;
            check(
                original.da.contains(&(position, commitment)),
                "D pending DA body is outside the named reader ledger",
            )?;
        }
    }
    for row in old.derived_prefix() {
        if let DerivationCause::AcceptedBatch {
            position,
            commitment,
            ..
        } = row.cause
        {
            check(
                original.da.contains(&(position, commitment)),
                "D checkpoint depends on a DA body outside the named reader ledger",
            )?;
        }
    }
    Ok(cp)
}

pub(crate) fn retire_d(
    root: &Path,
    at: Delivery,
    mut ready: PreparedD,
    live: &mut Option<Derivation>,
) -> PortResult<StoppedD> {
    let old = live
        .as_ref()
        .ok_or_else(|| problem("the named D instance is already stopped"))?;
    check(
        old.checkpoint() == ready.typed,
        "D moved after the selected checkpoint",
    )?;
    close_stop(&mut ready.seal, at)?;
    let sealed_ref = record(root, "stopped", &ready.seal)?;
    drop(live.take().expect("verified running D"));
    Ok(StoppedD {
        seal: ready.seal,
        sealed_ref,
    })
}

pub(crate) struct DInputs<'a, 'data> {
    pub reader: ReaderId,
    pub config: &'a DerivationConfig,
    pub genesis: &'a ExecutionAnchor,
    pub dep: &'a ValidatedDepFixture,
    pub restored: &'a VerifiedInputs<'data>,
    pub genesis_replay: &'a VerifiedInputs<'data>,
}

pub(crate) fn materialize_stopped_d(root: &Path, stop_ref: &FileRef) -> PortResult<StoppedD> {
    let seal: Seal = read_json(root, stop_ref)?;
    check(
        seal.engine == Engine::D,
        "wrong engine in durable D restart",
    )?;
    Ok(StoppedD {
        seal,
        sealed_ref: stop_ref.clone(),
    })
}

pub(crate) fn reopen_d(
    root: &Path,
    at: Delivery,
    stopped: &StoppedD,
    live: &mut Option<Derivation>,
    inputs: DInputs<'_, '_>,
) -> PortResult<Reopened<()>> {
    check(
        live.is_none() && inputs.reader == stopped.seal.point.reader,
        "D replacement requires the genuinely stopped named source",
    )?;
    validate_reopen(root, at, &stopped.seal, &stopped.sealed_ref)?;
    let expected: Checkpoint = read_json(root, &stopped.seal.checkpoint_ref)?;
    let restored = match Derivation::restore(
        &expected,
        inputs.config.clone(),
        inputs.genesis.clone(),
        inputs.dep.clone(),
        inputs.restored,
    ) {
        Outcome::Ready(value) => value,
        Outcome::Wait(wait) => {
            return Ok(Reopened::Wait {
                evidence: record(
                    root,
                    "restore-wait",
                    &json!({
                        "engine":Engine::D, "actual":at, "stop_ref":stopped.sealed_ref, "wait":d_wait(&wait),
                    }),
                )?,
            });
        }
        Outcome::Reject(error) => return Err(problem(format!("D checkpoint rejected: {error:?}"))),
    };
    let (oracle, encoded, count) = replay_d_genesis(&expected, &inputs)?;
    check(
        restored.checkpoint() == expected,
        "restored D differs from disk",
    )?;
    check_d_stage(&stopped.seal.point, &restored)?;
    let mut cuts = Vec::new();
    for cut in encoded["cuts"]
        .as_array()
        .ok_or_else(|| problem("D checkpoint has no cut index"))?
    {
        let position: L1Position = serde_json::from_value(cut["resume_position"].clone())?;
        let observed = ready_d(
            restored.derive_at_resume(position),
            "D restored historical cut",
        )?;
        let from_genesis = ready_d(
            oracle.derive_at_resume(position),
            "D genesis historical cut",
        )?;
        check(
            observed == from_genesis,
            "D historical cut changed on restart",
        )?;
        cuts.push(record(root, "d-cut", &observed)?);
    }
    let genesis_ref = record(root, "d-genesis-replay", &oracle.checkpoint())?;
    let evidence = record(
        root,
        "reopened",
        &json!({
            "engine": Engine::D, "point": stopped.seal.point, "actual": at, "stop_ref": stopped.sealed_ref,
            "checkpoint_ref": stopped.seal.checkpoint_ref, "genesis_ref": genesis_ref,
            "comparison": "exact_checkpoint_and_all_historical_cuts", "action_count": count,
            "last_log": restored.last_log(), "next_position": restored.next_position(),
            "complete_frontier": restored.complete_frontier(), "cuts": cuts,
            "height": restored.head().anchor.block.height, "native_hash": restored.head().native_hash,
        }),
    )?;
    *live = Some(restored);
    Ok(Reopened::Ready {
        instance: (),
        evidence,
    })
}

fn replay_d_genesis(
    expected: &Checkpoint,
    inputs: &DInputs<'_, '_>,
) -> PortResult<(Derivation, Value, u64)> {
    let mut oracle = ready_d(
        Derivation::init(
            inputs.config.clone(),
            inputs.genesis.clone(),
            inputs.dep.clone(),
            inputs.genesis_replay,
        ),
        "D genesis",
    )?;
    let encoded = serde_json::to_value(expected)?;
    let count = encoded["action_count"]
        .as_u64()
        .ok_or_else(|| problem("D checkpoint has no action count"))?;
    for _ in 0..count {
        ready_d(oracle.step(inputs.genesis_replay), "D raw genesis step")?;
    }
    check(
        &oracle.checkpoint() == expected,
        "D genesis replay differs at the saved action frontier",
    )?;
    Ok((oracle, encoded, count))
}

/// Close the pre-cut D arm after this reinstalled reader truly proceeds to
/// the original cut. The oracle uses the recipient's now-released frontier.
pub(crate) fn verify_d_continued(
    root: &Path,
    at: Delivery,
    stopped: &StoppedD,
    reopened_ref: &FileRef,
    live: &Derivation,
    inputs: DInputs<'_, '_>,
    ledger: &[ReleasedInput],
) -> PortResult<FileRef> {
    check(
        stopped.seal.point.stage == Stage::BeforeCut && stopped.seal.point.reader == inputs.reader,
        "continued cut belongs to a different restart stage or reader",
    )?;
    require_reopened(root, at, &stopped.seal, &stopped.sealed_ref, reopened_ref)?;
    check(
        ledger.starts_with(&stopped.seal.sources),
        "continued reader ledger dropped or replaced previously committed inputs",
    )?;
    let originals = validate_ledger(root, at, &stopped.seal.point, Engine::D, ledger)?;
    let checkpoint = validate_d_checkpoint_sources(live, &originals)?;
    let (oracle, encoded, count) = replay_d_genesis(&checkpoint, &inputs)?;
    let position = stopped.seal.point.control()?;
    let actual = ready_d(live.derive_at_resume(position), "reopened D cut")?;
    let expected = ready_d(oracle.derive_at_resume(position), "genesis D cut")?;
    check(
        actual == expected
            && encoded["cuts"].as_array().is_some_and(|cuts| {
                cuts.iter()
                    .filter(|cut| cut["resume_position"] == json!(position))
                    .count()
                    == 1
            }),
        "continued reader and genesis did not produce the same unique historical cut",
    )?;
    let checkpoint_ref = record(root, "d-continued-checkpoint", &checkpoint)?;
    let cut_ref = record(root, "d-cut", &actual)?;
    record(
        root,
        "continued",
        &json!({
            "engine":Engine::D, "point":stopped.seal.point, "actual":at, "reopened_ref":reopened_ref,
            "checkpoint_ref":checkpoint_ref, "cut_ref":cut_ref, "action_count":count,
            "comparison":"exact_genesis_checkpoint_and_cut", "sources":ledger,
        }),
    )
}

fn ready_d<T>(result: Outcome<T>, label: &str) -> PortResult<T> {
    match result {
        Outcome::Ready(value) => Ok(value),
        Outcome::Wait(wait) => Err(problem(format!("{label} waited: {wait:?}"))),
        Outcome::Reject(error) => Err(problem(format!("{label} rejected: {error:?}"))),
    }
}

fn check_gfr_stage(point: &RecoveryPoint, state: &PublicReplayState) -> PortResult<()> {
    let control = point.control()?;
    let applications = resume_applications(state, control);
    match point.stage {
        Stage::BeforeCut => check(
            applications == 0 && !state.resumes.contains_key(&control),
            "pre-cut point already applied this RESUME",
        ),
        Stage::AfterApply => check(
            applications == 1 && state.pc.as_ref() == Some(&point.resume),
            "after-application point is not the one matching RESUME commit",
        ),
        Stage::AfterRecoveredBatch => {
            let batch = point
                .recovered_batch
                .as_ref()
                .ok_or_else(|| problem("missing first recovered batch"))?;
            let target = state.records.iter().find_map(|row| {
                row.effects.iter().find_map(|effect| match effect {
                    ReplayEffect::Reset {
                        resume_position,
                        target_height,
                        ..
                    } if *resume_position == control => Some(*target_height),
                    _ => None,
                })
            });
            check(
                applications == 1
                    && target.and_then(|h| h.checked_add(1)) == Some(batch.first_height)
                    && state
                        .entries
                        .iter()
                        .any(|row| row.block.state.metadata.height == batch.first_height),
                "batch point does not cover the first height after this RESUME",
            )
        }
    }
}

fn check_d_stage(point: &RecoveryPoint, state: &Derivation) -> PortResult<()> {
    if point.stage == Stage::BeforeCut {
        return check(
            matches!(state.derive_at_resume(point.control()?), Outcome::Wait(_)),
            "D before-cut checkpoint already derived past the matched cut",
        );
    }
    let cut = ready_d(state.derive_at_resume(point.control()?), "positioned D cut")?;
    if point.stage == Stage::AfterRecoveredBatch {
        let batch = point
            .recovered_batch
            .as_ref()
            .ok_or_else(|| problem("missing first recovered batch"))?;
        check(
            cut.target_height.checked_add(1) == Some(batch.first_height)
                && state.derived_prefix().iter().any(|row|
                    row.state.metadata.height == batch.first_height
                    && matches!(row.cause, DerivationCause::AcceptedBatch{position, ..} if position == batch.position)),
            "D did not execute the first recovered batch at the claimed named acceptance",
        )?;
    }
    Ok(())
}

fn resume_applications(state: &PublicReplayState, control: L1Position) -> usize {
    state.records.iter().flat_map(|row| &row.effects).filter(|effect|
        matches!(effect, ReplayEffect::Reset { resume_position, .. } if *resume_position == control)
    ).count()
}

/// A duplicate is checked only after the actual Hub redelivery and the
/// selected reader's normal processing. The caller captures a fresh
/// before snapshot from the reinstalled engine, at the same input frontier.
pub(crate) fn verify_gfr_redelivery(
    root: &Path,
    at: Delivery,
    stopped: &StoppedGfr,
    reopened_ref: &FileRef,
    ledger: &[ReleasedInput],
    duplicate: &ReleasedInput,
    before: &GlobalCheckpoint,
    after: &ReplayState,
) -> PortResult<FileRef> {
    validate_duplicate(
        root,
        at,
        &stopped.seal,
        &stopped.sealed_ref,
        reopened_ref,
        ledger,
        duplicate,
    )?;
    check(
        after.checkpoint() == *before,
        "redelivery changed the GFR checkpoint",
    )?;
    let count = resume_applications(after.public_state(), stopped.seal.point.control()?);
    check(
        count == 1,
        "redelivery did not leave exactly one applied RESUME",
    )?;
    record(
        root,
        "duplicate",
        &json!({
            "engine": Engine::Gfr, "point": stopped.seal.point, "stop_ref": stopped.sealed_ref,
            "actual": at, "duplicate": duplicate, "resume_applications": count,
            "comparison": "unchanged_checkpoint", "pc": position_json(after.public_state().pc.as_ref())?,
        }),
    )
}

pub(crate) fn verify_d_redelivery(
    root: &Path,
    at: Delivery,
    stopped: &StoppedD,
    reopened_ref: &FileRef,
    ledger: &[ReleasedInput],
    duplicate: &ReleasedInput,
    before: &Checkpoint,
    after: &Derivation,
) -> PortResult<FileRef> {
    validate_duplicate(
        root,
        at,
        &stopped.seal,
        &stopped.sealed_ref,
        reopened_ref,
        ledger,
        duplicate,
    )?;
    check(
        after.checkpoint() == *before,
        "redelivery changed the D checkpoint",
    )?;
    let cut = ready_d(
        after.derive_at_resume(stopped.seal.point.control()?),
        "D redelivery historical cut",
    )?;
    let cut_ref = record(root, "d-cut", &cut)?;
    record(
        root,
        "duplicate",
        &json!({
            "engine": Engine::D, "point": stopped.seal.point, "stop_ref": stopped.sealed_ref,
            "actual": at, "duplicate": duplicate, "cut_ref": cut_ref, "comparison": "unchanged_checkpoint",
            "head_height": after.head().anchor.block.height,
        }),
    )
}

fn require_reopened(
    root: &Path,
    at: Delivery,
    seal: &Seal,
    stop_ref: &FileRef,
    reopened_ref: &FileRef,
) -> PortResult<()> {
    let reopened: Value = read_json(root, reopened_ref)?;
    let previous: Delivery = serde_json::from_value(reopened["actual"].clone())?;
    check(
        reopened["stop_ref"] == json!(stop_ref)
            && reopened["engine"] == json!(seal.engine)
            && reopened["point"] == json!(seal.point)
            && reopened["genesis_ref"].is_object()
            && (at.delivered_tick_us, at.causal_wave)
                > (previous.delivered_tick_us, previous.causal_wave),
        "no matching earlier X05 reopened event",
    )
}

fn validate_duplicate(
    root: &Path,
    at: Delivery,
    seal: &Seal,
    stop_ref: &FileRef,
    reopened_ref: &FileRef,
    ledger: &[ReleasedInput],
    duplicate: &ReleasedInput,
) -> PortResult<()> {
    require_reopened(root, at, seal, stop_ref, reopened_ref)?;
    check(
        duplicate.reader == seal.point.reader
            && at.event_id == duplicate.delivery.event_id
            && at.producer_seq == duplicate.delivery.producer_seq
            && at.produced_tick_us == duplicate.delivery.produced_tick_us
            && at.delivered_tick_us >= duplicate.delivery.delivered_tick_us
            && ledger.contains(duplicate),
        "X05 duplicate is not the same committed named input after this restart",
    )?;
    validate_ledger(root, at, &seal.point, seal.engine, ledger)?;
    let control = seal.point.control()?;
    let recovered_batch = seal
        .point
        .recovered_batch
        .as_ref()
        .map(|batch| batch.position);
    let raw = reference_bytes(root, &duplicate.raw_ref)?;
    let bound = match (seal.engine, duplicate.kind) {
        (Engine::Gfr, InputKind::Cut) => {
            crate::m1_smoke::m4::project_cut(&raw)?.position == control
        }
        (_, InputKind::L1) => {
            let row: Value = serde_json::from_slice(&raw)?;
            named_l1(&row, seal.point.reader)?.1["events"]
                .as_array()
                .is_some_and(|events| {
                    events.iter().any(|event| {
                        let position = &event["position"];
                        let same = |p: L1Position| {
                            position["block"] == p.block
                                && position["tx"] == p.tx
                                && position["log"] == p.log
                        };
                        (event["event"] == "resume" && same(control))
                            || (event["event"] == "cursor_advanced"
                                && recovered_batch.is_some_and(same))
                    })
                })
        }
        (Engine::D, InputKind::Da) => {
            let row: Value = serde_json::from_slice(&raw)?;
            let position: L1Position = serde_json::from_value(row["request"]["position"].clone())?;
            Some(position) == recovered_batch
        }
        _ => false,
    };
    check(
        bound,
        "redelivery does not name the X05 cut, control or recovered batch",
    )
}

fn named_gfr(reader: ReaderId, inputs: &ReplayReads<'_>) -> bool {
    let expected = match reader {
        ReaderId::GfrA => super::upstream::Upstream::publisher_reader_id(),
        other => l1_reader_name(other).as_bytes(),
    };
    inputs.espresso.reader_id() == expected
}

fn check_gfr_frontier(reads: &ReplayReads<'_>, originals: &Originals) -> PortResult<()> {
    let mut q = 0;
    while let Some((_, row)) = originals.espresso.get(&q) {
        let actual = checked(reads.espresso.read(q))?;
        check(actual == row, "reopened GFR has different named PELG bytes")?;
        q += 1;
    }
    check(
        reads.espresso.tip().map(|(height, _)| height) == q.checked_sub(1),
        "reopened GFR sees a different named Espresso frontier",
    )?;
    let mut n = 0;
    while let Some(hash) = originals.l1.get(&n) {
        check(
            matches!(reads.l1.header(n), poc_types::domain::InputStatus::Ready(header) if &header.hash == hash),
            "reopened GFR has different named finalized L1 bytes",
        )?;
        n += 1;
    }
    check(
        reads.l1.finalized_tip().map(|tip| tip.height) == n.checked_sub(1),
        "reopened GFR sees a different named L1 frontier",
    )?;
    for (position, digest) in &originals.cuts {
        check(
            matches!(reads.l1.resume_cut(*position), poc_types::domain::InputStatus::Ready(basis) if &basis.digest == digest),
            "reopened GFR has different named cut bytes",
        )?;
    }
    Ok(())
}

#[derive(Default)]
struct Originals {
    espresso: BTreeMap<u64, (Vec<u8>, sim_espresso::FinalizedBlock)>,
    l1: BTreeMap<u64, Hash32>,
    l1_refs: BTreeMap<u64, FileRef>,
    da: BTreeSet<(L1Position, Hash32)>,
    cuts: BTreeMap<L1Position, Hash32>,
}

fn validate_ledger(
    root: &Path,
    at: Delivery,
    point: &RecoveryPoint,
    engine: Engine,
    inputs: &[ReleasedInput],
) -> PortResult<Originals> {
    check(
        at.produced_tick_us <= at.delivered_tick_us && !point.id.is_empty(),
        "invalid X05 stop event",
    )?;
    point.control()?;
    check(
        (point.stage == Stage::AfterRecoveredBatch) == point.recovered_batch.is_some(),
        "recovered-batch identity disagrees with the X05 stage",
    )?;
    reference_bytes(root, &point.trigger_ref)?;
    let batch_receipt: Option<Value> = point
        .recovered_batch
        .as_ref()
        .map(|batch| -> PortResult<Value> {
            check(
                batch.position.block > point.control()?.block,
                "recovered batch precedes RESUME",
            )?;
            let receipt: Value = read_json(root, &batch.receipt_ref)?;
            check(
                receipt["status"] == "0x1"
                    && receipt["blockNumber"] == format!("{:#x}", batch.position.block)
                    && receipt["transactionIndex"] == format!("{:#x}", batch.position.tx),
                "recovered batch has a different original L1 receipt",
            )?;
            Ok(receipt)
        })
        .transpose()?;
    let mut recovered = false;
    let mut named_control = false;
    let mut originals = Originals::default();
    let mut seen = BTreeSet::new();
    for row in inputs {
        check(
            row.reader == point.reader
                && row.delivery.produced_tick_us <= row.delivery.delivered_tick_us
                && row.delivery.delivered_tick_us <= at.delivered_tick_us
                && (row.delivery.delivered_tick_us != at.delivered_tick_us
                    || row.delivery.causal_wave <= at.causal_wave)
                && seen.insert(row.delivery.event_id),
            "checkpoint source is from another reader, the future, or a duplicate logical delivery",
        )?;
        let raw = reference_bytes(root, &row.raw_ref)?;
        match (engine, row.kind) {
            (Engine::Gfr, InputKind::Espresso) => {
                let (source, block) = checked(sim_espresso::decode_finalized(&raw))?;
                check(
                    block.finalized_at_us.0 <= row.delivery.produced_tick_us,
                    "PEL GFR input was produced before finalization",
                )?;
                let q = block.proposal.q;
                if let Some(existing) = originals
                    .espresso
                    .insert(q, (source.clone(), block.clone()))
                {
                    check(existing == (source, block), "conflicting named PELG row")?;
                }
            }
            (_, InputKind::L1) => {
                let value: Value = serde_json::from_slice(&raw)?;
                let (height, block) = named_l1(&value, row.reader)?;
                if let Some(previous) = originals.l1_refs.insert(height, row.raw_ref.clone()) {
                    check(
                        previous == row.raw_ref,
                        "conflicting named L1 source evidence",
                    )?;
                }
                let hash = parse_hash(&block["hash"])?;
                check(
                    block["number"] == height,
                    "wrong height in original L1 driver archive",
                )?;
                if let Some(existing) = originals.l1.insert(height, hash) {
                    check(existing == hash, "conflicting named L1 header")?;
                }
                let control = point.control()?;
                if height == control.block {
                    named_control = block["events"].as_array().is_some_and(|events| {
                        events.iter().any(|event| {
                            event["event"] == "resume"
                                && event["position"]["block"] == control.block
                                && event["position"]["tx"] == control.tx
                                && event["position"]["log"] == control.log
                                && event["act"].as_u64().and_then(|s| s.checked_mul(1_000_000))
                                    == Some(point.resume.key_us)
                        })
                    });
                }
                if let Some((batch, receipt)) =
                    point.recovered_batch.as_ref().zip(batch_receipt.as_ref())
                    && batch.position.block == height
                {
                    let index = usize::try_from(batch.position.tx)?;
                    recovered = &block["receipts"][index] == receipt
                        && block["events"].as_array().is_some_and(|events| {
                            events.iter().any(|event| {
                                event["event"] == "cursor_advanced"
                                    && event["position"]["block"] == height
                                    && event["position"]["tx"] == batch.position.tx
                                    && event["position"]["log"] == batch.position.log
                                    && event["position"]["tx_hash"] == receipt["transactionHash"]
                                    && event["batch"]["first_height"] == batch.first_height
                            })
                        });
                }
            }
            (Engine::D, InputKind::Da) => {
                let value: Value = serde_json::from_slice(&raw)?;
                let request = &value["request"];
                check(
                    request["reader"] == json!(row.reader)
                        && value["delivery"] == json!(row.delivery),
                    "wrong reader/event in original DA delivery archive",
                )?;
                let position: L1Position = serde_json::from_value(request["position"].clone())?;
                let commitment: Hash32 = serde_json::from_value(request["commitment"].clone())?;
                let l1_ref: FileRef = serde_json::from_value(request["source_ref"].clone())?;
                check(
                    row.raw_ref.path
                        == format!("rs03/live-da-delivery/{}.json", row.raw_ref.sha256)
                        && originals.l1_refs.get(&position.block) == Some(&l1_ref),
                    "DA does not refer to the reader's actual named L1 acceptance",
                )?;
                let l1: Value = read_json(root, &l1_ref)?;
                let (_, l1) = named_l1(&l1, row.reader)?;
                check(
                    l1["events"].as_array().is_some_and(|events| {
                        events.iter().any(|event| {
                            event["event"] == "cursor_advanced"
                                && event["position"]["block"] == position.block
                                && event["position"]["tx"] == position.tx
                                && event["position"]["log"] == position.log
                                && parse_hash(&event["batch"]["commitment"])
                                    .is_ok_and(|hash| hash == commitment)
                        })
                    }),
                    "DA commitment absent at the named Inbox acceptance",
                )?;
                let body_ref: FileRef = serde_json::from_value(value["raw_body_ref"].clone())?;
                let body = reference_bytes(root, &body_ref)?;
                checked(batch_services::frame::verify_payload(commitment, &body))?;
                originals.da.insert((position, commitment));
            }
            (Engine::Gfr, InputKind::Cut) => {
                // The delivered cut can be an authorized DB→GfrB transfer.
                // The named GFR delivery preserves the original derivation payload.
                let basis = crate::m1_smoke::m4::project_cut(&raw)?;
                if let Some(existing) = originals.cuts.insert(basis.position, basis.digest) {
                    check(existing == basis.digest, "conflicting named cut material")?;
                }
            }
            _ => return Err(problem("checkpoint ledger includes another role's inputs")),
        }
    }
    check(
        engine != Engine::D || point.stage != Stage::BeforeCut || named_control,
        "D pre-cut checkpoint has no actual named RESUME receipt",
    )?;
    check(
        point.recovered_batch.is_none() || recovered,
        "first recovered batch acceptance is missing from this named reader's original L1 frontier",
    )?;
    Ok(originals)
}

fn named_l1(value: &Value, reader: ReaderId) -> PortResult<(u64, &Value)> {
    let name = l1_reader_name(reader);
    let (height, block) = if value["gateway_reader"] == name {
        (value["height"].as_u64(), &value["verified_block"])
    } else if value["reader"] == name {
        let ids = &value["commands"];
        check(
            ids[0]
                .as_u64()
                .zip(ids[1].as_u64())
                .is_some_and(|(deliver, read)| deliver < read),
            "GFR L1 delivery has no named driver command pair",
        )?;
        (value["block"]["number"].as_u64(), &value["block"])
    } else {
        return Err(problem("wrong reader in original L1 driver archive"));
    };
    let height = height.ok_or_else(|| problem("missing named L1 height"))?;
    Ok((height, block))
}

fn parse_hash(raw: &Value) -> PortResult<Hash32> {
    let text = raw
        .as_str()
        .ok_or_else(|| problem("missing canonical driver hash"))?;
    let bytes = batch_services::crypto::decode_fixed::<32>(text, "reader recovery L1 hash")?;
    Ok(Hash32::new(bytes))
}

fn validate_reopen(
    root: &Path,
    at: Delivery,
    stopped: &Seal,
    stop_ref: &FileRef,
) -> PortResult<()> {
    check(
        at.produced_tick_us <= at.delivered_tick_us
            && at.event_id != stopped.stop.event_id
            && (at.delivered_tick_us, at.causal_wave)
                > (stopped.stop.delivered_tick_us, stopped.stop.causal_wave),
        "reopen must follow the actual stopped reader event",
    )?;
    check(
        read_json::<Seal>(root, stop_ref)? == *stopped,
        "changed on-disk recovery seal",
    )?;
    validate_ledger(
        root,
        stopped.checkpoint_at,
        &stopped.point,
        stopped.engine,
        &stopped.sources,
    )?;
    Ok(())
}

fn position_json(pos: Option<&ReplayPosition>) -> PortResult<Option<String>> {
    pos.map(|pc| checked(gfr::encode_position(pc)).map(|raw| poc_types::hex(&raw)))
        .transpose()
}

fn cid(state: &PublicReplayState) -> Option<super::api::Cid> {
    match &state.tail {
        Tail::Next(descriptor) => Some(descriptor.cid),
        _ => None,
    }
}

fn gfr_claim(cp: &GlobalCheckpoint) -> PortResult<Value> {
    let state = &cp.state;
    let entries = state.entries.iter().map(|row| Ok(json!({
        "position": position_json(Some(&row.position))?, "native_block": row.block.native_block,
        "native_hash": row.block.native_hash, "state": row.block.state,
        "virtual_block": row.block.virtual_block, "physical_digest":row.block.physical_digest,
    }))).collect::<PortResult<Vec<_>>>()?;
    let cuts = state
        .resumes
        .iter()
        .map(|(position, basis)| {
            json!({
                "position":position, "digest":basis.digest, "target":basis.target,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "config_ref":state.config.reference()?, "genesis":state.genesis,
        "checkpoint_sha256":poc_types::hex(&Sha256::digest(format!("{cp:?}").as_bytes())),
        "pc":position_json(state.pc.as_ref())?, "branch":state.branch, "cid":cid(state),
        "l1_floor":state.l1_floor, "entries":entries, "historical_cuts":cuts,
        "supporting_pegl_q":cp.cuts.espresso.iter().map(|row| row.proposal.q).collect::<Vec<_>>(),
        "supporting_headers":cp.cuts.l1_headers,
    }))
}

fn gfr_status(status: &ReplayStatus) -> Value {
    match status {
        ReplayStatus::Wait {
            next_position,
            missing,
        } => json!({
            "next_position": next_position, "missing":format!("{missing:?}"),
        }),
        other => json!({"status":format!("{other:?}")}),
    }
}

fn d_wait(wait: &poc_derivation::Wait) -> Value {
    json!({"position":wait.position, "reason":format!("{:?}", wait.reason)})
}

fn record(root: &Path, area: &str, value: &impl Serialize) -> PortResult<FileRef> {
    let bytes = serde_json::to_vec(value)?;
    let sha256 = poc_types::hex(&Sha256::digest(&bytes));
    let path = format!("reader-recovery/{area}/{sha256}.json");
    let file = root.join(&path);
    let dir = file.parent().expect("reader recovery evidence directory");
    fs::create_dir_all(dir)?;
    match fs::read(&file) {
        Ok(old) => check(old == bytes, "reader recovery evidence digest conflict")?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => durable_file(&file, &bytes)?,
        Err(error) => return Err(error.into()),
    };
    File::open(root.join("reader-recovery"))?.sync_all()?;
    File::open(root)?.sync_all()?;
    Ok(FileRef { path, sha256 })
}

fn read_json<T: serde::de::DeserializeOwned>(root: &Path, reference: &FileRef) -> PortResult<T> {
    Ok(serde_json::from_slice(&reference_bytes(root, reference)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m1_smoke::{
        l1,
        profile::{NativeFinality, PublicInputs},
    };
    use poc_core::metadata::RegionalMetadata;
    use poc_types::domain::{DepFixture, L1Fixture, PublicConfig, RegistryRecord};
    use sim_espresso::{LogCapacity, ReaderState, TickUs};
    use std::path::PathBuf;

    fn coordinate(id: u64, tick: u64) -> Delivery {
        Delivery {
            event_id: id,
            producer_seq: id,
            produced_tick_us: tick,
            delivered_tick_us: tick,
            causal_wave: 0,
        }
    }

    fn file(root: &Path, source: &str, bytes: &[u8]) -> FileRef {
        let path = format!("originals/{source}");
        fs::write(root.join(&path), bytes).unwrap();
        FileRef {
            path,
            sha256: poc_types::hex(&Sha256::digest(bytes)),
        }
    }

    fn get_fixture(raw: &Path) -> PublicInputs {
        let read = |name| fs::read(raw.join(name)).unwrap();
        PublicInputs {
            config: PublicConfig::decode(&read("config.bin")).unwrap(),
            genesis: ExecutionAnchor::decode(&read("genesis.bin")).unwrap(),
            registry: RegistryRecord::decode(&read("registry.bin")).unwrap(),
            dep: DepFixture::decode(&read("dep.bin")).unwrap(),
            l1: L1Fixture::decode(&read("l1.bin")).unwrap(),
        }
    }

    #[test]
    #[ignore = "requires RS02_X05_ARCHIVE with the sealed native N4 probe runtime"]
    fn rs02_x05_real_originals_reopen_gfr_after_apply() -> PortResult<()> {
        let archive = PathBuf::from(
            std::env::var_os("RS02_X05_ARCHIVE")
                .ok_or_else(|| problem("missing RS02_X05_ARCHIVE"))?,
        );
        let root = PathBuf::from(
            std::env::var_os("RS02_X05_EVIDENCE")
                .ok_or_else(|| problem("missing RS02_X05_EVIDENCE"))?,
        );
        fs::create_dir(&root)?;
        fs::create_dir(root.join("originals"))?;
        let fixture = get_fixture(&archive);
        let setup = fixture.setup()?;
        let native = NativeFinality(fixture.plans()?);
        let mut primary_l1 = l1::Reader::resumable();
        let mut fresh_l1 = l1::Reader::resumable();
        let mut primary_stream = checked(ReaderState::with_capacity(
            crate::m1_smoke::profile::SOURCE.to_vec(),
            super::super::upstream::Upstream::publisher_reader_id().to_vec(),
            LogCapacity::STANDARD,
        ))?;
        let mut fresh_stream = checked(ReaderState::with_capacity(
            crate::m1_smoke::profile::SOURCE.to_vec(),
            super::super::upstream::Upstream::publisher_reader_id().to_vec(),
            LogCapacity::STANDARD,
        ))?;
        let observed_tick = 28_001_000;
        let mut control = None;
        let mut ledger = Vec::new();
        let role = ReaderId::GfrA; // the archived M4/N4 probe named its authority reader "A"
        for line in fs::read_to_string(archive.join("l1/hub-l1.jsonl"))?.lines() {
            let observation: Value = serde_json::from_str(line)?;
            let command = &observation["command"];
            if command["reader"] != "A"
                || !matches!(command["op"].as_str(), Some("deliver" | "genesis"))
                || command["tick_us"]
                    .as_u64()
                    .is_none_or(|tick| tick > observed_tick)
            {
                continue;
            }
            let tick = command["tick_us"].as_u64().unwrap();
            let block = &observation["result"];
            let header = primary_l1.receive(block, &fixture)?;
            fresh_l1.receive(block, &fixture)?;
            let source = file(
                &root,
                &format!("l1-{}.json", header.height),
                &serde_json::to_vec(&json!({
                    "gateway_reader": l1_reader_name(role), "height":header.height, "verified_block":block,
                    "original_command": command,
                }))?,
            );
            ledger.push(ReleasedInput {
                reader: role,
                kind: InputKind::L1,
                delivery: coordinate(ledger.len() as u64 + 1, tick),
                raw_ref: source,
            });
            for row in block["events"].as_array().unwrap() {
                if row["event"] == "resume" {
                    control = Some(ReplayPosition {
                        key_us: row["act"].as_u64().unwrap() * 1_000_000,
                        kind: ReplayKind::Resume,
                        index: ReplayIndex::L1(L1Position {
                            block: row["position"]["block"].as_u64().unwrap(),
                            tx: row["position"]["tx"].as_u64().unwrap(),
                            log: row["position"]["log"].as_u64().unwrap(),
                        }),
                    });
                }
            }
            if let Some(cuts) = block["derivation"]["cuts"].as_array() {
                for cut in cuts {
                    let bytes: Vec<u8> = serde_json::from_value(cut["bytes"].clone())?;
                    let source = file(&root, &format!("cut-{}.json", ledger.len()), &bytes);
                    ledger.push(ReleasedInput {
                        reader: role,
                        kind: InputKind::Cut,
                        delivery: coordinate(ledger.len() as u64 + 1, tick),
                        raw_ref: source,
                    });
                }
            }
        }

        let mut espresso = BTreeMap::new();
        for path in fs::read_dir(archive.join("espresso"))? {
            let raw = fs::read(path?.path())?;
            let (source, block) = checked(sim_espresso::decode_finalized(&raw))?;
            if block.finalized_at_us.0 <= observed_tick {
                espresso.insert(block.proposal.q, (source, block, raw));
            }
        }
        for (q, (source, block, raw)) in espresso {
            let tick = block.finalized_at_us;
            checked(primary_stream.receive_block(&source, block.clone(), tick))?;
            checked(fresh_stream.receive_block(&source, block, tick))?;
            let reference = file(&root, &format!("q{q}.pelg"), &raw);
            ledger.push(ReleasedInput {
                reader: role,
                kind: InputKind::Espresso,
                delivery: coordinate(ledger.len() as u64 + 1, tick.0),
                raw_ref: reference,
            });
        }

        let trigger = fs::read_to_string(archive.join("trace.jsonl"))?
            .lines()
            .find_map(|line| {
                let row: Value = serde_json::from_str(line).ok()?;
                (row["kind"] == "ResumeActivated" && row["tick_us"] == observed_tick).then_some(row)
            })
            .ok_or_else(|| problem("archived activation missing"))?;
        let trigger_ref = file(
            &root,
            "archived-activation.json",
            &serde_json::to_vec(&trigger)?,
        );
        let genesis = InitInput::Genesis {
            config: fixture.config.clone(),
            genesis: fixture.genesis.clone(),
            parameters: gfr::GfrParameters {
                announcement_us: 10_000_000,
                grace_us: 3_000_000,
                expiry_us: 30_000_000,
            },
            expected_verification: gfr::VerificationProfile::Native {
                protocol_version: 1,
                verifier_version: 1,
                source_revision: "commonware-2026.10.0".to_owned(),
            },
        };
        let params = |metadata| ReplayServices {
            config: &fixture.config,
            plan: &native.0,
            metadata,
            dep: setup.dep(),
            finality: Some(gfr::VerifierBinding {
                verifier: &native,
                basis: &native,
                profile: gfr::VerificationProfile::Native {
                    protocol_version: 1,
                    verifier_version: 1,
                    source_revision: "commonware-2026.10.0".to_owned(),
                },
            }),
        };
        let primary_reads = ReplayReads {
            espresso: &primary_stream,
            l1: &primary_l1,
        };
        let fresh_reads = ReplayReads {
            espresso: &fresh_stream,
            l1: &fresh_l1,
        };
        let primary_metadata = RegionalMetadata::new(&fixture.config, &primary_l1)?;
        let fresh_metadata = RegionalMetadata::new(&fixture.config, &fresh_l1)?;
        let primary_services = params(&primary_metadata);
        let fresh_services = params(&fresh_metadata);
        let primary = || GfrInputs {
            reads: &primary_reads,
            services: &primary_services,
        };
        let fresh = || GfrInputs {
            reads: &fresh_reads,
            services: &fresh_services,
        };
        let start = ready_gfr(
            gfr::init(&genesis, &primary_reads, &primary_services)?,
            "originals genesis",
        )?;
        let resume = control.ok_or_else(|| problem("archived control missing"))?;
        let applied = gfr::advance_global(&start, &primary_reads, &primary_services, Some(&resume));
        check(
            applied.status == ReplayStatus::Ready,
            format!("archived application: {:?}", applied.status),
        )?;
        assert_eq!(applied.state.public_state().branch, 1);
        let point = RecoveryPoint {
            id: "x05-archive-n4-after-apply".into(),
            stage: Stage::AfterApply,
            reader: role,
            resume,
            recovered_batch: None,
            trigger_ref,
        };
        let mut live = Some(applied.state);
        let stopped = stop_gfr(
            &root,
            coordinate(10_000, observed_tick),
            point,
            &mut live,
            &ledger,
        )?;
        assert!(live.is_none());
        let stop_ref = stopped.stop_ref().clone();
        drop(stopped);
        let restart = coordinate(10_001, observed_tick + 1);
        let Reopened::Ready {
            instance: reconstructed,
            ..
        } = materialize_stopped_gfr(&root, restart, &stop_ref, &genesis, fresh())?
        else {
            return Err(problem("archived disk checkpoint did not materialize"));
        };
        let Reopened::Ready {
            instance: reopened,
            evidence,
        } = reopen_gfr(&root, restart, &reconstructed, primary(), fresh())?
        else {
            return Err(problem("archived GFR did not reopen"));
        };
        assert_eq!(reopened.public_state().branch, 1);
        println!("archive component checkpoint {}", evidence.path);
        Ok(())
    }
}
