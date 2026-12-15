//! Fixed-width framing. A run has one cid, anchor and issuer. The network
//! authenticates a sender, whose individual signature is still verified.
use crate::slot::Vote;
use simplex_variant::{
    crypto::{Crypto, Kind},
    payload::{self, Hash},
};

pub const ZERO: Hash = [0; 32];
pub const HEADER: u8 = 1;
pub const BODY: u8 = 2;
pub const PART: u8 = 3;
pub const ECHO: u8 = 4;
pub const PREVIEW: u8 = 5;
pub const STORE: u8 = 6;
pub const LINK: u8 = 7;
pub const FIRST: u8 = 8;
pub const NOTAR: u8 = 9;
pub const FINAL: u8 = 10;
pub const FIRST_TIMEOUT: u8 = 11;
pub const TIMEOUT: u8 = 12;

pub fn frame(tag: u8, i: usize, id: Hash, data: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(41 + data.len());
    raw.push(tag);
    raw.extend((i as u64).to_be_bytes());
    raw.extend(id);
    raw.extend(data);
    raw
}
pub fn split(raw: &[u8]) -> Option<(u8, usize, Hash, &[u8])> {
    let data = raw.get(41..)?;
    Some((
        raw[0],
        u64::from_be_bytes(raw[1..9].try_into().ok()?) as usize,
        raw[9..41].try_into().ok()?,
        data,
    ))
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub parent: Hash,
    pub grid: u64,
    pub issued: u64,
    pub bytes: usize,
    pub coded: bool,
    pub order: Hash,
    pub commit: Hash,
}
impl Header {
    pub fn bytes(self) -> Vec<u8> {
        let mut b = self.parent.to_vec();
        b.extend(self.grid.to_be_bytes());
        b.extend(self.issued.to_be_bytes());
        b.extend((self.bytes as u64).to_be_bytes());
        b.push(self.coded as u8);
        b.extend(self.order);
        b.extend(self.commit);
        b
    }
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() != 121 || b[56] > 1 {
            return None;
        }
        Some(Self {
            parent: b[..32].try_into().ok()?,
            grid: u64::from_be_bytes(b[32..40].try_into().ok()?),
            issued: u64::from_be_bytes(b[40..48].try_into().ok()?),
            bytes: u64::from_be_bytes(b[48..56].try_into().ok()?) as usize,
            coded: b[56] == 1,
            order: b[57..89].try_into().ok()?,
            commit: b[89..].try_into().ok()?,
        })
    }
    pub fn digest(self, domain: Hash, i: usize) -> Hash {
        payload::hash(&frame(HEADER, i, domain, &self.bytes()))
    }
    pub fn matches(self, domain: Hash, i: usize, b: &[u8]) -> bool {
        b.len() == self.bytes
            && self.order == payload::leaf(domain, (i - 1) as u64, b)
            && (self.coded || self.commit == payload::hash(b))
    }
    pub fn timely(self, c: u64, grid_ns: u64) -> bool {
        let Some(t) = self.grid.checked_mul(grid_ns) else {
            return false;
        };
        c.saturating_sub(150_000_000) <= t
            && t <= c.saturating_add(120_000_000)
            && c.saturating_sub(120_000_000) <= self.issued
            && self.issued <= c.saturating_add(100_000_000)
    }
}

// The OK-1 namespace is supplied to committee(). Its auxiliary BLS primitive
// binds signer and index. Hash the role into every signed subject, including
// the two different statements that travel together in a First.
fn subject(tag: u8, id: Hash) -> Hash {
    payload::hash(&[&[tag][..], &id].concat())
}
pub fn sign(key: &Crypto, tag: u8, i: usize, id: Hash) -> Vec<u8> {
    let mut s = key.sign(Kind::Propose, i as u64, 0, subject(tag, id));
    if let Some(t) = included(tag) {
        s.extend(sign(key, t, i, id))
    }
    s
}
fn included(tag: u8) -> Option<u8> {
    match tag {
        FIRST => Some(NOTAR),
        FIRST_TIMEOUT => Some(TIMEOUT),
        _ => None,
    }
}
pub fn verify(key: &Crypto, from: usize, tag: u8, i: usize, id: Hash, sig: &[u8]) -> bool {
    if !matches!(tag, HEADER | PREVIEW..=TIMEOUT)
        || matches!(tag, FIRST_TIMEOUT | TIMEOUT) != (id == ZERO)
    {
        return false;
    }
    let extra = included(tag);
    if sig.len() != if extra.is_some() { 96 } else { 48 } {
        return false;
    }
    key.verify(
        from,
        Kind::Propose,
        i as u64,
        0,
        subject(tag, id),
        &sig[..48],
    ) && extra.is_none_or(|t| verify(key, from, t, i, id, &sig[48..]))
}
pub fn vote(tag: u8, id: Hash) -> Option<Vote> {
    Some(match tag {
        FIRST => Vote::First(Some(id)),
        FIRST_TIMEOUT => Vote::First(None),
        NOTAR => Vote::Notar(Some(id)),
        TIMEOUT => Vote::Notar(None),
        FINAL => Vote::Final(id),
        _ => return None,
    })
}
pub fn ballot(v: Vote) -> (u8, Hash) {
    match v {
        Vote::First(Some(h)) => (FIRST, h),
        Vote::First(None) => (FIRST_TIMEOUT, ZERO),
        Vote::Notar(Some(h)) => (NOTAR, h),
        Vote::Notar(None) => (TIMEOUT, ZERO),
        Vote::Final(h) => (FINAL, h),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bind_role_signer_position_and_embedded_notar() {
        let c = simplex_variant::crypto::committee(b"ok-1/test");
        let id = [1; 32];
        let mut f = sign(&c[0], FIRST, 1, id);
        assert!(verify(&c[3], 0, FIRST, 1, id, &f));
        assert!(!verify(&c[3], 1, FIRST, 1, id, &f));
        assert!(!verify(&c[3], 0, FIRST, 2, id, &f));
        assert!(!verify(&c[3], 0, PREVIEW, 1, id, &f[..48]));
        assert!(!verify(&c[3], 0, FIRST, 1, id, &f[..48]));
        assert!(!verify(&c[3], 0, FIRST_TIMEOUT, 1, ZERO, &f));
        f[95] ^= 1;
        assert!(!verify(&c[3], 0, FIRST, 1, id, &f));
    }
}
