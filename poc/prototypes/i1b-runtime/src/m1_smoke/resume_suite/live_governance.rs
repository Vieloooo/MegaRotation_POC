//! Joins actual released inputs for one signer and hosts the single RS04 committee.

pub(crate) mod anchor_path;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    path::{Path, PathBuf},
    rc::Rc,
};

use batch_services::crypto::{decode_fixed, hex};
use poc_authorization::RegionalPolicy;
use poc_publication_bridge::RecordDelivery;
use poc_types::domain::{
    L1BlockRef, LifecycleBody, PublicConfig, RegistryRecord, ReplayIndex, ReplayKind,
};
use poc_viewer_gfr::{GlobalSource, PublicReplayState, Tail, compare_positions};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sim_espresso::{FinalizedLogReader, LogCapacity, ReaderState, TickUs};

use super::{PortResult, api::*, runtime::l1_reader_name};
use crate::{
    Profile,
    m1_smoke::{
        check, checked,
        force_suite::{
            config::{decode_sha, reference_bytes},
            governance as force,
            policy::PolicyBasis,
            probe,
            types::DeliveredEvent,
        },
        governance::resume::{
            self, AuthorityDomain, Committee, ControlReplay, ControlRequest, Host,
            policy::{ClockMaterial, HistoryMaterial, NativePrefix, TailMaterial},
        },
        l1::{Port, SuiteL1},
        problem,
        worker::durable_file,
    },
};

const SECOND: u64 = 1_000_000;
const RECIPIENTS: [ReaderId; 3] = [ReaderId::Signer0, ReaderId::Signer1, ReaderId::Signer2];

pub(crate) struct LiveConfig<'a> {
    pub public: &'a PublicConfig,
    pub registry: &'a RegistryRecord,
    pub run_id: Hash32,
    pub probe_origin_us: u64,
    pub sequence_window_blocks: u64,
    pub expiry_us: u64,
    pub grace_us: u64,
    pub espresso_source: Vec<u8>,
    pub capacity: LogCapacity,
    /// The policy-history material already bound and delivered at startup.
    pub policy_history_ref: FileRef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyHistory {
    format: String,
    initial: InitialPolicyMaterial,
    resume_region_order: [u8; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitialPolicyMaterial {
    branch: u64,
    administrative_mask: u8,
    enabled_mask: u8,
    order: [u8; 3],
    floor: u64,
}

/// The readiness probe exercises state preparation for a specific candidate
/// region. Its expiry and exact L1/control basis are supplied by that service.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnchorPath {
    pub reader: ReaderId,
    pub region: RegionId,
    pub branch: u64,
    pub l1: L1BlockRef,
    pub observed_tick_us: u64,
    pub valid_until_us: u64,
    pub ready: bool,
    pub source_ref: FileRef,
}

pub(crate) enum DriverReceipt<'a> {
    Included(&'a Value),
    Finalized(&'a FinalizedL1Block),
}

pub(crate) enum SignerInput {
    /// Canonical PELG emitted by RS02. The event may close a gap in the prefix.
    Espresso(FileRef),
    /// The driver actually announced this row to the named reader.
    EspressoAnnounced(FileRef),
    Clock(FileRef),
    FinalizedL1 {
        block: FinalizedL1Block,
        block_ref: FileRef,
    },
    DeliveryView(Box<DeliveryView>),
    PublisherPath(PublisherPath),
    ClosedProbe {
        region: RegionId,
        round: u64,
        report_ref: FileRef,
        available: bool,
    },
    AnchorPath(FileRef),
}

pub(crate) struct LiveGovernance<'a> {
    cfg: LiveConfig<'a>,
    config_hash: Hash32,
    policy: PolicyHistory,
    signing: Rc<RefCell<Port>>,
    committee: Committee<'a, LiveHost<'a>>,
    host: Rc<RefCell<HostState>>,
    readers: [Signer; 3],
}

struct LiveHost<'a> {
    force_cfg: force::Config<'a>,
    state: Rc<RefCell<HostState>>,
    signing: Rc<RefCell<Port>>,
    caller: [u8; 20],
}

struct HostState {
    root: PathBuf,
    allowed: [BTreeMap<String, String>; 3],
    force: force::State,
    nonce: Option<u64>,
    trace_seq: u64,
    signer_running: [bool; 3],
    /// Each is installed only for the corresponding synchronous Committee call.
    transaction: Option<(L1Transaction, Value)>,
    replay: Option<(FileRef, ControlReplay)>,
}

struct Signer {
    order: ReaderState,
    espresso_refs: BTreeMap<u64, FileRef>,
    advertised_order: Option<EspressoTip>,
    clock: Option<(ClockMaterial, FileRef)>,
    blocks: BTreeMap<u64, SignerBlock>,
    delivery: Option<DeliveryView>,
    view_at: Option<(u64, u64)>,
    publisher_paths: Vec<PublisherPath>,
    probes: [Option<(u64, FileRef)>; 3],
    probe_floors: [Option<u64>; 3],
    anchor: [Option<(AnchorPath, FileRef)>; 3],
    anchor_produced: BTreeMap<String, String>,
    anchor_basis: Option<(u64, FileRef)>,
    last_receipt: u64,
    observations: BTreeMap<u64, (u64, u64, Option<FileRef>)>,
    received: BTreeMap<u64, (u64, u64, Hash32)>,
    pending_receipts: Vec<FileRef>,
    needs_observation: bool,
    anchor_expiry: Option<u64>,
    physical: BTreeSet<(super::api::Cid, Hash32, String)>,
}

struct SignerBlock {
    identity: L1BlockRef,
    reference: FileRef,
    latest_control: Option<ChainControl>,
}

#[derive(Clone)]
struct ChainControl {
    at: ReplayPosition,
    request: u64,
    sequence: u64,
}

impl Host for LiveHost<'_> {
    fn signer_running(&self, signer: u8) -> bool {
        self.state.borrow().signer_running.get(usize::from(signer)).copied().unwrap_or(false)
    }

    fn read_signer(&self, signer: u8, reference: &FileRef) -> PortResult<Vec<u8>> {
        let state = self.state.borrow();
        check(
            state
                .allowed
                .get(usize::from(signer))
                .and_then(|allowed| allowed.get(&reference.path))
                == Some(&reference.sha256),
            "material has not been released to this signer",
        )?;
        reference_bytes(&state.root, reference)
    }

    fn authority(&mut self, command: Value) -> PortResult<Value> {
        self.signing.borrow_mut().step(command)
    }

    fn force_assessment(
        &self,
        signer: u8,
        tick_us: u64,
        send_in_us: u64,
    ) -> PortResult<Option<force::ForceAssessment>> {
        Ok(self.state.borrow().force.assess_for_shared_slot(
            &self.force_cfg,
            signer,
            tick_us,
            send_in_us,
        ))
    }

    fn nonce(&self) -> PortResult<Option<u64>> {
        Ok(self.state.borrow().nonce)
    }

    fn control_position(
        &self,
        tx: &L1Transaction,
        request: ControlRequest,
    ) -> PortResult<Option<L1Position>> {
        let state = self.state.borrow();
        let (actual, block) = state
            .transaction
            .as_ref()
            .ok_or_else(|| problem("missing live driver receipt"))?;
        check(
            actual == tx,
            "receipt differs from the current driver delivery",
        )?;
        resume::driver::control_position(block, tx, request, self.caller)
    }

    fn control_replay(&self, reference: &FileRef) -> PortResult<ControlReplay> {
        let state = self.state.borrow();
        let (active, replay) = state
            .replay
            .as_ref()
            .ok_or_else(|| problem("missing live GFR control commit"))?;
        check(
            active == reference,
            "control replay differs from the current GFR delivery",
        )?;
        Ok(replay.clone())
    }
}

