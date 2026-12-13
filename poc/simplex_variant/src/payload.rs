//! OS-1 lease streams and 5-of-15 coded delivery.
//!
//! Each real block in this fixture contributes one length-delimited occurrence.
//! Its append proof and last-leaf opening can be checked before data arrives.
//! A data witness must additionally match the recovered bytes to that leaf.

use commonware_codec::{Copying, Decode, Encode};
use commonware_coding::{Config, ReedSolomon, Scheme};
use commonware_cryptography::{Sha256, sha256::Digest};
use commonware_parallel::Sequential;
use commonware_utils::NZU16;
use sha2::{Digest as _, Sha256 as Hasher};
use std::collections::BTreeMap;

pub type Hash = [u8; 32];

pub fn hash(data: &[u8]) -> Hash {
    Hasher::digest(data).into()
}

/// Index is absolute within the lease. A retry may change the view and transport.
pub fn leaf(domain: Hash, index: u64, body: &[u8]) -> Hash {
    Hasher::new()
        .chain_update(b"OS-1/stream/leaf")
        .chain_update(domain)
        .chain_update(index.to_be_bytes())
        .chain_update((body.len() as u64).to_be_bytes())
        .chain_update(body)
        .finalize()
        .into()
}

// RFC 9162 tree shape. Bind subtree sizes so reinterpreting an opaque sibling
// as a subtree of a different length also changes the parent hash.
fn node(size: usize, left: Hash, right: Hash) -> Hash {
    Hasher::new()
        .chain_update(b"OS-1/stream/node")
        .chain_update((size as u64).to_be_bytes())
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}

/// Largest power of two strictly below size, for size >= 2.
fn split(size: usize) -> usize {
    1 << (size - 1).ilog2()
}

pub fn root(leaves: &[Hash]) -> Hash {
    match leaves {
        [] => hash(b"OS-1/stream/empty"),
        [only] => *only,
        _ => {
            let (left, right) = leaves.split_at(split(leaves.len()));
            node(leaves.len(), root(left), root(right))
        }
    }
}

/// RFC 9162 SUBPROOF, ordered from the split nearest the prefix boundary
/// out to the root. An aligned old root is already known to the verifier.
pub fn consistency(leaves: &[Hash], old: usize) -> Vec<Hash> {
    fn visit(tree: &[Hash], m: usize, known: bool, out: &mut Vec<Hash>) {
        if tree.len() == m {
            if !known {
                out.push(root(tree));
            }
            return;
        }
        let (left, right) = tree.split_at(split(tree.len()));
        if m <= left.len() {
            visit(left, m, known, out);
            out.push(root(right));
        } else {
            visit(right, m - left.len(), false, out);
            out.push(root(left));
        }
    }

    let mut proof = Vec::new();
    if old > 0 && old <= leaves.len() {
        visit(leaves, old, true, &mut proof);
    }
    proof
}

/// Check the shorter endpoint against the longer one. For Prefix Retry the
/// signed lock can occupy either side. A shorter retry never replaces it.
pub fn extends(old: usize, old_root: Hash, new: usize, new_root: Hash, proof: &[Hash]) -> bool {
    // Reconstruct both endpoints from one shared subtree. Recursion depth is
    // at most usize::BITS, independent of the supplied proof length.
    fn rebuild(
        m: usize,
        n: usize,
        known: Option<Hash>,
        path: &mut &[Hash],
    ) -> Option<(Hash, Hash)> {
        if m == n {
            let common = known.or_else(|| path.split_off_first().copied())?;
            return Some((common, common));
        }
        let k = split(n);
        if m <= k {
            let (prefix, left) = rebuild(m, k, known, path)?;
            Some((prefix, node(n, left, *path.split_off_first()?)))
        } else {
            let (prefix, right) = rebuild(m - k, n - k, None, path)?;
            let left = *path.split_off_first()?;
            Some((node(m, left, prefix), node(n, left, right)))
        }
    }

    let empty = root(&[]);
    if old > new || (old == 0) != (old_root == empty) || (new == 0) != (new_root == empty) {
        return false;
    }
    if old == 0 {
        return proof.is_empty();
    }
    let mut path = proof;
    rebuild(old, new, Some(old_root), &mut path) == Some((old_root, new_root)) && path.is_empty()
}

pub fn inclusion(leaves: &[Hash], index: usize) -> Vec<Hash> {
    fn visit(tree: &[Hash], i: usize, out: &mut Vec<Hash>) {
        if tree.len() == 1 {
            return;
        }
        let (left, right) = tree.split_at(split(tree.len()));
        if i < left.len() {
            visit(left, i, out);
            out.push(root(right));
        } else {
            visit(right, i - left.len(), out);
            out.push(root(left));
        }
    }

    let mut proof = Vec::new();
    if index < leaves.len() {
        visit(leaves, index, &mut proof);
    }
    proof
}

