//! One open (cid, lease, index) instance of OK-1 §3.
//! The caller checks the signing window, authenticates inputs for this key,
//! and supplies the digest only after validating the entire certified prefix.

use simplex_variant::payload::Hash;
use std::collections::BTreeMap;

const N: usize = 15;
const Q: u32 = 10;
const D_K: u32 = 6;
const R: u32 = 14;

/// None denotes the key's base-independent timeout. A First carries both
/// the First signature and the same signer's matching Notar signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Vote {
    First(Option<Hash>),
    Notar(Option<Hash>),
    Final(Hash),
}

/// Each bit represents one registered signer. Certificate evidence survives
/// equivocation even when another First won the local first-seen race.
#[derive(Default)]
struct Evidence {
    first: u16,
    notar: u16,
    finals: u16,
    first_before_timeout: u16,
}

#[derive(Default)]
pub struct Slot {
    by_digest: BTreeMap<Hash, Evidence>,
    timeout_first: u16,
    timeout_notar: u16,
    eligible: Option<Hash>,
    // The signing history and exit lock are independent of network loopback.
    sent: Vec<Vote>,
    exited: bool,
}

impl Slot {
    /// Buffer authenticated statements, including votes received before
    /// their descriptor. Both signatures of a First must already be checked.
    pub fn observe(&mut self, signer: usize, vote: Vote) {
        if signer >= N {
            return;
        }
        let bit = 1u16 << signer;
        let digest = match vote {
            Vote::First(None) => {
                self.timeout_first |= bit;
                self.timeout_notar |= bit;
                return;
            }
            Vote::Notar(None) => {
                self.timeout_notar |= bit;
                return;
            }
            Vote::First(Some(x)) | Vote::Notar(Some(x)) | Vote::Final(x) => x,
        };
        if self.eligible.is_some_and(|x| x != digest) {
            return;
        }
        let evidence = self.by_digest.entry(digest).or_default();
        match vote {
            Vote::First(_) => {
                evidence.first |= bit;
                evidence.notar |= bit;
                evidence.first_before_timeout |= bit & !self.timeout_first;
            }
            Vote::Notar(_) => evidence.notar |= bit,
            Vote::Final(_) => evidence.finals |= bit,
        }
    }

    fn real(&self) -> Option<&Evidence> {
        self.by_digest.get(&self.eligible?)
    }

    pub fn complete(&self) -> bool {
        self.real().is_some_and(|e| e.notar.count_ones() >= Q)
    }

    pub fn timed_out(&self) -> bool {
        self.timeout_notar.count_ones() >= Q
    }

    pub fn fast(&self) -> bool {
        self.complete() && self.real().is_some_and(|e| e.first.count_ones() >= R)
    }

    pub fn slow(&self) -> bool {
        self.complete() && self.real().is_some_and(|e| e.finals.count_ones() >= Q)
    }

    fn notarized(&self, subject: Option<Hash>) -> bool {
        self.sent
            .iter()
            .any(|vote| matches!(vote, Vote::First(x) | Vote::Notar(x) if *x == subject))
    }

