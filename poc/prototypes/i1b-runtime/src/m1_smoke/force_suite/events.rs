//! Host bindings for the existing FS02 reducer and the real Authority codec.

use super::{
    config::{InitialPolicy, sha},
    evidence::{Evidence, from_path},
    governance as gov,
    policy::PolicyBasis,
    request::{Inclusion, Payload, PreparedTx, Signature, Stage},
    types::{
        ClockSample, EspressoTip, FileRef, GovernanceAction, L1Enqueue, L1Lane, L1Tip,
        SignerObservation, SubmissionBudget, TraceOutcome,
    },
};
use crate::{
    Id, Profile,
    m1_smoke::{
        M1Result, check, checked,
        l1::{Port, Reader, SuiteL1},
        problem,
        profile::{PublicInputs, SECOND, SOURCE},
        public::{Public, receive_ordering},
        worker::durable_file,
    },
};
use batch_services::crypto::{decode_fixed, decode_hex, hex, recover_signer};
use poc_types::domain::{
    Hash32, L1Position, LifecycleBody, PublicConfig, RegionId, RegistryRecord, ReplayIndex,
    ReplayKind, ReplayPosition,
};
use poc_viewer_gfr::{
    GlobalSource, InputRef, PublicReplayState, ReplayRecord, ReplayState, ReplayStatus, Tail,
    compare_positions,
};
use serde::Serialize;
use serde_json::{Value, json};
use sim_espresso::{FinalizedBlock, FinalizedLogReader, ReaderState};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) const SIGN_DELAY_US: u64 = 10_000;
pub(crate) const SEND_DELAY_US: u64 = 10_000;

struct Authority(Rc<RefCell<Port>>);

impl Authority {
    fn call(&self, command: Value) -> Result<Value, &'static str> {
        let answer = self
            .0
            .borrow_mut()
            .step(command)
            .map_err(|_| "AUTHORITY_PORT_IO")?;
        answer.get("value").cloned().ok_or("AUTHORITY_PORT_REJECT")
    }

    fn prepare(
        &self,
        nonce: u64,
        request: Payload,
        signatures: &[&Signature],
    ) -> M1Result<PreparedTx> {
        let signers: Vec<_> = signatures
            .iter()
            .map(|proof| signature_row(request, proof))
            .collect();
        let saved = checked(
            self.call(json!({"op":"prepare","request":request,"signatures":signers,"nonce":nonce})),
        )?;
        parse_prepared(&saved)
    }
}

impl gov::AuthorityCodec for Authority {
    fn digest(&self, payload: Payload) -> Result<Hash32, &'static str> {
        let answer = self.call(json!({"op":"digest","request":payload}))?;
        fixed(&answer)
            .map(Hash32::new)
            .map_err(|_| "INVALID_AUTHORITY_DIGEST")
    }

    fn sign(&self, signer: u8, payload: Payload) -> Result<Signature, &'static str> {
        let value = self.call(json!({"op":"sign","request":payload,"signer":signer}))?;
        parse_signature(&value).map_err(|_| "INVALID_AUTHORITY_SIGNATURE")
    }

    fn verify_signature(&self, payload: Payload, proof: &Signature) -> bool {
        let row = signature_row(payload, proof);
        self.call(json!({"op":"verify","request":payload,"signature":row}))
            .is_ok_and(|result| result["address"] == hex(&proof.address))
            && recover_signer(proof.digest, &proof.bytes)
                .is_ok_and(|signer| signer == proof.address)
    }

    fn verify_prepared(
        &self,
        payload: Payload,
        signatures: [&Signature; 2],
        tx: &PreparedTx,
    ) -> bool {
        self.call(
            json!({"op":"get","request_id":payload.request_id,"digest":hex(tx.digest.as_bytes())}),
        )
        .is_ok_and(|saved| {
            saved["request"] == json!(payload)
                && saved["signers"] == json!(signatures.map(|proof| signature_row(payload, proof)))
                && parse_prepared(&saved).is_ok_and(|checked| checked == *tx)
        })
    }
}

fn fixed<const N: usize>(value: &Value) -> M1Result<[u8; N]> {
    let raw = value
        .as_str()
        .ok_or_else(|| problem("missing Authority hexadecimal string"))?;
    Ok(decode_fixed(raw, "Authority wire field")?)
}

fn parse_signature(value: &Value) -> M1Result<Signature> {
    Ok(Signature {
        signer: u8::try_from(number(&value["signer"])?)?,
        address: fixed(&value["address"])?,
        digest: Hash32::new(fixed(&value["digest"])?),
        bytes: fixed::<65>(&value["signature"])?.to_vec(),
    })
}

fn signature_row(request: Payload, proof: &Signature) -> Value {
    json!({"signer":proof.signer,"address":hex(&proof.address),"digest":hex(proof.digest.as_bytes()),"signature":hex(&proof.bytes),"request":request})
}

