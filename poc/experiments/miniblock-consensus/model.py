#!/usr/bin/env python3
"""Deterministic event timing for healthy rotating full-body Simplex and Kudzu v2.

The C++ engine implements max-min fluid transfer with shared node ingress and
egress, followed by directed propagation. All local protocol operations have zero
duration apart from one serial application validation per mini and replica.
Validation starts on complete local bytes and a usable parent, including at the
leader before publication. Certifications reuse that work. The leader of view v
is v%n. Its next proposal can overlap delivery of an earlier one.

The model assumes homogeneous healthy replicas, authenticated distinct votes, and
lossless links. It omits faults, retries, timeouts, signature CPU, application build
other than validation, journaling and actor scheduling. The optional Simplex repair
sensitivity adds one missing-body request per replica and group, with no retries.
"""

import argparse
from bisect import bisect_right
from functools import cache
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
from statistics import fmean
import subprocess
import tempfile


NANOSECONDS_PER_MS = 1_000_000
PACKET_TRACE_FIELDS = (
    "kind", "view", "sender", "receiver", "wire_bytes", "start_ns", "transfer_end_ns",
    "arrival_ns", "signers",
)
KUDZU_PROFILES = {7: (2, 0), 9: (2, 1), 15: (4, 1), 21: (6, 1)}


def quorum_profile(protocol, n):
    if protocol == "simplex":
        f = (n - 1) // 3
        return {"f": f, "p": None, "notar": n - f, "first": None, "final": n - f}
    if protocol == "kudzu" and n in KUDZU_PROFILES:
        f, p = KUDZU_PROFILES[n]
        return {"f": f, "p": p, "notar": n - f - p, "first": n - p, "final": n - f - p}
    raise ValueError("use simplex or kudzu with a supported Kudzu profile (7, 9, 15, 21)")


def propagation_matrix(topology, n):
    if isinstance(topology, str):
        if topology in ("low", "local2"):
            delay = 0.25 if topology == "low" else 2
            return [[0 if i == j else delay for j in range(n)] for i in range(n)]
        if topology == "split":
            return [
                [0 if i == j else 2 if i % 2 == j % 2 else 8 if i % 2 else 7 for j in range(n)]
                for i in range(n)
            ]
        raise ValueError("topology must be low, local2, split, or a directed one-way ms matrix")
    delays = [list(row) for row in topology]
    if len(delays) != n or any(len(row) != n for row in delays):
        raise ValueError("topology matrix dimensions must match n")
    if any(not math.isfinite(ms) or ms < 0 for row in delays for ms in row):
        raise ValueError("propagation must be finite and nonnegative")
    return delays


@cache
def engine():
    """Compile the stdlib-only engine once for each distinct source and compiler."""
    source = Path(__file__).resolve().with_name("model_engine.cc")
    compiler = shutil.which(os.environ.get("CXX", "g++"))
    if compiler is None:
        raise RuntimeError("a C++20 compiler is required (set CXX to its executable)")
    flags = ("-O3", "-std=c++20", "-Wall", "-Wextra", "-Wpedantic")
    version = subprocess.check_output([compiler, "--version"])
    source_bytes = source.read_bytes()
    identity = hashlib.sha256(source_bytes + version + " ".join(flags).encode()).hexdigest()
    cache_dir = Path(tempfile.gettempdir()) / f"miniblock-model-{os.getuid()}"
    cache_dir.mkdir(mode=0o700, exist_ok=True)
    executable = cache_dir / identity
    if not executable.is_file():
        with tempfile.TemporaryDirectory(dir=cache_dir) as scratch:
            candidate = Path(scratch) / "model"
            subprocess.run([compiler, *flags, str(source), "-o", str(candidate)], check=True)
            candidate.replace(executable)
    return executable, hashlib.sha256(source_bytes).hexdigest()


def percentiles(milliseconds):
    ordered = sorted(milliseconds)
    stats = {}
    for pct in (50, 95, 99):
        index = (len(ordered) - 1) * pct / 100
        low = math.floor(index)
        high = math.ceil(index)
        stats[f"p{pct}"] = ordered[low] + (index - low) * (ordered[high] - ordered[low])
    stats["max"] = ordered[-1]
    return stats