    /// Record each signing choice before returning it. The caller explicitly
    /// loops back its signed messages through observe, just like peer votes.
    pub fn drive(&mut self, eligible: Option<Hash>, expired: bool) -> Vec<Vote> {
        // PC uniqueness allows at most one eligible real digest. Keep learning
        // its proofs after exit, including after a timeout certificate.
        if self.eligible.is_none()
            && let Some(x) = eligible
        {
            self.eligible = Some(x);
            self.by_digest.retain(|digest, _| *digest == x);
        }
        if self.exited {
            return Vec::new();
        }

        let start = self.sent.len();
        if self.sent.is_empty() && (expired || self.eligible.is_some()) {
            let choice = if expired { None } else { self.eligible };
            self.sent.push(Vote::First(choice));
        }

        if self.complete() {
            self.exited = true;
            if !self.notarized(None) {
                self.sent.push(Vote::Final(self.eligible.unwrap()));
            }
        } else if self.timed_out() {
            self.exited = true;
        } else if !self.sent.is_empty() {
            // Only one real subject can qualify. Its first-seen voters and
            // the remaining timeout voters partition the local First map.
            let real = self.real().map_or(0, |e| e.first_before_timeout);
            let largest = real.count_ones();
            let total = (real | self.timeout_first).count_ones();
            if largest >= D_K && !self.notarized(self.eligible) {
                self.sent.push(Vote::Notar(self.eligible));
            }
            if total - largest >= D_K && !self.notarized(None) {
                self.sent.push(Vote::Notar(None));
            }
        }
        self.sent[start..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::Vote::*;
    use super::*;
    use std::ops::Range;

    const X: Hash = [1; 32];
    const Y: Hash = [2; 32];

    fn observe(slot: &mut Slot, signers: Range<usize>, vote: Vote) {
        for signer in signers {
            slot.observe(signer, vote);
        }
    }

    #[test]
    fn fast_requires_fourteen_distinct_firsts_and_keeps_learning_after_exit() {
        let mut slot = Slot::default();
        assert_eq!(slot.drive(Some(X), false), [First(Some(X))]);
        observe(&mut slot, 1..10, First(Some(X)));
        slot.observe(1, Notar(Some(X)));
        slot.observe(15, First(Some(X)));
        assert!(!slot.complete()); // The local First has not looped back.
        assert!(slot.drive(Some(X), true).is_empty());
        slot.observe(0, First(Some(X)));
        assert!(slot.complete());
        assert_eq!(slot.drive(Some(X), true), [Final(X)]);
        observe(&mut slot, 10..13, First(Some(X)));
        slot.observe(12, First(Some(X)));
        slot.observe(13, First(Some(Y)));
        assert!(!slot.fast());
        slot.observe(13, First(Some(X)));
        assert!(slot.fast());
        observe(&mut slot, 0..9, Final(X));
        slot.observe(8, Final(X));
        slot.observe(9, Final(Y));
        assert!(!slot.slow());
        slot.observe(9, Final(X));
        assert!(slot.slow());
        observe(&mut slot, 0..6, First(None));
        assert!(slot.drive(Some(X), true).is_empty());
    }

    #[test]
    fn finals_wait_for_a_separate_matching_complete_proof() {
        let mut slot = Slot::default();
        observe(&mut slot, 0..9, Final(X));
        slot.observe(9, Final(Y));
        observe(&mut slot, 0..9, Notar(Some(X)));
        slot.observe(9, Notar(Some(Y)));
        assert_eq!(slot.drive(Some(X), false), [First(Some(X))]);
        assert!(!slot.complete());
        slot.observe(9, Final(X));
        assert!(!slot.slow());
        slot.observe(9, Notar(Some(X)));
        assert!(slot.slow());
        assert!(!slot.fast());
        assert_eq!(slot.drive(Some(X), false), [Final(X)]);
        assert!(slot.drive(Some(X), false).is_empty());
    }

    #[test]
    fn withheld_descriptor_blocks_all_real_evidence_until_repair() {
        let mut slot = Slot::default();
        observe(&mut slot, 0..14, First(Some(X)));
        observe(&mut slot, 0..10, Final(X));
        assert!(slot.drive(None, false).is_empty());
        assert!(!slot.complete() && !slot.fast() && !slot.slow());
        assert_eq!(slot.drive(Some(X), true), [First(None)]);
        assert!(slot.complete() && slot.fast() && slot.slow());
        assert!(!slot.timed_out());
        assert!(slot.drive(Some(X), false).is_empty());
    }

    #[test]
    fn second_look_needs_six_firsts_and_eligibility_after_timeout_first() {
        let mut slot = Slot::default();
        assert_eq!(slot.drive(None, true), [First(None)]);
        observe(&mut slot, 1..6, First(Some(X)));
        slot.observe(6, Notar(Some(X)));
        slot.observe(5, First(Some(X)));
        slot.observe(6, First(Some(Y)));
        assert!(slot.drive(None, true).is_empty());
        assert!(slot.drive(Some(X), true).is_empty());
        slot.observe(6, First(Some(X)));
        assert_eq!(slot.drive(Some(X), true), [Notar(Some(X))]);
        assert!(slot.drive(Some(X), true).is_empty());
        observe(&mut slot, 7..11, Notar(Some(X)));
        assert!(slot.complete());
        assert!(slot.drive(Some(X), true).is_empty()); // Timeout blocks Final.
    }

    #[test]
    fn five_five_split_stalls_until_six_distinct_off_value_firsts() {
        let mut slot = Slot::default();
        assert_eq!(slot.drive(Some(X), false), [First(Some(X))]);
        observe(&mut slot, 0..5, First(Some(X)));
        observe(&mut slot, 5..10, First(None));
        slot.observe(5, First(None));
        slot.observe(0, First(None)); // Already in the map for X.
        slot.observe(10, Notar(None));
        assert!(slot.drive(Some(X), true).is_empty());
        slot.observe(10, First(None));
        assert_eq!(slot.drive(Some(X), true), [Notar(None)]);
        assert!(slot.drive(Some(X), true).is_empty());
        observe(&mut slot, 10..15, Notar(Some(X)));
        assert!(slot.complete());
        assert!(slot.drive(Some(X), true).is_empty());
    }

    #[test]
    fn first_seen_equivocation_does_not_hide_a_certificate() {
        let mut slot = Slot::default();
        slot.observe(0, First(None));
        observe(&mut slot, 0..6, First(Some(X)));
        assert_eq!(slot.drive(Some(X), true), [First(None)]);
        slot.observe(6, First(Some(X)));
        assert_eq!(slot.drive(Some(X), true), [Notar(Some(X))]);
        observe(&mut slot, 7..14, First(Some(X)));
        assert!(slot.fast());
    }

    #[test]
    fn timeout_exit_freezes_voting_but_accepts_late_complete() {
        let mut slot = Slot::default();
        observe(&mut slot, 0..9, Notar(None));
        slot.observe(0, First(None));
        assert!(!slot.timed_out());
        assert!(slot.drive(None, false).is_empty());
        slot.observe(9, First(None));
        assert!(slot.timed_out());
        assert!(slot.drive(None, false).is_empty());
        observe(&mut slot, 0..10, Notar(Some(X)));
        assert!(slot.drive(Some(X), true).is_empty());
        assert!(slot.complete() && slot.timed_out());
        assert!(!slot.fast() && !slot.slow());
    }

    #[test]
    fn complete_wins_a_tie_before_any_supplement() {
        let mut slot = Slot::default();
        observe(&mut slot, 0..10, Notar(Some(X)));
        observe(&mut slot, 0..10, First(None));
        assert_eq!(slot.drive(Some(X), false), [First(Some(X)), Final(X)]);
        assert!(slot.complete() && slot.timed_out());
        assert!(slot.drive(Some(X), true).is_empty());
    }
}