pub fn contains(
    size: usize,
    expected: Hash,
    index: usize,
    item_leaf: Hash,
    proof: &[Hash],
) -> bool {
    fn rebuild(n: usize, i: usize, item: Hash, path: &mut &[Hash]) -> Option<Hash> {
        if n == 1 {
            return Some(item);
        }
        let k = split(n);
        if i < k {
            let left = rebuild(k, i, item, path)?;
            Some(node(n, left, *path.split_off_first()?))
        } else {
            let right = rebuild(n - k, i - k, item, path)?;
            Some(node(n, *path.split_off_first()?, right))
        }
    }

    let mut path = proof;
    index < size
        && expected != root(&[])
        && rebuild(size, index, item_leaf, &mut path) == Some(expected)
        && path.is_empty()
}

type Coding = ReedSolomon<Sha256>;
type Shard = <Coding as Scheme>::Shard;
const CONFIG: Config = Config {
    minimum_shards: NZU16!(5),
    extra_shards: NZU16!(10),
};

/// Decoder allocation ceiling. The signed proposal can impose a tighter limit.
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Encode a locally selected, bounded body. Commonware commits to the u32
/// length, body and canonical padding through its complete codeword.
pub fn encode(body: &[u8]) -> (Hash, Vec<Vec<u8>>) {
    assert!(body.len() <= MAX_BODY_BYTES);
    let (commit, shards) =
        Coding::encode(&CONFIG, body, &Sequential).expect("bounded 5-of-15 encoding");
    (
        commit.0,
        shards.iter().map(|s| s.encode().to_vec()).collect(),
    )
}

fn checked(commit: Hash, index: usize, bytes: &[u8]) -> Option<<Coding as Scheme>::CheckedShard> {
    if index >= CONFIG.total_shards() as usize
        || bytes.len() > Coding::max_shard_size(&CONFIG, MAX_BODY_BYTES)
    {
        return None;
    }
    let shard = Shard::decode_cfg(Copying(bytes), &(CONFIG, MAX_BODY_BYTES)).ok()?;
    if shard.encode().as_ref() != bytes {
        return None;
    }
    Coding::check(&CONFIG, &Digest(commit), index as u16, &shard, &Sequential).ok()
}

/// Authenticate a single custody assignment. A complete data witness also
/// requires recovery plus the proposal's length and interval checks.
pub fn check(commit: Hash, index: usize, bytes: &[u8]) -> bool {
    checked(commit, index, bytes).is_some()
}

