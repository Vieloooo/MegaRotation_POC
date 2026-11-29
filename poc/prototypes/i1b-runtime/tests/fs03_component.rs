//! Bounded component exercises for FS03 using the runtime's locked dependencies.
#![allow(dead_code)]

mod types {
    pub use poc_native_runtime::m1_smoke::force_suite::types::*;
}
#[path = "../src/m1_smoke/force_suite/delivery.rs"]
mod delivery;
#[path = "../src/m1_smoke/force_suite/delivery_source.rs"]
mod delivery_source;
#[path = "../src/m1_smoke/force_suite/g1_delivery.rs"]
mod g1_delivery;

use batch_services::{
    ServiceConfig,
    accepted_view::{CurrentCursor, FinalizedBlock, InboxGateway, ReadError},
    batcher::JobTerminal,
    crypto::{InboxDomain, InboxSigners, SigningKey, decode_fixed, decode_hex, hex},
    frame::commitment,
    source::SourceQuery,
    transaction::{LegacyTerms, create_address, sign_legacy},
};
use delivery::{Delivery, DeliveryReader, PreparedBatch, record_g};
use delivery_source::{CommittedGSource, RowAcceptance, SOURCE_ID};
use l1_adapter::{
    Action, Command, Config, Outcome, Reply,
    rpc::{AnvilRpc, Rpc},
};
use poc_core::{
    execution::apply,
    fixture::{DepProvider, ValidatedDepFixture},
    merge::MergedBlock,
};
use poc_derivation::{InputPoint, WaitReason};
use poc_types::domain::*;
use poc_viewer_gfr::{ChainEntry, ChainView, GlobalSource, encode_position};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    process::{Child, Command as Process},
    time::Duration,
};
use types::{DeliveryEvent, DeliveryStage, FileRef};

const CHAIN: u64 = 31337;
const START: u64 = 1_700_000_000;
const SLOT: u64 = 2_000_000;
const FINALITY: u64 = 1_500_000;
const BATCH: &str = "batcher";
const CERT: &str = "certifier";

fn key(scalar: u8) -> SigningKey {
    let mut bytes = [0; 32];
    bytes[31] = scalar;
    SigningKey::new(bytes).unwrap()
}

fn terms(nonce: u64) -> LegacyTerms {
    LegacyTerms {
        nonce,
        gas_price: 2_000_000_000,
        gas_limit: 8_000_000,
    }
}

fn save(path: &Path, value: &impl Serialize) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn position(n: u64) -> ReplayPosition {
    ReplayPosition {
        key_us: n * 1_000_000 + 10_000,
        kind: ReplayKind::Espresso,
        index: ReplayIndex::Espresso(n),
    }
}

struct Fixture {
    public: PublicConfig,
    genesis: ExecutionAnchor,
    dep: DepFixture,
    entries: Vec<ChainEntry>,
    service: ServiceConfig,
    driver: Config,
}

