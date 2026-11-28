//! Sealing of actual G1 input bindings and controlled output, including partial runs.

use super::{
    config::{RunInput, reference_bytes, sha},
    g1::{BlockDigest, ObservedD},
    types::{DeliveredEvent, DeliveryEvent, DeliveryStage, EventPoint, FileRef, TraceOutcome},
};
use crate::m1_smoke::{M1Result, check, problem, worker::durable_file};
use poc_types::domain::{CanonicalObject, ExecutionAnchor};
use poc_viewer_gfr::{ChainView, encode_position};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Invocation {
    candidate: String,
    dirty: bool,
    attempt_id: String,
    command: Vec<String>,
    wall_pause: Option<Value>,
    inputs: BTreeMap<String, FileRef>,
}

pub(crate) struct Evidence {
    root: PathBuf,
    output: PathBuf,
    invocation: Invocation,
    trace: File,
    manifest: Value,
    run_id: String,
    first: Option<EventPoint>,
    last: Option<EventPoint>,
    source_seq: BTreeMap<String, u64>,
    sequence: u64,
    frozen_prefix: Option<FrozenPrefix>,
}

#[derive(Serialize)]
struct FrozenPrefix {
    through: EventPoint,
    gpos: String,
    height: u64,
    rows: FileRef,
}

impl Evidence {
    pub fn delivered_l1_refs(&self, commands: [u64; 2]) -> M1Result<Vec<Value>> {
        commands.into_iter().map(|id| {
            let directory = self.output.join("l1");
            Ok(json!({"id":id,"command":from_path(&self.root,&directory.join(format!("{id:08}-command.json")))?,
                "rpc":from_path(&self.root,&directory.join(format!("{id:08}-rpc.json")))?}))
        }).collect()
    }

    pub fn ordering_ref(&self, q: u64) -> M1Result<FileRef> {
        from_path(
            &self.root,
            &self.output.join("espresso").join(format!("{q:04}.bin")),
        )
    }

    pub fn new(output: &Path, input: &RunInput) -> M1Result<Self> {
        let root = output
            .parent()
            .ok_or_else(|| problem("Force output has no attempt directory"))?
            .to_owned();
        let invocation: Invocation =
            serde_json::from_slice(&fs::read(root.join("inputs/runtime-invocation.json"))?)?;
        let get = |name: &str| {
            invocation
                .inputs
                .get(name)
                .ok_or_else(|| problem(format!("missing archived Force {name}")))
        };
        for required in [
            "profile",
            "scenario",
            "fs01_contract",
            "fs04_expectations",
            "input_schema",
            "evidence_schema",
            "lockfile",
        ] {
            get(required)?;
        }
        check(
            get("profile")?.sha256 == poc_types::hex(&input.profile_hash),
            "Force invocation profile binding changed",
        )?;
        fs::create_dir(output.join("trace-raw"))?;
        let trace = File::options()
            .create_new(true)
            .write(true)
            .open(output.join("controlled-trace.jsonl"))?;
        let binaries = bundle_index(
            &root,
            output,
            "binary-index.json",
            invocation
                .inputs
                .iter()
                .filter(|(key, _)| *key == "binary" || key.starts_with("binary_"))
                .map(|(_, item)| item.clone())
                .collect(),
        )?;
        let toolchain = bundle_index(
            &root,
            output,
            "toolchain-index.json",
            invocation
                .inputs
                .iter()
                .filter(|(key, _)| *key == "toolchain" || *key == "runtime_toolchain")
                .map(|(_, item)| item.clone())
                .collect(),
        )?;
        let manifest = json!({"candidate":invocation.candidate,"dirty":invocation.dirty,
        "backend_kind":input.scenario.profile.backend_kind,"run_id":input.scenario.run_id,"attempt_id":invocation.attempt_id,
        "config_hash":poc_types::hex(&input.profile_hash), "seeds":input.scenario.seeds,"command":invocation.command,
        "wall_pause":invocation.wall_pause, "limits":input.scenario.profile.limits,
        "inputs":{
            "profile":get("profile")?,"scenario":get("scenario")?,"contract":get("fs01_contract")?,
            "independent_expectations":get("fs04_expectations")?,"input_schema":get("input_schema")?,
            "evidence_schema":get("evidence_schema")?,"binaries":binaries,"toolchain":toolchain,"lockfile":get("lockfile")?,
        }});
        Ok(Self {
            root,
            output: output.to_owned(),
            invocation,
            trace,
            manifest,
            run_id: input.scenario.run_id.clone(),
            first: None,
            last: None,
            source_seq: BTreeMap::new(),
            sequence: 0,
            frozen_prefix: None,
        })
    }

