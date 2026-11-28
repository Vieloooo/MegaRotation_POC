use super::profile::{self, Install, PublicInputs, ReadyMaterial};
use crate::{
    ControlledDriver, Error, Id, Result, hash_parts,
    native_config::Resolved,
    native_replica::Replica,
    native_step_journal::StepJournal,
    native_wire::{Ack, Grant, input},
    native_wire_support::{self as wire, MAX_FRAME},
};
use poc_types::domain::{BoundaryCause, Pid};
use prost::Message;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Launch {
    pub install: Install,
    pub inputs: PublicInputs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite_run: Option<SuiteRun>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SuiteRun {
    pub run_id: Id,
    pub profile_hash: Id,
    pub cutoff_us: u64,
}

impl SuiteRun {
    pub fn bind(&self, cfg: &mut Resolved) {
        cfg.run_id = self.run_id;
        cfg.base.cutoff = self.cutoff_us;
    }
}

pub(super) fn frame(reader: &mut impl Read) -> Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    let count = reader.read(&mut len[..1]).map_err(io_error)?;
    if count == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut len[1..]).map_err(io_error)?;
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(Error("invalid M1 worker frame length"));
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).map_err(io_error)?;
    Ok(Some(bytes))
}

fn write(writer: &mut impl Write, ack: Ack) -> Result<()> {
    write_frame(writer, &ack.encode_to_vec())
}

pub(super) fn write_frame(writer: &mut impl Write, bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(Error("invalid M1 worker output frame length"));
    }
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .map_err(io_error)?;
    writer.write_all(bytes).map_err(io_error)?;
    writer.flush().map_err(io_error)
}

fn io_error(_: std::io::Error) -> Error {
    Error("M1 worker pipe or journal I/O failure")
}

pub(super) const IDLE_RETIRE: &[u8] = b"PoC/M3/idle-retire/v1";

pub(crate) fn run(pid: Pid, root: PathBuf, auto_force: bool) -> Result<()> {
    run_worker(pid, root, auto_force, false)
}

pub(super) fn run_force_suite(pid: Pid, root: PathBuf) -> Result<()> {
    run_worker(pid, root, false, true)
}

fn run_worker(pid: Pid, root: PathBuf, auto_force: bool, force_suite: bool) -> Result<()> {
    let mut input = std::io::stdin();
    let frame_bytes = frame(&mut input)?.ok_or(Error("M1 worker exited before assigned"))?;
    if (auto_force || force_suite) && frame_bytes == IDLE_RETIRE {
        return durable_file(&root.join("idle-retire.bin"), &frame_bytes);
    }
    let launch: Launch =
        serde_json::from_slice(&frame_bytes).map_err(|_| Error("invalid M1 Launch"))?;
    let plans = launch.inputs.plans()?;
    let mut cfg = Resolved::normal(&plans, &launch.install.descriptor)?;
    if let Some(run) = &launch.suite_run { run.bind(&mut cfg); }
    let cfg = Arc::new(cfg);
    let member = u32::from(pid.member().get());
    let native = cfg.signer(member, profile::fixture_key(pid))?;
    let mut replica = Replica::new(cfg.clone(), member, native)?;
    let material = ReadyMaterial::prepare_with_history(launch.inputs.clone(), &launch.install, pid, launch.suite_run.is_some())?;
    if force_suite {
        replica.prepare_force_suite(material);
    } else {
        replica.prepare_normal(material);
    }
    durable_file(&root.join("install.json"), &frame_bytes)?;
    let mut steps = StepJournal::create(&root, &cfg, u32::from(pid.get()))?;
    let storage = root.join("native");
    ControlledDriver::run_async(
        commonware_runtime::tokio::Config::default()
            .with_worker_threads(1)
            .with_storage_directory(storage),
        cfg.profile(member),
        async move |driver| {
            driver.enable_native_clock_audit();
            driver.configure_witness(cfg.witness(member)?, &root.join("witness"))?;
            let mut output = std::io::stdout();
            if force_suite {
                return ForceSuiteWorker {
                    replica: Some(replica),
                    cid: cfg.cid,
                    install_hash: install_hash(&frame_bytes),
                    prepared_at: launch.install.prepared_at_us,
                    installed: BTreeSet::from([cfg.cid]),
                    launch,
                    cfg,
                    pid,
                    root,
                    steps,
                }
                .run(driver, &mut input, &mut output)
                .await;
            }
            while let Some(bytes) = frame(&mut input)? {
                let grant = Grant::decode(bytes.as_slice())
                    .map_err(|_| Error("invalid M1 Grant protobuf"))?;
                if grant.tick_us < launch.install.prepared_at_us {
                    return Err(Error("M1 runtime grant preceded installation"));
                }
                let ack = if let Some(ack) = steps.cached(&grant)? {
                    ack
                } else {
                    let ack = replica.step(driver, &grant).await?;
                    steps.commit(grant, ack)?
                };
                write(&mut output, ack)?;
            }
            Ok(())
        },
    )
}

