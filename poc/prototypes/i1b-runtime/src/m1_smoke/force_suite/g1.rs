//! Force suite inputs and faults owned by the existing controlled Hub.

use super::{
    config::{ClockAndLinks, RunInput, reference_bytes},
    evidence::Evidence,
    probe,
    types::{
        FaultBatch, FaultOperation, L1Lane, ProbeReply, ProbeRequest, ReaderStream, Service,
        TraceOutcome,
    },
};
use crate::{
    Id,
    m1_smoke::{M1Result, check, checked, l1::SuiteL1, problem, worker::durable_file},
};
use commonware_cryptography::Signer;
use poc_types::domain::{Hash32, Pid, RegionId, RegistryRecord};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FaultInput {
    pub batch: FaultBatch,
    pub source_data_lines: Vec<u64>,
}

#[derive(Clone, Serialize)]
struct ReaderFault {
    reader: String,
    stream: ReaderStream,
    object_key: String,
    available: bool,
}

#[derive(Clone, Serialize)]
pub(crate) struct Faults {
    reachability: [u8; 3],
    participation: [u8; 3],
    production: [bool; 3],
    publication: [bool; 3],
    readers: Vec<ReaderFault>,
    services: [bool; 7],
    lost_reply: [bool; 2],
}

impl Default for Faults {
    fn default() -> Self {
        Self {
            reachability: [31; 3],
            participation: [31; 3],
            production: [true; 3],
            publication: [true; 3],
            readers: Vec::new(),
            services: [true; 7],
            lost_reply: [false; 2],
        }
    }
}

impl Faults {
    pub fn reachable(&self, pid: Pid) -> bool {
        self.reachability[usize::from(pid.region().get())] & (1 << pid.member().get()) != 0
    }

    pub fn participates(&self, pid: Pid) -> bool {
        self.participation[usize::from(pid.region().get())] & (1 << pid.member().get()) != 0
    }

    pub fn produce(&self, region: RegionId) -> bool {
        self.production[usize::from(region.get())]
    }

    pub fn publish(&self, region: RegionId) -> bool {
        self.publication[usize::from(region.get())] && self.service(Service::Publisher)
    }

    pub fn service(&self, service: Service) -> bool {
        self.services[service_index(service)]
    }

    pub fn reader(&self, reader: &str, stream: ReaderStream, key: &str) -> bool {
        self.readers
            .iter()
            .find(|row| row.reader == reader && row.stream == stream && row.object_key == key)
            .is_none_or(|row| row.available)
    }

    pub fn take_lost_reply(&mut self, lane: L1Lane) -> bool {
        std::mem::take(&mut self.lost_reply[lane_index(lane)])
    }

    fn apply(&mut self, batch: &FaultBatch) {
        for operation in &batch.operations {
            match operation {
                FaultOperation::Reachability { region, mask } => {
                    self.reachability[usize::from(region.get())] = *mask
                }
                FaultOperation::Participation { region, mask } => {
                    self.participation[usize::from(region.get())] = *mask
                }
                FaultOperation::Production { region, enabled } => {
                    self.production[usize::from(region.get())] = *enabled
                }
                FaultOperation::Publication { region, enabled } => {
                    self.publication[usize::from(region.get())] = *enabled
                }
                FaultOperation::ReaderMaterial {
                    reader,
                    stream,
                    object_key,
                    available,
                } => {
                    if let Some(row) = self.readers.iter_mut().find(|row| {
                        row.reader == *reader
                            && row.stream == *stream
                            && row.object_key == *object_key
                    }) {
                        row.available = *available;
                    } else {
                        self.readers.push(ReaderFault {
                            reader: reader.clone(),
                            stream: *stream,
                            object_key: object_key.clone(),
                            available: *available,
                        });
                    }
                }
                FaultOperation::Service { service, available } => {
                    self.services[service_index(*service)] = *available
                }
                FaultOperation::LoseBroadcastReply { lane } => {
                    self.lost_reply[lane_index(*lane)] = true
                }
            }
        }
    }
}

pub(crate) struct Runtime {
    pub run_id: Id,
    pub profile_hash: Id,
    pub clocks: ClockAndLinks,
    pub fault_input: Vec<FaultInput>,
    pub faults: Faults,
    pub l1: SuiteL1,
    pub hard_end_us: u64,
    pub max_events: u64,
    pub evidence: Evidence,
    probes: BTreeMap<(u64, RegionId), ProbeRound>,
    fault_steps: BTreeMap<u64, (FaultBatch, u64)>,
}

