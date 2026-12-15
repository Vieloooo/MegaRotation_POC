//! OS-1 individual BLS signatures. The enclosing message supplies the signer
//! and coordinates, so only the compressed signature travels in this field.
//! Certificate consumers must count distinct verified indices for one subject.

use bytes::Bytes;
use commonware_codec::{DecodeExt, Encode, FixedSize};
use commonware_consensus::{
    simplex::types::{Finalize, Notarize, Nullify, Proposal},
    types::{Epoch, Round, View},
};
use commonware_cryptography::{
    bls12381::primitives::{
        group::Private,
        ops::{sign_message, verify_message},
        variant::{MinSig, Variant},
    },
    certificate::{Attestation, Membership, Scheme},
    sha256::Digest,
};
use commonware_parallel::Sequential;
use commonware_utils::Participant;
use rand::{SeedableRng, rngs::StdRng};
use regional_bft_sim::{
    checker::{SimplexScheme, ValidatedRegistry, validate_public_registry},
    experiment::test_committee,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

type Signature = <MinSig as Variant>::Signature;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Debug)]
pub enum Kind {
    Propose,
    Notar,
    Dummy,
    Final,
    Store,
    Link,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Statement {
    signer: Participant,
    kind: Kind,
    view: u64,
    parent: u64,
    id: [u8; 32],
}

enum Subject<'a> {
    Notar(Proposal<Digest>),
    Dummy(Round),
    Final(Proposal<Digest>),
    Auxiliary(&'a [u8], Bytes),
}

struct Shared {
    registry: ValidatedRegistry,
    propose: Vec<u8>,
    store: Vec<u8>,
    link: Vec<u8>,
    // Each run domain owns a fresh cache. Only positive results enter it.
    verified: Mutex<BTreeSet<(Statement, [u8; Signature::SIZE])>>,
}

impl Shared {
    fn subject(&self, s: Statement) -> Option<Subject<'_>> {
        let round = Round::new(Epoch::new(0), View::new(s.view));
        if s.kind == Kind::Dummy {
            // Native Nullify signs exactly the round. Disallow aliases in
            // the envelope even when the signature over the round is valid.
            return (s.parent == 0 && s.id == [0; 32]).then_some(Subject::Dummy(round));
        }
        let proposal = Proposal::new(round, View::new(s.parent), Digest(s.id));
        let namespace = match s.kind {
            Kind::Notar => return Some(Subject::Notar(proposal)),
            Kind::Final => return Some(Subject::Final(proposal)),
            Kind::Propose => &self.propose,
            Kind::Store => &self.store,
            Kind::Link => &self.link,
            Kind::Dummy => unreachable!(),
        };
        // STORE and LINK use the caller's exact commitment and coordinates.
        // Include the registered index so storage also binds the assignment.
        Some(Subject::Auxiliary(namespace, (s.signer, proposal).encode()))
    }
}

pub struct Crypto {
    index: Participant,
    secret: Private,
    scheme: SimplexScheme,
    shared: Arc<Shared>,
}

pub fn committee(domain: &[u8]) -> Vec<Crypto> {
    let (members, keys) = test_committee();
    assert_eq!(members.len(), 15);
    assert_eq!(members.len(), keys.len());
    let registry = validate_public_registry(&members).expect("registered BLS keys and PoPs");
    let namespace = |prefix: &[u8]| [prefix, domain].concat();
    let simplex = namespace(b"os-1/simplex/v1/");
    let shared = Arc::new(Shared {
        registry,
        propose: namespace(b"os-1/propose/v1/"),
        store: namespace(b"os-1/store/v1/"),
        link: namespace(b"os-1/link/v1/"),
        verified: Mutex::default(),
    });
    keys.into_iter()
        .enumerate()
        .map(|(i, secret)| {
            let index = Participant::from_usize(i);
            let scheme =
                SimplexScheme::signer(&simplex, shared.registry.as_map().clone(), secret.clone())
                    .expect("key in registered committee");
            assert_eq!(scheme.me(), Some(Membership::Signer(index)));
            Crypto {
                index,
                secret,
                scheme,
                shared: Arc::clone(&shared),
            }
        })
        .collect()
}

impl Crypto {
    /// Returns no signature for a dummy carrying a parent or payload.
    pub fn sign(&self, kind: Kind, view: u64, parent: u64, id: [u8; 32]) -> Vec<u8> {
        let statement = Statement {
            signer: self.index,
            kind,
            view,
            parent,
            id,
        };
        let Some(subject) = self.shared.subject(statement) else {
            return Vec::new();
        };
        let attestation = match subject {
            Subject::Notar(proposal) => Notarize::sign(&self.scheme, proposal).unwrap().attestation,
            Subject::Final(proposal) => Finalize::sign(&self.scheme, proposal).unwrap().attestation,
            Subject::Dummy(round) => {
                Nullify::sign::<Digest>(&self.scheme, round)
                    .unwrap()
                    .attestation
            }
            Subject::Auxiliary(namespace, message) => {
                return sign_message::<MinSig>(&self.secret, namespace, &message)
                    .encode()
                    .to_vec();
            }
        };
        attestation.signature.encode().to_vec()
    }

