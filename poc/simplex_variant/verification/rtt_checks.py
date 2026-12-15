"""Finite checks for the RTT note. Python 3.10+, standard library, no network.

All synthetic times use ms. The archived rows use ns. No consensus engine runs.
"""
import csv
import gzip
import hashlib
import json
import sys
from dataclasses import dataclass
from itertools import combinations
from math import ceil
from pathlib import Path
from statistics import mean

ARCHIVE = Path(__file__).resolve().parents[1] / "results"
OUT = csv.writer(sys.stdout, lineterminator="\n")


def min_intersection(n, left, right):
    """Fix one set by permutation symmetry. Exhaust every second set."""
    fixed = set(range(left))
    return min(len(fixed.intersection(s)) for s in combinations(range(n), right))


def quorum_checks():
    OUT.writerow(["n", "f", "q", "block_q", "mutual", "pool", "pool_min_overlap",
                  "min_in_pool_of_any_q", "one_less_vs_q"])
    for n, f, q in [(5, 1, 4), (15, 4, 11), (15, 4, 10)]:
        m = n + f - q + 1
        mutual = (n + f) // 2 + 1
        p = 2 * m - f - 1
        assert min_intersection(n, m, q) == f + 1
        smaller = min_intersection(n, m - 1, q)
        assert smaller == f
        assert min_intersection(n, mutual, mutual) > f
        assert min_intersection(n, mutual - 1, mutual - 1) <= f
        overlap = min_intersection(p, m, m)
        available = min_intersection(n, p, q)
        assert overlap == f + 1 and available == m
        if p < n:
            assert min_intersection(p + 1, m, m) == f
            assert min_intersection(n, m, m) <= f
            if mutual < q:
                assert min_intersection(n, m, mutual) <= f
        OUT.writerow([n, f, q, m, mutual, p, overlap, available, smaller])

    # Signer-level counterexamples. Leader 0 may equivocate in each one.
    faults = {0, 1, 2, 3}
    eight = set(range(8))
    conflicting_nc = faults | set(range(8, 15))
    assert len(conflicting_nc) == 11 and eight & conflicting_nc == faults
    nine = set(range(9))
    other_nine = faults | set(range(9, 14))
    assert len(other_nine) == 9 and nine & other_nine == faults
    # A pool receipt and unrestricted ten can conflict.
    assert nine & (other_nine | {14}) == faults
    # n=5: even requiring an honest child voter to have voted parent
    # guarantees only q-f matching parent votes in this execution.
    parent, equivocation, child = {1, 2, 3}, {4}, {0, 1, 2, 3}
    assert parent.isdisjoint(equivocation) and child - {0} == parent
    assert len(parent) < 4 == len(child)


def order(times, count):
    return sorted(times)[count - 1]


def link(x, y):
    """Replicas are (site, id). M denotes a hypothetical midpoint site."""
    if x == y:
        return 0
    if x[0] == y[0]:
        return 2
    if "M" in (x[0], y[0]):
        return 4
    return 7 if x[0] == "A" else 8


def members(a, b, mid=0):
    return [(site, i) for site, size in zip("ABM", (a, b, mid)) for i in range(size)]


def placement_checks():
    OUT.writerow([])
    OUT.writerow(["sites_A_B_M", "leader", "m9_pool", "u10", "q11", "q11_opposite",
                  "q11_relay_opposite", "m9_worst_4_silent"])
    for layout in [(8, 7, 0), (9, 6, 0), (10, 5, 0), (6, 6, 3), (5, 5, 5)]:
        nodes = members(*layout)
        for src, dst in ["AB", "BA"]:
            leader, remote = (src, 0), (dst, 0)
            arrival = {i: link(leader, i) + link(i, leader) for i in nodes}
            # Fixed by the public placement, before the lease. Ties by id.
            pool = sorted(nodes, key=lambda i: (arrival[i], i))[:13]
            times = [arrival[i] for i in pool]
            worst = max(order([arrival[i] for i in pool if i not in silent], 9)
                        for silent in combinations([i for i in nodes if i != leader], 4))
            direct = order((link(leader, i) + link(i, remote) for i in nodes), 11)
            nc = order(arrival.values(), 11)
            OUT.writerow(["+".join(map(str, layout)), src, order(times, 9),
                          order(arrival.values(), 10), nc, direct, nc + link(leader, remote), worst])
            if layout == (8, 7, 0):
                assert order(times, 9) == nc == 15
                assert direct == (9 if src == "A" else 10)
            if layout == (6, 6, 3):
                assert (order(times, 9), nc, worst) == (8, 15, 15)


