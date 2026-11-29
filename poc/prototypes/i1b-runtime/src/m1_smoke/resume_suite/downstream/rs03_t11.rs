//! Directed T11. One sole L1 gateway and one fresh Anvil within each serial arm.

use super::{
    super::{PortResult, api::*, runtime::l1_reader_name},
    ArtifactStore, Downstream, DownstreamConfig,
};
use crate::{
    m1_smoke::{
        check, checked,
        l1::{self, SuiteL1},
        problem,
        profile::{self, PublicInputs, SECOND},
        public::{Public, initial_descriptor},
    },
    native_config::Resolved,
};
use batch_services::{
    crypto::{BatchWire, CursorWire, decode_fixed, decode_hex, hex, submit_batch_calldata},
    da::DaStore,
    frame::{BlockRecord, commitment, encode_closed},
    transaction::{LegacyTerms, sign_legacy},
};
use commonware_codec::Encode;
use commonware_consensus::{
    simplex::types::{Finalization, Finalize, Proposal},
    types::{Epoch, Round, View},
};
use commonware_cryptography::sha256::Digest as NativeDigest;
use commonware_parallel::Sequential;
use commonware_utils::iter::NonEmpty;
use l1_adapter::Action;
use poc_derivation::{Checkpoint, Derivation, InputPoint, Outcome};
use poc_publication_bridge::{RecordDelivery, publication_messages};
use poc_types::domain::{
    CanonicalObject, CloseReason, DepFixture, ExecutionAnchor, Hash32, L1Fixture, LifecycleBody,
    Metadata, PhysicalBlock, Pid, PublicConfig, RegistryRecord, ReplayIndex, ReplayKind,
};
use poc_viewer_gfr::{GlobalSource, Missing, ReplayEffect, ReplayStatus, Tail};
use serde_json::{Value, json};
use sim_espresso::{LogCapacity, SimEspresso, TickUs, TimestampPolicy};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
struct Arm {
    name: &'static str,
    target: u64,
    slot: u64,
    signed_origin: u64,
    actual_origin: u64,
    act: u64,
    expire: u64,
    end: u64,
}

const LATE: Arm = Arm {
    name: "late",
    target: 68,
    slot: 41,
    signed_origin: 32,
    actual_origin: 39,
    act: 92,
    expire: 91,
    end: 92,
};
const EQUALITY: Arm = Arm {
    name: "equality",
    target: 67,
    slot: 40,
    signed_origin: 40,
    actual_origin: 38,
    act: 90,
    expire: 90,
    end: 91,
};

#[test]
#[ignore = "requires the directed T11 runner with its pinned single-Anvil tools"]
fn rs03_t11() -> PortResult<()> {
    let output = PathBuf::from(std::env::var_os("RS03_T11_OUT").ok_or("RS03_T11_OUT missing")?);
    let inputs =
        PathBuf::from(std::env::var_os("RS03_T11_MATERIALS").ok_or("RS03_T11_MATERIALS missing")?);
    let tools = [
        "RESUME_SUITE_PYTHON",
        "RESUME_SUITE_L1_PORT",
        "RESUME_SUITE_ANVIL",
        "RESUME_SUITE_AUTHORITY_ARTIFACT",
    ]
    .into_iter()
    .map(|key| Ok((key.to_owned(), PathBuf::from(std::env::var(key)?))))
    .collect::<PortResult<BTreeMap<_, _>>>()?;
    fs::create_dir(&output)?;
    let mut arms = Vec::new();
    for arm in [LATE, EQUALITY] {
        let root = output.join(arm.name);
        let fixture = Fixture::open(&root, load_inputs(&inputs)?, &tools)?;
        arms.push(fixture.exercise(arm)?);
    }
    write_json(
        &output.join("manifest.json"),
        &json!({"schema":"rs03/t11/v1","status":"PASS",
        "layer":"directed actual Authority, named native D cut and committed native GFR replay",
        "sequence_window_blocks":28,"expiry_s":12,"grace_s":3,"announcement_s":10,
        "revision":std::env::var("M1_CANDIDATE")?,"arms":arms}),
    )
}