    pub fn freeze_prefix(
        &mut self,
        tick_us: u64,
        chain: ChainView<'_>,
        boundary: &Value,
    ) -> M1Result<()> {
        check(
            self.frozen_prefix.is_none(),
            "Force prefix evidence already sealed",
        )?;
        let pc = chain
            .pc
            .ok_or_else(|| problem("Force freeze requires a committed replay position"))?;
        let gpos = poc_types::hex(&encode_position(pc)?);
        let mut height = chain.genesis.anchor.block.height;
        let genesis = self.output.join("genesis.bin");
        check(
            fs::read(&genesis)? == chain.genesis.encode_checked()?,
            "Force freeze genesis binding changed",
        )?;
        let mut refs = vec![from_path(&self.root, &genesis)?];
        for row in chain.entries {
            height = height
                .checked_add(1)
                .ok_or_else(|| problem("Force frozen height overflow"))?;
            check(
                row.block.virtual_block.metadata.height == height,
                "Force frozen G is not continuous",
            )?;
            let raw = self
                .output
                .join("g-accepted")
                .join(format!("{height:06}.json"));
            let material: Value = serde_json::from_slice(&fs::read(&raw)?)?;
            check(
                material["height"] == height
                    && material["position"] == json!(row.position)
                    && material["native_hash"] == json!(row.block.native_hash)
                    && material["native_block"]["post_state_root"]
                        == json!(row.block.native_block.post_state_root),
                "Force frozen row does not bind authoritative G",
            )?;
            refs.push(from_path(&self.root, &raw)?);
        }
        let rows = bundle_index(&self.root, &self.output, "frozen-rows.json", refs)?;
        self.record(
            tick_us,
            "gfr",
            "hub",
            "FrozenPrefix",
            &json!({"gpos":gpos,"height":height,"rows":rows,"boundary":boundary}),
            TraceOutcome::Committed,
        )?;
        let through = self
            .last
            .clone()
            .ok_or_else(|| problem("missing actual Freeze EventPoint"))?;
        self.frozen_prefix = Some(FrozenPrefix {
            through,
            gpos,
            height,
            rows,
        });
        Ok(())
    }