    pub fn verify(
        &self,
        from: usize,
        kind: Kind,
        view: u64,
        parent: u64,
        id: [u8; 32],
        bytes: &[u8],
    ) -> bool {
        let Some(public) = self.shared.registry.as_map().value(from) else {
            return false;
        };
        let Ok(raw) = <[u8; Signature::SIZE]>::try_from(bytes) else {
            return false;
        };
        let signer = Participant::from_usize(from);
        let statement = Statement {
            signer,
            kind,
            view,
            parent,
            id,
        };
        let mut verified = self.shared.verified.lock().unwrap();
        if verified.contains(&(statement, raw)) {
            return true;
        }
        let Some(subject) = self.shared.subject(statement) else {
            return false;
        };
        // Commonware's G1 decoder checks subgroup membership and infinity.
        let Ok(signature) = Signature::decode(Bytes::copy_from_slice(bytes)) else {
            return false;
        };
        if signature.encode().as_ref() != bytes {
            return false;
        }
        let attestation = Attestation::<SimplexScheme> {
            signer,
            signature: signature.into(),
        };
        // The pinned individual BLS verifier uses no randomness. The shared
        // scheme interface requires a CryptoRng even on this path.
        let mut rng = StdRng::seed_from_u64(0);
        let valid = match subject {
            Subject::Notar(proposal) => Notarize {
                proposal,
                attestation,
            }
            .verify(&mut rng, &self.scheme, &Sequential),
            Subject::Final(proposal) => Finalize {
                proposal,
                attestation,
            }
            .verify(&mut rng, &self.scheme, &Sequential),
            Subject::Dummy(round) => Nullify { round, attestation }.verify::<_, Digest>(
                &mut rng,
                &self.scheme,
                &Sequential,
            ),
            Subject::Auxiliary(namespace, message) => {
                verify_message::<MinSig>(public, namespace, &message, &signature).is_ok()
            }
        };
        if valid {
            verified.insert((statement, raw));
        }
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonware_consensus::simplex::scheme::Namespace;
    use commonware_utils::{Faults, N3f1};

    #[test]
    fn native_subjects_match_the_registered_key_and_pinned_simplex_encoding() {
        let peers = committee(b"run");
        let (_, keys) = test_committee();
        let ns = Namespace::new(b"os-1/simplex/v1/run");
        let round = Round::new(Epoch::new(0), View::new(13));
        let proposal = Proposal::new(round, View::new(10), Digest([5; 32])).encode();
        for (kind, namespace, message, parent, id) in [
            (Kind::Notar, ns.notarize, proposal.clone(), 10, [5; 32]),
            (Kind::Final, ns.finalize, proposal, 10, [5; 32]),
            (Kind::Dummy, ns.nullify, round.encode(), 0, [0; 32]),
        ] {
            let expected = sign_message::<MinSig>(&keys[4], &namespace, &message).encode();
            assert_eq!(peers[4].sign(kind, 13, parent, id), expected.as_ref());
            assert!(peers[7].verify(4, kind, 13, parent, id, &expected));
        }
    }

    #[test]
    fn verified_bytes_are_bound_to_every_coordinate_and_run() {
        let peers = committee(b"first");
        let other = committee(b"second");
        let kinds = [
            Kind::Propose,
            Kind::Notar,
            Kind::Dummy,
            Kind::Final,
            Kind::Store,
            Kind::Link,
        ];
        for kind in kinds {
            let (parent, id) = if kind == Kind::Dummy {
                (0, [0; 32])
            } else {
                (3, [7; 32])
            };
            let sig = peers[14].sign(kind, 5, parent, id);
            assert_eq!(sig.len(), 48);
            assert_eq!(sig, peers[14].sign(kind, 5, parent, id));
            assert!(peers[0].verify(14, kind, 5, parent, id, &sig));
            assert!(peers[1].verify(14, kind, 5, parent, id, &sig));
            assert!(!other[1].verify(14, kind, 5, parent, id, &sig));
            for from in [0, 15, usize::MAX] {
                assert!(!peers[1].verify(from, kind, 5, parent, id, &sig));
            }
            assert!(!peers[1].verify(14, kind, 6, parent, id, &sig));
            assert!(!peers[1].verify(14, kind, 5, parent + 1, id, &sig));
            assert!(!peers[1].verify(14, kind, 5, parent, [8; 32], &sig));
            for different in kinds.into_iter().filter(|k| *k != kind) {
                assert!(!peers[1].verify(14, different, 5, parent, id, &sig));
            }
            let mut corrupt = sig.clone();
            corrupt[47] ^= 1;
            assert!(!peers[1].verify(14, kind, 5, parent, id, &corrupt));
            assert!(!peers[1].verify(14, kind, 5, parent, id, &sig[..47]));
            let mut extended = sig;
            extended.push(0);
            assert!(!peers[1].verify(14, kind, 5, parent, id, &extended));
            assert!(!peers[1].verify(14, kind, 5, parent, id, &[0; 48]));
        }
        assert_eq!(peers[2].shared.verified.lock().unwrap().len(), kinds.len());
        assert!(other[2].shared.verified.lock().unwrap().is_empty());
        assert!(peers[0].sign(Kind::Dummy, 5, 1, [0; 32]).is_empty());
        assert!(peers[0].sign(Kind::Dummy, 5, 0, [1; 32]).is_empty());
    }

    #[test]
    fn signing_does_not_populate_the_verification_cache() {
        let peers = committee(b"quorum");
        assert_eq!(N3f1::max_faults(peers.len()), 4);
        assert_eq!(N3f1::quorum(peers.len()), 11);
        let votes: Vec<_> = peers
            .iter()
            .map(|p| p.sign(Kind::Notar, 1, 0, [1; 32]))
            .collect();
        assert!(peers[0].shared.verified.lock().unwrap().is_empty());
        let mut distinct = BTreeSet::new();
        for i in (0..10).chain([0, 10]) {
            assert!(peers[14].verify(i, Kind::Notar, 1, 0, [1; 32], &votes[i]));
            distinct.insert(i);
            assert_eq!(distinct.len() >= 11, i == 10);
        }
        assert_eq!(peers[0].shared.verified.lock().unwrap().len(), 11);
    }
}