impl Fixture {
    fn new() -> Self {
        let genesis = ExecutionAnchor {
            anchor: Anchor {
                block: BlockRef {
                    height: 0,
                    origin: 0,
                    block_id: Hash32::new([1; 32]),
                },
                timestamp_us: START * 1_000_000,
            },
            state: ExecutionState {
                metadata: Metadata {
                    height: 0,
                    origin: 0,
                    timestamp_us: START * 1_000_000,
                },
                accounts: BTreeMap::from([(
                    0,
                    Account {
                        nonce: 0,
                        balance: 10_000,
                    },
                )]),
            },
            native_hash: Hash32::new([2; 32]),
        };
        let mut dep = DepFixture {
            first_height: 1,
            rows: vec![vec![]; 16],
        };
        dep.rows[1].push(Credit { to: 0, amount: 9 });
        let public = PublicConfig {
            chain_id: CHAIN,
            rule_version: 1,
            verifier_version: 1,
            registry_hash: Hash32::new([3; 32]),
            dep_fixture_hash: dep.digest().unwrap(),
            l1_fixture_hash: Hash32::new([4; 32]),
            genesis: genesis.anchor.clone(),
            genesis_state_root: genesis.state.root().unwrap(),
            genesis_native_hash: genesis.native_hash,
            l2_slot_us: 1_000_000,
            l1_genesis_timestamp_us: START * 1_000_000,
            l1_block_us: SLOT,
            t_dep_us: 5_000_000,
            t_drift_us: 15_000_000,
            metadata_window_us: 200_000,
            byte_limit: 65_536,
        };
        let provider = ValidatedDepFixture::load(&public, dep.clone()).unwrap();
        let mut state = genesis.state.clone();
        let mut native_hash = genesis.native_hash;
        let mut entries = Vec::new();
        for h in 1..=6 {
            let metadata = Metadata {
                height: h,
                origin: 0,
                timestamp_us: (START + h) * 1_000_000,
            };
            let InputStatus::Ready(dep) = provider.at(&metadata) else {
                panic!("DEP fixture")
            };
            let pre_state_root = state.root().unwrap();
            let physical_digest = (h == 1 || h == 4 || h == 6).then(|| Hash32::new([h as u8; 32]));
            let transactions = match h {
                1 => vec![
                    Transfer {
                        from: 0,
                        to: 1,
                        nonce: 0,
                        amount: 7,
                    }
                    .encode_raw(),
                    Transfer {
                        from: 0,
                        to: 1,
                        nonce: 0,
                        amount: 99,
                    }
                    .encode_raw(),
                ],
                4 => vec![
                    Transfer {
                        from: 1,
                        to: 0,
                        nonce: 0,
                        amount: 3,
                    }
                    .encode_raw(),
                ],
                _ => vec![],
            };
            let result = apply(&state, &metadata, &dep, &transactions).unwrap();
            let native_block = NativeBlock {
                parent: native_hash,
                metadata: metadata.clone(),
                dep: dep.clone(),
                kept: result.kept,
                post_state_root: result.state.root().unwrap(),
            };
            state = result.state;
            native_hash = native_block.digest().unwrap();
            // A later capture contains entries appended by three different public positions.
            let pc = position(match h {
                1 => 1,
                2..=4 => 4,
                _ => 6,
            });
            let source = GlobalSource::Regional(ResultKey {
                cid: Cid::new(Hash32::new([17; 32])),
                block_hash: Hash32::new([pc.key_us as u8; 32]),
            });
            entries.push(ChainEntry {
                block: MergedBlock {
                    virtual_block: VirtualBlock {
                        metadata,
                        dep,
                        pre_state_root,
                        transactions,
                    },
                    physical_digest,
                    state: state.clone(),
                    native_block,
                    native_hash,
                },
                source,
                position: pc,
            });
        }
        let submitter = key(1).address();
        let authority = create_address(submitter, 0);
        let inbox = InboxDomain {
            chain_id: CHAIN,
            inbox: create_address(authority, 1),
            config_ref: *public.reference().unwrap().as_hash(),
        };
        let service = ServiceConfig {
            inbox,
            submitter,
            source_fixture: SOURCE_ID.into(),
            signers: InboxSigners {
                da: key(2).address(),
                certifier: key(3).address(),
            },
        };
        let driver = Config {
            chain_id: CHAIN,
            authority: hex(&authority),
            inbox: hex(&inbox.inbox),
            submitter: hex(&submitter),
            config_ref: hex(inbox.config_ref.as_bytes()),
            genesis_height: 0,
            genesis_origin: 0,
            genesis_timestamp_seconds: START,
            slot_seconds: 2,
            announcement_seconds: 10,
            finality_delay_us: FINALITY,
            readers: [BATCH, CERT, "A", "B"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            regional_policy: false,
        };
        Self {
            public,
            genesis,
            dep,
            entries,
            service,
            driver,
        }
    }

    fn source(&self) -> CommittedGSource {
        CommittedGSource::new(self.public.clone(), self.genesis.clone(), self.dep.clone()).unwrap()
    }

    fn acceptances(&self, first: usize, through: usize, reference: &FileRef) -> Vec<RowAcceptance> {
        self.entries[first..through]
            .iter()
            .map(|entry| RowAcceptance {
                height: entry.block.virtual_block.metadata.height,
                accept_seq: entry.position.key_us,
                accepted_us: entry.position.key_us + 1_000,
                source_ref: reference.clone(),
                physical_ancestry_ref: reference.clone(),
            })
            .collect()
    }

    fn capture(
        &self,
        source: &mut CommittedGSource,
        from: usize,
        through: usize,
        visible_us: u64,
        reference: &FileRef,
    ) -> Vec<Value> {
        let pc = position(through as u64);
        source
            .capture(
                ChainView {
                    genesis: &self.genesis,
                    entries: &self.entries[..through],
                    pc: Some(&pc),
                },
                L1Position {
                    block: 1,
                    tx: 0,
                    log: 0,
                },
                &[],
                visible_us,
                &self.acceptances(from, through, reference),
            )
            .unwrap()
    }

    fn delivery(&self, run: &Path) -> Delivery {
        Delivery::open(
            run,
            self.service.clone(),
            BATCH,
            CERT,
            key(1),
            key(3),
            key(2),
        )
        .unwrap()
    }

    fn reader(&self, run: &Path, name: &str, l1: Hash32) -> DeliveryReader {
        DeliveryReader::open(
            run,
            name,
            self.public.clone(),
            self.genesis.clone(),
            ValidatedDepFixture::load(&self.public, self.dep.clone()).unwrap(),
            &self.driver,
            l1,
        )
        .unwrap()
    }
}

fn fixture_reference() -> FileRef {
    FileRef {
        path: "fixture-source.json".into(),
        sha256: "ab".repeat(32),
    }
}

#[test]
fn source_binds_old_gpos_and_contiguous_ranges() {
    let fixture = Fixture::new();
    let mut source = fixture.source();
    let reference = fixture_reference();
    let p1 = encode_position(&position(1)).unwrap();
    let p6 = encode_position(&position(6)).unwrap();
    let query = |gpos, first, last| SourceQuery {
        gpos,
        first,
        last,
        cursor_written_at: L1Position {
            block: 1,
            tx: 0,
            log: 0,
        },
        required_resume: None,
    };
    assert!(matches!(
        source.read(&query(&p1, 1, 1)),
        Err(ReadError::Wait(_))
    ));
    fixture.capture(&mut source, 0, 1, 1_050_000, &reference);
    let new = fixture.capture(&mut source, 1, 6, 6_050_000, &reference);
    assert_eq!(new[0]["key_us"], 4_010_000);
    assert_eq!(new[3]["key_us"], 6_010_000);
    assert!(
        fixture
            .capture(&mut source, 1, 6, 6_060_000, &reference)
            .is_empty()
    );
    assert!(matches!(
        source.read(&query(&p1, 1, 2)),
        Err(ReadError::Reject(_))
    ));
    assert!(matches!(
        source.read(&query(&p6, 3, 5)),
        Err(ReadError::Reject(_))
    ));
    assert_eq!(source.next_range(1).unwrap(), Some((p6.as_slice(), 2, 3)));
    let second = source.read(&query(&p6, 4, 5)).unwrap();
    assert_eq!(
        second.snapshot.native_parent,
        fixture.entries[2].block.native_hash
    );
    assert_eq!(
        second.native_hashes,
        [
            fixture.entries[3].block.native_hash,
            fixture.entries[4].block.native_hash
        ]
    );
    assert_eq!(
        source
            .read(&query(&p1, 1, 1))
            .unwrap()
            .snapshot
            .blocks
            .len(),
        1
    );
    let mut conflict = fixture.entries.clone();
    conflict[4].block.native_hash = Hash32::new([0; 32]);
    assert!(matches!(
        source.capture(
            ChainView {
                genesis: &fixture.genesis,
                entries: &conflict,
                pc: Some(&position(6))
            },
            L1Position {
                block: 1,
                tx: 0,
                log: 0
            },
            &[],
            6_070_000,
            &fixture.acceptances(1, 6, &reference),
        ),
        Err(ReadError::Reject(_))
    ));
}

struct Anvil(Child);
impl Drop for Anvil {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch(run: &Path, anvil: &Path, fixture: &Fixture) -> (Anvil, SocketAddr) {
    let genesis = run.join("anvil-genesis.json");
    save(
        &genesis,
        &json!({
            "config":{"chainId":CHAIN,"homesteadBlock":0,"eip150Block":0,"eip155Block":0,"eip158Block":0,
                "byzantiumBlock":0,"constantinopleBlock":0,"petersburgBlock":0,"istanbulBlock":0,
                "berlinBlock":0,"londonBlock":0,"shanghaiTime":0},
            "timestamp":format!("0x{START:x}"),"gasLimit":"0x5f5e100","difficulty":"0x0",
            "alloc":{fixture.driver.submitter.clone(): {"balance":"0x21e19e0c9bab2400000"}}
        }),
    );
    let reservation = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = reservation.local_addr().unwrap();
    drop(reservation);
    let log = fs::File::create(run.join("anvil.log")).unwrap();
    let args = [
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        addr.port().to_string(),
        "--quiet".into(),
        "--no-mining".into(),
        "--order".into(),
        "fifo".into(),
        "--no-cors".into(),
        "--accounts".into(),
        "0".into(),
        "--threads".into(),
        "2".into(),
        "--hardfork".into(),
        "shanghai".into(),
        "--timestamp".into(),
        START.to_string(),
        "--chain-id".into(),
        CHAIN.to_string(),
        "--gas-limit".into(),
        "100000000".into(),
        "--disable-default-create2-deployer".into(),
        "--init".into(),
        genesis.display().to_string(),
    ];
    save(&run.join("anvil-command.json"), &args);
    let mut guard = Anvil(
        Process::new(anvil)
            .args(args)
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap(),
    );
    let mut probe = AnvilRpc::new(addr).unwrap();
    for _ in 0..100 {
        assert!(guard.0.try_wait().unwrap().is_none(), "Anvil exited");
        if probe.call("eth_chainId", json!([])).is_ok() {
            return (guard, addr);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("Anvil failed to start");
}

fn word(value: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[24..].copy_from_slice(&value.to_be_bytes());
    bytes
}

fn address_word(address: [u8; 20]) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[12..].copy_from_slice(&address);
    bytes
}

fn deploy(artifact: &Path, fixture: &Fixture) -> Vec<u8> {
    let artifact: Value = serde_json::from_slice(&fs::read(artifact).unwrap()).unwrap();
    let mut bytes = decode_hex(
        artifact["bytecode"]["object"].as_str().unwrap(),
        1024 * 1024,
        "authority bytecode",
    )
    .unwrap();
    let service = &fixture.service;
    bytes.extend(service.inbox.config_ref.as_bytes());
    for address in [
        key(4).address(),
        service.submitter,
        service.signers.certifier,
        service.signers.da,
    ] {
        bytes.extend(address_word(address));
    }
    for number in [10, 0, 0] {
        bytes.extend(word(number));
    }
    sign_legacy(&key(1), CHAIN, None, terms(0), &bytes)
        .unwrap()
        .raw()
        .to_vec()
}

fn force(fixture: &Fixture, addr: SocketAddr, nonce: u64, seq: u64) -> Vec<u8> {
    let request = [seq as u8 + 71; 32];
    let policy = [word(7), word(0), word(1), word(2), word(0)];
    let mut input = address_word(fixture.service.submitter).to_vec();
    input.extend(request);
    input.extend(word(seq));
    input.extend(word(0));
    input.extend(policy.as_flattened());
    let mut digest_call =
        commitment(b"forceDigest(address,bytes32,uint64,uint64,(uint8,uint8,uint8,uint8,uint64))")
            .as_bytes()[..4]
            .to_vec();
    digest_call.extend(input);
    let authority = &fixture.driver.authority;
    let mut rpc = AnvilRpc::new(addr).unwrap();
    let digest = rpc
        .call(
            "eth_call",
            json!([{"to":authority,"data":hex(&digest_call)},"latest"]),
        )
        .unwrap();
    let digest = Hash32::new(decode_fixed(digest.as_str().unwrap(), "force digest").unwrap());
    let signature = key(4).sign_digest(digest).unwrap();
    let mut calldata =
        commitment(b"submitForce(bytes32,uint64,uint64,(uint8,uint8,uint8,uint8,uint64),bytes)")
            .as_bytes()[..4]
            .to_vec();
    calldata.extend(request);
    calldata.extend(word(seq));
    calldata.extend(word(0));
    calldata.extend(policy.as_flattened());
    calldata.extend(word(9 * 32));
    calldata.extend(word(65));
    calldata.extend(signature);
    calldata.extend([0; 31]);
    sign_legacy(
        &key(1),
        CHAIN,
        Some(decode_fixed(authority, "authority").unwrap()),
        terms(nonce),
        &calldata,
    )
    .unwrap()
    .raw()
    .to_vec()
}

struct Host {
    gateway: InboxGateway,
    id: u64,
    events: Vec<Value>,
}
impl Host {
    fn command(&mut self, action: Action) -> Reply {
        let command = Command {
            id: self.id,
            action,
        };
        self.id += 1;
        let reply = self.gateway.apply(command.clone());
        assert!(matches!(reply.outcome, Outcome::Ready { .. }), "{reply:?}");
        self.events.push(json!({"command":command,"reply":reply}));
        reply
    }
    fn tick(&mut self, tick: u64) {
        self.command(Action::Tick { reference_us: tick });
    }
    fn submit(&mut self, bytes: &[u8]) {
        self.command(Action::Submit { raw: hex(bytes) });
    }
    fn mine(&mut self, slot: u64) -> Reply {
        self.tick(slot * SLOT);
        self.command(Action::Mine { slot })
    }
    fn finalize(&mut self, slot: u64) -> Reply {
        self.tick(slot * SLOT + FINALITY);
        self.command(Action::Finalize {
            through_height: slot,
        })
    }
    fn deliver(&mut self, slot: u64, reader: &str) {
        self.command(Action::Deliver {
            reader: reader.into(),
            through_height: slot,
            from_height: None,
        });
    }
    fn read(&mut self, slot: u64, reader: &str) -> FinalizedBlock {
        let (reply, block) = self.gateway.read_finalized_block(self.id, reader, slot);
        self.id += 1;
        self.events.push(json!({"reader":reader,"reply":reply}));
        block.unwrap()
    }
    fn cursor(&mut self, slot: u64, reader: &str) -> CurrentCursor {
        let (steps, cursor) = self.gateway.read_current_cursor(&mut self.id, reader, slot);
        self.events.extend(
            steps
                .into_iter()
                .map(|(command, reply)| json!({"command":command,"reply":reply})),
        );
        cursor.unwrap()
    }
}

fn batch_range(run: &Path, effect: &PreparedBatch) -> (u64, u64) {
    let job: Value =
        serde_json::from_slice(&fs::read(run.join(&effect.job_ref.path)).unwrap()).unwrap();
    (
        job["first"].as_u64().unwrap(),
        job["last"].as_u64().unwrap(),
    )
}

fn deliver_d(
    host: &mut Host,
    reader: &mut DeliveryReader,
    name: &str,
    slot: u64,
    tick: u64,
    eid: &mut u64,
    stages: &mut Vec<DeliveryEvent>,
) -> FinalizedBlock {
    host.tick(tick);
    host.deliver(slot, name);
    let block = host.read(slot, name);
    stages.extend(reader.receive_block(&block, tick, eid).unwrap());
    block
}

#[test]
#[ignore = "requires private Anvil and compiled ControlAuthority fixture"]
fn g1_delivery_leaf() {
    use g1_delivery::{BatchSourceSide, DReaderSide, G1Delivery};

    let run = PathBuf::from(env::var_os("FS03_G1_TEST_OUT").expect("FS03_G1_TEST_OUT"));
    let artifact =
        PathBuf::from(env::var_os("FS03_AUTHORITY_ARTIFACT").expect("FS03_AUTHORITY_ARTIFACT"));
    let anvil = PathBuf::from(env::var_os("FS03_ANVIL").expect("FS03_ANVIL"));
    fs::create_dir(&run).unwrap();
    let mut fixture = Fixture::new();
    fixture.driver.readers = [BATCH, CERT, "d-a", "d-b"].map(str::to_owned).into();
    let (_anvil, addr) = launch(&run, &anvil, &fixture);
    let mut host = Host {
        gateway: InboxGateway::connect(addr, fixture.driver.clone(), fixture.service.signers)
            .unwrap(),
        id: 1,
        events: Vec::new(),
    };
    host.submit(&deploy(&artifact, &fixture));
    let mine = host.mine(1);
    let finalize = host.finalize(1);
    for name in [BATCH, CERT, "d-a", "d-b"] {
        host.deliver(1, name);
    }
    let prefix = [host.read(0, BATCH), host.read(1, BATCH)];
    let l1 = Hash32::new(
        decode_fixed(prefix[0].raw_block()["hash"].as_str().unwrap(), "genesis").unwrap(),
    );
    let b_cursor = host.cursor(1, BATCH);
    let c_cursor = host.cursor(1, CERT);
    let open = || {
        G1Delivery::open(
            &run,
            fixture.public.clone(),
            fixture.genesis.clone(),
            fixture.dep.clone(),
            ValidatedDepFixture::load(&fixture.public, fixture.dep.clone()).unwrap(),
            fixture.service.clone(),
            &fixture.driver,
            l1,
            key(1),
            key(3),
            key(2),
        )
        .unwrap()
    };
    let mut leaf = open();
    let mut eid = 1;
    let tick = SLOT + FINALITY;
    assert!(
        leaf.prepare(1, tick, &b_cursor, Some(&c_cursor), terms(2))
            .unwrap()
            .is_none()
    );
    assert_eq!(leaf.reserved_terms(), None);
    let a0 = host.read(0, "d-a");
    assert!(matches!(
        leaf.receive_block(DReaderSide::B, &a0, tick, &mut eid),
        Err(ReadError::Reject(_))
    ));
    assert!(
        leaf.step(DReaderSide::B, tick, &mut eid)
            .unwrap()
            .wait
            .is_some()
    );
    assert!(leaf.head(DReaderSide::B).is_none());
    for (side, blocks) in [
        (DReaderSide::A, [a0, host.read(1, "d-a")]),
        (DReaderSide::B, [host.read(0, "d-b"), host.read(1, "d-b")]),
    ] {
        for block in blocks {
            assert!(
                leaf.receive_block(side, &block, tick, &mut eid)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(leaf.step(side, tick, &mut eid).unwrap().events.is_empty());
        assert_eq!(leaf.head(side), Some(fixture.genesis.clone()));
    }
    save(&run.join("l1-commands.json"), &host.events);

    let fixture_bytes = serde_json::to_vec(&fixture.entries[0].block.virtual_block).unwrap();
    let reference = FileRef {
        sha256: poc_types::hex(&Sha256::digest(&fixture_bytes)),
        ..fixture_reference()
    };
    fs::write(run.join(&reference.path), &fixture_bytes).unwrap();
    let rows = fixture.acceptances(0, 1, &reference);
    let coverage = L1Position {
        block: 1,
        tx: 0,
        log: 0,
    };
    let capture = |leaf: &mut G1Delivery, side, pc, rows: &[RowAcceptance], eid: &mut u64| {
        leaf.capture(
            side,
            ChainView {
                genesis: &fixture.genesis,
                entries: &fixture.entries[..1],
                pc: Some(&position(pc)),
            },
            coverage,
            &[],
            tick + pc,
            rows,
            eid,
        )
        .unwrap()
    };
    let g_events = capture(&mut leaf, BatchSourceSide::Batcher, 1, &rows, &mut eid);
    assert_eq!(g_events.len(), 1);
    assert_eq!(g_events[0].stage, DeliveryStage::GCommitted);
    assert_eq!(g_events[0].first, 1);
    assert!(capture(&mut leaf, BatchSourceSide::Batcher, 1, &rows, &mut eid).is_empty());
    assert!(capture(&mut leaf, BatchSourceSide::Certifier, 2, &rows, &mut eid).is_empty());
    leaf.set_batcher_available(false);
    assert!(matches!(
        leaf.prepare(2, tick + 2, &b_cursor, Some(&c_cursor), terms(2)),
        Err(ReadError::Wait(reason)) if reason == "Batcher unavailable"
    ));
    assert_eq!(leaf.reserved_terms(), None);
    leaf.set_batcher_available(true);
    assert!(matches!(
        leaf.prepare(3, tick + 2, &c_cursor, Some(&b_cursor), terms(1)),
        Err(ReadError::Reject(_))
    ));
    assert!(matches!(
        leaf.prepare(4, tick + 2, &b_cursor, Some(&c_cursor), terms(1)),
        Err(ReadError::Wait(reason)) if reason == "exact committed GFR position unavailable"
    ));
    assert_eq!(leaf.reserved_terms(), Some(terms(1)));
    assert_eq!(leaf.reserved_terms(), Some(terms(1)));
    assert!(matches!(
        leaf.prepare(5, tick + 2, &b_cursor, Some(&c_cursor), terms(2)),
        Err(ReadError::Wait(reason)) if reason == "exact committed GFR position unavailable"
    ));
    assert_eq!(leaf.reserved_terms(), Some(terms(1)));

    drop(leaf);
    let mut leaf = open();
    assert_eq!(leaf.reserved_terms(), Some(terms(1)));
    assert_eq!(
        capture(&mut leaf, BatchSourceSide::Batcher, 1, &rows, &mut eid),
        g_events
    );
    assert!(capture(&mut leaf, BatchSourceSide::Certifier, 1, &rows, &mut eid).is_empty());
    assert!(capture(&mut leaf, BatchSourceSide::Certifier, 2, &[], &mut eid).is_empty());
    let prepared = leaf
        .prepare(6, tick + 3, &b_cursor, Some(&c_cursor), terms(2))
        .unwrap()
        .unwrap();
    assert_eq!(batch_range(&run, &prepared), (1, 1));
    let raw = fs::read(run.join(&prepared.raw_tx_ref.path)).unwrap();
    assert_eq!(commitment(&raw), prepared.tx_hash);
    assert_eq!(prepared.nonce, 1);
    assert!(
        leaf.observe_inclusion(&mine, SLOT, tick, &mut eid)
            .unwrap()
            .is_none()
    );
    assert!(
        leaf.observe_finality(&finalize, &mut eid)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        leaf.reconcile(7, &prefix),
        Err(ReadError::Wait(_))
    ));

    drop(leaf);
    let mut leaf = open();
    assert_eq!(leaf.reserved_terms(), Some(terms(1)));
    let recovered = leaf
        .prepare(8, tick + 4, &b_cursor, None, terms(2))
        .unwrap()
        .unwrap();
    assert_eq!(recovered, prepared);
    assert!(recovered.released(0).is_err());
    let effect = prepared.released(17).unwrap();
    assert_eq!(effect.lane, types::L1Lane::Batch);
    assert_eq!(effect.release_seq, 17);
    assert_eq!(effect.nonce, 1);
    assert_eq!(effect.tx_hash, commitment(&raw));
}

#[test]
#[ignore = "requires private Anvil and compiled ControlAuthority fixture"]
fn fifo_finalized_and_independent_n64() {
    let run = PathBuf::from(env::var_os("FS03_TEST_OUT").expect("FS03_TEST_OUT"));
    let artifact =
        PathBuf::from(env::var_os("FS03_AUTHORITY_ARTIFACT").expect("FS03_AUTHORITY_ARTIFACT"));
    let anvil = PathBuf::from(env::var_os("FS03_ANVIL").expect("FS03_ANVIL"));
    fs::create_dir(&run).unwrap();
    let fixture = Fixture::new();
    let (_anvil, addr) = launch(&run, &anvil, &fixture);
    let mut host = Host {
        gateway: InboxGateway::connect(addr, fixture.driver.clone(), fixture.service.signers)
            .unwrap(),
        id: 1,
        events: Vec::new(),
    };
    let mut service = fixture.delivery(&run);
    let mut g_batch = fixture.source();
    let mut g_cert = fixture.source();
    let mut stages = Vec::new();
    let mut waits = Vec::new();
    let mut eid = 1;
    let mut seq = 1;
    let mut next = || {
        let value = seq;
        seq += 1;
        value
    };
    let fixture_data = json!({
        "backend":"chain-view-fixture","config":fixture.public,"genesis":fixture.genesis,"dep":fixture.dep,
        "rows":fixture.entries.iter().map(|e| &e.block.virtual_block).collect::<Vec<_>>(),
    });
    let fixture_bytes = serde_json::to_vec(&fixture_data).unwrap();
    let reference = FileRef {
        sha256: poc_types::hex(&Sha256::digest(&fixture_bytes)),
        ..fixture_reference()
    };
    fs::write(run.join(&reference.path), &fixture_bytes).unwrap();

    host.submit(&deploy(&artifact, &fixture));
    host.mine(1);
    host.finalize(1);
    host.deliver(1, BATCH);
    host.deliver(1, CERT);
    let mut prefix = vec![host.read(0, BATCH), host.read(1, BATCH)];
    let l1 = Hash32::new(
        decode_fixed(prefix[0].raw_block()["hash"].as_str().unwrap(), "genesis").unwrap(),
    );
    let mut readers = [fixture.reader(&run, "A", l1), fixture.reader(&run, "B", l1)];
    for (index, name) in ["A", "B"].into_iter().enumerate() {
        host.deliver(1, name);
        for slot in 0..=1 {
            readers[index]
                .receive_block(&host.read(slot, name), SLOT + FINALITY, &mut eid)
                .unwrap();
        }
        assert!(
            readers[index]
                .step(SLOT + FINALITY, &mut eid)
                .unwrap()
                .events
                .is_empty()
        );
    }

    let first = fixture.capture(&mut g_batch, 0, 1, 1_050_000, &reference);
    fixture.capture(&mut g_cert, 0, 1, 1_060_000, &reference);
    let g_event = record_g(&run, &first[0], &mut eid).unwrap();
    let mut conflicting = first[0].clone();
    conflicting["post_root"] = json!(Hash32::new([99; 32]));
    assert!(matches!(
        record_g(&run, &conflicting, &mut eid),
        Err(ReadError::Reject(_))
    ));
    assert_eq!(record_g(&run, &first[0], &mut eid).unwrap(), g_event);
    stages.push(g_event);

    let b_cursor = host.cursor(1, BATCH);
    let c_cursor = host.cursor(1, CERT);
    service.set_batcher_available(false);
    assert!(matches!(service.prepare(
        next(),3_540_000,&b_cursor,Some(&c_cursor),&g_batch,&g_cert,terms(2),
    ),Err(ReadError::Wait(_))));
    service.set_batcher_available(true);
    assert!(matches!(
        service.prepare(
            next(),
            3_550_000,
            &b_cursor,
            Some(&b_cursor),
            &g_batch,
            &g_cert,
            terms(2)
        ),
        Err(ReadError::Reject(_))
    ));
    service.set_certifier_available(false);
    assert!(matches!(
        service.prepare(
            next(),
            3_570_000,
            &b_cursor,
            Some(&c_cursor),
            &g_batch,
            &g_cert,
            terms(2)
        ),
        Err(ReadError::Wait(_))
    ));
    drop(service);
    service = fixture.delivery(&run);
    let first = service
        .prepare(
            next(),
            3_600_000,
            &b_cursor,
            Some(&c_cursor),
            &g_batch,
            &g_cert,
            terms(2),
        )
        .unwrap()
        .unwrap();
    assert_eq!(batch_range(&run, &first), (1, 1));
    let raw = fs::read(run.join(&first.raw_tx_ref.path)).unwrap();
    host.submit(&force(&fixture, addr, 1, 0));
    host.submit(&raw);
    drop(service); // The external submission result was lost to the reopened outbox owner.
    service = fixture.delivery(&run);
    let recovered = service
        .prepare(
            next(),
            3_700_000,
            &b_cursor,
            None,
            &g_batch,
            &g_cert,
            terms(100),
        )
        .unwrap()
        .unwrap();
    assert_eq!(recovered, first);
    let released = recovered.released(50).unwrap();
    save(&run.join("released-action.json"), &released);
    assert!(matches!(
        service.reconcile(next(), &prefix),
        Err(ReadError::Wait(_))
    ));
    let mine = host.mine(2);
    let included = service
        .observe_inclusion(&mine, 4_000_000, 4_020_000, &mut eid)
        .unwrap()
        .unwrap();
    assert_eq!(included.tick_us, 4_000_000);
    assert_eq!(
        service
            .observe_inclusion(&mine, 4_000_000, 4_030_000, &mut eid)
            .unwrap(),
        Some(included.clone())
    );
    stages.push(included);
    assert!(matches!(
        service.reconcile(next(), &prefix),
        Err(ReadError::Wait(_))
    ));
    let finality = host.finalize(2);
    stages.push(
        service
            .observe_finality(&finality, &mut eid)
            .unwrap()
            .unwrap(),
    );
    host.deliver(2, BATCH);
    prefix.push(host.read(2, BATCH));
    assert!(matches!(
        service.reconcile(next(), &prefix).unwrap(),
        Some(JobTerminal::Accepted { .. })
    ));

    let first_d = deliver_d(
        &mut host,
        &mut readers[0],
        "A",
        2,
        5_510_000,
        &mut eid,
        &mut stages,
    );
    let record = &first_d.accepted()[0];
    assert_eq!(record.position().tx, 1);
    assert_eq!(record.position().log, 0);
    assert_eq!(record.rpc_log_index(), 1);
    let first_data = service.retrieve_da(next(), record.commitment()).unwrap();
    service.set_da_available(false);
    assert!(matches!(service.retrieve_da(next(), record.commitment()), Err(ReadError::Wait(_))));
    service.set_da_available(true);
    stages.push(
        readers[0]
            .offer_da(record.position(), first_data.payload(), 5_511_000, &mut eid)
            .unwrap(),
    );
    stages.extend(readers[0].step(5_512_000, &mut eid).unwrap().events);
    let b_record = deliver_d(
        &mut host,
        &mut readers[1],
        "B",
        2,
        5_520_000,
        &mut eid,
        &mut stages,
    )
    .accepted()[0]
        .clone();
    assert!(matches!(
        readers[1].offer_da(b_record.position(), b"wrong bytes", 5_520_001, &mut eid),
        Err(ReadError::Reject(_))
    ));
    let wait = readers[1].step(5_520_002, &mut eid).unwrap().wait.unwrap();
    waits.push(json!({"tick_us":5_520_002,"reader":"B","position":format!("{:?}",wait.position),
        "reason":format!("{:?}",wait.reason)}));
    assert_eq!(wait.position, InputPoint::Log(b_record.position()));
    assert_eq!(
        wait.reason,
        WaitReason::Feature11AcceptedPayloadRequired {
            commitment: b_record.commitment()
        }
    );

    let rest = fixture.capture(&mut g_batch, 1, 6, 6_060_000, &reference);
    for row in &rest {
        stages.push(record_g(&run, row, &mut eid).unwrap());
    }
    let b_cursor = host.cursor(2, BATCH);
    assert!(matches!(
        service.prepare(
            next(),
            6_080_000,
            &b_cursor,
            Some(&c_cursor),
            &g_batch,
            &g_cert,
            terms(3)
        ),
        Err(ReadError::Wait(_))
    ));
    host.deliver(2, CERT);
    // The two G views bind the same committed range. Only the Certifier's
    // captured proof covers the later L1 block, which contains no RESUME.
    let cert_coverage = host.read(2, CERT).accepted()[0].position();
    g_cert
        .capture(
            ChainView {
                genesis: &fixture.genesis,
                entries: &fixture.entries,
                pc: Some(&position(6)),
            },
            cert_coverage,
            &[],
            6_070_000,
            &fixture.acceptances(1, 6, &reference),
        )
        .unwrap();

    // Deliberately delay later batches to b63, b64 and b65 to exercise N64 boundaries.
    // Reader B receives all headers and later DA while the first acceptance stays unresolved.
    for slot in 3..=65 {
        let mut effect = None;
        let batch = match slot {
            63 => Some((2, 3, 3)),
            64 => Some((4, 5, 5)),
            65 => Some((6, 6, 6)),
            _ => None,
        };
        if let Some((first, last, nonce)) = batch {
            let b = host.cursor(slot - 1, BATCH);
            let c = host.cursor(slot - 1, CERT);
            let prepared = service
                .prepare(
                    next(),
                    (slot - 1) * SLOT + FINALITY + 30_000,
                    &b,
                    Some(&c),
                    &g_batch,
                    &g_cert,
                    terms(nonce),
                )
                .unwrap()
                .unwrap();
            assert_eq!(batch_range(&run, &prepared), (first, last));
            host.submit(&fs::read(run.join(&prepared.raw_tx_ref.path)).unwrap());
            if slot == 63 {
                host.submit(&force(&fixture, addr, 4, 1));
            }
            effect = Some(prepared);
        }
        let mine = host.mine(slot);
        if effect.is_some() {
            stages.push(
                service
                    .observe_inclusion(&mine, slot * SLOT, slot * SLOT, &mut eid)
                    .unwrap()
                    .unwrap(),
            );
        }
        let finality = host.finalize(slot);
        if effect.is_some() {
            stages.push(
                service
                    .observe_finality(&finality, &mut eid)
                    .unwrap()
                    .unwrap(),
            );
        }
        host.deliver(slot, BATCH);
        host.deliver(slot, CERT);
        prefix.push(host.read(slot, BATCH));
        if effect.is_some() {
            assert!(matches!(
                service.reconcile(next(), &prefix).unwrap(),
                Some(JobTerminal::Accepted { .. })
            ));
        }
        for (index, name) in ["A", "B"].into_iter().enumerate() {
            let tick = slot * SLOT + FINALITY + 10_000 + 10_000 * index as u64;
            let block = deliver_d(
                &mut host,
                &mut readers[index],
                name,
                slot,
                tick,
                &mut eid,
                &mut stages,
            );
            if let Some(record) = block.accepted().first() {
                if slot == 63 {
                    assert_eq!(record.position().tx, 0);
                }
                let data = service.retrieve_da(next(), record.commitment()).unwrap();
                stages.push(
                    readers[index]
                        .offer_da(record.position(), data.payload(), tick, &mut eid)
                        .unwrap(),
                );
            }
            let progress = readers[index].step(tick, &mut eid).unwrap();
            if index == 1 {
                assert!(progress.events.is_empty());
                let wait = progress.wait.unwrap();
                waits.push(json!({"tick_us":tick,"reader":"B","position":format!("{:?}",wait.position),
                    "reason":format!("{:?}",wait.reason)}));
                assert_eq!(wait.position, InputPoint::Log(b_record.position()));
                assert_eq!(
                    wait.reason,
                    WaitReason::Feature11AcceptedPayloadRequired {
                        commitment: b_record.commitment()
                    }
                );
            }
            stages.extend(progress.events);
        }
    }
    let tick = 65 * SLOT + FINALITY + 20_001;
    stages.push(
        readers[1]
            .offer_da(b_record.position(), first_data.payload(), tick, &mut eid)
            .unwrap(),
    );
    stages.extend(readers[1].step(tick, &mut eid).unwrap().events);
    assert_eq!(readers[0].head(), readers[1].head());
    let d_head = readers[0].head();

    for name in ["A", "B"] {
        for height in 1..=6 {
            let path = run.join(format!("delivery/raw/d-executed-{name}-{height}.json"));
            let raw: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            if height < 6 {
                assert_eq!(
                    raw["native_hash"],
                    json!(fixture.entries[height - 1].block.native_hash)
                );
                let expected = &fixture.entries[height - 1].block;
                assert_eq!(raw["derived"]["state"], json!(expected.state));
                assert_eq!(raw["derived"]["native_block"], json!(expected.native_block));
                assert_eq!(raw["parent_deadline"], 64);
                assert_eq!(raw["inclusion"]["record_deadline"], 64);
                assert_eq!(
                    raw["inclusion"]["inclusion_block"],
                    match height {
                        1 => 2,
                        2 | 3 => 63,
                        _ => 64,
                    }
                );
            } else {
                assert_eq!(raw["derived"]["cause"]["kind"], "fallback");
                assert_eq!(raw["derived"]["cause"]["frontier"]["height"], 64);
            }
        }
    }
    drop(readers);
    let mut restarted = fixture.reader(&run, "A", l1);
    for slot in 0..=65 {
        let block = host.read(slot, "A");
        restarted.receive_block(&block, tick, &mut eid).unwrap();
        for accepted in block.accepted() {
            let data = service.retrieve_da(next(), accepted.commitment()).unwrap();
            restarted
                .offer_da(accepted.position(), data.payload(), tick, &mut eid)
                .unwrap();
        }
    }
    assert!(restarted.step(tick, &mut eid).unwrap().events.is_empty());
    assert_eq!(restarted.head(), d_head);

    let b = host.cursor(65, BATCH);
    let c = host.cursor(65, CERT);
    assert!(
        service
            .prepare(next(), tick, &b, Some(&c), &g_batch, &g_cert, terms(7))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        stages
            .iter()
            .filter(|e| e.stage == DeliveryStage::Included)
            .map(|e| (e.first, e.last))
            .collect::<Vec<_>>(),
        [(1, 1), (2, 3), (4, 5), (6, 6)]
    );
    save(&run.join("stages.json"), &stages);
    save(&run.join("waits.json"), &waits);
    save(&run.join("driver-trace.json"), &host.events);
    save(
        &run.join("rpc-transcript.json"),
        &host.gateway.drain_rpc_evidence(),
    );
    save(
        &run.join("result.json"),
        &json!({
            "status":"PASS","backend":"real-anvil / chain-view fixture","seed":"none (explicit)",
            "fifo":[[1,1],[2,3],[4,5],[6,6]],"inclusion_blocks":[2,63,64,65],
            "source_head":6,"d_head":d_head,"reader_b_delayed_through":65,
        }),
    );
}