    pub fn derived_row(
        &self,
        event: &DeliveryEvent,
    ) -> M1Result<Option<(u64, ExecutionAnchor, ObservedD)>> {
        #[derive(Deserialize)]
        struct Raw {
            height: u64,
            parent: ExecutionAnchor,
            #[serde(flatten)]
            block: BlockDigest,
        }
        let bytes = match reference_bytes(&self.root, &event.raw_ref) {
            Ok(bytes) => bytes,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let row: Raw = serde_json::from_slice(&bytes)?;
        check(
            event.first == row.height && event.last == row.height,
            "Force D evidence height disagrees with event",
        )?;
        let observed = ObservedD {
            block: row.block,
            parent: Some(BlockDigest::anchor(&row.parent)?),
            tick_us: event.tick_us,
            raw_ref: event.raw_ref.clone(),
        };
        Ok(Some((row.height, row.parent, observed)))
    }

    pub fn record(
        &mut self,
        tick_us: u64,
        source: &str,
        recipient: &str,
        kind: &str,
        value: &Value,
        outcome: TraceOutcome,
    ) -> M1Result<DeliveredEvent> {
        self.record_at(tick_us, tick_us, source, recipient, kind, value, outcome)
    }

    pub fn record_at(
        &mut self,
        produced_us: u64,
        tick_us: u64,
        source: &str,
        recipient: &str,
        kind: &str,
        value: &Value,
        outcome: TraceOutcome,
    ) -> M1Result<DeliveredEvent> {
        check(
            produced_us <= tick_us,
            "event delivered before it was produced",
        )?;
        self.sequence += 1;
        let seq = self.sequence;
        let source_seq = self.source_seq.entry(source.into()).or_default();
        *source_seq += 1;
        let data = serde_json::to_vec(value)?;
        let archive = self.output.join("trace-raw").join(format!("{seq:08}.json"));
        durable_file(&archive, &data)?;
        let row = DeliveredEvent {
            seq,
            run_id: self.run_id.clone(),
            event_id: seq,
            source: source.into(),
            source_seq: *source_seq,
            produced_us,
            delivered_us: tick_us,
            recipient: recipient.into(),
            kind: kind.into(),
            raw_ref: from_path(&self.root, &archive)?,
            outcome,
        };
        let mut line = serde_json::to_vec(&row)?;
        line.push(b'\n');
        self.trace.write_all(&line)?;
        self.trace.sync_data()?;
        let point = EventPoint {
            seq,
            tick_us,
            event_sha256: poc_types::hex(&sha(&line)),
        };
        if self.first.is_none() {
            self.first = Some(point.clone());
        }
        self.last = Some(point);
        Ok(row)
    }

    pub fn paused_grant_us(&self) -> M1Result<Option<u64>> {
        let Some(value) = self.invocation.wall_pause.as_ref() else {
            return Ok(None);
        };
        check(
            value["grant_boundary"] == "before-first-controlled-grant"
                && value["duration_us"] == 650_000,
            "unsupported Force named Grant pause",
        )?;
        Ok(Some(650_000))
    }

    pub fn seal(mut self, stopped: &str) -> M1Result<()> {
        self.trace.sync_all()?;
        self.manifest["start"] = serde_json::to_value(self.first)?;
        self.manifest["last"] = serde_json::to_value(self.last)?;
        self.manifest["stop_reason"] = json!(stopped);
        let mut journals = Vec::new();
        for pid in 0..15 {
            for file in files(&self.root, &self.output.join(format!("worker-{pid}")))? {
                let name = file.path.rsplit('/').next().unwrap_or("");
                if name.starts_with("root-step")
                    || name.starts_with("witness")
                    || name.starts_with("install")
                    || name.starts_with("descriptor")
                    || name == "idle-retire.bin"
                {
                    journals.push(file);
                }
            }
        }
        journals.push(from_path(&self.root, &self.output.join("registry.bin"))?);
        journals.push(from_path(&self.root, &self.output.join("profile.json"))?);
        for pid in 0..15 {
            journals.extend(files(
                &self.root,
                &self.output.join(format!("probe-identities/pid-{pid}")),
            )?);
        }
        let index = |name: &str, rows| bundle_index(&self.root, &self.output, name, rows);
        let access = |name: &str| from_path(&self.root, &self.output.join(name));
        let public = files(&self.root, &self.output.join("espresso"))?;
        let mut decisions = files(&self.root, &self.output.join("governance"))?;
        decisions.retain(|file| {
            file.path.ends_with("-decision.json")
                || file.path.ends_with("-ack.json")
                || file.path.ends_with("-release-state.json")
                || file.path.ends_with("/state-current.json")
                || file
                    .path
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.starts_with("observation-"))
        });
        let mut l1 = files(&self.root, &self.output.join("l1"))?;
        l1.retain(|file| file.path.ends_with("-rpc.json") || file.path.ends_with("-command.json"));
        let delivery_directory = self.root.join("delivery");
        let mut da = Vec::new();
        let mut d_rows = Vec::new();
        for file in files(&self.root, &delivery_directory.join("events"))? {
            let data: DeliveryEvent =
                serde_json::from_slice(&fs::read(self.root.join(&file.path))?)?;
            match data.stage {
                DeliveryStage::DaRead => da.push(data.raw_ref),
                DeliveryStage::DExecuted => d_rows.push(data.raw_ref),
                _ => {}
            }
        }
        let g_rows = index(
            "g-row-index.json",
            files(&self.root, &self.output.join("g-accepted"))?,
        )?;
        let (da, inbox, d_rows) = if delivery_directory.is_dir() {
            (
                Some(index("da-read-index.json", da)?),
                Some(index(
                    "inbox-index.json",
                    files(&self.root, &self.output.join("inbox-accepted"))?,
                )?),
                Some(index("d-row-index.json", d_rows)?),
            )
        } else {
            (None, None, None)
        };
        let streams = json!({
            "trace":access("controlled-trace.jsonl")?, "frames":access("frames.bin")?,
            "fault_receipts":index("fault-index.json",files(&self.root,&self.output.join("fault-receipts"))?)?,
            "identity_journals":index("identity-index.json",journals)?,
            "probe_rounds":index("probe-index.json",files(&self.root,&self.output.join("probe-rounds"))?)?,
            "public_bytes":index("public-index.json",public)?,
            "l1_transactions_receipts":index("l1-index.json",l1)?,
            "signer_decisions":index("governance-index.json",decisions)?,"da_frames":da,"g_rows":g_rows,"inbox_rows":inbox,"d_rows":d_rows,
        });
        let bundle = json!({"version":"fs01-i-v1","provenance":"recorded","manifest":self.manifest,
            "streams":streams,"snapshot":null,"frozen_prefix":self.frozen_prefix,"check_report":null});
        durable_file(
            &self.root.join("evidence-bundle.json"),
            &serde_json::to_vec_pretty(&bundle)?,
        )?;
        Ok(())
    }
}

fn files(root: &Path, directory: &Path) -> M1Result<Vec<FileRef>> {
    let mut result = Vec::new();
    if directory.is_dir() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                result.push(from_path(root, &entry.path())?);
            }
        }
    }
    result.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

fn bundle_index(
    root: &Path,
    output: &Path,
    name: &str,
    references: Vec<FileRef>,
) -> M1Result<FileRef> {
    let path = output.join(name);
    durable_file(&path, &serde_json::to_vec(&references)?)?;
    from_path(root, &path)
}

pub(crate) fn from_path(root: &Path, path: &Path) -> M1Result<FileRef> {
    let name = path
        .strip_prefix(root)?
        .to_str()
        .ok_or_else(|| problem("non-UTF8 Force evidence path"))?;
    Ok(FileRef {
        path: name.into(),
        sha256: poc_types::hex(&sha(&fs::read(path)?)),
    })
}
