"""Bounded certificate-level check of OK-1 §5. Not a network simulation.

A digit encodes all proof material that may EVER emerge at that index.
A verifier may pick any available subset. Each path is a tuple of semantic
lease cuts, including zero-contribution leases. Assume the proven per-key
exclusion and prefix uniqueness lemmas. Include unresolved positions too.
"""
from itertools import product

# Complete, timeout, direct decision. A decision implies Complete.
C, T, D = 1, 2, 4
L = 3
PATTERNS = tuple(product((0, T, C, C | T, C | D), repeat=L))


def admissible(earlier, actual, proof):
    """The real endpoint carries its own base. An empty cut can pick any base."""
    if all(s & T for s in proof):
        yield from (p + (0,) for p in earlier)
    for i, s in enumerate(proof, 1):
        if s & C and all(t & T for t in proof[i:]):
            yield actual + (i,)


def includes(cut, direct):
    j = len(direct) - 1
    return len(cut) > j and cut[:j] == direct[:j] and cut[j] >= direct[j]


def walk(earlier, decided, remaining):
    states = cuts = 0
    for proof in PATTERNS:
        for actual in earlier:
            direct = decided + tuple(actual + (i,) for i, s in enumerate(proof, 1) if s & D)
            candidates = tuple(admissible(earlier, actual, proof))
            states += 1
            cuts += len(candidates)
            assert all(includes(b, a) for i, a in enumerate(direct) for b in direct[i + 1:])
            assert all(includes(cut, d) for cut in candidates for d in direct)
            if all(proof):
                assert candidates, (proof, "all indices resolved but no cut")
            if candidates and remaining > 1:
                ns, nc = walk(candidates, direct, remaining - 1)
                states += ns
                cuts += nc
    return states, cuts


def examples():
    root = ((),)
    assert tuple(admissible(root, (), (T, C | D, T))) == ((2,),)
    choices = tuple(admissible(root, (), (C | T, T, T)))
    assert set(choices) == {(0,), (1,)}
    assert set(admissible(choices, (1,), (T, T, T))) == {(0, 0), (1, 0)}
    # Later (1, 1) implicitly decides the first contribution. The earlier
    # tentative cut (0,) remains well-formed. It cannot be used as its base.
    assert not includes((0,), (1,))
    assert tuple(admissible(choices, (1,), (C | D, T, T))) == ((1, 1),)
    # Mutate each essential guard. Both mutations can lose a direct decision.
    assert not includes((1,), (2,))  # omitting TC for index 2
    assert not includes((0, 1), (1, 1))  # grafting the wrong previous cut
    assert (0,) in tuple(admissible(root, (), (C | D | T, T, T)))  # if TC and D could coexist


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O so assertions are enabled")
    examples()
    states, cuts = walk(((),), (), 2)
    print(f"2 leases × {L} attempts, {states} proof/base combinations, {cuts} admissible cuts checked")