pub fn recover(commit: Hash, parts: &BTreeMap<usize, Vec<u8>>) -> Option<Vec<u8>> {
    let counts = usize::from(CONFIG.minimum_shards.get())..=CONFIG.total_shards() as usize;
    if !counts.contains(&parts.len()) {
        return None;
    }
    // Check every assignment, including any beyond the reconstruction threshold.
    let verified = parts
        .iter()
        .map(|(&i, bytes)| checked(commit, i, bytes))
        .collect::<Option<Vec<_>>>()?;
    let body = Coding::decode(&CONFIG, &Digest(commit), verified.iter(), &Sequential).ok()?;
    if body.len() > MAX_BODY_BYTES {
        return None;
    }
    let (canonical, shards) = Coding::encode(&CONFIG, body.as_slice(), &Sequential).ok()?;
    (canonical.0 == commit
        && parts
            .iter()
            .all(|(&i, bytes)| shards[i].encode().as_ref() == bytes.as_slice()))
    .then_some(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn altered(mut digest: Hash) -> Hash {
        digest[0] ^= 1;
        digest
    }

    #[test]
    fn lease_occurrences_and_retry_after_rollback() {
        let d = hash(b"lease");
        let a = leaf(d, 0, b"a");
        let b = leaf(d, 1, b"b");
        let c = leaf(d, 2, b"c");
        assert_ne!(a, leaf(d, 1, b"a"));
        assert_ne!(a, leaf(altered(d), 0, b"a"));
        assert_ne!(a, leaf(d, 0, b"a\0"));
        let longest = [a, b, c];
        let lock = root(&longest);
        assert_eq!(lock, node(3, node(2, a, b), c));
        assert!(extends(1, a, 3, lock, &[b, c]));
        assert!(extends(2, root(&[a, b]), 3, lock, &[c]));
        let conflict = [a, leaf(d, 1, b"z")];
        // Checking only the immediate parent would accept the conflicting retry.
        assert!(extends(
            1,
            a,
            2,
            root(&conflict),
            &consistency(&conflict, 1)
        ));
        assert!(!extends(2, root(&conflict), 3, lock, &[c]));
        assert!(!extends(3, lock, 1, a, &[b, c]));
    }

    #[test]
    fn canonical_paths_for_every_prefix_and_position() {
        let leaves: Vec<_> = (0..33).map(|i| leaf([9; 32], i, b"same")).collect();
        let roots: Vec<_> = (0..=leaves.len()).map(|n| root(&leaves[..n])).collect();
        assert_eq!(
            consistency(&leaves[..7], 3),
            [leaves[2], leaves[3], roots[2], root(&leaves[4..7])]
        );
        for (n, &end) in roots.iter().enumerate() {
            let tree = &leaves[..n];
            for (m, &start) in roots[..=n].iter().enumerate() {
                let mut p = consistency(tree, m);
                assert!(extends(m, start, n, end, &p));
                assert!(!extends(m, altered(start), n, end, &p));
                if m > 0 {
                    assert!(!extends(m, start, n, altered(end), &p));
                    assert!(!extends(m, start, n + 1, end, &p));
                    assert!(!extends(m - 1, start, n, end, &p));
                }
                for i in 0..p.len() {
                    assert!(!extends(m, start, n, end, &p[..i]));
                    p[i][0] ^= 1;
                    assert!(!extends(m, start, n, end, &p));
                    p[i][0] ^= 1;
                }
                p.push(end);
                assert!(!extends(m, start, n, end, &p));
            }
            for (i, &item) in tree.iter().enumerate() {
                let mut p = inclusion(tree, i);
                assert!(contains(n, end, i, item, &p));
                assert!(!contains(n, end, i, altered(item), &p));
                assert!(!contains(n, end, i + 1, item, &p));
                assert!(!contains(n + 1, end, i, item, &p));
                for j in 0..p.len() {
                    assert!(!contains(n, end, i, item, &p[..j]));
                    p[j][0] ^= 1;
                    assert!(!contains(n, end, i, item, &p));
                    p[j][0] ^= 1;
                }
                p.push(item);
                assert!(!contains(n, end, i, item, &p));
            }
        }
    }

    #[test]
    fn reject_invalid_counts_and_empty_roots() {
        let e = root(&[]);
        let item = leaf([0; 32], 0, b"");
        assert!(!extends(0, item, 0, item, &[]));
        assert!(!extends(0, e, 1, e, &[]));
        assert!(!extends(1, e, 1, e, &[]));
        assert!(!contains(0, e, 0, item, &[]));
        assert!(!contains(usize::MAX, item, usize::MAX - 1, item, &[]));
        assert!(!extends(usize::MAX - 1, item, usize::MAX, item, &[]));
    }

    #[test]
    fn five_distinct_assignments_recover_variable_length_bodies() {
        for len in [0, 1, 6, 7, 16, 17, 65_537] {
            let body: Vec<_> = (0..len).map(|i| i as u8).collect();
            let (commit, shards) = encode(&body);
            assert_eq!(shards.len(), 15);
            assert!(shards.iter().enumerate().all(|(i, s)| check(commit, i, s)));
            for indices in [[0, 1, 2, 3, 4], [10, 11, 12, 13, 14], [0, 3, 6, 7, 13]] {
                let mut parts: BTreeMap<_, _> = indices
                    .into_iter()
                    .map(|i| (i, shards[i].clone()))
                    .collect();
                assert_eq!(recover(commit, &parts).as_ref(), Some(&body));
                parts.remove(&indices[0]);
                assert_eq!(recover(commit, &parts), None);
            }
        }
    }

    #[test]
    fn reject_bad_assignments_and_noncanonical_wire_bytes_even_beyond_threshold() {
        let (commit, shards) = encode(b"body");
        let (foreign, others) = encode(b"other");
        let s = &shards[0];
        assert!(!check(foreign, 0, s));
        assert!(!check(commit, 1, s));
        assert!(!check(commit, usize::MAX, s));
        assert!(!check(
            commit,
            0,
            &vec![0; Coding::max_shard_size(&CONFIG, MAX_BODY_BYTES) + 1]
        ));
        for i in 0..s.len() {
            assert!(!check(commit, 0, &s[..i]));
            let mut tampered = s.clone();
            tampered[i] ^= 1;
            assert!(!check(commit, 0, &tampered));
        }
        let mut parts: BTreeMap<_, _> = shards[..5].iter().cloned().enumerate().collect();
        parts.insert(14, shards[14].clone());
        assert_eq!(recover(commit, &parts).as_deref(), Some(&b"body"[..]));
        parts.get_mut(&14).unwrap().push(0);
        assert_eq!(recover(commit, &parts), None);
        parts.insert(14, others[14].clone());
        assert_eq!(recover(commit, &parts), None);
        parts.insert(14, shards[0].clone());
        assert_eq!(recover(commit, &parts), None);
        parts.remove(&14);
        parts.insert(65536, shards[0].clone());
        assert_eq!(recover(commit, &parts), None);
    }

    #[test]
    fn valid_assignments_do_not_establish_codeword_consistency() {
        use bytes::Bytes;
        use commonware_codec::Write;
        use commonware_storage::bmt::Builder;

        // Five zero originals encode the empty body. Corrupt a parity shard
        // outside that set *before* constructing the commitment and its proofs.
        let mut builder = Builder::<Sha256>::new(15);
        for i in 0..15 {
            builder.add(&Digest(hash(&[0, u8::from(i == 14)])));
        }
        let tree = builder.build();
        let commit = tree.root().0;
        let mut parts = BTreeMap::new();
        for i in 0..5 {
            let mut bytes = Vec::new();
            Bytes::from_static(&[0, 0]).write(&mut bytes);
            (i as u16).write(&mut bytes);
            tree.proof(i as u32).unwrap().write(&mut bytes);
            assert!(check(commit, i, &bytes));
            parts.insert(i, bytes);
        }
        assert_eq!(recover(commit, &parts), None);
    }
}