fn load_inputs(root: &Path) -> PortResult<PublicInputs> {
    let read = |name| fs::read(root.join(name));
    Ok(PublicInputs {
        config: PublicConfig::decode(&read("config.bin")?)?,
        registry: RegistryRecord::decode(&read("registry.bin")?)?,
        genesis: ExecutionAnchor::decode(&read("genesis.bin")?)?,
        dep: DepFixture::decode(&read("dep.bin")?)?,
        l1: L1Fixture::decode(&read("l1.bin")?)?,
    })
}

struct Prepared {
    request: Value,
    envelope: Value,
    raw_ref: FileRef,
    request_ref: FileRef,
    tx_hash: Hash32,
    nonce: u64,
    prepared_tick_us: u64,
}

struct Fixture {
    root: PathBuf,
    store: ArtifactStore,
    l1: SuiteL1,
    public: Public,
    ordering: SimEspresso,
    d: Downstream,
    received_h1: Option<Hash32>,
    cut: Option<HistoricalCut>,
    event: u64,
}

impl Fixture {
    fn open(
        root: &Path,
        inputs: PublicInputs,
        tools: &BTreeMap<String, PathBuf>,
    ) -> PortResult<Self> {
        fs::create_dir(root)?;
        fs::create_dir(root.join("runtime"))?;
        let public = Public::new_resume(
            &root.join("runtime"),
            inputs,
            [0x11; 32],
            3 * SECOND,
            12 * SECOND,
            LogCapacity::STANDARD,
        )?;
        let mut l1 = SuiteL1::start_resume(root, &public.inputs, tools)?;
        let genesis = l1.deliver(l1_reader_name(ReaderId::DA), 0)?;
        let l1_genesis = Hash32::new(decode_fixed(
            genesis.raw_block()["hash"].as_str().ok_or("genesis hash")?,
            "L1 genesis",
        )?);
        let store = ArtifactStore::new(root.to_owned());
        let d = Downstream::open(DownstreamConfig {
            artifacts: store.clone(),
            driver: l1.config.clone(),
            l1_genesis,
            config: public.inputs.config.clone(),
            genesis: public.inputs.genesis.clone(),
            dep: public.inputs.dep.clone(),
            sequence_window_blocks: 28,
            readers: [
                ReaderId::DA,
                ReaderId::DB,
                ReaderId::Signer0,
                ReaderId::Signer1,
                ReaderId::Signer2,
            ]
            .into_iter()
            .map(|reader| (reader, l1_reader_name(reader).into()))
            .collect(),
            batching: None,
        })?;
        let ordering = checked(SimEspresso::new(
            profile::SOURCE.to_vec(),
            TimestampPolicy::Offset {
                offset_us: 0,
                quantum_us: 1,
            },
        ))?;
        let mut fixture = Self {
            root: root.to_owned(),
            store,
            l1,
            public,
            ordering,
            d,
            received_h1: None,
            cut: None,
            event: 0,
        };
        fixture.deliver_l1(0, 0)?;
        Ok(fixture)
    }

    fn tick(&mut self, tick: u64) -> PortResult<()> {
        l1::ready(&self.l1.apply(Action::Tick { reference_us: tick })?)?;
        Ok(())
    }

    fn mine(&mut self, slot: u64) -> PortResult<Value> {
        self.tick(2 * slot * SECOND)?;
        if slot == 3 {
            self.l1.deploy(slot)?;
        }
        let reply = self.l1.apply(Action::Mine { slot })?;
        let value = l1::ready(&reply)?["included_block"].clone();
        if slot == 3 {
            self.l1.verify_deployment(&value)?;
        }
        let final_tick = 2 * slot * SECOND + l1::FINALITY_US;
        self.tick(final_tick)?;
        l1::ready(&self.l1.apply(Action::Finalize {
            through_height: slot,
        })?)?;
        self.deliver_l1(slot, final_tick)?;
        Ok(value)
    }