impl<'a> LiveGovernance<'a> {
    pub(crate) fn open(root: &Path, cfg: LiveConfig<'a>, l1: &SuiteL1) -> PortResult<Self> {
        let root = root.canonicalize()?;
        let config_hash = Hash32::new(*cfg.public.reference()?.as_bytes());
        let policy: PolicyHistory =
            serde_json::from_slice(&reference_bytes(&root, &cfg.policy_history_ref)?)?;
        check(
            policy.format == "resume-genesis-policy-v1"
                && policy.initial.branch == 0
                && policy.initial.administrative_mask & !7 == 0
                && policy.initial.enabled_mask & !policy.initial.administrative_mask == 0
                && l1.config.announcement_seconds == 10,
            "invalid live governance policy/driver binding",
        )?;
        valid_policy(
            policy.initial.enabled_mask,
            policy.initial.order,
            policy.initial.floor,
        )?;
        valid_policy(
            policy.initial.enabled_mask,
            policy.resume_region_order,
            policy.initial.floor,
        )?;
        let identity = l1.signing.borrow_mut().step(json!({"op":"identity"}))?;
        let caller = decode_fixed(&l1.config.submitter, "driver caller")?;
        let members: [String; 3] = serde_json::from_value(identity["members"].clone())?;
        let domain = AuthorityDomain {
            authority: decode_fixed(&l1.config.authority, "driver authority")?,
            caller,
            members: [
                decode_fixed(&members[0], "registered signer 0")?,
                decode_fixed(&members[1], "registered signer 1")?,
                decode_fixed(&members[2], "registered signer 2")?,
            ],
            chain_id: l1.config.chain_id,
        };
        let dir = root.join("live-governance");
        fs::create_dir_all(&dir)?;
        File::open(&root)?.sync_all()?;
        let host = Rc::new(RefCell::new(HostState {
            root: root.clone(),
            allowed: std::array::from_fn(|_| BTreeMap::new()),
            force: force::State::new(cfg.run_id, config_hash),
            nonce: None,
            trace_seq: 0,
            signer_running: [true; 3],
            transaction: None,
            replay: None,
        }));
        let reopening = root.join("rs04-governance/checkpoint.json").try_exists()?;
        let committee = Committee::open(
            resume::Config {
                public: cfg.public,
                registry: cfg.registry,
                run_id: cfg.run_id,
                config_hash,
                probe_origin_us: cfg.probe_origin_us,
                sequence_window_blocks: cfg.sequence_window_blocks,
            },
            domain,
            LiveHost {
                force_cfg: force_config(&cfg),
                state: Rc::clone(&host),
                signing: Rc::clone(&l1.signing),
                caller,
            },
            &root,
        )?;
        let mut readers = [
            Signer::new(RECIPIENTS[0], &cfg)?,
            Signer::new(RECIPIENTS[1], &cfg)?,
            Signer::new(RECIPIENTS[2], &cfg)?,
        ];
        for reader in &mut readers {
            reader.needs_observation = reopening;
        }
        Ok(Self {
            cfg,
            config_hash,
            policy,
            signing: Rc::clone(&l1.signing),
            committee,
            host,
            readers,
        })
    }

