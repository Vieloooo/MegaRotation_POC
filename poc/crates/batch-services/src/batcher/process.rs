//! Private pipe transport for the run's supervised Batcher. The parent owns the L1 reader.

use super::*;
use crate::{
    accepted_view::{batcher_block_packet, batcher_cursor_packet},
    source::{FixtureSnapshot, SourceQuery},
};
use poc_types::domain::ExecutionAnchor;
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    config: ServiceConfig,
    submitter_key: [u8; 32],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    seq: u64,
    op: String,
    material: Value,
}

pub struct Client {
    program: PathBuf,
    journal: PathBuf,
    reader: String,
    setup: Setup,
    running: Option<Pipes>,
    jobs: BTreeMap<Hash32, BatchJob>,
}

struct Pipes {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for Pipes {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

impl Client {
    pub fn new(
        program: PathBuf,
        journal: &Path,
        reader: &str,
        config: ServiceConfig,
        submitter_key: [u8; 32],
    ) -> Result<Self, ReadError> {
        if SigningKey::new(submitter_key)?.address() != config.submitter {
            return Err(reject("Batcher worker signing identity differs"));
        }
        fs::create_dir_all(journal).map_err(io_error)?;
        let journal = journal.canonicalize().map_err(io_error)?;
        Ok(Self {
            program,
            journal,
            reader: reader.into(),
            setup: Setup {
                config,
                submitter_key,
            },
            running: None,
            jobs: BTreeMap::new(),
        })
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn running_pid(&self) -> Option<u32> {
        self.running.as_ref().map(|pipes| pipes.child.id())
    }

    pub fn start(&mut self) -> Result<Value, ReadError> {
        if let Some(pipes) = &self.running {
            return Ok(json!({"event":"already_running","pid":pipes.child.id()}));
        }
        let mut child = Command::new(&self.program)
            .arg("--rs03-batcher")
            .arg(&self.journal)
            .arg(&self.reader)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(io_error)?;
        let mut pipes = Pipes {
            stdin: child.stdin.take().expect("private stdin pipe"),
            stdout: BufReader::new(child.stdout.take().expect("private stdout pipe")),
            child,
        };
        write_line(&mut pipes.stdin, &self.setup)?;
        let hello =
            read_line(&mut pipes.stdout)?.ok_or_else(|| reject("missing Batcher open receipt"))?;
        let pid = pipes.child.id();
        if hello["event"] != "opened"
            || hello["pid"] != pid
            || hello["identity"] != self.reader
            || hello["journal"] != json!(self.journal)
            || hello["config"] != json!(self.setup.config)
        {
            return Err(reject("Batcher process open identity differs"));
        }
        let jobs: Vec<BatchJob> = read(&hello["jobs"])?;
        self.jobs = jobs.into_iter().map(|job| (job.id(), job)).collect();
        self.running = Some(pipes);
        Ok(hello)
    }

    pub fn stop(&mut self) -> Result<Value, ReadError> {
        let Some(mut pipes) = self.running.take() else {
            return Ok(json!({"event":"already_stopped"}));
        };
        let pid = pipes.child.id();
        let stopped_by_request = pipes.child.try_wait().map_err(io_error)?.is_none();
        if stopped_by_request {
            pipes.child.kill().map_err(io_error)?;
        }
        let status = pipes.child.wait().map_err(io_error)?;
        use std::os::unix::process::ExitStatusExt;
        Ok(
            json!({"event":"exited","pid":pid,"identity":self.reader,"journal":self.journal,
            "config":self.setup.config,"code":status.code(),"signal":status.signal(),
            "stopped_by_request":stopped_by_request,
            "journal_hash":journal_hash(&self.journal)?,"jobs":self.jobs.values().collect::<Vec<_>>()}),
        )
    }

    pub fn job(&self, id: Hash32) -> Option<&BatchJob> {
        self.jobs.get(&id)
    }

    pub fn build(
        &mut self,
        seq: u64,
        cursor: &CurrentCursor,
        source: &dyn BatchSource,
        gpos: &[u8],
        first: u64,
        last: u64,
    ) -> Result<BatchJob, ReadError> {
        let query = SourceQuery {
            gpos,
            first,
            last,
            cursor_written_at: cursor.written_at(),
            required_resume: cursor.latest_resume(),
        };
        self.job_step(
            seq,
            "build",
            json!({
                "cursor":cursor,"snapshot":source.checked_snapshot(&query)?,
                "anchor":source.resume_anchor(&query),"first":first,"last":last,
            }),
        )
    }

    pub fn record_da(
        &mut self,
        seq: u64,
        job: Hash32,
        commitment: Hash32,
        certificate: &[u8],
    ) -> Result<BatchJob, ReadError> {
        self.job_step(
            seq,
            "da",
            json!({"job":job,"commitment":commitment,"certificate":certificate}),
        )
    }

    pub fn record_certified(
        &mut self,
        seq: u64,
        job: Hash32,
        batch: &BatchWire,
    ) -> Result<BatchJob, ReadError> {
        self.job_step(seq, "certified", json!({"job":job,"batch":batch}))
    }

    pub fn prepare_transaction(
        &mut self,
        seq: u64,
        id: Hash32,
        terms: LegacyTerms,
    ) -> Result<PreparedTransaction, ReadError> {
        let (job, tx) = self.request(seq, "prepare", json!({"job":id,"terms":terms}))?;
        self.remember(job);
        Ok(tx)
    }

    pub fn retire_stale(
        &mut self,
        seq: u64,
        job: Hash32,
        cursor: &CurrentCursor,
    ) -> Result<BatchJob, ReadError> {
        self.job_step(seq, "retire", json!({"job":job,"cursor":cursor}))
    }

    pub fn reconcile(
        &mut self,
        seq: u64,
        id: Hash32,
        blocks: &[FinalizedBlock],
    ) -> Result<JobTerminal, ReadError> {
        let (job, terminal) = self.request(seq, "reconcile", json!({"job":id,"blocks":blocks}))?;
        self.remember(job);
        Ok(terminal)
    }

    fn request<T: serde::de::DeserializeOwned>(
        &mut self,
        seq: u64,
        op: &str,
        material: Value,
    ) -> Result<T, ReadError> {
        let pipes = self
            .running
            .as_mut()
            .ok_or_else(|| wait("Batcher process is stopped"))?;
        write_line(
            &mut pipes.stdin,
            &json!({"seq":seq,"op":op,"material":material}),
        )?;
        let reply = read_line(&mut pipes.stdout)?
            .ok_or_else(|| io_error("Batcher process exited during step"))?;
        if reply["seq"] != seq {
            return Err(reject("Batcher response sequence differs"));
        }
        let message = || {
            reply["reason"]
                .as_str()
                .unwrap_or("missing Batcher response reason")
                .to_owned()
        };
        match reply["status"].as_str() {
            Some("ready") => read(&reply["result"]),
            Some("wait") => Err(ReadError::Wait(message())),
            Some("reject") => Err(ReadError::Reject(message())),
            Some("infrastructure") => Err(ReadError::Infrastructure(message())),
            _ => Err(reject("invalid Batcher response")),
        }
    }

    fn remember(&mut self, job: BatchJob) {
        self.jobs.insert(job.id(), job);
    }

    fn job_step(&mut self, seq: u64, op: &str, material: Value) -> Result<BatchJob, ReadError> {
        let job: BatchJob = self.request(seq, op, material)?;
        self.jobs.insert(job.id(), job.clone());
        Ok(job)
    }
}

struct TransportSource {
    snapshot: FixtureSnapshot,
    anchor: Option<ExecutionAnchor>,
}

impl BatchSource for TransportSource {
    fn checked_snapshot(&self, query: &SourceQuery<'_>) -> Result<&FixtureSnapshot, ReadError> {
        if self.snapshot.gpos != query.gpos {
            return Err(reject("forwarded G position differs from build"));
        }
        Ok(&self.snapshot)
    }