#[derive(Default, Serialize)]
struct ProbeRound {
    requests: Vec<ProbeRequest>,
    replies: Vec<ProbeReply>,
}

impl Runtime {
    pub fn new(root: &Path, input: &RunInput, package: &Path) -> M1Result<Self> {
        fs::create_dir(root.join("fault-receipts"))?;
        fs::create_dir(root.join("probe-rounds"))?;
        Ok(Self {
            run_id: input.run_id,
            profile_hash: input.profile_hash,
            clocks: input.clocks.clone(),
            fault_input: batches(input, package)?,
            faults: Faults::default(),
            l1: SuiteL1::start(root, &input.inputs, input.clocks.l1_finality_us)?,
            hard_end_us: input.scenario.end.hard_end_us,
            max_events: input.scenario.profile.limits.max_events,
            evidence: Evidence::new(root, input)?,
            probes: BTreeMap::new(),
            fault_steps: BTreeMap::new(),
        })
    }

    pub fn probe_round(&mut self, number: u64) -> M1Result<Vec<ProbeRequest>> {
        let mut requests = Vec::new();
        for raw in 0..15 {
            let pid = Pid::new(raw)?;
            let request = probe::challenge(
                Hash32::new(self.run_id),
                Hash32::new(self.profile_hash),
                pid,
                number,
                0,
            )
            .ok_or_else(|| problem("Force probe interval overflow"))?;
            self.probes
                .entry((number, pid.region()))
                .or_default()
                .requests
                .push(request.clone());
            requests.push(request);
        }
        Ok(requests)
    }

    pub fn answer_probe(&mut self, request: ProbeRequest, tick: u64) -> M1Result<()> {
        let recipient = format!("probe-pid-{}", request.pid.get());
        let available = self.faults.service(Service::Probe) && self.faults.reachable(request.pid);
        self.evidence.record(
            tick,
            "probe-dispatch",
            &recipient,
            "ProbeChallenge",
            &serde_json::to_value(&request)?,
            if available {
                TraceOutcome::Committed
            } else {
                TraceOutcome::Wait
            },
        )?;
        if !available {
            return Ok(());
        }
        let key = commonware_cryptography::ed25519::PrivateKey::from_seed(
            303_000 + u64::from(request.pid.get()),
        );
        let signature = probe::sign(&key, &request);
        let reply = ProbeReply {
            challenge_bytes: request.challenge_bytes,
            pid: request.pid,
            signature,
            received_us: tick,
        };
        self.evidence.record(
            tick,
            &recipient,
            "probe-round",
            "ProbeReplyAck",
            &serde_json::to_value(&reply)?,
            TraceOutcome::Committed,
        )?;
        self.probes
            .get_mut(&(request.round, request.region))
            .ok_or_else(|| problem("probe reply outside issued round"))?
            .replies
            .push(reply);
        Ok(())
    }

    pub fn close_probe(
        &mut self,
        root: &Path,
        registry: &RegistryRecord,
        number: u64,
        region: RegionId,
        tick: u64,
    ) -> M1Result<u32> {
        let report = self
            .probes
            .remove(&(number, region))
            .ok_or_else(|| problem("Force probe round missing"))?;
        let (round, outcomes) = checked(probe::verify_round(
            Hash32::new(self.run_id),
            Hash32::new(self.profile_hash),
            0,
            region,
            number,
            registry,
            &report.requests,
            &report.replies,
        ))?;
        let value = serde_json::json!({"region":region,"round":number,"requests":report.requests,"replies":report.replies});
        durable_file(
            &root
                .join("probe-rounds")
                .join(format!("{number:06}-r{}.json", region.get())),
            &serde_json::to_vec(&value)?,
        )?;
        self.evidence.record(
            tick,
            "probe-round",
            "hub",
            "ProbeRoundClosed",
            &serde_json::json!({"report":value,"outcomes":outcomes}),
            TraceOutcome::Committed,
        )?;
        Ok(round.count())
    }