    fn deliver_l1(&mut self, height: u64, tick: u64) -> PortResult<()> {
        let (block, _) = self
            .l1
            .deliver_with_commands(l1_reader_name(ReaderId::GfrA), height)?;
        self.public.deliver_anvil(block.verified_block())?;
        let (for_d, commands) = self
            .l1
            .deliver_with_commands(l1_reader_name(ReaderId::DA), height)?;
        let block_ref=self.store.record("t11-named-l1",&json!({"reader":for_d.reader(),
            "deliver_command":commands[0],"read_command":commands[1],"verified_block":for_d.verified_block()}))?;
        let before_cut = if std::env::var_os("RS03_T11_EXERCISE_D_REOPEN").is_some() {
            for_d.overrides()?.first().map(|cut| cut.set)
        } else {
            None
        };
        if let Some(set) = before_cut {
            self.d
                .readers
                .get_mut(&ReaderId::DA)
                .expect("named D")
                .stage_before_cut(set)?;
        }
        let at = self.delivery(tick);
        let input = || DerivationInput::FinalizedL1 {
            block: for_d.clone(),
            block_ref: block_ref.clone(),
        };
        let mut outputs = self.d.derive(at, ReaderId::DA, input())?;
        if let Some(set) = before_cut {
            assert!(outputs.iter().any(
                |out| matches!(out,DownstreamOutput::Wait(wait) if wait.l1_position==Some(set))
            ));
            assert!(
                !outputs
                    .iter()
                    .any(|out| matches!(out, DownstreamOutput::Cut(_)))
            );
            let checkpoint = self
                .d
                .reader_recovery_context(ReaderId::DA, |slot, _, _, _, _| {
                    let old = slot.take().ok_or("missing actual D engine")?;
                    assert_eq!(old.next_position(), InputPoint::Log(set));
                    Ok(old.checkpoint())
                })?;
            let path = self.root.join("x05-d-checkpoint.json");
            write_json(&path, &serde_json::to_value(&checkpoint)?)?;
            let while_stopped = self.delivery(tick);
            let held = self.d.derive(while_stopped, ReaderId::DA, input())?;
            assert!(
                held.iter()
                    .any(|out| matches!(out,DownstreamOutput::Wait(wait)
                if wait.missing.iter().any(|item|item=="named_d_recovery_in_progress")))
            );
            let saved: Checkpoint = serde_json::from_reader(fs::File::open(&path)?)?;
            self.d.reader_recovery_context(
                ReaderId::DA,
                |slot, config, genesis, dep, inputs| {
                    assert!(slot.is_none());
                    let Outcome::Ready(actual) = Derivation::restore(
                        &saved,
                        config.clone(),
                        genesis.clone(),
                        dep.clone(),
                        inputs,
                    ) else {
                        return Err(problem("actual named D checkpoint failed to reopen"));
                    };
                    assert_eq!(actual.checkpoint(), checkpoint);
                    assert_eq!(actual.next_position(), InputPoint::Log(set));
                    *slot = Some(actual);
                    Ok(())
                },
            )?;
            let resumed = self
                .d
                .readers
                .get_mut(&ReaderId::DA)
                .expect("named D")
                .resume_after_cut_boundary(&self.store)?;
            let cuts = resumed
                .iter()
                .filter(|out| matches!(out, DownstreamOutput::Cut(_)))
                .count();
            assert_eq!(cuts, 1);
            write_json(
                &self.root.join("x05-d-hook.json"),
                &json!({"status":"PASS","reader":ReaderId::DA,
                "sealed_l1_ref":block_ref,"cursor_set":set,"before_cut_wait":true,"stopped_delivery_held":true,
                "reopened_equal_checkpoint":true,"continued_cuts":cuts}),
            )?;
            outputs.extend(resumed);
        }
        for output in outputs {
            if let DownstreamOutput::Cut(cut) = output {
                check(
                    self.cut.is_none(),
                    "unexpected second successful directed cut",
                )?;
                self.cut = Some(*cut);
            }
        }
        Ok(())
    }

    fn delivery(&mut self, tick: u64) -> Delivery {
        self.event += 1;
        Delivery {
            event_id: self.event,
            producer_seq: self.event,
            produced_tick_us: tick,
            delivered_tick_us: tick,
            causal_wave: 0,
        }
    }