fn parse_prepared(value: &Value) -> M1Result<PreparedTx> {
    let signatures = value["signers"]
        .as_array()
        .ok_or_else(|| problem("missing prepared signers"))?;
    check(signatures.len() == 2, "wrong prepared signers")?;
    let raw = decode_hex(
        value["raw"]
            .as_str()
            .ok_or_else(|| problem("missing prepared raw transaction"))?,
        1024 * 1024,
        "Force raw transaction",
    )?;
    let hash = Hash32::new(fixed(&value["hash"])?);
    check(
        batch_services::frame::commitment(&raw) == hash,
        "wrong prepared transaction hash",
    )?;
    Ok(PreparedTx {
        digest: Hash32::new(fixed(&value["digest"])?),
        sender: fixed(&value["caller"])?,
        nonce: number(&value["nonce"])?,
        hash,
        raw,
        signers: [
            parse_signature(&signatures[0])?.signer,
            parse_signature(&signatures[1])?.signer,
        ],
    })
}

struct Officer {
    stream: ReaderState,
    l1: Reader,
    replay: ReplayState,
    l1_tip: Option<L1Tip>,
    ordering_tip: Option<EspressoTip>,
    advertised_l1: Option<L1Tip>,
    advertised_ordering: Option<EspressoTip>,
    clock: Option<(ClockSample, u64, FileRef)>,
    seq: u64,
    observations: u64,
    on_chain_request: u64,
    on_chain_seq: u64,
    probe_refs: [Option<FileRef>; 3],
    gprime_head: Option<FileRef>,
    derived: BTreeMap<u64, (Hash32, FileRef)>,
}

pub(crate) struct Governance {
    authority: Authority,
    state: gov::State,
    readers: Vec<Officer>,
    archive: PathBuf,
    directory: PathBuf,
    run: Id,
    profile: Id,
    configured: Value,
    initial: InitialPolicy,
    public: PublicConfig,
    registry: RegistryRecord,
    grace: u64,
    prepared: BTreeSet<u64>,
    signing_due: BTreeSet<(u64, u8)>,
    resolution: BTreeSet<u64>,
    state_head: Id,
}

#[derive(Default)]
pub(crate) struct Released {
    pub sign: Vec<(u8, u64)>,
    pub prepare: Option<u64>,
    pub tx: Option<L1Enqueue>,
}

impl Governance {
    pub fn open(
        root: &Path,
        public: &Public,
        l1: &SuiteL1,
        run: Id,
        profile: Id,
        grace: u64,
        initial: InitialPolicy,
    ) -> M1Result<Self> {
        let archive = root
            .parent()
            .ok_or_else(|| problem("missing Force attempt root"))?
            .to_owned();
        let directory = root.join("governance");
        fs::create_dir(&directory)?;
        let mut readers = Vec::new();
        for id in 0..3 {
            readers.push(Officer {
                stream: checked(ReaderState::with_capacity(
                    SOURCE.to_vec(),
                    format!("signer-{id}").into_bytes(),
                    public.ordering_capacity(),
                ))?,
                l1: Reader::suite(),
                replay: public.replay.clone(),
                l1_tip: None,
                ordering_tip: None,
                advertised_l1: None,
                advertised_ordering: None,
                clock: None,
                seq: 0,
                observations: 0,
                on_chain_request: 0,
                on_chain_seq: 0,
                probe_refs: std::array::from_fn(|_| None),
                gprime_head: None,
                derived: BTreeMap::new(),
            });
        }
        let configured = json!({"authority":l1.config.authority,"caller":l1.config.submitter,"chain_id":l1.config.chain_id,
            "config_ref":l1.config.config_ref});
        save(&archive, &directory.join("authority.json"), &configured)?;
        Ok(Self {
            authority: Authority(Rc::clone(&l1.signing)),
            state: gov::State::new(Hash32::new(run), Hash32::new(profile)),
            readers,
            archive,
            directory,
            run,
            profile,
            configured,
            initial,
            public: public.inputs.config.clone(),
            registry: public.inputs.registry.clone(),
            grace,
            prepared: BTreeSet::new(),
            signing_due: BTreeSet::new(),
            resolution: BTreeSet::new(),
            state_head: [0; 32],
        })
    }

