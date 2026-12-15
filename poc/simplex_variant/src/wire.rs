//! Compact control frames. Proof witnesses are outside the signed header.
use crate::{
    config::{Config, MS},
    crypto::Kind,
    payload::{self, Hash},
};
use serde::{Deserialize, Serialize};

pub const ZERO: Hash = [0; 32];
pub const PROPOSAL: u8 = 0;
pub const BODY: u8 = 1;
pub const PART: u8 = 2;
pub const ECHO: u8 = 3;
pub const NOTAR: u8 = 4;
pub const STORE: u8 = 5;
pub const LINK: u8 = 6;
pub const FINAL: u8 = 7;
pub const DUMMY: u8 = 8;
pub const OFFER: u8 = 9;
pub const WIDTH: usize = 41;

pub fn kind(tag: u8) -> Option<Kind> {
    Some(match tag {
        NOTAR => Kind::Notar,
        STORE => Kind::Store,
        LINK => Kind::Link,
        FINAL => Kind::Final,
        DUMMY => Kind::Dummy,
        _ => return None,
    })
}
pub fn frame(tag: u8, v: u64, id: Hash, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(WIDTH + payload.len());
    bytes.push(tag);
    bytes.extend(v.to_be_bytes());
    bytes.extend(id);
    bytes.extend(payload);
    bytes
}
pub fn split(bytes: &[u8]) -> Option<(u8, u64, Hash, &[u8])> {
    let rest = bytes.get(WIDTH..)?;
    Some((
        bytes[0],
        u64::from_be_bytes(bytes[1..9].try_into().ok()?),
        bytes[9..41].try_into().ok()?,
        rest,
    ))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Header {
    pub v: u64,
    pub parent: u64,
    pub ph: Hash,
    pub k: u64,
    pub p: u64,
    pub index: u64,
    pub leaf: Hash,
    pub root: Hash,
    pub data: Hash,
    pub bytes: usize,
    pub coded: bool,
    pub append: Vec<Hash>,
    pub opening: Vec<Hash>,
}
impl Header {
    // A single lease, one ordered occurrence per proposal. cid binds the lease,
    // all skipped views are the unique dummies between parent and v.
    pub fn digest(&self, domain: Hash) -> Hash {
        let mut x = domain.to_vec();
        for i in [
            self.v,
            self.parent,
            self.k,
            self.p,
            self.index,
            self.bytes as u64,
        ] {
            x.extend(i.to_be_bytes())
        }
        x.push(self.coded as u8);
        for h in [self.ph, self.leaf, self.root, self.data] {
            x.extend(h)
        }
        payload::hash(&x)
    }
    // U is independent of the view, slot, and sampling time. The ordered
    // root and index bind the previous stream; the run domain fixes policy.
    pub fn storage(&self, domain: Hash) -> Hash {
        let mut x = b"os-1/storage/v1".to_vec();
        x.extend(domain);
        x.extend(self.index.to_be_bytes());
        x.extend((self.bytes as u64).to_be_bytes());
        x.push(self.coded as u8);
        for h in [self.leaf, self.root, self.data] {
            x.extend(h)
        }
        payload::hash(&x)
    }
    pub fn encode(&self, sig: &[u8]) -> Vec<u8> {
        let mut b = sig.to_vec();
        ciborium::into_writer(self, &mut b).unwrap();
        b
    }
    pub fn decode(bytes: &[u8]) -> Option<(Self, &[u8])> {
        if bytes.len() > 8192 || bytes.len() < 48 {
            return None;
        }
        let (sig, mut raw) = bytes.split_at(48);
        let h: Self = ciborium::from_reader(&mut raw).ok()?;
        if !raw.is_empty() {
            return None;
        }
        Some((h, sig))
    }
    pub fn shape(&self, c: &Config, old: Hash) -> bool {
        let n = self.index as usize;
        self.index > 0
            && self.index <= c.blocks
            && self.v >= self.index
            && self.v <= c.lease
            && self.parent < self.v
            && self.bytes == c.size(self.index)
            && self.coded == c.coded(self.index)
            && self.k <= c.cutoff_ms * MS / (c.grid_us * 1000) + 12_000
            && payload::extends(n - 1, old, n, self.root, &self.append)
            && payload::contains(n, self.root, n - 1, self.leaf, &self.opening)
    }
    pub fn timely(&self, c: &Config, now: u64) -> bool {
        let k = self.k.saturating_mul(c.grid_us * 1000);
        k >= now.saturating_sub(150 * MS)
            && k <= now + 120 * MS
            && self.p >= now.saturating_sub(120 * MS)
            && self.p <= now + 100 * MS
    }
    pub fn body_matches(&self, domain: Hash, body: &[u8]) -> bool {
        body.len() == self.bytes
            && self.index > 0
            && payload::leaf(domain, self.index - 1, body) == self.leaf
            && (self.coded || payload::hash(body) == self.data)
    }
}