    fn order(&mut self, key_us: u64, messages: Vec<sim_espresso::LogMessage>) -> PortResult<()> {
        let q = checked(self.ordering.propose(TickUs(key_us), true, messages))?.q;
        let tick = key_us + 1000;
        let row = checked(self.ordering.finalize(q, TickUs(tick)))?.clone();
        let bytes = checked(sim_espresso::encode_finalized(profile::SOURCE, &row))?;
        fs::write(self.root.join(format!("espresso-{q:04}.bin")), bytes)?;
        self.public.deliver_resume_ordering(row, tick)
    }

    fn drain(&mut self) -> PortResult<ReplayStatus> {
        loop {
            let (status, next) = self.public.plan_resume_position()?;
            let Some(next) = next else { return Ok(status) };
            let before = self.public.replay.public_state();
            let ordinal = before.records.len();
            let old = projection(before);
            let delivery = RecordDelivery::from_replay(&next, ordinal)?;
            self.public.commit_resume_position(next, &delivery)?;
            let record = delivery.record();
            let current = self.public.replay.public_state();
            let effects=record.effects.iter().map(|effect|match effect {
                ReplayEffect::Reset {resume_position,target_height,cut_digest}=>json!({
                    "kind":"reset","resume_position":resume_position,"target_height":target_height,"cut_digest":cut_digest,
                }),
                ReplayEffect::Append{first,last,source}=>json!({"kind":"append","first":first,"last":last,"source":format!("{source:?}")}),
                ReplayEffect::Duty{before,after}=>json!({"kind":"duty","before":tail(before),"after":tail(after)}),
            }).collect::<Vec<_>>();
            let mut out = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.root.join("replay.jsonl"))?;
            writeln!(
                out,
                "{}",
                json!({"ordinal":ordinal,"gpos":poc_types::hex(&encode_position(&record.position)?),
                "position":record.position,"record_id":delivery.id(),"event_ids":delivery.event_ids(),
                "events":record.events,"effects":effects,"before":old,"after":projection(current)})
            )?;
        }
    }

    fn prelude(&mut self) -> PortResult<()> {
        for block in 1..=4 {
            self.mine(block)?;
        }
        let descriptor = initial_descriptor(&self.public.replay)?.clone();
        let genesis = &self.public.inputs.genesis;
        let physical = PhysicalBlock {
            parent: genesis.anchor.block.block_id,
            metadata: Metadata {
                height: 1,
                origin: 3,
                timestamp_us: 11 * SECOND,
            },
            pre_state_root: genesis.state.root()?,
            transactions: vec![],
        };
        let certificate = fixture_final(&self.public, &descriptor, &physical)?;
        let bridge = self
            .public
            .result(descriptor, vec![physical], certificate)?;
        self.order(11_073_000, publication_messages(&bridge, profile::SOURCE)?)?;
        assert_eq!(self.drain()?, ReplayStatus::Ready);
        let rows = &self.public.replay.public_state().entries;
        assert_eq!(rows.len(), 1);
        assert!(matches!(rows[0].source, GlobalSource::Regional(_)));
        self.mine(5)?;
        self.h1_batch()?;
        self.mine(6)?;
        let commitment = self.received_h1.expect("real h1 staged");
        let body = self.root.join("h1-da.bin");
        let body_ref = self
            .store
            .record_bytes("t11-da", "bin", &fs::read(&body)?)?;
        let at = self.delivery(13_500_000);
        self.d.derive(
            at,
            ReaderId::DA,
            DerivationInput::DaBody {
                commitment,
                body_ref,
            },
        )?;
        let g = self.public.replay.public_state().entries[0]
            .block
            .native_hash;
        assert_eq!(
            self.d.native_hash_at(ReaderId::DA, 1),
            Some(g),
            "actual G and Inbox h1"
        );
        for block in 7..=12 {
            self.mine(block)?;
        }
        self.order(24 * SECOND, vec![])?;
        assert_eq!(self.drain()?, ReplayStatus::Ready);
        assert!(matches!(
            self.public.replay.public_state().tail,
            Tail::Halt { .. }
        ));
        assert_eq!(self.public.replay.public_state().entries.len(), 1);
        Ok(())
    }

    fn h1_batch(&mut self) -> PortResult<()> {
        let keys = self.l1.delivery_keys()?;
        let cursor = self.l1.cursor(l1_reader_name(ReaderId::DA), 5)??;
        let payload = checked(encode_closed(&[BlockRecord {
            block_number: 1,
            epoch_num: 3,
            transactions: vec![],
        }]))?;
        let mut da = DaStore::open(&self.root.join("da"), keys.service.clone(), keys.da)?;
        let (hash, receipt) = da.disperse(1, &payload)?;
        assert_eq!(da.retrieve(2, hash)?.payload(), payload);
        fs::write(self.root.join("h1-da.bin"), &payload)?;
        let gpos = encode_position(&self.public.replay.public_state().entries[0].position)?;
        let gpos = hex(&gpos);
        let mut batch = BatchWire {
            request_id: hex(commitment(b"rs03/t11/prelude/h1").as_bytes()),
            prev: cursor.cursor().clone(),
            next: CursorWire {
                height: 1,
                origin: 3,
                frames_digest: hex(&[0; 32]),
                source_kind: 1,
                source: gpos.clone(),
            },
            commitment: hex(hash.as_bytes()),
            da_certificate: hex(&receipt),
            first_height: 1,
            last_height: 1,
            gpos,
            certifier_signature: String::new(),
        };
        batch.certifier_signature = hex(&keys
            .certifier
            .sign_digest(keys.service.inbox.batch_digest(&batch)?)?);
        let tx = sign_legacy(
            &keys.submitter,
            keys.service.inbox.chain_id,
            Some(keys.service.inbox.inbox),
            LegacyTerms {
                nonce: self.l1.next_nonce,
                gas_price: 1_000_000_000,
                gas_limit: 1_000_000,
            },
            &submit_batch_calldata(&batch)?,
        )?;
        let raw_tx_ref = self
            .store
            .record_bytes("t11-h1-transaction", "bin", tx.raw())?;
        let request_or_job_ref = self.store.record("t11-h1-batch", &batch)?;
        self.l1.enqueue(
            &self.root,
            11_600_000,
            L1Enqueue {
                lane: L1Lane::Batch,
                action_id: "t11-h1".into(),
                raw_tx_ref,
                tx_hash: tx.hash(),
                nonce: tx.nonce(),
                request_or_job_ref,
                release_seq: 1,
            },
            false,
        )?;
        self.received_h1 = Some(hash);
        Ok(())
    }

    fn prepare(
        &mut self,
        id: u64,
        seq: u64,
        target: u64,
        origin: u64,
        tick: u64,
    ) -> PortResult<Prepared> {
        self.tick(tick)?;
        let request = json!({"request_id":id,"control_seq":seq,"enabled_mask":7,"order":[2,0,1],
            "signed_floor":3,"target_height":target,"signed_origin":origin});
        let nonce = self.l1.next_nonce;
        let mut port = self.l1.signing.borrow_mut();
        let signatures = (0..2)
            .map(|signer| port.step(json!({"op":"sign","signer":signer,"request":request})))
            .collect::<PortResult<Vec<_>>>()?;
        let envelope = port.step(
            json!({"op":"prepare","request":request,"signatures":signatures,"nonce":nonce}),
        )?;
        assert_eq!(envelope["request"], request);
        let raw = decode_hex(
            value_str(&envelope, "raw")?,
            4096,
            "directed authority transaction",
        )?;
        let tx_hash = Hash32::new(decode_fixed(
            value_str(&envelope, "hash")?,
            "authority transaction hash",
        )?);
        assert_eq!(commitment(&raw), tx_hash);
        let raw_ref = self
            .store
            .record_bytes("t11-authority-transaction", "bin", &raw)?;
        let request_ref = self.store.record("t11-authority-request", &request)?;
        Ok(Prepared {
            request,
            envelope,
            raw_ref,
            request_ref,
            tx_hash,
            nonce,
            prepared_tick_us: tick,
        })
    }

    fn release(&mut self, prepared: &Prepared, release_seq: u64, tick: u64) -> PortResult<()> {
        let id = prepared.request["request_id"]
            .as_u64()
            .ok_or("request id")?;
        let old = self.l1.signing.borrow_mut().step(json!({
            "op":"get","request_id":id,"digest":prepared.envelope["digest"],
        }))?;
        check(
            old == prepared.envelope,
            "original signed transaction changed before release",
        )?;
        self.l1.enqueue(
            &self.root,
            tick,
            L1Enqueue {
                lane: L1Lane::Governance,
                action_id: id.to_string(),
                raw_tx_ref: prepared.raw_ref.clone(),
                tx_hash: prepared.tx_hash,
                nonce: prepared.nonce,
                request_or_job_ref: prepared.request_ref.clone(),
                release_seq,
            },
            false,
        )?;
        Ok(())
    }

    fn exercise(mut self, arm: Arm) -> PortResult<Value> {
        self.prelude()?;
        for b in 13..=31 {
            self.mine(b)?;
        }
        let prepared = self.prepare(68_001, 1, arm.target, arm.signed_origin, 63_531_000)?;
        for b in 32..arm.slot {
            self.mine(b)?;
        }
        let release_tick = (2 * arm.slot) * SECOND - 100_000;
        self.release(&prepared, 2, release_tick)?;
        let block = self.mine(arm.slot)?;
        let receipt = actual_receipt(&block, prepared.tx_hash, true)?;
        let [set, resume] = control_events(&block, prepared.tx_hash)?
            .try_into()
            .map_err(|_| problem("exact pair missing"))?;
        assert_eq!(set["event"], "cursor_set");
        assert_eq!(resume["event"], "resume");
        assert_eq!(resume["act"], arm.act);
        assert_eq!(resume["height"], arm.target);
        assert_eq!(resume["origin"], arm.signed_origin);
        assert_eq!(set["resume"], resume["position"]);
        assert_eq!(resume["set"], set["position"]);
        assert_eq!(block["cursor_at_end"]["cursor"]["height"], arm.target);
        assert_eq!(block["last_control_seq"], 1);
        assert_eq!(block["cursor_at_end"]["written_at"], set["position"]);
        let cut = self.cut.clone().ok_or("named M4 cut missing")?;
        assert_eq!(cut.pair.tx_hash, prepared.tx_hash);
        assert_eq!(cut.pair.resume_recorded.block, arm.slot);
        assert_eq!(cut.pair.target_height, arm.target);
        assert_eq!(cut.cut.target_anchor.anchor.block.origin, arm.actual_origin);

        let mut reverts = Vec::new();
        if arm.name == "late" {
            for (i, target) in [arm.target, arm.target - 1].into_iter().enumerate() {
                let slot = arm.slot + i as u64 + 1;
                let tick = (2 * slot) * SECOND - 100_000;
                let invalid =
                    self.prepare(68_002 + i as u64, 2 + i as u64, target, arm.slot, tick)?;
                self.release(&invalid, 3 + i as u64, tick)?;
                let failed = self.mine(slot)?;
                let receipt = actual_receipt(&failed, invalid.tx_hash, false)?;
                assert!(control_events(&failed, invalid.tx_hash)?.is_empty());
                assert_eq!(failed["cursor_at_end"], block["cursor_at_end"]);
                assert_eq!(failed["last_control_seq"], block["last_control_seq"]);
                let row = json!({"target":target,"slot":slot,"request":invalid.request,"raw_tx_ref":invalid.raw_ref,
                    "authority_outbox":invalid.envelope,"tx_hash":invalid.tx_hash,"receipt":receipt,
                    "events":control_events(&failed,invalid.tx_hash)?,"cursor_at_end":failed["cursor_at_end"],
                    "last_control_seq":failed["last_control_seq"]});
                write_json(&self.root.join(format!("revert-b{slot}.json")), &row)?;
                reverts.push(row);
            }
        }

        // Through the later SessionEnd key the GFR requires the next L1 header.
        if arm.end > arm.act {
            self.mine(arm.slot + 1)?;
        }

        // A blocked cut must leave the real public replay prefix unchanged.
        self.order(arm.act * SECOND, vec![])?;
        let prefix = projection(self.public.replay.public_state());
        let status = self.drain()?;
        let ReplayStatus::Wait {
            next_position: Some(wait),
            missing,
        } = status
        else {
            return Err(problem("GFR did not wait for the unpublished cut"));
        };
        assert_eq!(wait.kind, ReplayKind::Resume);
        assert_eq!(wait.index, ReplayIndex::L1(cut.pair.resume_recorded));
        assert!(missing.contains(&Missing::ResumeCut {
            position: cut.pair.resume_recorded
        }));
        assert_eq!(projection(self.public.replay.public_state()), prefix);
        write_json(
            &self.root.join("cut-wait.json"),
            &json!({"position":wait,"before":prefix,"missing":"ResumeCut"}),
        )?;
        let mut for_g = cut.clone();
        for_g.reader = ReaderId::GfrA;
        let cut_bytes = self.store.read(&cut.cut_ref)?;
        let exact_receipt: Value =
            serde_json::from_slice(&self.store.read(&cut.pair.receipt_ref)?)?;
        assert_eq!(&exact_receipt, receipt);
        assert!(
            self.public
                .attach_resume_cut(&for_g, cut_bytes.clone(), &exact_receipt)?
        );
        assert_eq!(self.drain()?, ReplayStatus::Ready);

        // Advance through both nominated deadlines; an expired branch stays terminal.
        if arm.end > arm.act {
            self.order(arm.end * SECOND, vec![])?;
            assert_eq!(self.drain()?, ReplayStatus::Ready);
        }
        let final_public = self.public.replay.public_state();
        assert!(matches!(&final_public.tail, Tail::Halt { .. }));
        assert_eq!(final_public.branch, 1);
        assert_eq!(final_public.entries.len() as u64, arm.target);
        assert_eq!(
            final_public.entries.last().unwrap().block.native_hash,
            cut.basis.target.native_hash
        );
        let records = &final_public.records;
        let index = records
            .iter()
            .position(|row| row.position == wait)
            .ok_or("missing committed RESUME")?;
        let accepted = &records[index];
        assert!(
            accepted
                .events
                .iter()
                .any(|row| matches!(row.body, LifecycleBody::Resumed { branch: 1, .. }))
        );
        let assigned = accepted.events.iter().find_map(|row| match &row.body {
            LifecycleBody::SessionAssigned { descriptor } => Some(descriptor),
            _ => None,
        });
        let plan = if arm.act == arm.expire {
            let desc = assigned.ok_or("equal-key control lacked verified Plan")?;
            assert_eq!(desc.plan.window.h_min, arm.target + 1);
            assert_eq!(desc.anchor, cut.basis.target.anchor);
            let expire = &records[index + 1];
            assert_eq!(expire.position.key_us, arm.expire * SECOND);
            assert_eq!(expire.position.kind, ReplayKind::Expire);
            assert_eq!(expire.position.index, ReplayIndex::Height(arm.target + 1));
            assert!(expire.events.iter().any(|event| matches!(
                event.body,
                LifecycleBody::BranchClosed {
                    branch: 1,
                    reason: CloseReason::Expired
                }
            )));
            let basis = final_public
                .plan_bases
                .get(&desc.cid)
                .ok_or("missing historical Plan basis")?;
            Some(json!({"descriptor":desc,"historical_plan_hex":poc_types::hex(&basis.encode())}))
        } else {
            assert!(assigned.is_none());
            assert!(accepted.events.iter().any(|event|matches!(&event.body,
                LifecycleBody::SessionClosed{session,reason:CloseReason::Expired} if session.beta==1 && session.r==0)));
            assert!(
                !records
                    .iter()
                    .any(|r| r.position.index == ReplayIndex::Height(arm.target + 1))
            );
            None
        };
        assert!(
            !records[index + 1..]
                .iter()
                .any(|r| r.position.kind == ReplayKind::SessionEnd)
        );
        write_json(
            &self.root.join("final-public.json"),
            &projection(final_public),
        )?;
        write_json(&self.root.join("block.json"), &block)?;
        write_json(&self.root.join("receipt.json"), receipt)?;
        write_json(
            &self.root.join("pair.json"),
            &serde_json::to_value(&cut.pair)?,
        )?;
        fs::write(self.root.join("cut.json"), cut_bytes)?;
        fs::write(
            self.root.join("authority-request.json"),
            self.store.read(&prepared.request_ref)?,
        )?;
        fs::write(
            self.root.join("authority-transaction.bin"),
            self.store.read(&prepared.raw_ref)?,
        )?;
        fs::copy(
            self.root
                .join("l1/governance-transactions/00000000000109a1.json"),
            self.root.join("authority-outbox.json"),
        )?;
        assert_eq!(
            serde_json::from_reader::<_, Value>(fs::File::open(
                self.root.join("authority-outbox.json")
            )?)?,
            prepared.envelope
        );

        let result = json!({"case_id":if arm.name=="late"{"E2-t11-late-expired"}else{"E2-t11-expire-equality"},
            "arm":arm.name,"target":arm.target,"slot":arm.slot,"prepared_tick_us":prepared.prepared_tick_us,
            "release_tick_us":release_tick,"nonce":prepared.nonce,"tx_hash":prepared.tx_hash,"digest":prepared.envelope["digest"],
            "act_s":arm.act,"expire_s":arm.expire,"session_end_s":arm.end,"cut_origin":arm.actual_origin,
            "pair":cut.pair,"plan":plan,"reverted_targets":reverts,
            "directed_authorization":{"raw_tx_sha256":prepared.raw_ref.sha256,"request_sha256":prepared.request_ref.sha256}});
        write_json(&self.root.join("case.json"), &result)?;
        self.l1.finish()?;
        Ok(result)
    }
}