    pub fn clock(
        &mut self,
        signer: u8,
        tick: u64,
        transit_us: u64,
        lease: u64,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let officer = &mut self.readers[usize::from(signer)];
        officer.seq += 1;
        let as_of = tick.saturating_sub(transit_us);
        let profile = Profile {
            run_id: self.run,
            config_hash: self.profile,
            run_seed: 42,
            node: 100 + u32::from(signer),
            incarnation: 1,
            epsilon_us: [-500, 0, 500][usize::from(signer)],
        };
        let sample = ClockSample {
            run_id: self.run,
            node: profile.node,
            incarnation: 1,
            clock_domain: profile.clock_domain(),
            rate_profile: Profile::rate_profile(),
            request_id: officer.seq,
            sequence: officer.seq,
            as_of_tick_us: as_of,
            node_time_at_as_of_us: i64::try_from(as_of)? + profile.epsilon_us,
            uncertainty_us: profile.epsilon_us.unsigned_abs(),
            lease_end_tick_us: as_of + lease,
        };
        let row = evidence.record_at(
            as_of,
            tick,
            "signer-clock",
            &format!("signer-{signer}"),
            "ClockSampleDelivered",
            &json!({"sample":sample,"received_us":tick}),
            TraceOutcome::Committed,
        )?;
        officer.clock = Some((sample, tick, row.raw_ref));
        Ok(())
    }