/// Private worker IPC: kind byte, cid, u32 grant length, original protobuf Grant,
/// then the exact JSON Install bytes for installation. Ordinary M1 IPC is unchanged.
pub(super) const FORCE_STEP: u8 = 0;
pub(super) const FORCE_INSTALL: u8 = 1;
pub(super) const FORCE_ACK: u8 = 0;
pub(super) const FORCE_WAIT: u8 = 1;
pub(super) const FORCE_REJECT: u8 = 2;

struct ForceDispatch<'a> {
    cid: Id,
    grant: Grant,
    install: Option<&'a [u8]>,
}

impl<'a> ForceDispatch<'a> {
    fn parse(frame: &'a [u8]) -> Option<Self> {
        let (&kind, rest) = frame.split_first()?;
        let (cid, rest) = rest.split_at_checked(32)?;
        let (len, rest) = rest.split_at_checked(4)?;
        let len = u32::from_be_bytes(len.try_into().ok()?) as usize;
        let (grant_bytes, install) = rest.split_at_checked(len)?;
        let grant = Grant::decode(grant_bytes).ok()?;
        let install = match kind {
            FORCE_STEP if install.is_empty() => None,
            FORCE_INSTALL => Some(install),
            _ => return None,
        };
        if grant.encode_to_vec() != grant_bytes {
            return None;
        }
        Some(Self {
            cid: cid.try_into().ok()?,
            grant,
            install,
        })
    }
}

struct ForceSuiteWorker {
    replica: Option<Replica>,
    cid: Id,
    install_hash: Id,
    prepared_at: u64,
    installed: BTreeSet<Id>,
    launch: Launch,
    cfg: Arc<Resolved>,
    pid: Pid,
    root: PathBuf,
    steps: StepJournal,
}

enum ForceReply {
    Ack(Ack),
    Wait,
    Reject,
}

impl ForceSuiteWorker {
    async fn run(
        mut self,
        driver: &mut ControlledDriver,
        input: &mut impl Read,
        output: &mut impl Write,
    ) -> Result<()> {
        while let Some(bytes) = frame(input)? {
            let reply = self.dispatch(driver, bytes).await?;
            let bytes = match reply {
                ForceReply::Ack(ack) => {
                    let mut bytes = Vec::with_capacity(ack.encoded_len() + 1);
                    bytes.push(FORCE_ACK);
                    ack.encode(&mut bytes)
                        .map_err(|_| Error("encode M1 Force Ack"))?;
                    bytes
                }
                ForceReply::Wait => vec![FORCE_WAIT],
                ForceReply::Reject => vec![FORCE_REJECT],
            };
            write_frame(output, &bytes)?;
        }
        Ok(())
    }

    async fn dispatch(
        &mut self,
        driver: &mut ControlledDriver,
        bytes: Vec<u8>,
    ) -> Result<ForceReply> {
        let Some(ForceDispatch {
            cid,
            grant,
            install,
        }) = ForceDispatch::parse(&bytes)
        else {
            return Ok(ForceReply::Reject);
        };
        let member = u32::from(self.pid.member().get());
        if grant.binding.as_ref() != Some(&self.cfg.binding(member))
            || grant.logical_step_id == 0
            || grant.event_id == 0
            || grant.grant_hash != wire::grant_hash(&grant)
            || grant.tie_rank != wire::tie_hash(self.cfg.base.seed, grant.event_id)
        {
            return Ok(ForceReply::Reject);
        }
        match self.steps.cached_m1(&grant, cid, &bytes) {
            Ok(Some(ack)) => return Ok(ForceReply::Ack(ack)),
            Err(_) => return Ok(ForceReply::Reject),
            Ok(None) => {}
        }
        if grant.tick_us < self.prepared_at
            || self
                .steps
                .latest()
                .is_some_and(|(old, _)| grant.tick_us < old.tick_us)
        {
            return Ok(ForceReply::Reject);
        }
        let Some(kind) = grant.input.as_ref().and_then(|input| input.kind.as_ref()) else {
            return Ok(ForceReply::Reject);
        };
        if let Some(install) = install {
            if !matches!(kind, input::Kind::DriveReady(_)) {
                return Ok(ForceReply::Reject);
            }
            return self
                .install(driver, cid, grant, install.to_vec(), bytes, member)
                .await;
        }
        if cid != self.cid || !self.matches_cid(kind) {
            return Ok(ForceReply::Reject);
        }
        let clock = matches!(kind, input::Kind::RequestSample(_) | input::Kind::Sample(_));
        if self.steps.m1_terminal(cid).is_some() && !clock {
            return Ok(ForceReply::Reject);
        }
        let replica = self
            .replica
            .as_mut()
            .ok_or(Error("M1 installation incomplete"))?;
        let projected = driver.recovery_local_at(grant.tick_us);
        if matches!(kind, input::Kind::DriveReady(_) | input::Kind::Start(_))
            && !replica.force_suite_clock_known()
            && projected.is_none()
        {
            return Ok(ForceReply::Wait);
        }
        if matches!(kind, input::Kind::Start(_))
            && projected.is_some_and(|local| local < self.cfg.base.stop)
            && !replica.force_suite_can_start()
        {
            return Ok(ForceReply::Reject);
        }
        let ack = replica.step(driver, &grant).await?;
        Ok(ForceReply::Ack(self.steps.commit_m1(
            grant,
            ack,
            cid,
            self.install_hash,
            bytes,
        )?))
    }