    pub fn commit_fault(&mut self, root: &Path, input: FaultInput, tick_us: u64) -> M1Result<u64> {
        let batch = input.batch;
        if let Some((previous, seq)) = self.fault_steps.get(&batch.batch_id) {
            check(previous == &batch, "conflicting Force fault replay")?;
            return Ok(*seq);
        }
        check(
            batch.tick_us == tick_us,
            "Force fault delivered at a different tick",
        )?;
        let mut changed = self.faults.clone();
        changed.apply(&batch);
        let sequence = self.fault_steps.len() as u64 + 1;
        let receipt = serde_json::json!({"run_id":poc_types::hex(&self.run_id), "seq":sequence,
            "batch":batch,"source_data_lines":input.source_data_lines,"before":self.faults,"after":changed});
        durable_file(
            &root
                .join("fault-receipts")
                .join(format!("{sequence:08}.json")),
            &serde_json::to_vec(&receipt)?,
        )?;
        self.faults = changed;
        self.fault_steps.insert(batch.batch_id, (batch, sequence));
        Ok(sequence)
    }
}

fn batches(input: &RunInput, package: &Path) -> M1Result<Vec<FaultInput>> {
    let mut result = input
        .scenario
        .fault_batches
        .iter()
        .cloned()
        .map(|batch| FaultInput {
            batch,
            source_data_lines: Vec::new(),
        })
        .collect::<Vec<_>>();
    if let Some(schedule) = &input.scenario.schedule {
        check(
            schedule.format == "force-long-v1"
                && schedule.file.sha256
                    == "952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2",
            "unrecognized Force long schedule binding",
        )?;
        let schedule = reference_bytes(&package.canonicalize()?, &schedule.file)?;
        let mut rows = std::str::from_utf8(&schedule)?.lines();
        let _: serde_json::Value = serde_json::from_str(
            rows.next()
                .ok_or_else(|| problem("missing Force schedule header"))?,
        )?;
        let mut groups = BTreeMap::new();
        for (line, raw) in rows.enumerate() {
            #[derive(Deserialize)]
            struct Row {
                tick_us: u64,
                region: RegionId,
                online_mask: u8,
            }
            let Row {
                tick_us,
                region,
                online_mask,
            } = serde_json::from_str(raw)?;
            let source = line as u64 + 1;
            let item = groups.entry(tick_us).or_insert_with(|| FaultInput {
                batch: FaultBatch {
                    batch_id: source,
                    tick_us,
                    operations: Vec::new(),
                },
                source_data_lines: Vec::new(),
            });
            item.source_data_lines.push(source);
            item.batch.operations.extend([
                FaultOperation::Reachability {
                    region,
                    mask: online_mask,
                },
                FaultOperation::Participation {
                    region,
                    mask: online_mask,
                },
            ]);
        }
        result.extend(groups.into_values());
    }
    result.sort_by_key(|entry| entry.batch.tick_us);
    let mut ids = BTreeSet::new();
    let mut ticks = BTreeSet::new();
    for entry in &result {
        let batch = &entry.batch;
        check(
            ids.insert(batch.batch_id)
                && ticks.insert(batch.tick_us)
                && batch.tick_us <= input.scenario.end.hard_end_us
                && !batch.operations.is_empty(),
            "invalid or duplicate Force fault batch",
        )?;
        let mut targets = BTreeSet::new();
        for operation in &batch.operations {
            let key = match operation {
                FaultOperation::Reachability { region, mask }
                | FaultOperation::Participation { region, mask } => {
                    check(*mask < 32, "invalid regional fault mask")?;
                    format!("{:?}:{}", std::mem::discriminant(operation), region.get())
                }
                FaultOperation::Production { region, .. }
                | FaultOperation::Publication { region, .. } => {
                    format!("{:?}:{}", std::mem::discriminant(operation), region.get())
                }
                FaultOperation::ReaderMaterial {
                    reader,
                    stream,
                    object_key,
                    ..
                } => format!("reader:{reader}:{stream:?}:{object_key}"),
                FaultOperation::Service { service, .. } => format!("service:{service:?}"),
                FaultOperation::LoseBroadcastReply { lane } => format!("reply:{lane:?}"),
            };
            check(targets.insert(key), "duplicate target in Force fault batch")?;
        }
    }
    Ok(result)
}

fn service_index(service: Service) -> usize {
    match service {
        Service::Probe => 0,
        Service::Publisher => 1,
        Service::Ordering => 2,
        Service::Batcher => 3,
        Service::Certifier => 4,
        Service::Da => 5,
        Service::L1Reader => 6,
    }
}

fn lane_index(lane: L1Lane) -> usize {
    match lane {
        L1Lane::Governance => 0,
        L1Lane::Batch => 1,
    }
}