    pub(crate) fn receive(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        input: SignerInput,
    ) -> PortResult<()> {
        let id = signer_id(reader)?;
        check(self.host.borrow().signer_running[id], "input was released to an offline signer")?;
        let slot = &mut self.readers[id];
        check(
            at.produced_tick_us <= at.delivered_tick_us
                && slot.last_receipt <= at.delivered_tick_us,
            "out-of-order signer input",
        )?;
        let source = input_material(&input);
        let digest = Hash32::new(Sha256::digest(serde_json::to_vec(&source)?).into());
        let identity = (at.producer_seq, at.produced_tick_us, digest);
        if let Some(previous) = slot.received.get(&at.event_id) {
            return check(
                previous == &identity,
                "conflicting immutable signer delivery",
            );
        }
        let mut host = self.host.borrow_mut();
        let advertised_only = matches!(&input, SignerInput::EspressoAnnounced(_));
        match input {
            SignerInput::Espresso(reference) | SignerInput::EspressoAnnounced(reference) => {
                let (source, row) = checked(sim_espresso::decode_finalized(&reference_bytes(
                    &host.root, &reference,
                )?))?;
                check(
                    source == self.cfg.espresso_source
                        && row.finalized_at_us.0 == at.produced_tick_us,
                    "PELG source or finalization time differs from actual delivery",
                )?;
                let tip = EspressoTip {
                    q: row.proposal.q,
                    theta_us: row.proposal.theta_us.0,
                    prefix_ref: reference.clone(),
                };
                if let Some(previous) = slot.advertised_order.as_ref().filter(|old| old.q == tip.q)
                {
                    check(previous == &tip, "conflicting announced Espresso row")?;
                }
                if slot
                    .advertised_order
                    .as_ref()
                    .is_none_or(|old| old.q < tip.q)
                {
                    slot.advertised_order = Some(tip.clone());
                }
                if !advertised_only {
                    let prior = slot.espresso_refs.get(&tip.q);
                    check(
                        prior.is_none_or(|current| current == &reference),
                        "conflicting canonical PELG reference",
                    )?;
                    checked(
                        slot.order
                            .receive_block(&source, row, TickUs(at.delivered_tick_us)),
                    )?;
                    host.allow(id, &reference)?;
                    slot.espresso_refs.insert(tip.q, reference);
                }
            }
            SignerInput::Clock(reference) => {
                let clock: ClockMaterial =
                    serde_json::from_slice(&reference_bytes(&host.root, &reference)?)?;
                let node = 100 + id as u32;
                let domain = crate::hash_parts(
                    b"I1/clock-domain/v1",
                    &[
                        self.cfg.run_id.as_bytes(),
                        self.config_hash.as_bytes(),
                        &node.to_be_bytes(),
                    ],
                );
                let sample = &clock.sample;
                check(
                    clock.received_us == at.delivered_tick_us
                        && sample.as_of_tick_us == at.produced_tick_us
                        && sample.node == node
                        && sample.run_id == *self.cfg.run_id.as_bytes()
                        && sample.clock_domain == domain
                        && sample.rate_profile == Profile::rate_profile()
                        && sample.incarnation != 0
                        && sample.sequence != 0
                        && sample.request_id != 0,
                    "Clock sample differs from the signer release",
                )?;
                if let Some((old, old_ref)) = &slot.clock {
                    if old.sample.incarnation == sample.incarnation
                        && old.sample.sequence == sample.sequence
                    {
                        check(&reference == old_ref, "conflicting signer clock sample")?;
                        return Ok(());
                    }
                    check(
                        (sample.incarnation, sample.sequence)
                            > (old.sample.incarnation, old.sample.sequence)
                            && sample.as_of_tick_us >= old.sample.as_of_tick_us,
                        "signer clock delivery regressed",
                    )?;
                }
                host.allow(id, &reference)?;
                slot.clock = Some((clock, reference));
            }
            SignerInput::FinalizedL1 { block, block_ref } => {
                let normalized: Value =
                    serde_json::from_slice(&reference_bytes(&host.root, &block_ref)?)?;
                let verified = block.verified_block();
                check(
                    block.reader() == l1_reader_name(reader)
                        && (&normalized == verified
                            || (normalized["gateway_reader"] == block.reader()
                                && &normalized["verified_block"] == verified)),
                    "signer L1 artifact differs from the named driver read",
                )?;
                let identity = L1BlockRef {
                    height: block.height(),
                    hash: Hash32::new(fixed_hash(&verified["hash"])?),
                };
                host.allow(id, &block_ref)?;
                let received = SignerBlock {
                    identity,
                    reference: block_ref,
                    latest_control: latest_control(verified)?,
                };
                if let Some(previous) = slot.blocks.get(&block.height()) {
                    check(
                        previous.identity == received.identity
                            && previous.reference == received.reference,
                        "conflicting signer L1 read",
                    )?;
                } else {
                    slot.blocks.insert(block.height(), received);
                }
            }
            SignerInput::DeliveryView(view) => {
                check(view.reader == reader, "RS03 view belongs to another signer")?;
                let produced = (at.produced_tick_us, at.producer_seq);
                if slot.view_at.is_none_or(|previous| previous < produced) {
                    slot.allow_view(&mut host, id, reader, &view)?;
                    slot.delivery = Some(*view);
                    slot.view_at = Some(produced);
                }
            }
            SignerInput::PublisherPath(path) => {
                let evidence: Value = serde_json::from_slice(&host.allow(id, &path.evidence_ref)?)?;
                check(
                    evidence["run_id"] == poc_types::hex(self.cfg.run_id.as_bytes())
                        && evidence["publisher_id"] == path.publisher_id
                        && evidence["endpoint_id"] == path.endpoint_id
                        && evidence["detail"]["region"] == path.region.get()
                        && evidence["detail"]["ready"] == path.ready
                        && evidence["delivery"]["delivered_tick_us"] == path.observed_tick_us
                        && path.observed_tick_us <= at.produced_tick_us,
                    "Publisher path differs from the RS02 observation",
                )?;
                if path.ready {
                    let endpoint: FileRef =
                        serde_json::from_value(evidence["detail"]["endpoint_ref"].clone())?;
                    let receipt: Value = serde_json::from_slice(&host.allow(id, &endpoint)?)?;
                    check(
                        receipt["run_id"] == evidence["run_id"]
                            && receipt["publisher_id"] == path.publisher_id
                            && receipt["endpoint_id"] == path.endpoint_id
                            && receipt["service_generation"] == evidence["service_generation"]
                            && receipt["basis"] == evidence["detail"]["probe"]
                            && receipt["basis"]["kind"] == "publisher_submit_path_probe",
                        "probe did not use the bound Publisher submit endpoint",
                    )?;
                }
                slot.publisher_paths.push(path);
            }
            SignerInput::ClosedProbe {
                region,
                round,
                report_ref,
                available,
            } => {
                let index = usize::from(region.get());
                if slot.probe_floors[index].is_some_and(|old| {
                    old > round || (old == round && available && slot.probes[index].is_none())
                }) {
                    return Ok(());
                }
                let raw = reference_bytes(&host.root, &report_ref)?;
                if available {
                    check_closed_probe(&self.cfg, self.config_hash, at, region, round, &raw)?;
                }
                host.allow(id, &report_ref)?;
                let notice = envelope(
                    host.next_trace_seq()?,
                    self.cfg.run_id,
                    at,
                    id,
                    "probe-round",
                    "ClosedProbe",
                    report_ref.clone(),
                    if available {
                        TraceOutcome::Committed
                    } else {
                        TraceOutcome::Wait
                    },
                );
                let event = if available {
                    host.force.probe_event(
                        notice,
                        id as u8,
                        self.cfg.probe_origin_us,
                        region,
                        round,
                        self.cfg.registry,
                        &raw,
                    )
                } else {
                    checked(force::Event::delivered(
                        notice,
                        Some(id as u8),
                        force::Input::ProbeUnavailable {
                            region,
                            round: Some(round),
                        },
                    ))?
                };
                checked(
                    host.force
                        .observe_for_shared_slot(&force_config(&self.cfg), event),
                )?;
                if !available
                    || slot.probe_floors[index] != Some(round)
                    || slot.probes[index].is_some()
                {
                    slot.probes[index] = available.then_some((round, report_ref));
                }
                slot.probe_floors[index] = Some(round);
            }
            SignerInput::AnchorPath(reference) => {
                check(
                    slot.anchor_produced.get(&reference.path) == Some(&reference.sha256),
                    "anchor path was not produced from this signer's committed regional observation",
                )?;
                let path: AnchorPath =
                    serde_json::from_slice(&reference_bytes(&host.root, &reference)?)?;
                check(
                    path.reader == reader
                        && path.observed_tick_us <= at.produced_tick_us
                        && path.observed_tick_us < path.valid_until_us,
                    "anchor path belongs to another signer or time",
                )?;
                host.allow(id, &path.source_ref)?;
                host.allow(id, &reference)?;
                let region = usize::from(path.region.get());
                if slot.anchor[region].as_ref().is_none_or(|(old, _)| {
                    old.observed_tick_us < path.observed_tick_us
                        || (old.observed_tick_us == path.observed_tick_us
                            && old.ready
                            && !path.ready)
                }) {
                    slot.anchor[region] = Some((path, reference));
                }
            }
        }
        let receipt = host.save(
            id,
            "received",
            &json!({
                "kind": "received", "reader": reader, "delivery": at, "input": source,
            }),
        )?;
        slot.received.insert(at.event_id, identity);
        slot.pending_receipts.push(receipt);
        slot.last_receipt = at.delivered_tick_us;
        slot.needs_observation = true;
        Ok(())
    }

