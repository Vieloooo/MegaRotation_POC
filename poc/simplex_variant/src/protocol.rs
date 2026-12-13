//! Single-lease OS-1. Each Machine has private history, signed votes, shards,
//! input queue and timer. Quorums are made from individually verified native
//! votes received on the simulated network, never from the observer.
use crate::{
    config::*,
    crypto::{self, Crypto, Kind},
    metrics::Trace,
    network::{self, Action, Input, Machine},
    payload::{self, Hash},
    wire::{self, Header, *},
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const EXPIRE: u64 = 1;
const BUILD: u64 = 2;
const EXECUTE: u64 = 3;
const RELEASE_AC: u64 = 4;
const DECODE: u64 = 5;
const fn timer(v: u64, event: u64) -> u64 {
    (v << 8) | event
}

#[derive(Default)]
struct Votes {
    // Verified votes retained with their signer. A mask alone is not a certificate.
    signatures: BTreeMap<usize, Vec<u8>>,
}
impl Votes {
    fn add(&mut self, peer: usize, sig: &[u8]) -> bool {
        if self.signatures.contains_key(&peer) {
            return false;
        }
        self.signatures.insert(peer, sig.to_vec());
        true
    }
    fn has(&self, threshold: u32) -> bool {
        self.signatures.len() >= threshold as usize
    }
    fn mask(&self) -> u16 {
        self.signatures.keys().fold(0, |a, i| a | 1 << i)
    }
}

#[derive(Default)]
struct Round {
    header: Option<Header>,
    id: Hash,
    received: u64,
    preparing: bool,
    storage: Hash,
    waiting: Vec<(usize, Vec<u8>)>,
    proposal_sig: Vec<u8>,
    votes: [Votes; 5],
    shards: BTreeMap<usize, Vec<u8>>,
    body: Option<Vec<u8>>,
    assigned: bool,
    reconstructing: bool,
    decoded: bool,
    valid: bool,
    notarized: bool,
    ac_pending: bool,
    available: bool,
    qualified: bool,
    decided: bool,
    executing: bool,
    state: Option<Hash>,
}
impl Round {
    fn votes(&self, tag: u8) -> &Votes {
        &self.votes[usize::from(tag - NOTAR)]
    }
    fn header(&self) -> &Header {
        self.header.as_ref().expect("header present")
    }
    fn stored(&self) -> bool {
        if self.header().coded {
            self.votes(STORE).has((D + F) as u32) && self.votes(LINK).has((F + 1) as u32)
        } else {
            self.votes(STORE).has((F + 1) as u32)
        }
    }
}

#[derive(Default, Clone)]
struct Journal {
    signed: BTreeMap<(u64, u8), Hash>,
    largest: u64,
    longest: Vec<Hash>,
    // An issued header can precede our N vote. Retain its stream across retries.
    offered: Vec<Hash>,
}
impl Journal {
    fn permits(&self, v: u64, tag: u8) -> bool {
        let had = |k| self.signed.contains_key(&(v, k));
        !had(tag)
            && match tag {
                NOTAR => v > self.largest && !had(DUMMY),
                DUMMY => !had(FINAL),
                FINAL => !had(DUMMY),
                _ => true,
            }
    }
    fn record(&mut self, v: u64, tag: u8, id: Hash) {
        assert!(self.permits(v, tag));
        if tag == NOTAR {
            self.largest = v
        }
        self.signed.insert((v, tag), id);
    }
    // Each fixture block appends one leaf, so a voter already has the leaf
    // hashes of the parent path. Generate the comparison from those hashes.
    fn extend_lock(&mut self, items: &[Hash]) -> bool {
        Self::retain_prefix(&mut self.longest, items)
    }
    fn retain_prefix(lock: &mut Vec<Hash>, items: &[Hash]) -> bool {
        if items.starts_with(lock) {
            lock.extend_from_slice(&items[lock.len()..]);
            true
        } else {
            lock.starts_with(items)
        }
    }
}

struct Node {
    cfg: Config,
    domain: Hash,
    me: usize,
    crypto: Crypto,
    rounds: BTreeMap<u64, Round>,
    log: Journal,
    now: u64,
    cursor: u64,
    deadline: u64,
    resolved: u64,
    decided: u64,
    issued: u64,
    wake: Option<(u64, u64)>,
    adaptive_cap: u64,
    trace: Arc<Mutex<Trace>>,
    actions: Vec<Action>,
}
impl Node {
    fn new(cfg: Config, me: usize, crypto: Crypto, trace: Arc<Mutex<Trace>>) -> Self {
        let domain = cfg.cid();
        let mut rounds = BTreeMap::new();
        rounds.insert(
            0,
            Round {
                valid: true,
                available: true,
                qualified: true,
                notarized: true,
                decided: true,
                state: Some(ZERO),
                ..Default::default()
            },
        );
        let cap = cfg.byte_limit.min(4 * cfg.work(1));
        Self {
            cfg,
            domain,
            me,
            crypto,
            rounds,
            log: Journal::default(),
            now: 0,
            cursor: 1,
            deadline: 0,
            resolved: 0,
            decided: 0,
            issued: 0,
            wake: None,
            adaptive_cap: cap,
            trace,
            actions: vec![],
        }
    }
    fn out(&mut self, mut dest: Vec<usize>, bytes: Vec<u8>) {
        dest.retain(|i| *i != self.me);
        if dest.is_empty() {
            return;
        }
        let cost = (bytes.len() * dest.len()) as u64;
        let mut t = self.trace.lock().unwrap();
        t.wire[bytes[0] as usize] += cost;
        t.egress[self.me] += cost;
        self.actions.push(Action::Send(dest, bytes));
    }
    fn broadcast(&mut self, bytes: Vec<u8>) {
        self.out((0..N).collect(), bytes)
    }
    // 2f+1 nearby custodians include the leader. At least f+1 of them
    // can respond even if all f faulty identities refuse to help.
    fn helpers(&self) -> Vec<usize> {
        let a = self.cfg.leader;
        let mut ids: Vec<_> = (0..N).collect();
        ids.sort_by_key(|i| (self.cfg.split() && i % 2 != a % 2, (i + N - a) % N));
        ids.truncate(2 * F + 1);
        ids
    }
    fn arm(&mut self) {
        self.deadline = self.now + self.cfg.timeout_us * 1000;
        self.actions
            .push(Action::At(self.deadline, timer(self.cursor, EXPIRE)));
    }
    fn invalid(&self) {
        self.trace.lock().unwrap().invalid += 1
    }
    fn path(&self, mut tip: u64) -> Vec<Hash> {
        let mut leaves = vec![];
        while tip > 0 {
            let h = self.rounds[&tip].header();
            leaves.push(h.leaf);
            tip = h.parent
        }
        leaves.reverse();
        leaves
    }
    fn sign(&mut self, v: u64, tag: u8) {
        let r = self.rounds.entry(v).or_default();
        let (id, parent, coord) = match tag {
            DUMMY => (ZERO, 0, v),
            STORE | LINK => (r.storage, 0, 0),
            _ => (r.id, r.header().parent, v),
        };
        self.log.record(v, tag, id);
        let sig = self.crypto.sign(kind(tag).unwrap(), coord, parent, id);
        assert!(r.votes[(tag - NOTAR) as usize].add(self.me, &sig));
        self.broadcast(frame(tag, v, id, &sig))
    }
    fn receive(&mut self, from: usize, bytes: Vec<u8>) -> bool {
        let Some((tag, v, id, raw)) = wire::split(&bytes) else {
            self.invalid();
            return false;
        };
        if v == 0 || v > self.cfg.lease || from >= N || tag > OFFER {
            self.invalid();
            return false;
        }
        if tag == PROPOSAL || tag == OFFER {
            if from != self.cfg.leader {
                self.invalid();
                return false;
            }
            let Some((h, sig)) = Header::decode(raw) else {
                self.invalid();
                return false;
            };
            if h.v != v
                || h.parent >= v
                || h.index == 0
                || h.index > v
                || h.index > self.cfg.blocks
                || (if tag == OFFER {
                    h.storage(self.domain)
                } else {
                    h.digest(self.domain)
                }) != id
                || !self
                    .crypto
                    .verify(from, Kind::Propose, v, h.parent, id, sig)
            {
                self.invalid();
                return false;
            }
            let r = self.rounds.entry(v).or_default();
            if r.header.is_some() {
                if r.storage != h.storage(self.domain) {
                    self.invalid();
                    return false;
                }
                if tag == OFFER {
                    return false;
                }
                if !r.preparing {
                    if r.id != id {
                        self.invalid();
                        return false;
                    }
                    // Same authenticated core may repair a previously bad proof.
                    if !r.valid {
                        r.header = Some(h);
                        return true;
                    }
                    return false;
                }
                r.valid = false;
            }
            r.storage = h.storage(self.domain);
            r.preparing = tag == OFFER;
            r.proposal_sig = sig.to_vec();
            r.id = id;
            r.header = Some(h);
            r.received = self.now;
            for (sender, msg) in std::mem::take(&mut r.waiting) {
                self.receive(sender, msg);
            }
            return true;
        }
        let r = self.rounds.entry(v).or_default();
        if tag != DUMMY && (r.header.is_none() || (r.preparing && matches!(tag, NOTAR | FINAL))) {
            if r.waiting.len() < N * 8 {
                r.waiting.push((from, bytes))
            }
            return false;
        }
        let bound = match tag {
            DUMMY => ZERO,
            NOTAR | FINAL => r.id,
            _ => r.storage,
        };
        if bound != id {
            self.invalid();
            return false;
        }
        if let Some(k) = kind(tag) {
            let (coord, parent) = match tag {
                DUMMY => (v, 0),
                STORE | LINK => (0, 0),
                _ => (v, r.header().parent),
            };
            if !self.crypto.verify(from, k, coord, parent, id, raw) {
                self.invalid();
                return false;
            }
            let votes = &mut r.votes[(tag - NOTAR) as usize];
            let threshold = match tag {
                LINK => F + 1,
                STORE => {
                    if r.header.as_ref().unwrap().coded {
                        D + F
                    } else {
                        F + 1
                    }
                }
                _ => Q as usize,
            };
            let fresh = votes.add(from, raw);
            return fresh && votes.signatures.len() == threshold;
        }
        if tag == BODY {
            if from != self.cfg.leader
                || r.header().coded
                || !r.header().body_matches(self.domain, raw)
            {
                self.invalid();
                return false;
            }
            if r.body.is_some() {
                return false;
            }
            r.body = Some(raw.to_vec());
            r.assigned = true;
            r.decoded = true;
            self.trace.lock().unwrap().views.get_mut(&v).unwrap().body[self.me] = Some(self.now);
            return true;
        }
        if !r.header().coded || (tag == PART && from != self.cfg.leader) {
            self.invalid();
            return false;
        }
        let index = if tag == PART { self.me } else { from };
        if r.shards.contains_key(&index) {
            return false;
        }
        if !payload::check(r.header().data, index, raw) {
            self.invalid();
            return false;
        }
        r.shards.insert(index, raw.to_vec());
        if tag == PART {
            r.assigned = true;
            if self.cfg.mode.optimized() {
                self.out(self.helpers(), frame(ECHO, v, id, raw));
            } else {
                self.broadcast(frame(ECHO, v, id, raw))
            }
        }
        let r = &self.rounds[&v];
        if !r.reconstructing && r.shards.len() >= D {
            let Some(body) = payload::recover(r.header().data, &r.shards) else {
                self.invalid();
                return true;
            };
            if !r.header().body_matches(self.domain, &body) {
                self.invalid();
                return true;
            }
            let r = self.rounds.get_mut(&v).unwrap();
            r.reconstructing = true;
            r.body = Some(body);
            self.actions.push(Action::At(
                self.now + self.cfg.decode_us * 1000,
                timer(v, DECODE),
            ));
        }
        true
    }
    // The path and all its gaps must be certified using local evidence.
    fn admit(&self, v: u64) -> bool {
        let r = &self.rounds[&v];
        let h = r.header();
        let Some(p) = self.rounds.get(&h.parent) else {
            return false;
        };
        if !p.notarized || p.id != h.ph {
            return false;
        }
        if h.parent > 0 {
            if h.index != p.header().index + 1 || h.k <= p.header().k {
                return false;
            }
        } else if h.index != 1 {
            return false;
        }
        if !(h.parent + 1..v).all(|x| self.rounds.get(&x).is_some_and(|s| s.votes(DUMMY).has(Q))) {
            return false;
        }
        let root = p
            .header
            .as_ref()
            .map_or_else(|| payload::root(&[]), |b| b.root);
        h.shape(&self.cfg, root)
    }
    // Charge the entire suffix after the earliest data gap, including this
    // proposal. Only the first gap must be tracked along a linear path.
    fn debt(&self, mut v: u64) -> (u64, u64, u64) {
        let mut debt = (0, 0, u64::MAX);
        let (mut count, mut bytes) = (0, 0);
        while v > 0 {
            let r = &self.rounds[&v];
            if r.qualified {
                break;
            }
            count += 1;
            bytes += r.header().bytes as u64;
            if !r.available {
                debt = (count, bytes, v)
            }
            v = r.header().parent;
        }
        debt
    }
    fn allowed(&self, v: u64) -> bool {
        let r = &self.rounds[&v];
        let h = r.header();
        if !(self.cursor..self.cursor + VIEW_CAP).contains(&v)
            || self.now >= self.deadline && self.cursor == v
            || !self.log.permits(v, NOTAR)
            || !h.timely(&self.cfg, r.received)
        {
            return false;
        }
        match self.cfg.mode {
            Mode::Full => r.state.is_some(),
            Mode::Coded => r.assigned && self.rounds[&h.parent].qualified,
            _ => {
                let (n, b, oldest) = self.debt(v);
                n <= self.cfg.hard(v) && b <= self.cfg.byte_limit && oldest >= self.cursor
            }
        }
    }
    fn set_available(&mut self, v: u64) {
        let r = self.rounds.get_mut(&v).unwrap();
        if r.available {
            return;
        }
        r.available = true;
        let mut trace = self.trace.lock().unwrap();
        let obs = trace.views.get_mut(&v).unwrap();
        obs.ac[self.me] = Some(self.now);
        if self.me == 0 {
            obs.signers[1] = r.votes(STORE).mask();
            obs.signers[2] = r.votes(LINK).mask();
        }
    }
    fn qualify(&mut self, v: u64) {
        let r = &self.rounds[&v];
        if r.header.is_none() {
            return;
        }
        if !r.valid {
            if !self.admit(v) {
                return;
            }
            self.rounds.get_mut(&v).unwrap().valid = true
        }
        let r = &self.rounds[&v];
        let parent = r.header().parent;
        // No storage or linkage attestation before interval verification.
        let os = self.cfg.mode.optimized()
            && !(self.me == self.cfg.leader && self.cfg.withhold_view == v);
        let store =
            os && r.assigned && (r.header().coded || r.decoded) && self.log.permits(v, STORE);
        let link = os && r.header().coded && r.decoded && self.log.permits(v, LINK);
        if store {
            self.sign(v, STORE)
        }
        if link {
            self.sign(v, LINK)
        }
        let r = &self.rounds[&v];
        if self.cfg.mode.optimized() && !r.ac_pending && r.stored() {
            self.rounds.get_mut(&v).unwrap().ac_pending = true;
            if self.cfg.ac_delay_us == 0 {
                self.set_available(v)
            } else {
                self.actions.push(Action::At(
                    self.now + self.cfg.ac_delay_us * 1000,
                    timer(v, RELEASE_AC),
                ))
            }
        } else if !self.cfg.mode.optimized() && !r.available && r.state.is_some() {
            self.set_available(v)
        }
        if self.rounds[&v].preparing {
            if self.me != self.cfg.leader
                || !self.rounds[&v].available
                || v < self.cursor
                || self.log.signed.contains_key(&(v, DUMMY))
            {
                return;
            }
            self.release_header(v);
        }
        let r = &self.rounds[&v];
        if !r.preparing && r.decoded && !r.executing && self.rounds[&parent].state.is_some() {
            self.rounds.get_mut(&v).unwrap().executing = true;
            self.actions.push(Action::At(
                self.now + self.cfg.exec_us * 1000,
                timer(v, EXECUTE),
            ));
        }
        if self.allowed(v) {
            let items = self.path(v);
            if self.log.extend_lock(&items) {
                {
                    let mut trace = self.trace.lock().unwrap();
                    let row = trace.views.get_mut(&v).unwrap();
                    row.vote[self.me] = Some(self.now);
                    row.first_receipt[self.me] = Some(self.rounds[&v].received);
                }
                self.sign(v, NOTAR)
            }
        }
        let r = &self.rounds[&v];
        if !r.notarized && r.votes(NOTAR).has(Q) {
            let mut t = self.trace.lock().unwrap();
            let obs = t.views.get_mut(&v).unwrap();
            obs.nc[self.me] = Some(self.now);
            if self.me == 0 {
                obs.signers[0] = r.votes(NOTAR).mask()
            }
            self.rounds.get_mut(&v).unwrap().notarized = true;
        }
        let r = &self.rounds[&v];
        if !r.qualified && r.available && r.notarized && self.rounds[&parent].qualified {
            self.trace
                .lock()
                .unwrap()
                .views
                .get_mut(&v)
                .unwrap()
                .qualified[self.me] = Some(self.now);
            self.rounds.get_mut(&v).unwrap().qualified = true;
            if self.me == self.cfg.leader && self.cfg.adaptive {
                let dur = self.now - self.rounds[&v].header().p;
                let work = self.cfg.work(self.rounds[&v].header().index);
                let floor = if self.cfg.split() { 16 * MS } else { 4 * MS };
                let budget = floor + self.cfg.ac_delay_us * 1000 + work * 8000 / self.cfg.mbps;
                self.adaptive_cap = if dur > 2 * budget {
                    (self.adaptive_cap / 2).max(work)
                } else if dur < budget + floor {
                    self.adaptive_cap.saturating_add(work)
                } else {
                    self.adaptive_cap
                }
                .min(self.cfg.byte_limit)
            }
        }
    }
    fn decide(&mut self, v: u64) {
        if self.rounds[&v].decided {
            return;
        }
        let mut tip = v;
        let fc = self.rounds[&v].votes(FINAL).mask();
        while tip != self.decided {
            assert!(tip > self.decided, "incompatible decision");
            let r = self.rounds.get_mut(&tip).unwrap();
            assert!(r.qualified);
            r.decided = true;
            let mut t = self.trace.lock().unwrap();
            let obs = t.views.get_mut(&tip).unwrap();
            obs.final_at[self.me] = Some(self.now);
            if self.me == 0 {
                obs.signers[3] = fc;
                obs.fc_view = Some(v);
            }
            if r.header().index == self.cfg.blocks
                && obs.final_at.iter().flatten().count() == self.cfg.active()
            {
                t.end = self.now;
                self.actions.push(Action::Finish);
            }
            tip = r.header().parent;
        }
        self.decided = v;
        if self.cursor <= v {
            self.resolved = v;
            self.cursor = v + 1;
            self.arm()
        }
    }
    fn progress(&mut self, from: u64) {
        // Commit expiry first even on an equal-time data or control event.
        if self.now >= self.deadline
            && self.cursor <= self.cfg.lease
            && self.log.permits(self.cursor, DUMMY)
        {
            self.sign(self.cursor, DUMMY)
        }
        // A late AC for an ancestor can unblock several buffered views. Never
        // use a local dummy path as evidence for the missing parent of a child.
        let hi = self.rounds.last_key_value().unwrap().0.to_owned();
        let start = from.min(self.cursor);
        for v in start..=hi {
            if !self.rounds.contains_key(&v) {
                continue;
            }
            if self.rounds[&v].votes(DUMMY).has(Q) {
                self.trace.lock().unwrap().local_dc.entry(v).or_default()[self.me]
                    .get_or_insert(self.now);
            }
            self.qualify(v);
            if self.cursor == v {
                if self.rounds[&v].qualified {
                    if self.now < self.deadline && self.log.permits(v, FINAL) {
                        self.sign(v, FINAL)
                    }
                    self.resolved = v;
                    self.cursor += 1;
                    self.arm();
                } else if self.rounds[&v].votes(DUMMY).has(Q) {
                    self.trace.lock().unwrap().dc.entry(v).or_insert(self.now);
                    self.cursor += 1;
                    self.arm();
                }
            }
            let r = &self.rounds[&v];
            if r.qualified && r.votes(FINAL).has(Q) {
                self.decide(v)
            }
        }
        if self.cfg.leader == self.me {
            self.plan()
        }
    }
    fn window(&self, v: u64, j: u64) -> u64 {
        let hard = self.cfg.hard(v);
        if self.cfg.mode.optimized() && self.cfg.size(j) as u64 > self.cfg.byte_limit {
            return 0;
        }
        if !self.cfg.adaptive {
            return hard;
        }
        let service = self.cfg.work(j) * 8000 / self.cfg.mbps;
        let network = if self.cfg.split() { 16 * MS } else { 4 * MS };
        let target = network
            + service
            + self.cfg.ac_delay_us * 1000
            + if self.cfg.coded(j) {
                self.cfg.decode_us * 1000 + network / 2
            } else {
                0
            };
        hard.min(target.div_ceil(self.cfg.pace_us.max(self.cfg.grid_us) * 1000))
            .min(self.adaptive_cap.max(self.cfg.work(j)) / self.cfg.work(j))
    }

    fn candidate(&self) -> Option<(u64, u64, u64, u64)> {
        let v = self.cursor.max(self.issued + 1);
        if v > self.cfg.lease || v >= self.cursor + VIEW_CAP || self.now >= self.deadline {
            return None;
        }
        let parent = if v == self.cursor {
            self.resolved
        } else {
            let r = &self.rounds[&self.issued];
            if !self.cfg.mode.optimized() && !r.qualified {
                return None;
            }
            // Only the proposer can overlap the previous NC. A valid round
            // already passed admit(), including all gap DCs and its parent NC.
            // Never treat an unsigned placeholder or prestore as a parent.
            if !r.notarized
                && !(self.cfg.lookahead == 2
                    && r.valid
                    && !r.preparing
                    && !r.proposal_sig.is_empty()
                    && self.rounds[&r.header().parent].notarized)
            {
                return None;
            }
            if self.log.signed.contains_key(&(self.cursor, DUMMY)) {
                return None;
            }
            self.issued
        };
        let p = &self.rounds[&parent];
        p.state?;
        let j = p.header.as_ref().map_or(1, |h| h.index + 1);
        if j > self.cfg.blocks {
            return None;
        }
        let w = self.window(v, j);
        if w == 0 && !p.qualified {
            return None;
        }
        let (n, b, oldest) = self.debt(parent);
        if n > 0
            && (n >= w || oldest < self.cursor || b + self.cfg.size(j) as u64 > self.cfg.byte_limit)
        {
            return None;
        }
        if self.cfg.adaptive && n > 0 {
            let mut outstanding = self.cfg.work(j);
            let mut k = parent;
            while k >= oldest {
                let h = self.rounds[&k].header();
                outstanding += self.cfg.work(h.index);
                k = h.parent;
            }
            if outstanding > self.adaptive_cap {
                return None;
            }
        }
        Some((v, parent, j, w))
    }
    fn plan(&mut self) {
        let Some((v, parent, j, _)) = self.candidate() else {
            return;
        };
        if self.wake.is_some_and(|(u, _)| u == v) {
            return;
        }
        let earliest = self.rounds[&parent].header.as_ref().map_or(0, |p| {
            ((p.k + 1) * self.cfg.grid_us * 1000).saturating_sub(20 * MS)
        });
        let cost = if self.cfg.coded(j) {
            self.cfg.encode_us * 1000
        } else {
            0
        };
        let when = (self.now.max(self.cfg.release(j)) + cost).max(earliest);
        self.wake = Some((v, when));
        self.actions.push(Action::At(when, timer(v, BUILD)));
    }
    fn propose(&mut self, v: u64) {
        if !self
            .wake
            .is_some_and(|(view, at)| v == view && self.now >= at)
        {
            return;
        }
        self.wake = None;
        let Some((next, parent, j, w)) = self.candidate() else {
            return;
        };
        if v != next {
            return;
        }
        let mut body = vec![0u8; self.cfg.size(j)];
        // The input is generated only at the proposer. No replica regenerates
        // a body from the seed to justify a custody vote or to execute it.
        StdRng::seed_from_u64(self.cfg.seed ^ j.rotate_left(29)).fill_bytes(&mut body);
        let mut leaves = self.path(parent);
        let leaf = payload::leaf(self.domain, j - 1, &body);
        leaves.push(leaf);
        assert!(self.log.longest.starts_with(&leaves) || leaves.starts_with(&self.log.longest));
        assert!(Journal::retain_prefix(&mut self.log.offered, &leaves));
        let coded = self.cfg.coded(j);
        let (data, parts) = if coded {
            payload::encode(&body)
        } else {
            (payload::hash(&body), vec![])
        };
        let lower = self.rounds[&parent].header.as_ref().map_or(0, |h| h.k + 1);
        let k = lower.max(
            self.now
                .saturating_sub(30 * MS)
                .div_ceil(self.cfg.grid_us * 1000),
        );
        assert!(k * self.cfg.grid_us * 1000 <= self.now + 20 * MS);
        let h = Header {
            v,
            parent,
            ph: self.rounds[&parent].id,
            k,
            p: self.now,
            index: j,
            leaf,
            root: payload::root(&leaves),
            data,
            bytes: body.len(),
            coded,
            append: payload::consistency(&leaves, j as usize - 1),
            opening: payload::inclusion(&leaves, j as usize - 1),
        };
        let storage = h.storage(self.domain);
        let id = if w == 0 {
            storage
        } else {
            h.digest(self.domain)
        };
        let sig = self.crypto.sign(Kind::Propose, v, parent, id);
        let n = self.debt(parent).0;
        self.trace
            .lock()
            .unwrap()
            .proposed(&h, id, w, if w == 0 { 0 } else { n + 1 });
        self.issued = v;
        self.broadcast(frame(
            if w == 0 { OFFER } else { PROPOSAL },
            v,
            id,
            &h.encode(&sig),
        ));
        let r = self.rounds.entry(v).or_default();
        r.header = Some(h);
        r.preparing = w == 0;
        r.storage = storage;
        r.id = id;
        r.received = self.now;
        r.proposal_sig = sig;
        r.body = Some(body);
        r.assigned = true;
        r.decoded = true;
        r.reconstructing = true;
        self.trace.lock().unwrap().views.get_mut(&v).unwrap().body[self.me] = Some(self.now);
        if self.cfg.withhold_view == v {
            return;
        }
        let os = self.cfg.mode.optimized();
        if coded {
            if os {
                // A also proves the codeword-to-stream relation by decoding
                // and re-encoding, even though it already knows the source.
                let sample = parts.iter().take(D).cloned().enumerate().collect();
                assert_eq!(payload::recover(data, &sample).as_ref(), r.body.as_ref());
                r.decoded = false;
                self.actions.push(Action::At(
                    self.now + self.cfg.decode_us * 1000,
                    timer(v, DECODE),
                ));
            }
            for (i, shard) in parts.iter().enumerate() {
                if i == self.me {
                    self.rounds
                        .get_mut(&v)
                        .unwrap()
                        .shards
                        .insert(i, shard.clone());
                } else {
                    self.out(vec![i], frame(PART, v, storage, shard))
                }
            }
            if !os {
                self.broadcast(frame(ECHO, v, storage, &parts[self.me]));
            }
        } else {
            let dest = if os { self.helpers() } else { (0..N).collect() };
            let msg = frame(BODY, v, storage, self.rounds[&v].body.as_ref().unwrap());
            self.out(dest, msg);
        }
    }
    fn release_header(&mut self, v: u64) {
        // W=0 pre-dispersal has a separate domain. Sample the proposal
        // only after the storage quorum; pre-dispersal is part of input lag.
        let r = self.rounds.get_mut(&v).unwrap();
        let h = r.header.as_mut().unwrap();
        h.p = self.now;
        h.k = h.k.max(
            self.now
                .saturating_sub(30 * MS)
                .div_ceil(self.cfg.grid_us * 1000),
        );
        r.id = h.digest(self.domain);
        r.received = self.now;
        r.preparing = false;
        r.proposal_sig = self.crypto.sign(Kind::Propose, v, h.parent, r.id);
        let msg = frame(PROPOSAL, v, r.id, &h.encode(&r.proposal_sig));
        let mut tr = self.trace.lock().unwrap();
        let obs = tr.views.get_mut(&v).unwrap();
        obs.id = r.id;
        obs.proposal = h.p;
        obs.issued = true;
        obs.slot = h.k;
        drop(tr);
        self.broadcast(msg);
    }
}

impl Machine for Node {
    fn step(&mut self, now: u64, event: Input) -> Vec<Action> {
        self.now = now;
        if self.me >= self.cfg.active() {
            return vec![];
        }
        let v = match event {
            Input::Start => {
                self.arm();
                1
            }
            Input::Receive(from, bytes) => {
                let Some((_, v, _, _)) = wire::split(&bytes) else {
                    self.invalid();
                    return vec![];
                };
                if !self.receive(from, bytes) {
                    return vec![];
                }
                v
            }
            Input::Timer(token) => {
                let v = token >> 8;
                match token & 255 {
                    EXPIRE => {
                        if v != self.cursor || self.deadline > now || v > self.cfg.lease {
                            return vec![];
                        }
                        if self.log.permits(v, DUMMY) {
                            self.sign(v, DUMMY)
                        }
                    }
                    BUILD => self.propose(v),
                    EXECUTE => {
                        let r = &self.rounds[&v];
                        let prev = self.rounds[&r.header().parent].state.unwrap();
                        let mut bytes = prev.to_vec();
                        bytes.extend(r.header().leaf);
                        bytes.extend(r.header().k.to_be_bytes());
                        self.rounds.get_mut(&v).unwrap().state = Some(payload::hash(&bytes));
                        self.trace.lock().unwrap().views.get_mut(&v).unwrap().exec[self.me] =
                            Some(now);
                    }
                    DECODE => {
                        self.rounds.get_mut(&v).unwrap().decoded = true;
                        self.trace.lock().unwrap().views.get_mut(&v).unwrap().body[self.me] =
                            Some(now);
                    }
                    RELEASE_AC => self.set_available(v),
                    _ => unreachable!(),
                }
                v
            }
        };
        self.progress(v);
        std::mem::take(&mut self.actions)
    }
}

pub fn simulate(config: Config) -> serde_json::Value {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let members = crypto::committee(&config.cid())
        .into_iter()
        .enumerate()
        .map(|(i, c)| Node::new(config.clone(), i, c, trace.clone()))
        .collect();
    let completed = network::run(
        members,
        config.split(),
        config.seed,
        config.mbps,
        config.cutoff_ms * MS,
    );
    let result = trace.lock().unwrap().finish(&config, completed);
    result
}

#[cfg(test)]
mod tests;