@dataclass
class Round:
    header: float
    n: dict     # local vote time
    nc: dict    # local full notarization
    f: dict     # local qualified final vote
    fc: dict    # local direct decision
    ac: float   # uniform synthetic AC time


def pipeline(k, w, delay, *, count=500, a=8, b=7, src="A", pace=10,
             execution=0.25, service=0, relay=False, tail=False, gate_data=False):
    """Healthy direct multicast. Fixed work, continuous AC, no missing inputs.

    service is the minimum interval of a serial data bottleneck. A current
    header enqueues its own work. With gate_data it also waits for leader
    parent NC. delay is the remaining AC wait after service. Assume sufficient
    cursor and byte limits, legal slots and no expiry. pace sets input cadence.
    pace=0 removes the slot grid for a network capacity diagnostic.
    """
    assert k >= 1 and w >= 1 and a + b >= 11
    nodes = members(a, b)
    leader = (src, 0)
    d = {i: {o: link(i, o) for o in nodes} for i in nodes}

    def collect(sent, observer):
        return order((sent[i] + d[i][observer] for i in nodes), 11)

    rounds = []
    service_done = 0
    for j in range(count):
        width = min(w, count - j) if tail else w
        h = max(j * pace,
                rounds[-1].header + execution if j else 0,
                rounds[j - k].nc[leader] if j >= k else 0,
                rounds[j - width].ac if j >= width else 0)
        data_gate = rounds[-1].nc[leader] if j and gate_data else 0
        service_done = max(h, data_gate, service_done) + service
        ac = service_done + delay
        n = {i: max(h + d[leader][i], rounds[-1].nc[i] if j else 0) for i in nodes}
        if relay:
            assembled = collect(n, leader)
            nc = {i: assembled + d[leader][i] for i in nodes}
        else:
            nc = {i: collect(n, i) for i in nodes}
        # AC is globally simultaneous and monotone here, so the leader's
        # projected W bound also holds at every later honest vote.
        f = {i: max(nc[i], ac, rounds[-1].f[i] if j else 0) for i in nodes}
        fc = {i: max(f[i], collect(f, i)) for i in nodes}
        rounds.append(Round(h, n, nc, f, fc, ac))
    return rounds


def pipeline_checks():
    OUT.writerow([])
    OUT.writerow(["synthetic", "K", "W", "post_service_ac", "mean_gap", "last_backlog",
                  "last_nc_A", "last_nc_B", "last_fc_A", "last_fc_B", "last_input_to_fc_A"])
    for name, k, w, delay, opts in [
        ("control", 1, 2, 0, {}), ("preview", 2, 2, 0, {}),
        ("relay_only", 2, 2, 0, {"relay": True}),
        ("ac18", 1, 2, 18, {}), ("ac18", 2, 1, 18, {}), ("ac18", 2, 2, 18, {}),
        ("ac18_gated", 2, 2, 18, {"gate_data": True}),
        ("ac18_gated", 2, 3, 18, {"gate_data": True}),
        ("ac20", 2, 2, 20, {}), ("ac21", 2, 2, 21, {}),
        ("ac21", 2, 3, 21, {}), ("ac21_tail", 2, 3, 21, {"tail": True}),
        ("serial_exec12", 2, 3, 0, {"execution": 12}),
        ("serial_data12", 2, 3, 0, {"service": 12}),
        ("network_only", 2, 4, 0, {"pace": 0}),
        ("network_only", 4, 4, 0, {"pace": 0}),
    ]:
        r = pipeline(k, w, delay, **opts)
        last = r[-1]
        h = last.header
        gap = (h - r[0].header) / (len(r) - 1)
        lag = h - (len(r) - 1) * opts.get("pace", 10)
        offsets = [t[i, 0] - h for t in (last.nc, last.fc) for i in "AB"]
        OUT.writerow([name, k, w, delay, round(gap, 4), lag, *offsets, lag + offsets[2]])
        if opts.get("pace", 10):
            assert all(y.header - x.header >= 10 for x, y in zip(r, r[1:]))
        # Test the last 100 intervals against whole periods, not only a
        # finite average distorted by filling the initial pipeline.
        def cycle(period, duration):
            for j in range(len(r) - 100, len(r)):
                assert r[j].header - r[j - period].header == duration
                assert r[j].nc["A", 0] - r[j - period].nc["A", 0] == duration

        if name == "control":
            assert (gap, lag, offsets) == (15, 2495, [15, 9, 17, 22])
        if name == "preview":
            assert (gap, lag, offsets) == (10, 0, [15, 12, 20, 22])
        if name == "ac18":
            assert gap == {(1, 2): 15, (2, 1): 18, (2, 2): 10}[k, w]
            assert offsets[2:] == [26, 25]
        if name == "ac18_gated":
            cycle(3, 33 if w == 2 else 30)
        if name == "ac21":
            assert lag == (249 if w == 2 else 0)
            cycle(2, 21 if w == 2 else 20)
        if name == "ac21_tail":
            assert lag == 12
        if name in ("serial_exec12", "serial_data12"):
            cycle(1, 12)
        if name == "relay_only":
            cycle(1, 15)
            assert last.nc["A", 0] - h == 30
        if name == "network_only":
            cycle(2, 15)

    # Symmetric members within a site, all count placements of 0..4 silent
    # nonleaders. No inference about an actively equivocating leader.
    for src, dst in ["AB", "BA"]:
        lead, remote = (src, 0), (dst, 0)
        for a in range(4, 9):
            for b in range(3, 8):
                if a + b < 11:
                    continue
                rows = pipeline(2, 2, 0, count=30, a=a, b=b, src=src)
                for j, row in enumerate(rows):
                    assert row.header == 10 * j
                    assert row.nc[lead] - row.header == 15
                    assert row.nc[remote] - row.header == link(lead, remote) + (5 if j else 2)
                    if j:
                        assert all(row.n[i] >= rows[j - 1].nc[i] for i in row.n)