    /// Observe the state immediately after the signer's own GFR delivery wave.
    /// A replayer blocked strictly after the verified tip may still observe that tip.
    pub(crate) fn observe(
        &mut self,
        at: Delivery,
        reader: ReaderId,
        state: &PublicReplayState,
        replay_ref: Option<&FileRef>,
        wait: Option<&Wait>,
        l1: &SuiteL1,
    ) -> PortResult<Vec<GovernanceOutput>> {
        let id = signer_id(reader)?;
        let slot = &mut self.readers[id];
        check(
            at.delivered_tick_us >= slot.last_receipt
                && at.produced_tick_us <= at.delivered_tick_us,
            "observation precedes a local signer arrival",
        )?;
        check(
            &state.config == self.cfg.public && state.espresso_source == self.cfg.espresso_source,
            "signer replay belongs to another profile",
        )?;
        let identity = (at.producer_seq, at.produced_tick_us, replay_ref.cloned());
        if let Some(previous) = slot.observations.get(&at.event_id) {
            check(
                previous == &identity,
                "conflicting delivery for signer observation",
            )?;
            return Ok(Vec::new());
        }

        let mut host = self.host.borrow_mut();
        let g_source = if let Some(pc) = &state.pc {
            let source = replay_ref
                .ok_or_else(|| problem("current signer GFR commit reference required"))?;
            let raw: Value = serde_json::from_slice(&reference_bytes(&host.root, source)?)?;
            bind_replay(&raw, reader, pc, state.branch)?;
            host.allow(id, source)?;
            source.clone()
        } else {
            host.save(id, "genesis", &state.genesis)?
        };
        let mut hashes = vec![state.genesis.native_hash];
        hashes.extend(state.entries.iter().map(|row| row.block.native_hash));
        let head = state
            .genesis
            .anchor
            .block
            .height
            .checked_add(u64::try_from(state.entries.len())?)
            .ok_or_else(|| problem("signer G height overflow"))?;
        let g = host.save(
            id,
            "g-prefix",
            &NativePrefix {
                version: 1,
                genesis_height: state.genesis.anchor.block.height,
                hashes,
                source_ref: g_source.clone(),
            },
        )?;
        let (duty, halted_at) = projected_duty(state);
        let tail = host.save(
            id,
            "tail",
            &TailMaterial {
                duty,
                pc: state.pc.clone(),
                halted_at,
            },
        )?;
        let l1_tip = slot
            .delivery
            .as_ref()
            .and_then(|view| view.verified_l1.clone());
        let advertised_l1 = slot.blocks.last_key_value().map(|(_, latest)| {
            l1_tip
                .as_ref()
                .filter(|tip| tip.block == latest.identity)
                .cloned()
                .unwrap_or_else(|| L1Tip {
                    block: latest.identity.clone(),
                    prefix_ref: latest.reference.clone(),
                })
        });
        let order = slot.order.tip().and_then(|(q, theta)| {
            Some(EspressoTip {
                q,
                theta_us: theta.0,
                prefix_ref: slot.espresso_refs.get(&q)?.clone(),
            })
        });
        let control = l1_tip.as_ref().and_then(|tip| {
            slot.blocks
                .range(..=tip.block.height)
                .rev()
                .find_map(|(_, item)| item.latest_control.clone())
        });
        let pending = control
            .as_ref()
            .is_some_and(|control| !covers(state.pc.as_ref(), &control.at));
        let policy_basis = projected_policy(&self.policy, state);
        let anchors = l1_tip.as_ref().map_or([None, None, None], |tip| {
            std::array::from_fn(|region| {
                let (path, reference) = slot.anchor[region].as_ref()?;
                (path.ready
                    && path.branch == state.branch
                    && at.delivered_tick_us < path.valid_until_us
                    && path.l1.height <= tip.block.height
                    && slot
                        .blocks
                        .get(&path.l1.height)
                        .is_some_and(|seen| seen.identity == path.l1))
                .then(|| (reference.clone(), path.valid_until_us))
            })
        });
        let anchor_expiry = anchors.iter().flatten().map(|(_, expires)| *expires).min();
        let history = l1_tip
            .as_ref()
            .map(|tip| {
                let anchor_ready_refs = anchors
                    .clone()
                    .map(|anchor| anchor.map(|(reference, _)| reference));
                host.save(
                    id,
                    "policy",
                    &HistoryMaterial {
                        basis: PolicyBasis {
                            order: self.policy.resume_region_order,
                            ..policy_basis
                        },
                        pc: state.pc.clone(),
                        branch: state.branch,
                        l1: tip.block.clone(),
                        on_chain_request: control.as_ref().map_or(0, |row| row.request),
                        on_chain_seq: control.as_ref().map_or(0, |row| row.sequence),
                        public_control_pending: pending,
                        anchor_ready_refs,
                    },
                )
            })
            .transpose()?;
        host.allow(id, &self.cfg.policy_history_ref)?;
        let budget = quote(&mut host, id, at.delivered_tick_us, l1)?;
        let budget_ref = budget
            .as_ref()
            .map(|value| host.save(id, "budget", value))
            .transpose()?;
        let mut missing = Vec::new();
        if l1_tip.is_none() || l1_tip != advertised_l1 {
            missing.push("L1_PREFIX".to_owned());
        }
        if slot.clock.is_none() {
            missing.push("CLOCK_SAMPLE".to_owned());
        }
        let ordered = order.as_ref().is_some_and(|tip| {
            slot.advertised_order.as_ref() == Some(tip)
                && state.pc.as_ref().is_some_and(|pc| {
                    pc.key_us == tip.theta_us
                        && pc.kind == ReplayKind::Espresso
                        && pc.index == ReplayIndex::Espresso(tip.q)
                })
        });
        if !ordered {
            missing.push("ESPRESSO_REPLAY_PREFIX".into());
            if let Some(wait) = wait.filter(|value| value.reader == reader) {
                missing.extend(wait.missing.iter().cloned());
            }
        }
        let gprime = slot
            .delivery
            .as_ref()
            .and_then(|view| {
                let l1 = view.verified_l1.as_ref()?;
                Some(json!({"reader": reader, "inbox_cursor": view.inbox_cursor,
                "cursor_written_at": view.cursor_written_at, "l1": l1}))
            })
            .map(|evidence| host.save(id, "inbox", &evidence))
            .transpose()?;
        let force_history =
            history
                .as_ref()
                .map(|_| {
                    host.save(id, "force-policy", &json!({
            "basis": policy_basis, "branch": state.branch, "pc": state.pc,
            "policy_source_ref": self.cfg.policy_history_ref, "replay_ref": g_source,
        }))
                })
                .transpose()?;
        let trace_seq = host.next_trace_seq()?;
        let receipt = host.save(id, "observation", &json!({
            "kind": "live_signer_observation", "trace_seq": trace_seq,
            "reader": reader, "delivery": at, "input_receipts": slot.pending_receipts,
            "l1": l1_tip, "advertised_l1": advertised_l1, "ordering": order,
            "advertised_ordering": slot.advertised_order, "replay_ref": g_source, "g_prefix_ref": g,
            "tail_ref": tail, "history_ref": history, "force_history_ref": force_history,
            "policy_source_ref": self.cfg.policy_history_ref, "gprime_ref": gprime,
            "clock_ref": slot.clock.as_ref().map(|(_, file)| file),
            "d_prefix_ref": slot.delivery.as_ref().and_then(|view| view.d.as_ref()).map(|d| &d.prefix_ref),
            "pending_jobs_ref": slot.delivery.as_ref().and_then(|view| view.pending_jobs_ref.as_ref()),
            "budget_ref": budget_ref, "missing": missing,
        }))?;
        let observation = SignerObservation {
            signer_id: id as u8,
            delivered_event: envelope(
                trace_seq,
                self.cfg.run_id,
                at,
                id,
                "live-signer",
                "SignerObservation",
                receipt.clone(),
                if missing.is_empty() {
                    TraceOutcome::Committed
                } else {
                    TraceOutcome::Wait
                },
            ),
            clock_sample_and_lease_ref: slot
                .clock
                .as_ref()
                .map_or_else(|| receipt.clone(), |(_, file)| file.clone()),
            l1_advertised: advertised_l1,
            l1_verified: l1_tip.clone(),
            espresso_advertised: slot.advertised_order.clone(),
            espresso_verified: order.clone(),
            replay_pc: state.pc.clone(),
            tail_ref: tail,
            branch: state.branch,
            cid: match duty {
                force::Duty::Next { cid, .. } => Some(cid),
                _ => None,
            },
            g_head_ref: g,
            gprime_head_ref: gprime.unwrap_or_else(|| receipt.clone()),
            d_head_ref: slot
                .delivery
                .as_ref()
                .and_then(|view| view.d.as_ref())
                .map_or_else(|| receipt.clone(), |tip| tip.prefix_ref.clone()),
            q: order.as_ref().map(|tip| tip.q),
            theta_us: order.as_ref().map(|tip| tip.theta_us),
            x_begin_us: None,
            x_progress_us: None,
            probe_round_refs: slot
                .probes
                .iter()
                .flatten()
                .map(|(_, file)| file.clone())
                .collect(),
            history_policy_ref: history.clone().unwrap_or(receipt),
            submission_budget_ref: budget_ref.clone(),
            missing,
        };

        let physical = slot.physical_rows(state, at.delivered_tick_us);
        let force_event = checked(force::Event::observation(
            observation.clone(),
            force::Observed {
                duty,
                next_height: head
                    .checked_add(1)
                    .ok_or_else(|| problem("next G height overflow"))?,
                history: force_history
                    .as_ref()
                    .map(|reference| {
                        decode_sha(&reference.sha256).map(|hash| (Hash32::new(hash), policy_basis))
                    })
                    .transpose()?,
                on_chain_request: control.as_ref().map_or(0, |row| row.request),
                on_chain_seq: control.as_ref().map_or(0, |row| row.sequence),
                public_control_pending: pending,
                // RS04 computes the recovery reason from the exact G/D bytes and arbitrates priority.
                resume_reason: false,
                clock: slot
                    .clock
                    .as_ref()
                    .map(|(clock, _)| (clock.sample.clone(), clock.received_us)),
                budget: budget_ref.zip(budget),
                physical,
            },
        ))?;
        checked(
            host.force
                .observe_for_shared_slot(&force_config(&self.cfg), force_event),
        )?;
        drop(host);
        let delivery = slot.delivery.clone().map(Box::new);
        let paths = slot.publisher_paths.clone();
        let outputs = self.step(
            at,
            GovernanceInput::Signer {
                observation: Box::new(observation),
                delivery,
                publisher_paths: paths,
            },
            l1,
        )?;
        let reader = &mut self.readers[id];
        reader.observations.insert(at.event_id, identity);
        reader.publisher_paths.clear();
        reader.pending_receipts.clear();
        reader.needs_observation = false;
        reader.anchor_expiry = anchor_expiry;
        reader.anchor_basis = Some((state.branch, g_source));
        Ok(outputs)
    }