    pub fn l1(
        &mut self,
        signer: u8,
        tick: u64,
        block: &Value,
        inputs: &PublicInputs,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let officer = &mut self.readers[usize::from(signer)];
        let event = evidence.record(
            tick,
            "finalized-l1",
            &format!("signer-{signer}"),
            "L1PrefixDelivered",
            block,
            TraceOutcome::Committed,
        )?;
        let header = officer.l1.receive(block, inputs)?;
        if block["events"].as_array().into_iter().flatten().any(|row| {
            matches!(
                row["event"].as_str(),
                Some("cursor_initialized" | "cursor_advanced")
            )
        }) {
            officer.gprime_head = Some(event.raw_ref.clone());
        }
        for row in block["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["event"] == "force")
        {
            officer.on_chain_seq = officer.on_chain_seq.max(number(&row["seq"])?);
            if let Some(raw) = row["request_id"].as_str() {
                let bytes: Id = decode_fixed(raw, "Force request id")?;
                if bytes[..24] == [0; 24] {
                    officer.on_chain_request = officer
                        .on_chain_request
                        .max(u64::from_be_bytes(bytes[24..].try_into()?));
                }
            }
        }
        officer.l1_tip = Some(L1Tip {
            block: header.reference(),
            prefix_ref: event.raw_ref,
        });
        Ok(())
    }

    pub fn receive_derived(
        &mut self,
        signer: u8,
        frame: &super::types::DeliveryEvent,
        tick: u64,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let role = if signer == 1 { "d-b" } else { "d-a" };
        check(
            frame.reader.as_deref() == Some(role)
                && frame.stage == super::types::DeliveryStage::DExecuted
                && frame.first == frame.last,
            "Force signer received mismatched independent D output",
        )?;
        let payload = super::config::reference_bytes(&self.archive, &frame.raw_ref)?;
        let raw: Value = serde_json::from_slice(&payload)?;
        let height = number(&raw["height"])?;
        let hash: Hash32 = serde_json::from_value(raw["native_hash"].clone())?;
        check(
            height == frame.first,
            "Force D output height differs from recorded stage",
        )?;
        evidence.record_at(
            frame.tick_us,
            tick,
            role,
            &format!("signer-{signer}"),
            "IndependentDDelivered",
            &json!({"stage":frame,"height":height,"native_hash":hash}),
            TraceOutcome::Committed,
        )?;
        let officer = &mut self.readers[usize::from(signer)];
        check(
            officer
                .derived
                .insert(height, (hash, frame.raw_ref.clone()))
                .is_none(),
            "duplicate independent D row for Force signer",
        )
    }

    pub fn advertise_l1(
        &mut self,
        signer: u8,
        tick: u64,
        block: &Value,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let event = evidence.record(
            tick,
            "finalized-l1",
            &format!("signer-{signer}"),
            "L1PrefixAdvertised",
            block,
            TraceOutcome::Committed,
        )?;
        let tip = L1Tip {
            block: poc_types::domain::L1BlockRef {
                height: number(&block["number"])?,
                hash: Hash32::new(fixed(&block["hash"])?),
            },
            prefix_ref: event.raw_ref,
        };
        self.readers[usize::from(signer)].advertised_l1 = Some(tip);
        Ok(())
    }

    pub fn espresso(
        &mut self,
        signer: u8,
        tick: u64,
        row: FinalizedBlock,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let officer = &mut self.readers[usize::from(signer)];
        let tip = (row.proposal.q, row.proposal.theta_us.0);
        let raw = checked(sim_espresso::encode_finalized(SOURCE, &row))?;
        let finalized_at = row.finalized_at_us.0;
        receive_ordering(&mut officer.stream, row, tick)?;
        let delivered = evidence.record_at(
            finalized_at,
            tick,
            "finalized-ordering",
            &format!("signer-{signer}"),
            "EspressoPrefixDelivered",
            &json!({"raw":raw,"q":tip.0,"theta_us":tip.1}),
            TraceOutcome::Committed,
        )?;
        officer.ordering_tip = Some(EspressoTip {
            q: tip.0,
            theta_us: tip.1,
            prefix_ref: delivered.raw_ref,
        });
        Ok(())
    }

    pub fn advertise_espresso(
        &mut self,
        signer: u8,
        tick: u64,
        row: &FinalizedBlock,
        evidence: &mut Evidence,
    ) -> M1Result<()> {
        let (q, theta_us) = (row.proposal.q, row.proposal.theta_us.0);
        let raw = checked(sim_espresso::encode_finalized(SOURCE, row))?;
        let delivered = evidence.record_at(
            row.finalized_at_us.0,
            tick,
            "finalized-ordering",
            &format!("signer-{signer}"),
            "EspressoPrefixAdvertised",
            &json!({"raw":raw,"q":q,"theta_us":theta_us}),
            TraceOutcome::Committed,
        )?;
        self.readers[usize::from(signer)].advertised_ordering = Some(EspressoTip {
            q,
            theta_us,
            prefix_ref: delivered.raw_ref,
        });
        Ok(())
    }

    pub fn probe(
        &mut self,
        signer: u8,
        tick: u64,
        produced: u64,
        region: RegionId,
        round: u64,
        report: &Value,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let raw = serde_json::to_vec(report)?;
        let delivery = evidence.record_at(
            produced,
            tick,
            "probe-round",
            &format!("signer-{signer}"),
            "ProbeRoundDelivered",
            report,
            TraceOutcome::Committed,
        )?;
        self.readers[usize::from(signer)].probe_refs[usize::from(region.get())] =
            Some(delivery.raw_ref.clone());
        let event =
            self.state
                .probe_event(delivery, signer, 0, region, round, &self.registry, &raw);
        self.reduce(event)
    }

    pub fn probe_unavailable(
        &mut self,
        signer: u8,
        tick: u64,
        produced: u64,
        region: RegionId,
        round: u64,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let recipient = format!("signer-{signer}");
        let row = evidence.record_at(
            produced,
            tick,
            "probe-round",
            &recipient,
            "ProbeRoundUnavailable",
            &json!({"region":region,"round":round}),
            TraceOutcome::Wait,
        )?;
        self.readers[usize::from(signer)].probe_refs[usize::from(region.get())] = None;
        let event = checked(gov::Event::delivered(
            row,
            Some(signer),
            gov::Input::ProbeUnavailable {
                region,
                round: Some(round),
            },
        ))?;
        self.reduce(event)
    }

    pub fn observe(
        &mut self,
        signer: u8,
        tick: u64,
        public: &Public,
        l1: &SuiteL1,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let officer = &mut self.readers[usize::from(signer)];
        officer.observations += 1;
        let ordinal = officer.observations;
        let prior = officer.replay.public_state().entries.len();
        if let Some((q, theta)) = officer.stream.tip() {
            let at = ReplayPosition {
                key_us: theta.0,
                kind: ReplayKind::Espresso,
                index: ReplayIndex::Espresso(q),
            };
            let advanced =
                public.advance_reader(&officer.replay, &officer.stream, &officer.l1, &at)?;
            check(
                !matches!(
                    advanced.status,
                    ReplayStatus::Reject(_) | ReplayStatus::UnsupportedControl { .. }
                ),
                format!("signer {signer} replay: {:?}", advanced.status),
            )?;
            officer.replay = advanced.state;
        }
        let state = officer.replay.public_state();
        let duty=match &state.tail {
            Tail::Next(desc)=>gov::Duty::Next{cid:desc.cid,region:desc.plan.region,h_min:desc.plan.window.h_min,h_max:desc.plan.window.h_max,
                assignment_key_us:state.records.iter().rev().find_map(|record|record.events.iter().any(|event|
                    matches!(&event.body,LifecycleBody::SessionAssigned{descriptor} if descriptor.cid==desc.cid)).then_some(record.position.key_us)).unwrap_or(0)},
            Tail::Pending(boundary)=>gov::Duty::Pending{no_eligible_plan:true,source:boundary.input.source_region},
            Tail::Halt{..}=>gov::Duty::Halt,
        };
        let entries = &state.entries;
        let height = entries.len() as u64;
        let native = entries
            .last()
            .map_or(state.genesis.native_hash, |row| row.block.native_hash);
        let g = save(
            &self.archive,
            &self.directory.join(format!("g-{signer}-{ordinal:08}.json")),
            &json!({"height":height,"native_hash":native,"pc":state.pc}),
        )?;
        let tail = save(
            &self.archive,
            &self
                .directory
                .join(format!("duty-{signer}-{ordinal:08}.json")),
            &json!({"duty":duty,"pc":state.pc}),
        )?;
        let basis = state.policies.get(&state.branch).map_or(
            PolicyBasis {
                authorized_mask: self.initial.administrative_mask,
                proposer_mask: self.initial.administrative_mask,
                active_mask: self.initial.enabled_mask,
                order: self.initial.order,
                floor: state.l1_floor,
            },
            |row| PolicyBasis {
                authorized_mask: self.initial.administrative_mask,
                proposer_mask: self.initial.administrative_mask,
                active_mask: row.policy.enabled_mask,
                order: row.policy.order,
                floor: row.floor,
            },
        );
        let history = save(
            &self.archive,
            &self
                .directory
                .join(format!("policy-{signer}-{ordinal:08}.json")),
            &json!({"basis":basis,"pc":state.pc,"branch":state.branch}),
        )?;
        let genesis = save(
            &self.archive,
            &self
                .directory
                .join(format!("derived-basis-{signer}-{ordinal:08}.json")),
            &json!({"genesis":state.genesis,"later_delivery":"not_yet_delivered"}),
        )?;

        let next_slot = (l1.included_slot + 1) * l1.config.slot_seconds;
        let quote_path = self
            .directory
            .join(format!("quote-{signer}-{ordinal:08}.json"));
        let commitment = save(
            &self.archive,
            &self
                .directory
                .join(format!("quote-source-{signer}-{ordinal:08}.json")),
            &json!({"lane":"governance","included_slot":l1.included_slot,"next_slot_s":next_slot,"capacity":l1.lane_available(L1Lane::Governance)}),
        )?;
        let budget = if l1.lane_available(L1Lane::Governance) && tick < next_slot * SECOND {
            let budget = SubmissionBudget {
                as_of_tick_us: tick,
                broadcast_by_us: next_slot * SECOND - 1,
                inclusion_min_s: next_slot,
                inclusion_max_s: next_slot,
                valid_until_us: next_slot * SECOND,
                commitment_ref: commitment,
            };
            let link = save(&self.archive, &quote_path, &budget)?;
            Some((link, budget))
        } else {
            None
        };
        let mut missing = Vec::new();
        if officer.l1_tip.is_none() {
            missing.push("L1_PREFIX".into())
        }
        if officer.ordering_tip.is_none() {
            missing.push("ESPRESSO_PREFIX".into())
        }
        if officer.clock.is_none() {
            missing.push("CLOCK_SAMPLE".into())
        }
        if budget.is_none() {
            missing.push("SUBMISSION_BUDGET".into())
        }
        let physical = entries[prior..]
            .iter()
            .filter_map(|row| {
                let GlobalSource::Regional(key) = row.source else {
                    return None;
                };
                if row.block.physical_digest != Some(key.block_hash) {
                    return None;
                }
                let q = state.publications.results.get(&key)?.q_avail?;
                let available = officer.stream.read(q).ok()?;
                let branch = state
                    .selected
                    .values()
                    .find(|descriptor| descriptor.cid == key.cid)?
                    .plan
                    .session
                    .beta;
                Some(gov::Physical {
                    branch,
                    result: key,
                    native_hash: row.block.native_hash,
                    available: gov::Tip {
                        q,
                        theta_us: available.proposal.theta_us.0,
                    },
                    accepted: row.position.clone(),
                    qualified_at_us: tick,
                })
            })
            .collect::<Vec<_>>();
        let data = json!({"l1":officer.l1_tip,"espresso":officer.ordering_tip,"clock":officer.clock.as_ref().map(|(_,_,file)|file),
            "tail":tail,"g":g,"history":history,"budget":budget.as_ref().map(|(file,_)|file),"missing":missing,"physical":physical});
        let delivered_event = evidence.record(
            tick,
            "signer-reader",
            &format!("signer-{signer}"),
            "SignerObservation",
            &data,
            TraceOutcome::Committed,
        )?;
        let d_head = officer
            .derived
            .last_key_value()
            .map(|(_, (_, raw))| raw.clone())
            .unwrap_or_else(|| genesis.clone());
        let gprime_head = officer
            .gprime_head
            .clone()
            .unwrap_or_else(|| genesis.clone());
        let divergence = entries.iter().any(|row| {
            officer
                .derived
                .get(&row.block.virtual_block.metadata.height)
                .is_some_and(|(hash, _)| *hash != row.block.native_hash)
        });
        let observation = SignerObservation {
            signer_id: signer,
            delivered_event,
            clock_sample_and_lease_ref: officer
                .clock
                .as_ref()
                .map_or_else(|| genesis.clone(), |(_, _, file)| file.clone()),
            l1_advertised: officer.advertised_l1.clone(),
            l1_verified: officer.l1_tip.clone(),
            espresso_advertised: officer.advertised_ordering.clone(),
            espresso_verified: officer.ordering_tip.clone(),
            replay_pc: state.pc.clone(),
            tail_ref: tail,
            branch: state.branch,
            cid: match duty {
                gov::Duty::Next { cid, .. } => Some(cid),
                _ => None,
            },
            g_head_ref: g,
            gprime_head_ref: gprime_head,
            d_head_ref: d_head,
            q: officer.ordering_tip.as_ref().map(|tip| tip.q),
            theta_us: officer.ordering_tip.as_ref().map(|tip| tip.theta_us),
            x_begin_us: None,
            x_progress_us: None,
            probe_round_refs: officer.probe_refs.iter().flatten().cloned().collect(),
            history_policy_ref: history.clone(),
            submission_budget_ref: budget.as_ref().map(|(file, _)| file.clone()),
            missing,
        };
        let observed = gov::Observed {
            duty,
            next_height: height + 1,
            history: Some((
                Hash32::new(super::config::decode_sha(&history.sha256)?),
                basis,
            )),
            on_chain_request: officer.on_chain_request,
            on_chain_seq: officer.on_chain_seq,
            public_control_pending: false,
            resume_reason: divergence,
            clock: officer
                .clock
                .as_ref()
                .map(|(sample, tick, _)| (sample.clone(), *tick)),
            budget,
            physical,
        };
        let raw = save(
            &self.archive,
            &self
                .directory
                .join(format!("observation-{signer}-{ordinal:08}.json")),
            &observation,
        )?;
        check(!raw.path.is_empty(), "missing signer observation evidence")?;
        self.reduce(checked(gov::Event::observation(observation, observed))?)
    }

    pub fn sign_due(
        &mut self,
        signer: u8,
        request_id: u64,
        tick: u64,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        self.signing_due.remove(&(request_id, signer));
        self.event(
            Some(signer),
            tick,
            "SignDue",
            json!({"request_id":request_id}),
            gov::Input::SignDue { request_id },
            evidence,
        )
    }

    pub fn poll(&mut self, tick: u64, evidence: &mut Evidence) -> M1Result<Released> {
        self.event(
            None,
            tick,
            "Poll",
            json!({"tick_us":tick}),
            gov::Input::Poll,
            evidence,
        )
    }

    pub fn next_l1_height(&self, signer: u8) -> u64 {
        self.readers[usize::from(signer)]
            .l1_tip
            .as_ref()
            .map_or(0, |tip| tip.block.height + 1)
    }

    pub fn prepare_due(
        &mut self,
        request_id: u64,
        nonce: u64,
        tick: u64,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let Some(candidate) = self.state.requests.active() else {
            return Ok(Released::default());
        };
        if candidate.payload.request_id != request_id || candidate.stage != Stage::Signed {
            return Ok(Released::default());
        }
        let signatures = candidate.signatures.values().take(2).collect::<Vec<_>>();
        let tx = self
            .authority
            .prepare(nonce, candidate.payload, &signatures)?;
        self.event(
            None,
            tick,
            "Prepared",
            json!({"request_id":request_id,"prepared":tx}),
            gov::Input::Prepared { request_id, tx },
            evidence,
        )
    }

    pub fn receipt(
        &mut self,
        block: &Value,
        finalized: bool,
        tick: u64,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let Some((request_id, transaction)) = self.state.requests.active().and_then(|row| {
            row.prepared
                .as_ref()
                .map(|tx| (row.payload.request_id, tx.hash))
        }) else {
            return Ok(Released::default());
        };
        let tx_hex = hex(transaction.as_bytes());
        let Some(row) = block["receipts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["transactionHash"] == tx_hex)
        else {
            return Ok(Released::default());
        };
        let position = block["events"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["event"] == "force" && row["position"]["tx_hash"] == tx_hex)
            .map(|row| &row["position"]);
        let control = position
            .map(|position| -> M1Result<_> {
                Ok(L1Position {
                    block: number(&position["block"])?,
                    tx: number(&position["tx"])?,
                    log: number(&position["log"])?,
                })
            })
            .transpose()?;
        let inclusion = Inclusion {
            hash: transaction,
            block_hash: Hash32::new(fixed(&block["hash"])?),
            block: number(&block["number"])?,
            tx: quantity(&row["transactionIndex"])?,
            timestamp_s: number(&block["timestamp"])?,
            succeeded: quantity(&row["status"])? == 1,
            control,
        };
        self.event(
            None,
            tick,
            if finalized {
                "ForceFinalized"
            } else {
                "ForceIncluded"
            },
            json!({"receipt":row,"position":inclusion,"finalized":finalized}),
            gov::Input::Receipt {
                request_id,
                inclusion,
                finalized,
            },
            evidence,
        )
    }

    pub fn resolve(
        &mut self,
        record: &ReplayRecord,
        committed: &PublicReplayState,
        tick: u64,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let InputRef::L1(control) = &record.input_ref else {
            return Ok(Released::default());
        };
        let Some((request_id, seq)) = self
            .state
            .requests
            .active()
            .map(|row| (row.payload.request_id, row.payload.control_seq))
        else {
            return Ok(Released::default());
        };
        if control.control_seq != seq || !self.resolution.insert(request_id) {
            return Ok(Released::default());
        }
        let descriptor = record.events.iter().find_map(|event| match &event.body {
            LifecycleBody::SessionAssigned { descriptor } => Some(descriptor),
            _ => None,
        });
        let branch_closed = record.events.iter().find_map(|event| match &event.body {
            LifecycleBody::BranchClosed { branch, .. } => Some(*branch),
            _ => None,
        });
        let (applied, deadlines) = if let Some(branch) = branch_closed {
            let keys = public_recovery_keys(committed, record, descriptor)?;
            let activation = gov::Activation {
                branch: checked_add(branch, 1)?,
                cid: descriptor.map(|desc| desc.cid),
                deadline_us: keys.deadline_us,
            };
            (Some(activation), Some(keys))
        } else {
            (None, None)
        };
        self.event(
            None,
            tick,
            "ForceResolution",
            json!({"record_position":record.position,"applied":applied,"events":record.events,"public_recovery_keys":deadlines}),
            gov::Input::Resolution {
                request_id,
                at: record.position.clone(),
                applied,
            },
            evidence,
        )
    }

    fn event(
        &mut self,
        signer: Option<u8>,
        tick: u64,
        kind: &str,
        raw: Value,
        input: gov::Input,
        evidence: &mut Evidence,
    ) -> M1Result<Released> {
        let to = signer.map_or_else(|| "governance".to_owned(), |id| format!("signer-{id}"));
        let delivered = evidence.record(
            tick,
            "governance-input",
            &to,
            kind,
            &raw,
            TraceOutcome::Committed,
        )?;
        self.reduce(checked(gov::Event::delivered(delivered, signer, input))?)
    }

    fn reduce(&mut self, event: gov::Event) -> M1Result<Released> {
        let archive = &self.archive;
        let output = &self.directory;
        let cfg = gov::Config {
            public: &self.public,
            expiry_us: 30 * SECOND,
            grace_us: self.grace,
        };
        let computed = self
            .state
            .clone()
            .reduce(&cfg, &self.authority, event, |effect, step| {
                let scoped = match effect {
                    gov::Effect::Propose { payload, .. }
                    | gov::Effect::Sign { payload, .. }
                    | gov::Effect::Submit { payload, .. }
                    | gov::Effect::Reconcile { payload, .. } => payload,
                };
                let label = format!(
                    "{:08}-{}",
                    step.log_seq,
                    effect.action_id().replace('/', "-")
                );
                let payload = save(
                    archive,
                    &output.join(format!("{label}-payload.json")),
                    scoped,
                )
                .map_err(|_| "WRITE_FORCE_PAYLOAD")?;
                let proof = save(archive, &output.join(format!("{label}-proof.json")), effect)
                    .map_err(|_| "WRITE_FORCE_PROOF")?;
                let actor = match effect {
                    gov::Effect::Propose { signer, .. } => format!("signer-{signer}"),
                    gov::Effect::Sign { proof, .. } => format!("signer-{}", proof.signer),
                    _ => "governance-caller".into(),
                };
                let raw_transaction = match effect {
                    gov::Effect::Submit { tx, .. } | gov::Effect::Reconcile { tx, .. } => {
                        let file = output.join(format!("{label}-raw.rlp"));
                        durable_file(&file, &tx.raw).map_err(|_| "WRITE_FORCE_RLP")?;
                        Some(from_path(archive, &file).map_err(|_| "REFERENCE_FORCE_RLP")?)
                    }
                    _ => None,
                };
                Ok(gov::ActionRefs {
                    payload,
                    proof,
                    actor,
                    raw_transaction,
                })
            });
        let result = checked(computed)?;
        let step = result.decision_log;
        let seq = step.event.seq;
        let state_bytes = serde_json::to_vec(&result.new_state)?;
        let state_digest = poc_types::hex(&sha(&state_bytes));
        let previous_state = poc_types::hex(&self.state_head);
        let state_binding = json!({"codec":"fs02-governance-state-json-v1","sequence":step.log_seq,
            "trace_seq":seq,"source_event_id":step.event.event_id,"event_raw_ref":step.event.raw_ref,
            "previous_head_sha256":previous_state,"state_sha256":state_digest});
        let head = persist_current(output, &state_binding, &state_bytes)?;
        let release_state = if result.pending_actions.is_empty() {
            None
        } else {
            let file = output.join(format!("{:08}-release-state.json", step.log_seq));
            durable_file(&file, &state_bytes)?;
            Some(from_path(archive, &file)?)
        };
        let journal = save(
            archive,
            &output.join(format!("{:08}-decision.json", step.log_seq)),
            &json!({"step":step,"state_binding":state_binding,"state_head_sha256":poc_types::hex(&head),
                "release_state":release_state,"requests":result.new_state.requests,"pending_actions":result.pending_actions}),
        )?;
        let ack = save(
            archive,
            &output.join(format!("{:08}-ack.json", step.log_seq)),
            &json!({"event":step.event,"decision":journal,"inputs":self.configured,
            "state_sha256":state_digest,"state_head_sha256":poc_types::hex(&head),"release_state":release_state,
            "release_seq":seq,"outcome":"COMMITTED"}),
        )?;
        check(!ack.path.is_empty(), "missing committed governance Ack")?;
        self.state = result.new_state;
        self.state_head = head;
        let mut released = Released::default();
        for action in result.pending_actions {
            match action {
                GovernanceAction::Propose(_) => {}
                GovernanceAction::Sign(row) => {
                    if self.state.requests.active().is_some_and(|candidate| {
                        candidate.stage == Stage::Signed
                            && candidate.payload.request_id == row.request_id
                    }) && self.prepared.insert(row.request_id)
                    {
                        released.prepare = Some(row.request_id);
                    }
                }
                GovernanceAction::Submit(row) | GovernanceAction::Reconcile(row) => {
                    released.tx = Some(L1Enqueue {
                        lane: L1Lane::Governance,
                        action_id: format!("gov/{}/submit", row.request_id),
                        raw_tx_ref: row.raw_tx_ref,
                        tx_hash: row.tx_hash,
                        nonce: row.nonce,
                        request_or_job_ref: row.payload_ref,
                        release_seq: seq,
                    })
                }
            }
        }
        if let Some(active) = self.state.requests.active()
            && matches!(active.stage, Stage::Proposed | Stage::Signed)
        {
            for signer in 0..3u8 {
                if step.decisions[usize::from(signer)].intent == Some(active.payload.intent)
                    && !active.signatures.contains_key(&signer)
                    && self.signing_due.insert((active.payload.request_id, signer))
                {
                    released.sign.push((signer, active.payload.request_id));
                }
            }
        }
        Ok(released)
    }
}

fn save<T: Serialize>(archive: &Path, file: &Path, value: &T) -> M1Result<FileRef> {
    durable_file(file, &serde_json::to_vec(value)?)?;
    from_path(archive, file)
}

fn persist_current(directory: &Path, binding: &Value, state: &[u8]) -> M1Result<Id> {
    // A JSON pair keeps the exact bytes of the existing FS02 State codec.
    let header = serde_json::to_vec(binding)?;
    let mut bytes = Vec::with_capacity(header.len() + state.len() + 3);
    bytes.push(b'[');
    bytes.extend_from_slice(&header);
    bytes.push(b',');
    bytes.extend_from_slice(state);
    bytes.push(b']');
    let pending = directory.join("state-current.pending");
    durable_file(&pending, &bytes)?;
    fs::rename(pending, directory.join("state-current.json"))?;
    fs::File::open(directory)?.sync_all()?;
    Ok(sha(&bytes))
}

#[derive(Serialize)]
struct RecoveryKeys {
    next_missing_height: u64,
    earliest_missing_expiry_us: u64,
    session_end_us: Option<u64>,
    deadline_us: u64,
    frontier_sha256: String,
}

fn public_recovery_keys(
    committed: &PublicReplayState,
    record: &ReplayRecord,
    descriptor: Option<&poc_types::domain::Descriptor>,
) -> M1Result<RecoveryKeys> {
    // Viewer's key helpers are crate-private. Use their checked definitions
    // over this committed record's public prefix, parameters and window.
    let mut height = committed.genesis.anchor.block.height;
    for row in &committed.entries {
        if compare_positions(&row.position, &record.position)?.is_gt() {
            break;
        }
        height = row.block.virtual_block.metadata.height;
    }
    let next_missing_height = checked_add(height, 1)?;
    let timestamp = |height| poc_core::metadata::l2_timestamp_us(&committed.config, height);
    let earliest_missing_expiry_us = checked_add(
        timestamp(next_missing_height)?,
        committed.parameters.expiry_us,
    )?;
    let session_end_us = descriptor
        .map(|descriptor| -> M1Result<u64> {
            let next = checked_add(descriptor.plan.window.h_max, 1)?;
            checked_add(timestamp(next)?, committed.parameters.grace_us)
        })
        .transpose()?;
    let deadline_us = session_end_us.map_or(earliest_missing_expiry_us, |end| {
        end.min(earliest_missing_expiry_us)
    });
    let frontier = include_bytes!("../../../../../crates/viewer-gfr/src/frontier.rs");
    Ok(RecoveryKeys {
        next_missing_height,
        earliest_missing_expiry_us,
        session_end_us,
        deadline_us,
        frontier_sha256: poc_types::hex(&sha(frontier)),
    })
}

fn checked_add(a: u64, b: u64) -> M1Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| problem("Force public deadline overflow"))
}

fn number(value: &Value) -> M1Result<u64> {
    value
        .as_u64()
        .ok_or_else(|| problem("missing real L1 numeric field"))
}
fn quantity(value: &Value) -> M1Result<u64> {
    Ok(u64::from_str_radix(
        value
            .as_str()
            .and_then(|text| text.strip_prefix("0x"))
            .ok_or_else(|| problem("missing real L1 quantity"))?,
        16,
    )?)
}
