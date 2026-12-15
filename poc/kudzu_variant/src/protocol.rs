//! OK-1. No observer state is used for voting or release. The only output
//! shared across machines is timing/traffic telemetry and the run stop gate.
use crate::{Config, N, Report, slot::Slot, wire::*};
use rand::{Rng, SeedableRng, rngs::StdRng};
use simplex_variant::{
    crypto::Crypto,
    network::{Action, Input, Machine},
    payload::{self, Hash},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct Entry {
    header: Option<Header>,
    id: Hash,
    receipt: u64,
    chain: bool,
    ready: bool,
    // Single-leader fixture stores one authenticated proposal per position.
    // Both this header and every ancestor must match the local Preview log.
    proposal_sig: Vec<u8>,
    previewed: bool,
    stored: bool,
    linked: bool,
    body: Option<Vec<u8>>,
    shards: BTreeMap<usize, Vec<u8>>,
    waiting: VecDeque<(usize, Vec<u8>)>,
    signatures: BTreeMap<(u8, usize), Vec<u8>>,
    pc: bool,
    ac: bool,
    slot: Slot,
    done: bool,
}
impl Entry {
    fn signed(&self, tag: u8) -> usize {
        self.signatures.range((tag, 0)..=(tag, N - 1)).count()
    }
    fn certificates(&mut self) {
        self.pc = self.signed(PREVIEW) >= 10;
        self.ac = if self.header.is_some_and(|h| h.coded) {
            self.signed(STORE) >= 9 && self.signed(LINK) >= 5
        } else {
            self.signed(STORE) >= 5
        };
    }
}

pub struct Node {
    me: usize,
    key: Crypto,
    cid: Hash,
    cfg: Config,
    trace: Arc<Mutex<Report>>,
    entries: Vec<Entry>,
    now: u64,
    issued: usize,
    base: usize,
    covered: usize,
    done: usize,
    state: Hash,
    next_build: Option<u64>,
    actions: Vec<Action>,
    inbox: VecDeque<(usize, Vec<u8>)>,
}
impl Node {
    pub fn new(me: usize, key: Crypto, cid: Hash, cfg: Config, trace: Arc<Mutex<Report>>) -> Self {
        let mut entries: Vec<Entry> = (0..=cfg.blocks).map(|_| Entry::default()).collect();
        entries[0].chain = true;
        entries[0].ready = true;
        entries[0].id = cid;
        Self {
            me,
            key,
            cid,
            cfg,
            trace,
            entries,
            now: 0,
            issued: 0,
            base: 0,
            covered: 0,
            done: 0,
            state: cid,
            next_build: None,
            actions: vec![],
            inbox: VecDeque::new(),
        }
    }
    fn helpers(&self) -> Vec<usize> {
        let mut dst: Vec<_> = (0..N).collect();
        dst.sort_by_key(|i| (self.cfg.split() && i % 2 != 0, *i));
        dst.truncate(9);
        dst
    }
    fn send(&mut self, mut dst: Vec<usize>, data: Vec<u8>) {
        if dst.contains(&self.me) {
            self.inbox.push_back((self.me, data.clone()));
            dst.retain(|&i| i != self.me);
        }
        if dst.is_empty() {
            return;
        }
        let cost = (dst.len() * data.len()) as u64;
        let mut trace = self.trace.lock().unwrap();
        trace.wire_bytes += cost;
        if self.me == 0 {
            trace.leader_bytes += cost;
        }
        if !matches!(data[0], BODY | PART | ECHO) {
            trace.control_bytes += cost;
        }
        self.actions.push(Action::Send(dst, data));
    }
    fn multicast(&mut self, tag: u8, i: usize, id: Hash) {
        let signature = sign(&self.key, tag, i, id);
        self.send((0..N).collect(), frame(tag, i, id, &signature));
    }

    fn receive(&mut self, from: usize, bytes: Vec<u8>) {
        let Some((tag, i, id, raw)) = split(&bytes) else {
            return;
        };
        if i == 0 || i > self.cfg.blocks || from >= N {
            return;
        }
        let e = &mut self.entries[i];
        if tag == HEADER {
            if from != 0 || e.header.is_some() || raw.len() != 121 + 48 {
                return;
            }
            let Some(h) = Header::parse(&raw[..121]) else {
                return;
            };
            if h.bytes != self.cfg.bytes
                || h.coded != self.cfg.coded()
                || h.digest(self.cid, i) != id
                || !verify(&self.key, 0, HEADER, i, id, &raw[121..])
            {
                return;
            }
            e.header = Some(h);
            e.id = id;
            e.receipt = self.now;
            e.proposal_sig = raw[121..].to_vec();
            self.inbox.append(&mut e.waiting);
        } else if matches!(tag, FIRST_TIMEOUT | TIMEOUT) {
            if !verify(&self.key, from, tag, i, id, raw) {
                return;
            }
            e.signatures.insert((tag, from), raw.to_vec());
            e.slot.observe(from, vote(tag, id).unwrap());
        } else {
            let Some(h) = e.header else {
                // In the reliable fixture echo, votes and ACKs can beat the
                // proposal. Buffer bounded traffic without dating the header.
                if e.waiting.len() < 12 * N {
                    e.waiting.push_back((from, bytes));
                }
                return;
            };
            if id != e.id {
                return;
            }
            match tag {
                BODY if from == 0 && !h.coded => {
                    if e.body.is_some() || !h.matches(self.cid, i, raw) {
                        return;
                    }
                    e.body = Some(raw.to_vec());
                }
                PART | ECHO if h.coded => {
                    if tag == PART && from != 0 {
                        return;
                    }
                    let owner = if tag == PART { self.me } else { from };
                    if e.shards.contains_key(&owner) || !payload::check(h.commit, owner, raw) {
                        return;
                    }
                    e.shards.insert(owner, raw.to_vec());
                    if e.shards.len() >= 5 && e.body.is_none() {
                        if let Some(body) = payload::recover(h.commit, &e.shards)
                            && h.matches(self.cid, i, &body)
                        {
                            e.body = Some(body);
                        }
                    }
                    if tag == PART && self.me != 0 {
                        let mut dst = self.helpers();
                        dst.retain(|&i| i != self.me);
                        self.send(dst, frame(ECHO, i, id, raw));
                    }
                }
                PREVIEW..=FINAL => {
                    if e.signatures.contains_key(&(tag, from))
                        || !verify(&self.key, from, tag, i, id, raw)
                    {
                        return;
                    }
                    e.signatures.insert((tag, from), raw.to_vec());
                    if let Some(v) = vote(tag, id) {
                        e.slot.observe(from, v);
                    } else {
                        e.certificates();
                    }
                }
                _ => return,
            }
        }
        self.drive(i);
    }

    fn drive(&mut self, first: usize) {
        for i in first..=self.cfg.blocks {
            let (head, tail) = self.entries.split_at_mut(i);
            let p = &head[i - 1];
            let e = &mut tail[0];
            let old = (e.chain, e.ready);
            let mut out = Vec::new();
            if let Some(h) = e.header {
                // Locking one authenticated header per index and checking all
                // parent links is sufficient for exact-prefix Preview here.
                e.chain =
                    p.chain && h.parent == p.id && p.header.is_none_or(|prev| h.grid > prev.grid);
                if e.chain && !e.previewed && h.timely(e.receipt, self.cfg.grid_us * 1000) {
                    e.previewed = true;
                    out.push((PREVIEW, e.id));
                }
                if !e.stored
                    && if h.coded {
                        e.shards.contains_key(&self.me)
                    } else {
                        e.body.is_some()
                    }
                {
                    e.stored = true;
                    out.push((STORE, e.id));
                }
                if h.coded && e.body.is_some() && !e.linked {
                    e.linked = true;
                    out.push((LINK, e.id));
                }
                e.ready = e.chain && p.ready && e.pc && e.ac;
            }
            let changed = old != (e.chain, e.ready);
            out.extend(
                e.slot
                    .drive(e.ready.then_some(e.id), self.now >= self.cfg.deadline(i))
                    .into_iter()
                    .map(ballot),
            );
            let decision = e.slot.fast() || e.slot.slow();
            assert!(!(decision && e.slot.timed_out()));
            {
                let mut trace = self.trace.lock().unwrap();
                let row = &mut trace.rows[i - 1];
                for (present, times) in [
                    (e.chain && e.pc, &mut row.pc),
                    (e.ac, &mut row.ac),
                    (e.ready, &mut row.ready),
                    (e.slot.complete(), &mut row.complete),
                    (e.slot.fast(), &mut row.fast),
                    (e.slot.slow(), &mut row.slow),
                    (e.slot.timed_out(), &mut row.tc),
                ] {
                    if present {
                        times[self.me].get_or_insert(self.now);
                    }
                }
                if decision && i > self.covered {
                    for row in &mut trace.rows[self.covered..i] {
                        row.cover[self.me] = Some(self.now);
                    }
                    self.covered = i;
                }
                if !e.done && (decision || e.slot.timed_out()) {
                    e.done = true;
                    self.done += 1;
                    if self.done == self.cfg.blocks {
                        trace.done += 1;
                        if trace.done == self.cfg.live() {
                            trace.elapsed_ns = self.now;
                        }
                    }
                }
            }
            for (tag, id) in out {
                self.multicast(tag, i, id);
            }
            if !changed {
                break;
            }
        }
    }

    fn plan(&mut self) {
        if self.me != 0 || self.issued == self.cfg.blocks || self.next_build.is_some() {
            return;
        }
        while self.base < self.issued && self.entries[self.base + 1].slot.complete() {
            self.base += 1;
        }
        if self.issued - self.base >= self.cfg.window {
            return;
        }
        let mut when = self.now.max(self.issued as u64 * self.cfg.pace_us * 1000);
        if let Some(p) = self.entries[self.issued].header {
            when = when
                .max(p.issued + self.cfg.exec_us.max(self.cfg.pace_us) * 1000)
                .max(((p.grid + 1) * self.cfg.grid_us * 1000).saturating_sub(20_000_000));
        }
        if when >= self.cfg.deadline(self.issued + 1) {
            return;
        }
        self.next_build = Some(when);
        self.actions.push(Action::At(when, 0));
    }

    fn build(&mut self) {
        assert_eq!(self.next_build.take(), Some(self.now));
        let i = self.issued + 1;
        let prev = &self.entries[i - 1];
        let grid = prev.header.map_or(0, |h| h.grid + 1).max(
            self.now
                .saturating_sub(30_000_000)
                .div_ceil(self.cfg.grid_us * 1000),
        );
        assert!(grid * self.cfg.grid_us * 1000 <= self.now + 20_000_000);
        let mut body = vec![0; self.cfg.bytes];
        StdRng::seed_from_u64(self.cfg.seed ^ (i as u64).rotate_left(29)).fill_bytes(&mut body);
        let coded = self.cfg.coded();
        let (commit, parts) = if coded {
            payload::encode(&body)
        } else {
            (payload::hash(&body), vec![])
        };
        let h = Header {
            parent: prev.id,
            grid,
            issued: self.now,
            bytes: body.len(),
            coded,
            order: payload::leaf(self.cid, (i - 1) as u64, &body),
            commit,
        };
        let id = h.digest(self.cid, i);
        let mut raw = h.bytes();
        raw.extend(sign(&self.key, HEADER, i, id));
        self.issued = i;
        self.trace.lock().unwrap().rows[i - 1].issue = Some(self.now);
        self.send((0..N).collect(), frame(HEADER, i, id, &raw));
        // A local deterministic execution proxy. The next build timer waits
        // for exec_us on this branch. State is never put into a wire object.
        self.state = payload::hash(&[self.state.as_slice(), &id, &body].concat());
        if self.cfg.withhold == i {
            return;
        }
        if coded {
            // As in OS-1 the source can validate five of its freshly encoded
            // shards locally. The other LINK witnesses need actual messages.
            let sample = parts.iter().take(5).cloned().enumerate().collect();
            let linked = payload::recover(commit, &sample).unwrap();
            assert!(h.matches(self.cid, i, &linked));
            self.entries[i].body = Some(linked);
            for (peer, part) in parts.into_iter().enumerate() {
                self.send(vec![peer], frame(PART, i, id, &part));
            }
        } else {
            self.send(self.helpers(), frame(BODY, i, id, &body));
        }
    }
}

impl Machine for Node {
    fn step(&mut self, now: u64, event: Input) -> Vec<Action> {
        if self.me >= self.cfg.live() {
            return Vec::new();
        }
        self.now = now;
        match event {
            Input::Start => {
                // Timers cover even never-issued positions. All slots open at
                // Start. The simulated authorization lasts through the cutoff.
                for i in 1..=self.cfg.blocks {
                    self.actions
                        .push(Action::At(self.cfg.deadline(i), i as u64));
                }
            }
            Input::Receive(from, data) => self.inbox.push_back((from, data)),
            Input::Timer(0) => self.build(),
            Input::Timer(i) => self.drive(i as usize),
        }
        while let Some((sender, raw)) = self.inbox.pop_front() {
            self.receive(sender, raw);
        }
        self.plan();
        std::mem::take(&mut self.actions)
    }
}