    /// Call after staging each tick's released events, then re-observe these
    /// readers at their own committed GFR positions before a committee poll.
    pub(crate) fn set_signer_running(&mut self, reader: ReaderId, running: bool) -> PortResult<()> {
        let id = signer_id(reader)?;
        let mut host = self.host.borrow_mut();
        if host.signer_running[id] != running {
            host.signer_running[id] = running;
            self.readers[id].clock = None;
            self.readers[id].needs_observation = running;
        }
        Ok(())
    }

    pub(crate) fn needs_observation(&self, now_us: u64) -> Vec<ReaderId> {
        let running = self.host.borrow().signer_running;
        RECIPIENTS
            .into_iter()
            .zip(&self.readers)
            .zip(running)
            .filter_map(|((reader, state), online)| {
                (online && (state.needs_observation
                    || state.anchor_expiry.is_some_and(|expiry| now_us >= expiry)))
                .then_some(reader)
            })
            .collect()
    }

    pub(crate) fn poll(&mut self, at: Delivery, l1: &SuiteL1) -> PortResult<Vec<GovernanceOutput>> {
        let unsettled = self.needs_observation(at.delivered_tick_us);
        if !unsettled.is_empty() {
            let host = self.host.borrow();
            let reference = host.save_artifact(
                "waiting-for-observation",
                &json!({
                    "kind": "live_join_wait", "delivery": at, "readers": unsettled,
                }),
            )?;
            return Ok(vec![
                GovernanceOutput::Evidence(reference),
                GovernanceOutput::WakeAt(at.delivered_tick_us.saturating_add(100_000)),
            ]);
        }
        self.step(at, GovernanceInput::Poll, l1)
    }

    pub(crate) fn enqueue_receipt(
        &mut self,
        at: Delivery,
        receipt: L1EnqueueReceipt,
        l1: &SuiteL1,
    ) -> PortResult<Vec<GovernanceOutput>> {
        self.step(at, GovernanceInput::EnqueueReceipt(receipt), l1)
    }

    /// The Hub supplies the actual Mine/Finalize result from the unique gateway.
    pub(crate) fn transaction(
        &mut self,
        at: Delivery,
        tx: L1Transaction,
        source: DriverReceipt<'_>,
        l1: &SuiteL1,
    ) -> PortResult<Vec<GovernanceOutput>> {
        if tx.lane != L1Lane::Governance {
            return Ok(Vec::new());
        }
        let verified_block = match (source, tx.stage) {
            (DriverReceipt::Included(block), L1Stage::Included) => block,
            (DriverReceipt::Finalized(block), L1Stage::Finalized)
                if block.height() == tx.block.height =>
            {
                block.verified_block()
            }
            _ => return Err(problem("unverified driver transaction stage")),
        };
        let index = usize::try_from(tx.transaction_index)?;
        let raw = &verified_block["header_and_transactions"]["transactions"][index];
        let receipt: Value =
            serde_json::from_slice(&reference_bytes(&self.host.borrow().root, &tx.receipt_ref)?)?;
        check(
            raw["hash"] == hex(tx.tx_hash.as_bytes())
                && raw["from"] == l1.config.submitter
                && raw["nonce"] == format!("{:#x}", tx.nonce)
                && receipt == verified_block["receipts"][index]
                && !receipt.is_null()
                && tx.block.height
                    <= match tx.stage {
                        L1Stage::Included => l1.included_slot,
                        L1Stage::Finalized => l1.finalized_slot,
                    },
            "transaction receipt, nonce or stage differs from committed driver history",
        )?;
        self.host.borrow_mut().transaction = Some((tx.clone(), verified_block.clone()));
        let result = self.step(at, GovernanceInput::Transaction(tx), l1);
        self.host.borrow_mut().transaction = None;
        result
    }