fn fixture_final(
    public: &Public,
    descriptor: &poc_types::domain::Descriptor,
    block: &PhysicalBlock,
) -> PortResult<Vec<u8>> {
    let resolved = Resolved::normal(&public.finality.0, descriptor)?;
    let proposal = Proposal::new(
        Round::new(Epoch::new(1), View::new(1)),
        View::new(0),
        NativeDigest(*block.digest()?.as_bytes()),
    );
    let mut signers = (0..4).map(|member| {
        let pid =
            Pid::new(descriptor.plan.region.get() * 5 + member).expect("registered fixture PID");
        resolved
            .signer(u32::from(member), profile::fixture_key(pid))
            .expect("registered fixture key")
    });
    let first = signers.next().expect("first signer");
    let votes = NonEmpty::new(
        Finalize::sign(&first, proposal.clone()).expect("valid vote"),
        signers.map(|signer| Finalize::sign(&signer, proposal.clone()).expect("valid vote")),
    );
    Ok(
        Finalization::from_owned_finalizes(&first, votes, &Sequential)
            .expect("four fixture signatures")
            .encode()
            .to_vec(),
    )
}

fn tail(value: &Tail) -> Value {
    match value {
        Tail::Next(descriptor) => json!({"kind":"next","descriptor":descriptor}),
        Tail::Halt { boundary, anchor } => {
            json!({"kind":"halt","boundary":boundary,"anchor":anchor})
        }
        Tail::Pending(boundary) => json!({"kind":"pending","boundary":boundary}),
    }
}