def archived_checks():
    OUT.writerow([])
    OUT.writerow(["suite", "layout", "mode", "seed", "leader", "blocks", "mean_gap",
                  "nc_lead", "nc_peer", "p95_nc_peer", "decision_lead", "decision_peer",
                  "max_ac_lead", "last_input_to_decision_lead", "min_relay_penalty_to_peer"])
    manifest = {path: sha for sha, path in
                (line.split() for line in (ARCHIVE / "SHA256SUMS").read_text().splitlines())}
    for suite in ("lease", "lease-cross", "robustness"):
        path = suite + "/records.jsonl.gz"
        assert hashlib.sha256((ARCHIVE / path).read_bytes()).hexdigest() == manifest[path]
        found = set()
        with gzip.open(ARCHIVE / path) as f:
            for record in map(json.loads, f):
                c = record["config"]
                if c["mode"] not in ("os-full", "os-coded") or c["bytes"] != 131072:
                    continue
                selected = {"lease": ("r2", 0, 42, 500), "lease-cross": ("r1", 0, 42, 500),
                            "robustness": ("r2", 1, 73, 16)}
                if (c["topology"], c["leader"], c["seed"], c["blocks"]) != selected[suite]:
                    continue
                assert record["status"] == "complete" and record["result"]["complete"]
                assert (c["window"], c["pace_us"], c["exec_us"], c["mbps"]) == (2, 10000, 250, 1000)
                assert c["mode"] not in found
                found.add(c["mode"])
                rows = record["result"]["rows"]
                assert len(rows) == c["blocks"]
                leader, peer = c["leader"], 1 - c["leader"]
                propagation = 2 if c["topology"] == "r1" else (7 if leader == 0 else 8)

                def offsets(kind, observer):
                    return [(r[kind + "_by_node_ns"][observer] - r["proposal_ns"]) / 1e6
                            for r in rows]

                local, other = offsets("nc", leader), offsets("nc", peer)
                gap = (rows[-1]["proposal_ns"] - rows[0]["proposal_ns"]) / (len(rows) - 1) / 1e6
                last = (rows[-1]["decision_by_node_ns"][leader] - rows[-1]["release_ns"]) / 1e6
                # Relay is a counterfactual lower bound on the same underlying trace.
                penalty = min(x + propagation - y for x, y in zip(local, other))
                metrics = [gap, mean(local), mean(other), sorted(other)[ceil(.95 * len(rows)) - 1],
                           mean(offsets("decision", leader)), mean(offsets("decision", peer)),
                           max(offsets("ac", leader)), last, penalty]
                OUT.writerow([suite, c["topology"], c["mode"], c["seed"], leader, len(rows),
                              *[round(v, 4) for v in metrics]])
        assert found == {"os-full", "os-coded"}


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run without -O. The checks require assertions.")
    quorum_checks()
    placement_checks()
    pipeline_checks()
    archived_checks()