    pub(crate) fn control_applied(
        &mut self,
        at: Delivery,
        commit: &GCommit,
        record: &RecordDelivery,
        l1: &SuiteL1,
    ) -> PortResult<Vec<GovernanceOutput>> {
        let rec = record.record();
        check(
            commit.reader == ReaderId::GfrA && commit.position == rec.position,
            "control position is not the authority GFR commit",
        )?;
        if !matches!(rec.position.kind, ReplayKind::Resume | ReplayKind::Force) {
            return Ok(Vec::new());
        }
        let poc_viewer_gfr::InputRef::L1(control) = &rec.input_ref else {
            return Err(problem("control commit has no public L1 input"));
        };
        check(
            rec.position.index == ReplayIndex::L1(control.position)
                && rec.position.kind == control.kind,
            "control commit has a different public input",
        )?;
        let raw: Value = serde_json::from_slice(&reference_bytes(
            &self.host.borrow().root,
            &commit.replay_ref,
        )?)?;
        bind_replay(&raw, ReaderId::GfrA, &commit.position, commit.after_branch)?;
        check(
            raw["record_id"] == json!(record.id())
                && raw["branch_before"] == commit.before_branch
                && (commit.before_branch == commit.after_branch
                    || commit.before_branch.checked_add(1) == Some(commit.after_branch)),
            "control archive differs from the committed record",
        )?;
        let applied = commit.after_branch != commit.before_branch;
        self.host.borrow_mut().replay = Some((
            commit.replay_ref.clone(),
            ControlReplay {
                position: commit.position.clone(),
                applied,
            },
        ));
        let result = self.step(
            at,
            GovernanceInput::ControlApplied {
                position: control.position,
                replay_ref: commit.replay_ref.clone(),
            },
            l1,
        );
        self.host.borrow_mut().replay = None;
        if result.is_ok() && applied {
            self.host
                .borrow_mut()
                .force
                .advance_shared_branch_floor(commit.after_branch);
        }
        result
    }

    fn step(
        &mut self,
        at: Delivery,
        input: GovernanceInput,
        l1: &SuiteL1,
    ) -> PortResult<Vec<GovernanceOutput>> {
        check(
            l1.config.config_ref == hex(self.config_hash.as_bytes())
                && Rc::ptr_eq(&l1.signing, &self.signing),
            "different Authority driver",
        )?;
        self.host.borrow_mut().nonce = l1
            .lane_available(L1Lane::Governance)
            .then_some(l1.next_nonce);
        self.committee.step(at, input)
    }
}

impl HostState {
    fn next_trace_seq(&mut self) -> PortResult<u64> {
        self.trace_seq = self
            .trace_seq
            .checked_add(1)
            .ok_or_else(|| problem("governance trace sequence overflow"))?;
        Ok(self.trace_seq)
    }

    fn allow(&mut self, id: usize, reference: &FileRef) -> PortResult<Vec<u8>> {
        let bytes = reference_bytes(&self.root, reference)?;
        let prior = self.allowed[id]
            .entry(reference.path.clone())
            .or_insert_with(|| reference.sha256.clone());
        check(
            *prior == reference.sha256,
            "signer artifact path changed identity",
        )?;
        Ok(bytes)
    }

    fn save(&mut self, id: usize, label: &str, value: &impl Serialize) -> PortResult<FileRef> {
        let reference = self.save_artifact(&format!("signer-{id}-{label}"), value)?;
        self.allow(id, &reference)?;
        Ok(reference)
    }

    fn save_artifact(&self, label: &str, value: &impl Serialize) -> PortResult<FileRef> {
        let bytes = serde_json::to_vec(value)?;
        let sha256 = poc_types::hex(&Sha256::digest(&bytes));
        let path = format!("live-governance/{label}-{sha256}.json");
        let filename = self.root.join(&path);
        match fs::read(&filename) {
            Ok(existing) => check(existing == bytes, "signer evidence content changed")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                durable_file(&filename, &bytes)?
            }
            Err(error) => return Err(error.into()),
        }
        Ok(FileRef { path, sha256 })
    }
}

#[derive(Deserialize)]
struct L1PrefixLink {
    reader: ReaderId,
    block: L1BlockRef,
    input_ref: FileRef,
    previous: Option<FileRef>,
}

impl Signer {
    fn new(reader: ReaderId, cfg: &LiveConfig<'_>) -> PortResult<Self> {
        Ok(Self {
            order: checked(ReaderState::with_capacity(
                cfg.espresso_source.clone(),
                l1_reader_name(reader).as_bytes().to_vec(),
                cfg.capacity,
            ))?,
            espresso_refs: BTreeMap::new(),
            advertised_order: None,
            clock: None,
            blocks: BTreeMap::new(),
            delivery: None,
            view_at: None,
            publisher_paths: Vec::new(),
            probes: [None, None, None],
            probe_floors: [None; 3],
            anchor: [None, None, None],
            anchor_produced: BTreeMap::new(),
            anchor_basis: None,
            last_receipt: 0,
            observations: BTreeMap::new(),
            received: BTreeMap::new(),
            pending_receipts: Vec::new(),
            needs_observation: false,
            anchor_expiry: None,
            physical: BTreeSet::new(),
        })
    }