    fn resume_anchor(&self, _: &SourceQuery<'_>) -> Option<&ExecutionAnchor> {
        self.anchor.as_ref()
    }
}

/// Worker entry point. No Anvil RPC or caller-controlled file access commands.
pub fn serve(journal: &Path, reader: &str) -> Result<(), ReadError> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let setup: Setup =
        read(&read_line(&mut input)?.ok_or_else(|| reject("missing Batcher setup"))?)?;
    let config = setup.config;
    let mut batcher = Batcher::open(
        journal,
        config.clone(),
        reader,
        SigningKey::new(setup.submitter_key)?,
    )?;
    write_line(
        &mut output,
        &json!({
            "event":"opened","pid":std::process::id(),"identity":reader,"journal":journal,
            "config":config,"journal_hash":journal_hash(journal)?,
            "jobs":batcher.journal.state.jobs.values().collect::<Vec<_>>(),
        }),
    )?;
    while let Some(row) = read_line(&mut input)? {
        let req: Request = read(&row)?;
        let seq = req.seq;
        let body = match apply(&mut batcher, req) {
            Ok(result) => json!({"seq":seq,"status":"ready","result":result}),
            Err(ReadError::Wait(reason)) => json!({"seq":seq,"status":"wait","reason":reason}),
            Err(ReadError::Reject(reason)) => json!({"seq":seq,"status":"reject","reason":reason}),
            Err(ReadError::Infrastructure(reason)) => {
                json!({"seq":seq,"status":"infrastructure","reason":reason})
            }
        };
        write_line(&mut output, &body)?;
    }
    Ok(())
}

fn apply(batcher: &mut Batcher, req: Request) -> Result<Value, ReadError> {
    let at = req.seq;
    let value = req.material;
    let job = || read(&value["job"]);
    match req.op.as_str() {
        "build" => {
            let cursor =
                batcher_cursor_packet(&value["cursor"], batcher.config.inbox, &batcher.reader)?;
            let source = TransportSource {
                snapshot: read(&value["snapshot"])?,
                anchor: read(&value["anchor"])?,
            };
            let gpos = source.snapshot.gpos.clone();
            let first = read(&value["first"])?;
            let last = read(&value["last"])?;
            encode(batcher.build(at, &cursor, cursor.cursor(), &gpos, first, last, &source)?)
        }
        "da" => encode(batcher.record_da(
            at,
            job()?,
            read(&value["commitment"])?,
            &read::<Vec<u8>>(&value["certificate"])?,
        )?),
        "certified" => {
            encode(batcher.record_certified(at, job()?, &parse_batch(&value["batch"])?)?)
        }
        "prepare" => {
            let job = job()?;
            let tx = batcher.prepare_transaction(at, job, read(&value["terms"])?)?;
            encode((batcher.job(job).expect("durable prepared job"), tx))
        }
        "retire" => {
            let cursor =
                batcher_cursor_packet(&value["cursor"], batcher.config.inbox, &batcher.reader)?;
            encode(batcher.retire_stale(at, job()?, &cursor)?)
        }
        "reconcile" => {
            let blocks = value["blocks"]
                .as_array()
                .ok_or_else(|| reject("forwarded prefix must be an array"))?;
            let blocks = blocks
                .iter()
                .map(|block| {
                    batcher_block_packet(
                        block,
                        batcher.config.inbox,
                        batcher.config.submitter,
                        batcher.config.signers,
                        &batcher.reader,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let job = job()?;
            let terminal = batcher.reconcile(at, job, &blocks)?;
            encode((batcher.job(job).expect("durable terminal job"), terminal))
        }
        _ => Err(reject("unknown Batcher process operation")),
    }
}

fn encode(value: impl Serialize) -> Result<Value, ReadError> {
    serde_json::to_value(value).map_err(io_error)
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, ReadError> {
    serde_json::from_value(value.clone())
        .map_err(|error| reject(&format!("Batcher packet: {error}")))
}

fn read_line(input: &mut impl BufRead) -> Result<Option<Value>, ReadError> {
    let mut line = String::new();
    if input.read_line(&mut line).map_err(io_error)? == 0 {
        return Ok(None);
    }
    serde_json::from_str(&line).map(Some).map_err(io_error)
}

fn write_line(out: &mut impl Write, value: &impl Serialize) -> Result<(), ReadError> {
    serde_json::to_writer(&mut *out, value).map_err(io_error)?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(io_error)
}

fn journal_hash(root: &Path) -> Result<Option<Hash32>, ReadError> {
    // Journal::open writes the same state file on initial construction and reopen.
    let path = root.join("state.json");
    match fs::read(path) {
        Ok(bytes) => Ok(Some(commitment(&bytes))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(error)),
    }
}

fn io_error(error: impl std::fmt::Display) -> ReadError {
    ReadError::Infrastructure(error.to_string())
}