fn projection(state: &poc_viewer_gfr::PublicReplayState) -> Value {
    json!({"branch":state.branch,"height":state.entries.len(),"pc":state.pc,"tail":tail(&state.tail),
        "tip_native_hash":state.entries.last().map(|entry|entry.block.native_hash).unwrap_or(state.genesis.native_hash)})
}

fn value_str<'a>(value: &'a Value, key: &str) -> PortResult<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| problem(format!("missing Authority {key}")))
}
fn actual_receipt(block: &Value, hash: Hash32, successful: bool) -> PortResult<&Value> {
    let found = block["receipts"]
        .as_array()
        .ok_or("receipts missing")?
        .iter()
        .find(|row| row["transactionHash"] == hex(hash.as_bytes()))
        .ok_or("original receipt missing")?;
    assert_eq!(found["status"], if successful { "0x1" } else { "0x0" });
    if !successful {
        assert!(found["logs"].as_array().is_some_and(Vec::is_empty));
    }
    Ok(found)
}
fn control_events(block: &Value, hash: Hash32) -> PortResult<Vec<&Value>> {
    let hash = hex(hash.as_bytes());
    Ok(block["events"]
        .as_array()
        .ok_or("events missing")?
        .iter()
        .filter(|event| event["position"]["tx_hash"] == hash)
        .collect())
}
fn write_json(path: &Path, value: &Value) -> PortResult<()> {
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}