    fn allow_view(
        &self,
        host: &mut HostState,
        id: usize,
        reader: ReaderId,
        view: &DeliveryView,
    ) -> PortResult<()> {
        if let Some(tip) = &view.verified_l1 {
            let mut expected = tip.block.height;
            let mut link = tip.prefix_ref.clone();
            let mut links = Vec::new();
            loop {
                let file: L1PrefixLink =
                    serde_json::from_slice(&reference_bytes(&host.root, &link)?)?;
                check(
                    file.reader == reader
                        && file.block.height == expected
                        && self.blocks.get(&expected).is_some_and(|stored| {
                            stored.identity == file.block && stored.reference == file.input_ref
                        })
                        && (expected != tip.block.height || tip.block == file.block),
                    "RS03 L1 prefix is not bound to the signer's named driver read",
                )?;
                if host.allowed[id].get(&link.path) == Some(&link.sha256) {
                    break;
                }
                links.push(link);
                match file.previous {
                    Some(previous) if expected != 0 => {
                        expected -= 1;
                        link = previous;
                    }
                    None if expected == 0 => break,
                    _ => return Err(problem("truncated RS03 L1 prefix")),
                }
            }
            for reference in links {
                host.allow(id, &reference)?;
            }
        }
        if let Some(tip) = &view.d {
            let mut remaining = tip.height;
            let mut link = tip.prefix_ref.clone();
            let mut links = Vec::new();
            loop {
                let prefix: resume::policy::prefix::DerivedPrefix =
                    serde_json::from_slice(&reference_bytes(&host.root, &link)?)?;
                check(prefix.reader == reader, "wrong-reader RS03 D dependency")?;
                if host.allowed[id].get(&link.path) == Some(&link.sha256) {
                    break;
                }
                links.push(link);
                let count = u64::try_from(prefix.rows.len())?;
                remaining = remaining
                    .checked_sub(count)
                    .ok_or_else(|| problem("oversized RS03 D dependency"))?;
                match (prefix.previous, prefix.genesis) {
                    (Some(previous), None) if count > 0 => link = previous,
                    (None, Some(genesis)) if remaining == genesis.anchor.block.height => break,
                    _ => return Err(problem("truncated RS03 D prefix")),
                }
            }
            for reference in links {
                host.allow(id, &reference)?;
            }
        }
        for reference in [
            &view.pending_jobs_ref,
            &view.l1_write_ready_ref,
            &view.batcher_ready_ref,
            &view.certifier_ready_ref,
            &view.da_ready_ref,
        ]
        .into_iter()
        .flatten()
        {
            host.allow(id, reference)?;
        }
        Ok(())
    }

    fn physical_rows(&mut self, state: &PublicReplayState, tick: u64) -> Vec<force::Physical> {
        state
            .entries
            .iter()
            .filter_map(|row| {
                let GlobalSource::Regional(key) = row.source else {
                    return None;
                };
                if row.block.physical_digest != Some(key.block_hash) {
                    return None;
                }
                let q = state.publications.results.get(&key)?.q_avail?;
                let available = self.order.read(q).ok()?;
                let branch = state
                    .selected
                    .values()
                    .find(|plan| plan.cid == key.cid)?
                    .plan
                    .session
                    .beta;
                let position = encode_position(&row.position).ok()?;
                self.physical
                    .insert((key.cid, key.block_hash, poc_types::hex(&position)))
                    .then(|| force::Physical {
                        branch,
                        result: key,
                        native_hash: row.block.native_hash,
                        available: force::Tip {
                            q,
                            theta_us: available.proposal.theta_us.0,
                        },
                        accepted: row.position.clone(),
                        qualified_at_us: tick,
                    })
            })
            .collect()
    }
}

fn signer_id(reader: ReaderId) -> PortResult<usize> {
    RECIPIENTS
        .iter()
        .position(|&candidate| candidate == reader)
        .ok_or_else(|| problem("unknown governance recipient"))
}

fn force_config<'a>(cfg: &LiveConfig<'a>) -> force::Config<'a> {
    force::Config {
        public: cfg.public,
        expiry_us: cfg.expiry_us,
        grace_us: cfg.grace_us,
    }
}

fn latest_control(block: &Value) -> PortResult<Option<ChainControl>> {
    let events = block["events"]
        .as_array()
        .ok_or_else(|| problem("verified driver block has no events"))?;
    let mut latest = None;
    for row in events {
        let kind = match row["event"].as_str() {
            Some("force") => ReplayKind::Force,
            Some("resume") => ReplayKind::Resume,
            _ => continue,
        };
        let number = |part: &Value| {
            part.as_u64()
                .ok_or_else(|| problem("invalid normalized driver event"))
        };
        let position = &row["position"];
        let position = L1Position {
            block: number(&position["block"])?,
            tx: number(&position["tx"])?,
            log: number(&position["log"])?,
        };
        check(
            position.block == number(&block["number"])?,
            "normalized control belongs to another block",
        )?;
        let request_id = fixed_hash(&row["request_id"])?;
        check(
            request_id[..24] == [0; 24],
            "unsupported on-chain request identifier",
        )?;
        let key_us = number(&row["act"])?
            .checked_mul(SECOND)
            .ok_or_else(|| problem("public activation overflow"))?;
        latest = Some(ChainControl {
            at: ReplayPosition {
                key_us,
                kind,
                index: ReplayIndex::L1(position),
            },
            request: u64::from_be_bytes(request_id[24..].try_into().expect("fixed width")),
            sequence: number(&row["seq"])?,
        });
    }
    Ok(latest)
}

fn fixed_hash(value: &Value) -> PortResult<[u8; 32]> {
    Ok(decode_fixed(
        value
            .as_str()
            .ok_or_else(|| problem("missing driver hash"))?,
        "driver hash",
    )?)
}

fn bind_replay(
    raw: &Value,
    reader: ReaderId,
    position: &ReplayPosition,
    branch: u64,
) -> PortResult<()> {
    check(
        raw["reader"] == json!(reader)
            && raw["position"] == poc_types::hex(&checked(encode_position(position))?)
            && raw["branch_after"] == branch,
        "raw GFR record differs from this reader's committed position",
    )
}

fn covers(current: Option<&ReplayPosition>, expected: &ReplayPosition) -> bool {
    current.is_some_and(|pc| compare_positions(pc, expected).is_ok_and(|order| order.is_ge()))
}

fn projected_duty(state: &PublicReplayState) -> (force::Duty, Option<ReplayPosition>) {
    match &state.tail {
        Tail::Next(desc) => (force::Duty::Next {
            cid: desc.cid, region: desc.plan.region, h_min: desc.plan.window.h_min, h_max: desc.plan.window.h_max,
            assignment_key_us: state.records.iter().rev().find(|record| record.events.iter().any(|event|
                matches!(&event.body, LifecycleBody::SessionAssigned { descriptor } if descriptor.cid == desc.cid)))
                .map_or(0, |record| record.position.key_us),
        }, None),
        Tail::Pending(boundary) => (force::Duty::Pending {
            no_eligible_plan: true, source: boundary.input.source_region,
        }, None),
        Tail::Halt { .. } => (force::Duty::Halt, state.records.iter().rev().find_map(|record|
            record.effects.iter().any(|effect| matches!(effect, poc_viewer_gfr::ReplayEffect::Duty {
                after: Tail::Halt { .. }, ..
            })).then_some(record.position.clone()))),
    }
}

fn projected_policy(policy: &PolicyHistory, state: &PublicReplayState) -> PolicyBasis {
    let active = state.policies.get(&state.branch);
    PolicyBasis {
        authorized_mask: policy.initial.administrative_mask,
        proposer_mask: policy.initial.administrative_mask,
        active_mask: active.map_or(policy.initial.enabled_mask, |row| row.policy.enabled_mask),
        order: active.map_or(policy.initial.order, |row| row.policy.order),
        floor: active.map_or(state.l1_floor, |row| row.floor),
    }
}

fn valid_policy(mask: u8, order: [u8; 3], floor: u64) -> PortResult<()> {
    let [a, b, c] = order;
    checked(RegionalPolicy::from_parts([mask, a, b, c], floor))?;
    Ok(())
}

