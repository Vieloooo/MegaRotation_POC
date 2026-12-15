from itertools import product

def step(vote_at, q, link):
    return tuple(sorted(vote_at[s] + link[s][r] for s in range(len(vote_at)))[q - 1]
                 for r in range(len(vote_at)))

def certificates(local, link):
    return tuple(min(local[s] + link[s][r] for s in range(len(local)))
                 for r in range(len(local)))

def phases(leader, link, protocol, f, p=0, verification_ms=0, batch=1):
    n = len(link)
    q_notar = n - f - p
    q_first = n - p
    vote = tuple(t + batch * verification_ms for t in link[leader])
    notar = certificates(step(vote, q_notar, link), link)
    complete = tuple(max(check, cert) for check, cert in zip(vote, notar))
    final = certificates(step(complete, q_notar, link), link)
    if protocol == 'kudzu':
        first = certificates(step(vote, q_first, link), link)
        decision = tuple(max(ready, min(fst, fin))
                         for ready, fst, fin in zip(complete, first, final))
    else:
        decision = tuple(max(check, fin) for check, fin in zip(vote, final))
    return complete, decision

def links(regions, d):
    return tuple(tuple(0 if src == dst else d[a][b] for dst, b in enumerate(regions))
                 for src, a in enumerate(regions))

split = links(tuple(i % 2 for i in range(15)), ((2, 7), (8, 2)))
same = links((0,) * 15, ((2,),))

for mode, p in (('simplex', 0), ('kudzu', 1)):
    expected_split_cycle = 0
    for leader, l in product(range(15), (same, split)):
        comp, decision = phases(leader, l, mode, 4, p)
        next_leader = (leader + 1) % 15
        if l == same:
            assert comp[next_leader] == 4
            assert max(decision) == (6 if mode == 'simplex' else 4)
        else:
            if leader % 2:
                assert comp[0] == 10 and comp[1] == 15
            else:
                assert comp[0] == 15 and comp[1] == 9
            assert max(decision) == (15 if mode == 'kudzu' else 22 + leader % 2)
            expected_split_cycle += comp[next_leader]
    assert expected_split_cycle == 148
    print(f'{mode}: theoretical split cycle {expected_split_cycle} ms; '
          f'{15000 / expected_split_cycle:.6f} groups/s')

for n in (4, 5, 6, 7, 9, 11, 15, 19, 21):
    profiles = []
    for f in range(1, n // 3 + 1):
        for p in range(n // 2 + 1):
            if n == 3 * f + 2 * p + 1:
                profiles.append((f, p, n - p, n - f - p))
    print(n, f'Simplex={(n - 1) // 3, n - (n - 1) // 3}', f'Kudzu={profiles}')