def simulate(
    protocol, n, topology, bandwidth_gbps, verify_ms, k, mini_bytes, *, mode="open", groups=None,
    warmup_groups=None, arrival_ms=10.0, seed=0, trace=False, repair=False,
):
    """Run `groups` measured batches following `warmup_groups` extra batches.

    `mini_bytes` is an integer size or a sequence repeated across the entire run.
    At open-loop cadence a mini seals on arrival and K consecutive minis form one
    group. A group's release is when both its seal and the leader's usable parent
    are available. Busy batches use that same admission time as their seal, so busy
    samples exclude hypothetical waiting time in the always-ready workload.
    """
    if type(n) is not int or not 2 <= n <= 63 or type(k) is not int or k < 1:
        raise ValueError("n must be an integer in [2, 63] and k must be a positive integer")
    quorum = quorum_profile(protocol, n)
    if groups is None:
        groups = 4 * n
    if warmup_groups is None:
        warmup_groups = n
    if type(groups) is not int or groups < 1 or type(warmup_groups) is not int or warmup_groups < 0:
        raise ValueError("groups must be positive and warmup_groups nonnegative integers")
    if mode not in ("open", "busy"):
        raise ValueError("mode must be open or busy")
    if repair and protocol != "simplex":
        raise ValueError("the repair sensitivity models only the Simplex request/reply path")
    if repair and protocol != "simplex":
        raise ValueError("the optional missing-body repair sensitivity is Simplex only")
    if type(seed) is not int or not 0 <= seed < 2**64:
        raise ValueError("seed must be an unsigned 64-bit integer")
    if any(not math.isfinite(x) or x < 0 for x in (bandwidth_gbps, verify_ms, arrival_ms)):
        raise ValueError("bandwidth and timing parameters must be finite and nonnegative")
    if bandwidth_gbps == 0 or arrival_ms == 0:
        raise ValueError("bandwidth and arrival interval must be positive")
    sizes = (mini_bytes,) if isinstance(mini_bytes, int) else tuple(mini_bytes)
    if not sizes or any(type(size) is not int or size < 0 for size in sizes):
        raise ValueError("mini sizes must be nonnegative integers")
    placements = propagation_matrix(topology, n)
    total_groups = warmup_groups + groups
    payloads = [
        [sizes[(group * k + j) % len(sizes)] for j in range(k)] for group in range(total_groups)
    ]
    group_bytes = [sum(batch) for batch in payloads]
    if any(size + 80 >= 2**32 for size in group_bytes):
        raise ValueError("canonical group body must fit the u32 length in Kudzu's wire header")

    interval_ns = arrival_ms * NANOSECONDS_PER_MS
    # 1 Gbit/s = 0.125 byte/ns.
    args = [
        n, quorum["notar"], quorum["first"] or 0, k, warmup_groups, total_groups,
        int(protocol == "kudzu"), int(mode == "open"), int(trace), int(repair), bandwidth_gbps / 8,
        verify_ms * NANOSECONDS_PER_MS, interval_ns, seed,
    ]
    args.extend(ms * NANOSECONDS_PER_MS for row in placements for ms in row)
    args.extend(group_bytes)
    executable, engine_sha256 = engine()
    raw = json.loads(subprocess.check_output([executable], input=" ".join(map(str, args)), text=True))

    timeline = raw["groups"]
    measured = timeline[warmup_groups:]
    start_ns = timeline[warmup_groups - 1]["all_delivery_ns"] if warmup_groups else 0
    finish_ns = measured[-1]["all_delivery_ns"]
    stages = {
        "fill_ms": [], "queue_ms": [], "leader_verify_ms": [], "consensus_ms": [],
        "group_seal_to_all_ms": [], "delivery_ms": [],
    }
    for index, group in enumerate(timeline):
        seal = group["seal_ns"]
        release = group["release_ns"]
        proposal_ns = group["proposal_ns"]
        delivered = group["all_delivery_ns"]
        mini_seals = (
            [(index * k + j) * interval_ns for j in range(k)] if mode == "open" else [seal] * k
        )
        if index >= warmup_groups:
            stages["fill_ms"].extend((seal - t) / NANOSECONDS_PER_MS for t in mini_seals)
            stages["queue_ms"].append((release - seal) / NANOSECONDS_PER_MS)
            stages["leader_verify_ms"].append((proposal_ns - release) / NANOSECONDS_PER_MS)
            stages["consensus_ms"].append((delivered - proposal_ns) / NANOSECONDS_PER_MS)
            stages["group_seal_to_all_ms"].append((delivered - seal) / NANOSECONDS_PER_MS)
            stages["delivery_ms"].extend((delivered - t) / NANOSECONDS_PER_MS for t in mini_seals)
        if trace:
            group["mini_seal_ns"] = mini_seals
            group["mini_bytes"] = payloads[index]

    queue_times = stages["queue_ms"]
    result = {
        "protocol": protocol, "variant": "full_body", "n": n, "quorum": quorum,
        "topology": topology if isinstance(topology, str) else placements,
        "propagation_ms": placements, "bandwidth_gbps": bandwidth_gbps, "verify_ms": verify_ms,
        "k": k, "mini_bytes": list(sizes), "mode": mode, "groups": groups,
        "warmup_groups": warmup_groups, "arrival_ms": arrival_ms, "seed": seed, "repair": repair,
        "measured_minis": groups * k, "measured_payload_bytes": sum(group_bytes[warmup_groups:]),
        "mini_per_s": groups * k * 1e9 / (finish_ns - start_ns),
        "measured_interval_ms": (finish_ns - start_ns) / NANOSECONDS_PER_MS,
        "queue_drift_ms": fmean(queue_times[-n:]) - fmean(queue_times[:n]),
        "verification_service_ms_per_node": groups * k * verify_ms,
        "input_backlog_end_minis": None, "input_backlog_peak_minis": None, "drain_ms": None,
        "engine_sha256": engine_sha256, "network": raw["network"],
        "decision": {
            key: sum(group[key] for group in measured)
            for key in ("fast_nodes", "ordinary_nodes", "implicit_nodes")
        },
    }
    if mode == "open":
        releases = [group["release_ns"] for group in timeline]
        backlog = [
            index + 1 - k * bisect_right(releases, index * interval_ns)
            for index in range(warmup_groups * k, total_groups * k)
        ]
        result["input_backlog_end_minis"] = backlog[-1]
        result["input_backlog_peak_minis"] = max(backlog)
        result["drain_ms"] = (finish_ns - (total_groups * k - 1) * interval_ns) / NANOSECONDS_PER_MS
    result.update({name: percentiles(values) for name, values in stages.items()})
    if trace:
        result["group_trace"] = timeline
        result["packet_trace_fields"] = PACKET_TRACE_FIELDS
        result["packet_trace"] = raw["packets"]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--protocol", choices=("simplex", "kudzu"), required=True)
    parser.add_argument("--n", type=int, default=15)
    parser.add_argument("--topology", choices=("low", "local2", "split"), default="low")
    parser.add_argument("--bandwidth-gbps", type=float, default=1)
    parser.add_argument("--verify-ms", type=float, default=0)
    parser.add_argument("--k", type=int, default=1)
    parser.add_argument("--mini-bytes", type=lambda value: tuple(map(int, value.split(","))), required=True)
    parser.add_argument("--mode", choices=("open", "busy"), default="open")
    parser.add_argument("--groups", type=int, help="number of measured groups (default 4*n)")
    parser.add_argument("--warmup-groups", type=int, help="extra preceding groups (default n)")
    parser.add_argument("--arrival-ms", type=float, default=10)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--trace", action="store_true")
    parser.add_argument("--repair", action="store_true")
    print(json.dumps(simulate(**vars(parser.parse_args())), sort_keys=True))


if __name__ == "__main__":
    main()