    fn matches_cid(&self, kind: &input::Kind) -> bool {
        match kind {
            input::Kind::Start(start) => *start == self.cfg.start(),
            input::Kind::Deliver(envelope) => {
                envelope.cid == self.cid && envelope.epoch == self.cfg.base.epoch
            }
            input::Kind::TimerFired(timer) => timer.cid == self.cid,
            input::Kind::WorkCompleted(work) => work.cid == self.cid,
            input::Kind::Close(close) => close.cid == self.cid,
            input::Kind::RequestSample(_)
            | input::Kind::Sample(_)
            | input::Kind::DriveReady(_)
            | input::Kind::FlushArchive(_) => true,
            input::Kind::Recover(_) | input::Kind::RecoveryWork(_) | input::Kind::ArmFault(_) => {
                false
            }
        }
    }

    async fn install(
        &mut self,
        driver: &mut ControlledDriver,
        cid: Id,
        grant: Grant,
        bytes: Vec<u8>,
        dispatch: Vec<u8>,
        member: u32,
    ) -> Result<ForceReply> {
        let Some(terminal) = self.steps.m1_terminal(self.cid) else {
            return Ok(ForceReply::Reject);
        };
        if self.installed.contains(&cid) {
            return Ok(ForceReply::Reject);
        }
        if bytes.is_empty() {
            return Ok(ForceReply::Wait);
        }
        let Ok(install) = serde_json::from_slice::<Install>(&bytes) else {
            return Ok(ForceReply::Reject);
        };
        if install.descriptor.cid.as_bytes() != &cid || install.prepared_at_us != grant.tick_us {
            return Ok(ForceReply::Reject);
        }
        if install.descriptor.plan.cause == BoundaryCause::Force && install.plan_basis.is_none() {
            return Ok(ForceReply::Wait);
        }
        let plans = self.launch.inputs.plans()?;
        let Ok(mut config) = Resolved::normal(&plans, &install.descriptor) else {
            return Ok(ForceReply::Reject);
        };
        if let Some(run) = &self.launch.suite_run { run.bind(&mut config); }
        if config.binding(member) != self.cfg.binding(member) {
            return Ok(ForceReply::Reject);
        }
        let Ok(material) = ReadyMaterial::prepare_with_history(self.launch.inputs.clone(), &install, self.pid, self.launch.suite_run.is_some())
        else {
            return Ok(ForceReply::Reject);
        };
        let Some(local) = driver.recovery_local_at(grant.tick_us) else {
            return Ok(ForceReply::Wait);
        };
        if local >= config.base.stop {
            return Ok(ForceReply::Reject);
        }
        let policy = config.witness(member)?;
        let native = config.signer(member, profile::fixture_key(self.pid))?;
        let config = Arc::new(config);
        let mut replica = Replica::new(config.clone(), member, native)?;
        replica.prepare_force_suite(material);
        let key = poc_types::hex(&cid);
        durable_file(&self.root.join(format!("install-{key}.json")), &bytes)?;
        drop(self.replica.take());
        driver.switch_m1_witness(terminal, policy, &self.root.join(format!("witness-{key}")))?;
        let ack = replica.step(driver, &grant).await?;
        let hash = install_hash(&bytes);
        let ack = self.steps.commit_m1(grant, ack, cid, hash, dispatch)?;
        self.installed.insert(cid);
        self.replica = Some(replica);
        self.cid = cid;
        self.cfg = config;
        self.prepared_at = install.prepared_at_us;
        self.install_hash = hash;
        Ok(ForceReply::Ack(ack))
    }
}

pub(super) fn install_hash(bytes: &[u8]) -> Id {
    hash_parts(b"PoC/Force/M1-install/v1", &[bytes])
}

pub(crate) fn durable_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    File::open(path.parent().ok_or(Error("M1 file has no parent"))?)
        .and_then(|directory| directory.sync_all())
        .map_err(io_error)?;
    Ok(())
}