fn quote(
    host: &mut HostState,
    id: usize,
    tick: u64,
    l1: &SuiteL1,
) -> PortResult<Option<SubmissionBudget>> {
    let next = l1
        .included_slot
        .checked_add(1)
        .ok_or_else(|| problem("driver slot overflow"))?;
    let min = next
        .checked_mul(l1.config.slot_seconds)
        .and_then(|relative| relative.checked_add(l1.config.genesis_timestamp_seconds))
        .ok_or_else(|| problem("driver timestamp overflow"))?;
    let max = min
        .checked_add(l1.config.slot_seconds)
        .ok_or_else(|| problem("driver quote overflow"))?;
    let expires = min
        .checked_mul(SECOND)
        .ok_or_else(|| problem("driver quote out of range"))?;
    if !l1.lane_available(L1Lane::Governance) || tick >= expires {
        return Ok(None);
    }
    let commitment_ref = host.save(
        id,
        "driver-quote",
        &json!({
            "lane": L1Lane::Governance, "included_height": l1.included_slot,
            "finalized_height": l1.finalized_slot, "nonce": l1.next_nonce,
            "recipient": RECIPIENTS[id], "quote_tick_us": tick, "inclusion_slots": [next, next + 1],
            "slot_seconds": l1.config.slot_seconds,
            "inclusion_interval_s": [min, max],
        }),
    )?;
    Ok(Some(SubmissionBudget {
        as_of_tick_us: tick,
        broadcast_by_us: expires - 1,
        inclusion_min_s: min,
        inclusion_max_s: max,
        valid_until_us: expires,
        commitment_ref,
    }))
}

fn envelope(
    seq: u64,
    run: Hash32,
    at: Delivery,
    signer: usize,
    source: &str,
    kind: &str,
    raw_ref: FileRef,
    outcome: TraceOutcome,
) -> DeliveredEvent {
    DeliveredEvent {
        seq,
        run_id: poc_types::hex(run.as_bytes()),
        event_id: at.event_id,
        source: source.into(),
        source_seq: at.producer_seq,
        produced_us: at.produced_tick_us,
        delivered_us: at.delivered_tick_us,
        recipient: format!("signer-{signer}"),
        kind: kind.into(),
        raw_ref,
        outcome,
    }
}

fn check_closed_probe(
    config: &LiveConfig<'_>,
    config_hash: Hash32,
    at: Delivery,
    region: RegionId,
    round: u64,
    raw: &[u8],
) -> PortResult<()> {
    let report: force::ProbeReport = serde_json::from_slice(raw)?;
    check(
        report.region == region && report.round == round,
        "probe report scope changed",
    )?;
    let (closure, _) = checked(probe::verify_round(
        config.run_id,
        config_hash,
        config.probe_origin_us,
        region,
        round,
        config.registry,
        &report.requests,
        &report.replies,
    ))?;
    check(
        closure.close_us <= at.produced_tick_us,
        "probe report was released before closure",
    )
}

fn input_material(input: &SignerInput) -> Value {
    match input {
        SignerInput::Espresso(reference) => json!(["espresso", reference]),
        SignerInput::EspressoAnnounced(reference) => json!(["espresso_announced", reference]),
        SignerInput::Clock(reference) => json!(["clock", reference]),
        SignerInput::FinalizedL1 { block, block_ref } => {
            json!(["l1", block.reader(), block.height(), block_ref])
        }
        SignerInput::DeliveryView(view) => json!({
            "kind": "downstream", "reader": view.reader, "l1": view.verified_l1,
            "d": view.d.as_ref().map(|d| json!([d.height, d.native_hash, d.origin, d.post_state_root, d.prefix_ref])),
            "inbox_cursor": view.inbox_cursor, "cursor_at": view.cursor_written_at,
            "bound": view.pending_advance_bound, "bound_through": view.pending_bound_through_block,
            "jobs": view.pending_jobs_ref, "l1_write": view.l1_write_ready_ref, "batcher": view.batcher_ready_ref,
            "certifier": view.certifier_ready_ref, "da": view.da_ready_ref, "missing": view.missing,
        }),
        SignerInput::PublisherPath(path) => json!([
            "publisher_path",
            path.region,
            path.publisher_id,
            path.endpoint_id,
            path.ready,
            path.observed_tick_us,
            path.evidence_ref
        ]),
        SignerInput::ClosedProbe {
            region,
            round,
            report_ref,
            available,
        } => json!(["probe", region, round, report_ref, available]),
        SignerInput::AnchorPath(reference) => json!(["anchor", reference]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::m1_smoke::profile::PublicInputs;

    #[test]
    fn rs02_live_governance_probe_cannot_be_released_before_close() {
        let material = PublicInputs::fixture().unwrap();
        let config_hash = Hash32::new(*material.config.reference().unwrap().as_bytes());
        let config = LiveConfig {
            public: &material.config,
            registry: &material.registry,
            run_id: Hash32::new([61; 32]),
            probe_origin_us: 0,
            sequence_window_blocks: 28,
            expiry_us: 12_000_000,
            grace_us: 3_000_000,
            espresso_source: b"test order".to_vec(),
            capacity: LogCapacity::STANDARD,
            policy_history_ref: FileRef {
                path: String::new(),
                sha256: String::new(),
            },
        };
        let region = RegionId::new(0).unwrap();
        let round = 64;
        let requests = (0..5)
            .map(|pid| {
                probe::challenge(config.run_id, config_hash, Pid::new(pid).unwrap(), round, 0)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let close = requests[0].close_us;
        let raw = serde_json::to_vec(&force::ProbeReport {
            region,
            round,
            requests,
            replies: Vec::new(),
        })
        .unwrap();
        let released = Delivery {
            event_id: 8,
            producer_seq: 8,
            produced_tick_us: close,
            delivered_tick_us: close + 10_000,
            causal_wave: 0,
        };
        assert!(check_closed_probe(&config, config_hash, released, region, round, &raw).is_ok());
        let premature = Delivery {
            produced_tick_us: close - 1,
            ..released
        };
        assert!(check_closed_probe(&config, config_hash, premature, region, round, &raw).is_err());
    }

    #[test]
    fn rs02_live_governance_delivery_order_is_not_event_id_order() {
        let run = Hash32::new([17; 32]);
        let make = |seq, event_id, tick| {
            envelope(
                seq,
                run,
                Delivery {
                    event_id,
                    producer_seq: event_id,
                    produced_tick_us: 0,
                    delivered_tick_us: tick,
                    causal_wave: 0,
                },
                1,
                "source",
                "observed",
                FileRef {
                    path: "canonical/source".into(),
                    sha256: "00".repeat(32),
                },
                TraceOutcome::Committed,
            )
        };
        let first = make(4, 10, 11);
        let second = make(5, 9, 12);
        assert!(first.seq < second.seq);
        assert_eq!((first.event_id, second.event_id), (10, 9));
        assert_eq!((first.source_seq, second.source_seq), (10, 9));
        assert_eq!(second.recipient, "signer-1");
    }
}
