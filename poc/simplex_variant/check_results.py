#!/usr/bin/env python3
"""Check single-lease timing and signer metadata from the simulation.

    python3 check_results.py results/core runs/one.json
    python3 check_results.py --allow-incomplete - < raw.json

Accept a raw engine JSON object, an evaluate.py record, or a directory with
runs/*.json. Incomplete runs fail by default. --allow-incomplete only permits
consistent virtual cutoffs. Failed processes and inconsistent evidence fail.

Checks are bounded by the emitted rows. Masks cannot establish signatures,
shard validity, or durable custody. The trace lacks private cursor and
first-receipt state. Legacy K=1 records also omit most per-node vote times.
Witness body timestamps bound readiness. Individual ACK arrival and coded
shard storage times are unavailable, so only the recorded masks bind those.
No progress beyond the recorded cutoff or after other faults is inferred.
"""
import argparse
import json
from pathlib import Path
import sys

N, Q, F, D = 15, 11, 4, 5
MS = 1_000_000
STAGES = ("nc", "ac", "qualified", "decision", "body", "executed")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def uint(value, label, maximum=None):
    require(type(value) is int and value >= 0, f"invalid {label} {value!r}")
    require(maximum is None or value <= maximum, f"{label} exceeds {maximum}")
    return value


def by(when, *prerequisites):
    """Each prerequisite must have happened by the observed event."""
    return all(t is not None and t <= when for t in prerequisites)


def vector(row, stage):
    return row[stage + "_by_node_ns"]


def propagation(c, sender, receiver):
    """Pinned AWS-QUICK propagation floor, excluding any NIC contention."""
    if c["topology"] == "r2" and sender % 2 != receiver % 2:
        return (7 + sender % 2) * MS
    return 0 if sender == receiver else 2 * MS


def check_issuance(c, attempts, dc, local_dc, active, leader, limit):
    """Audit new-format attempts, including abandoned proposals, in view order."""
    k = uint(c["lookahead"], "lookahead", 2)
    require(k == 1 or (k == 2 and c["mode"] in ("os-full", "os-coded", "auto")),
            "bad lookahead for mode")
    leaves = {}
    latest = [0] * active
    for key, stamps in local_dc.items():
        require(len(stamps) == N and all(t is None for t in stamps[active:]),
                f"v{key} DC receivers")
        for t in stamps:
            if t is not None:
                require(uint(t, "DC time", limit) >= c["timeout_us"] * 1000, "premature DC")
    for v, r in sorted(attempts.items()):
        j, issued = r["index"], r["proposal_ns"]
        start = r["prestore_ns"] if r["prestore_ns"] is not None else issued
        parent = uint(r["parent_view"], "parent", v - 1)
        prev = attempts.get(parent)
        for key in ("leaf", "id", "parent_id"):
            require(len(r[key]) == 64 and len(bytes.fromhex(r[key])) == 32, f"v{v} {key}")
        require(leaves.setdefault(j, r["leaf"]) == r["leaf"], f"v{v} conflicting retry")
        gaps = range(parent + 1, v)
        require(all(x in dc and dc[x] <= start and str(x) in local_dc and
                    by(start, local_dc[str(x)][leader]) for x in gaps), f"v{v} missing skip evidence")
        if parent:
            require(prev is not None and prev["proposal_ns"] is not None and
                    prev["index"] + 1 == j and r["parent_id"] == prev["id"], f"v{v} ancestry")
            require(by(start, prev["proposal_ns"], vector(prev, "executed")[leader]),
                    f"v{v} build before parent execution")
            if not by(start, vector(prev, "nc")[leader]):
                require(k == 2 and parent + 1 == v and r["prestore_ns"] is None,
                        f"v{v} no parent NC")
                grand = prev["parent_view"]
                require(not grand or by(start, vector(attempts[grand], "nc")[leader]),
                        f"v{v} exceeded K")
            if r["prestore_ns"] is not None:
                require(by(start, vector(prev, "qualified")[leader]), f"v{v} early prestore")
        else:
            require(j == 1 and r["parent_id"] == "00" * 32, f"v{v} invalid anchor")

        for stage in (*STAGES, "vote", "vote_receipt"):
            stamps = vector(r, stage)
            require(len(stamps) == N and all(t is None for t in stamps[active:]),
                    f"v{v} {stage} senders")
            for t in stamps:
                if t is not None:
                    uint(t, stage, limit)
        votes = vector(r, "vote")
        require(votes[0] == r["obs0_vote_ns"], f"v{v} vote alias")
        for i, when in enumerate(votes[:active]):
            receipt = vector(r, "vote_receipt")[i]
            require((when is None) == (receipt is None), f"v{v} receipt at {i}")
            if when is not None:
                require(by(when, issued, receipt) and when >= latest[i], f"v{v} vote order at {i}")
                require(issued + propagation(c, leader, i) <= receipt <= issued + 120 * MS,
                        f"v{v} proposal receipt at {i}")
                slot = r["slot"] * c["grid_us"] * 1000
                require(receipt - 150 * MS <= slot <= receipt + 120 * MS, f"v{v} slot at {i}")
                require(all(by(when, local_dc[str(x)][i]) for x in gaps),
                        f"v{v} premature retry vote at {i}")
                latest[i] = when
                if parent:
                    require(by(when, vector(prev, "nc")[i]), f"v{v} premature vote at {i}")
            observed = vector(r, "nc")[i]
            if observed is not None:
                possible = sum(t is not None and t + propagation(c, sender, i) <= observed
                               for sender, t in enumerate(votes))
                require(possible >= Q, f"v{v} premature NC at {i}")
            done = vector(r, "executed")[i]
            if done is not None:
                begin = done - c["exec_us"] * 1000
                require(by(begin, issued, vector(r, "body")[i]), f"v{v} early execution at {i}")
                if parent:
                    require(by(begin, vector(prev, "nc")[i], vector(prev, "executed")[i]),
                            f"v{v} unadmitted execution at {i}")


def check(data):
    """Return observed yields after checking one raw result."""
    c, rows = data["config"], data["rows"]
    mode = c["mode"]
    require(mode in ("full", "coded", "os-full", "os-coded", "auto"), "unknown mode")
    os1 = mode not in ("full", "coded")
    gate = "availability certificate" if os1 else "local full verification"
    require(data["data_gate"] == gate, "wrong data gate")
    active = N - uint(c["silent"], "silent", F)
    leader = uint(c["leader"], "leader", active - 1)
    lease = uint(c["lease"], "lease", 10_000)
    target = uint(c["blocks"], "blocks", lease)
    require(target > 0, "empty workload")
    uint(c["tail"], "tail", lease - 1)
    uint(c["window"], "window", 8)
    for key in ("pace_us", "exec_us", "ac_delay_us", "decode_us", "encode_us", "burst_bytes"):
        uint(c[key], key)
    for key in ("grid_us", "timeout_us", "byte_limit", "cutoff_ms", "bytes"):
        require(uint(c[key], key) > 0, f"zero {key}")
    cutoff = c["cutoff_ms"] * MS
    elapsed = uint(data["elapsed_ns"], "elapsed_ns", cutoff)
    complete = data["complete"]
    require(type(complete) is bool and complete == (elapsed < cutoff), "cutoff mismatch")
    limit = min(cutoff - 1, elapsed)
    require(uint(data["invalid"], "invalid") == 0, "engine reported invalid messages")
    total = uint(data["wire_bytes"], "wire_bytes")
    require(not rows or total > 0, "proposals without network traffic")
    for field in ("wire_by_kind", "egress_bytes"):
        require(sum(uint(n, field) for n in data[field]) == total, f"{field} total")
    require(len(data["egress_bytes"]) == N and not any(data["egress_bytes"][active:]),
            "silent or unknown sender")

    dc = {}
    for key, observed in data["dummy_ns"].items():
        v = uint(int(key), "dummy view", lease)
        require(str(v) == key and v > 0, "invalid dummy view")
        dc[v] = uint(observed, "dummy_ns", limit)
        require(dc[v] >= c["timeout_us"] * 1000, "DC before any timeout")

    # Abbreviated failed attempts remain part of the send sequence.
    attempts = {}
    for r in rows + data["displaced"]:
        v = uint(r["view"], "view", lease)
        j = uint(r["index"], "index", min(v, target))
        require(j > 0 and v not in attempts, f"invalid or duplicate view {v}")
        attempts[v] = r
        for key, t in r.items():
            if key.endswith("_ns") and t is not None and not isinstance(t, list):
                uint(t, f"v{v} {key}", limit)
        p, pre = r["proposal_ns"], r["prestore_ns"]
        require(p is not None or (os1 and pre is not None), f"v{v} lacks proposal or prestore")
        start = pre if pre is not None else p
        require(start >= (j - 1) * c["pace_us"] * 1000, f"v{v} precedes input")
        require(p is None or start <= p, f"v{v} late prestore")
        require(r["ac_ns"] is None or r["ac_ns"] >= start, f"v{v} early AC")
        for key in ("nc_ns", "final_ns"):
            require(r[key] is None or (p is not None and r[key] >= p), f"v{v} early {key}")
    if "lookahead" in c:
        check_issuance(c, attempts, dc, data["dummy_by_node_ns"], active, leader, limit)
    else:
        require(not any("vote_by_node_ns" in r for r in attempts.values()), "missing lookahead")
    ordered = sorted(v for v, r in attempts.items() if r["proposal_ns"] is not None)
    for i, v in enumerate(ordered):
        r = attempts[v]
        nxt = attempts[ordered[i + 1]]["proposal_ns"] if i + 1 < len(ordered) else None
        require(nxt is None or r["proposal_ns"] <= nxt, "decreasing proposal times")
        if "next_ns" in r:
            require(r["next_ns"] == nxt, f"v{v} next proposal")
    for r in data["displaced"]:
        require(r["final_ns"] is None, f"displaced v{r['view']} finalized")
        if "lookahead" in c:
            require(all(t is None for t in vector(r, "decision")), "displaced decision")
            if r["proposal_ns"] is not None:
                check_row(c, r, attempts, attempts, dc, active, leader, os1)

    kept = {r["view"]: r for r in rows}
    require(all(r["proposal_ns"] is not None for r in rows), "unissued selected row")
    require(list(kept) == sorted(kept), "unordered selected views")
    require(len({r["index"] for r in rows}) == len(rows), "duplicate selected input")
    require(len({r["id"] for r in rows}) == len(rows), "duplicate proposal digest")
    latest = {attempts[v]["index"]: v for v in ordered}
    require(latest.keys() == {r["index"] for r in rows}, "omitted issued input")
    for r in rows:
        uint(r["parent_view"], "parent", r["view"] - 1)
        require(r["first_ns"] is not None or latest[r["index"]] == r["view"],
                "selected an older unfinalized attempt")
        for stage in STAGES:
            stamps = vector(r, stage)
            require(len(stamps) == N and all(t is None for t in stamps[active:]),
                    f"v{r['view']} {stage} observers")
            for t in stamps:
                if t is not None:
                    uint(t, stage, limit)

    last_vote = 0
    for v, r in kept.items():
        try:
            check_row(c, r, attempts, kept, dc, active, leader, os1)
            if r["obs0_vote_ns"] is not None:
                require(r["obs0_vote_ns"] >= last_vote, "out-of-order notarize vote")
                last_vote = r["obs0_vote_ns"]
        except (KeyError, TypeError, ValueError) as exc:
            raise ValueError(f"v{v} {exc}") from exc

    def count(key):
        return sum(r[key] is not None for r in rows)

    all_done = count("all_ns")
    require(complete == (all_done == target), "completion versus active decision yield")
    if complete:
        require([r["index"] for r in rows] == list(range(1, target + 1)), "incomplete chain")
        require(elapsed == rows[-1]["all_ns"], "termination differs from last decision")
    return (f"{mode} {c['topology']} proposals={len(ordered)} "
            f"displaced={len(data['displaced'])} obs0_nc={count('nc_ns')} "
            f"obs0_final={count('final_ns')} all_active={all_done}/{target}")


def check_row(c, r, attempts, kept, dc, active, leader, os1):
    v, j, p = r["view"], r["index"], r["proposal_ns"]
    pre = r["prestore_ns"]
    start = pre if pre is not None else p
    require(r["release_ns"] == (j - 1) * c["pace_us"] * 1000 <= start <= p, "release order")
    require(r["leader"] == leader, "unscheduled leader")
    burst = c["burst_bytes"] and c["blocks"] // 3 < j <= 2 * c["blocks"] // 3
    require(r["bytes"] == (c["burst_bytes"] if burst else c["bytes"]), "input size")
    coded = r["profile"] == "coded"
    require(r["profile"] in ("full", "coded") and
            (c["mode"] == "auto" or c["mode"].removeprefix("os-") == r["profile"]), "profile")
    require(isinstance(r["id"], str) and len(r["id"]) == 64 and
            len(bytes.fromhex(r["id"])) == 32, "proposal digest")
    parent = uint(r["parent_view"], "parent", v - 1)
    prev = attempts.get(parent)
    require((parent == 0 and j == 1) or
            (prev is not None and prev["proposal_ns"] is not None and prev["index"] + 1 == j),
            "parent or ordinal")
    require(all(x in dc and dc[x] <= p for x in range(parent + 1, v)), "missing timely DC")
    slot = uint(r["slot"], "slot")
    require(p - 30 * MS <= slot * c["grid_us"] * 1000 <= p + 20 * MS, "slot outside band")
    if parent in kept:
        require(slot > prev["slot"], "slot did not advance")
        require(by(p, prev["leader_executed_ns"]), "proposed without parent execution")
        if c.get("lookahead", 1) == 1:
            require(by(p, vector(prev, "nc")[leader]), "proposed without parent NC")
        if not os1:
            require(by(p, vector(prev, "qualified")[leader]), "control extended unqualified parent")

    hard = min(c["window"], max(0, c["lease"] + 1 - v - c["tail"])) if os1 else 1
    window = uint(r["window"], "window", hard)
    charge = uint(r["charge"], "charge", window)
    if pre is not None:
        require(os1 and charge == 0 and by(p, vector(r, "ac")[leader]), "prestore gate")
        if parent in kept:
            require(by(p, vector(prev, "qualified")[leader]), "prestore without qualified parent")
    else:
        require(charge >= 1, "zero exposure without prestore")
    require(charge <= j, "exposure exceeds history")
    if os1:
        # The charge includes every later occurrence after the earliest gap,
        # even those already available. Equal-time events can occur in either order.
        suffix = []
        a = r
        while a is not None and len(suffix) <= hard:
            suffix.append(a)
            t = vector(a, "ac")[leader]
            if t is None or t > p:
                require(len(suffix) <= charge, "uncharged AC gap")
            if len(suffix) == charge:
                require(t is None or t >= p, "charge starts on an available position")
            q = vector(a, "qualified")[leader]
            if len(suffix) == charge + 1 and a is not r:
                # A speculative parent can already have its own AC while its
                # NC is in flight. No earlier AC debt can be omitted.
                if c.get("lookahead") == 2 and a is prev and not by(p, q):
                    ancestor = attempts.get(a["parent_view"])
                    require(by(p, t) and (ancestor is None or
                            by(p, vector(ancestor, "qualified")[leader])), "uncharged AC gap")
                else:
                    require(by(p, q), "uncharged unqualified prefix")
                break
            if q is not None and q < p:
                require(charge < len(suffix), "charge includes qualified prefix")
                break
            a = kept.get(a["parent_view"])
        require(sum(x["bytes"] for x in suffix[:charge]) <= c["byte_limit"], "byte limit")

    nc, ac, qual, final, body, executed = (vector(r, s) for s in STAGES)
    decisions = [t for t in final if t is not None]
    expected = dict(nc_ns=nc[0], nc_remote_ns=nc[1], ac_ns=ac[0], qualified_ns=qual[0],
                    final_ns=final[0], final_remote_ns=final[1], body_ns=body[0],
                    leader_executed_ns=executed[leader], first_ns=min(decisions, default=None),
                    all_ns=max(decisions) if len(decisions) == active else None)
    for field, value in expected.items():
        require(r[field] == value, f"{field} differs from observer array")
    for i in range(active):
        if body[i] is not None:
            require(body[i] >= start, f"node {i} early body")
        if executed[i] is not None:
            ready = executed[i] - c["exec_us"] * 1000
            require(by(ready, body[i], p), f"node {i} early execution")
            if parent in kept:
                require(by(ready, vector(prev, "executed")[i]), f"node {i} nonserial execution")
        if ac[i] is not None:
            require(ac[i] >= start + c["ac_delay_us"] * 1000, f"node {i} early data gate")
        if not os1:
            require(ac[i] == executed[i], f"node {i} control data gate")
        if nc[i] is not None:
            require(nc[i] >= p, f"node {i} early NC")
        if qual[i] is not None:
            require(by(qual[i], nc[i], ac[i]), f"node {i} qualification without NC and AC")
            if parent in kept:
                require(by(qual[i], vector(prev, "qualified")[i]), f"node {i} unqualified parent")
        if final[i] is not None:
            require(by(final[i], qual[i]), f"node {i} decision without qualification")
            if parent:
                require(parent in kept and by(final[i], vector(prev, "decision")[i]),
                        f"node {i} decision skips ancestor")

    masks = r["obs0_nc_store_link_fc_masks"]
    require(len(masks) == 4, "expected NC, STORE, LINK and FC masks")
    for mask, event, threshold, kind in zip(
            masks, (nc[0], ac[0] if os1 else None, ac[0] if os1 and coded else None, final[0]),
            (Q, D + F if coded else F + 1, F + 1, Q), ("NC", "STORE", "LINK", "FC")):
        uint(mask, kind, (1 << active) - 1)
        require(mask == 0 if event is None else mask.bit_count() >= threshold, f"{kind} mask")
    vote = r["obs0_vote_ns"]
    if vote is not None:
        require(vote >= p, "early notarize vote")
        if parent in kept:
            require(by(vote, vector(prev, "nc")[0]), "vote before parent NC")
        if nc[0] is not None and vote < nc[0]:
            require(masks[0] & 1, "NC omits earlier local vote")
    if masks[0] & 1:
        require(by(nc[0], vote), "NC includes absent or late vote")
    cover = r["obs0_fc_view"]
    if final[0] is None:
        require(cover is None, "FC target without decision")
    else:
        require(uint(cover, "FC target") in kept and cover >= v and cover not in dc, "FC view")
        tip = kept[cover]
        require(tip["obs0_fc_view"] == cover and tip["final_ns"] == final[0] and
                tip["obs0_nc_store_link_fc_masks"][3] == masks[3], "indirect FC binding")
        while tip["view"] > v:
            tip = kept[tip["parent_view"]]
        require(tip is r, "FC does not cover ancestor")
    if os1 and ac[0] is not None:
        # The timer starts at quorum. The mask is captured on release, and
        # may also include witnesses that completed during the extra delay.
        witnesses = masks[2] if coded else masks[1]
        threshold_time = ac[0] - c["ac_delay_us"] * 1000
        early = 0
        for i in range(active):
            if witnesses & (1 << i):
                require(by(ac[0], body[i]), f"missing data witness {i} at AC")
                if coded:
                    require(body[i] >= start + c["decode_us"] * 1000, f"early decode witness {i}")
                early += body[i] <= threshold_time
        require(early >= F + 1, f"only {early} data witnesses ready before AC delay")
    for i in range(active):
        if masks[3] & (1 << i):
            require(by(final[0], vector(kept[cover], "qualified")[i]), f"unqualified FC signer {i}")
        when = vector(r, "vote")[i] if "lookahead" in c else (vote if i == 0 else None)
        if masks[0] & (1 << i):
            if "lookahead" in c:
                require(by(nc[0] - propagation(c, i, 0), when), f"NC signer {i} missing or late")
            when = nc[0] if when is None else when
        if when is None:
            continue
        if parent in kept:
            require(by(when, vector(prev, "nc")[i]), f"signer {i} lacks parent NC")
        if not os1:
            if not coded:
                require(by(when, executed[i]), f"full control signer {i} before execution")
            if parent in kept:
                require(by(when, vector(prev, "qualified")[i]), f"control signer {i} parent gate")
            continue
        if parent in kept and (hard == 0 or r["bytes"] > c["byte_limit"]):
            require(by(when, vector(prev, "qualified")[i]), f"signer {i} prestore parent")
        a, size = r, 0
        for depth in range(1, hard + 2):
            size += a["bytes"]
            if depth > hard or size > c["byte_limit"]:
                # The candidate never needs its own NC to vote. An older
                # position must also have its entire prefix available.
                needed = vector(a, "ac" if depth == 1 else "qualified")[i]
                require(by(when, needed), f"signer {i} exceeded voting window")
                break
            if a["parent_view"] not in kept:
                break
            a = kept[a["parent_view"]]


def inspect(record, allow_incomplete):
    if "status" in record:
        status = record["status"]
        require(status in ("complete", "incomplete"), f"process status {status}")
        require(record.get("exit_code", 0) == 0, "failed process")
        data = record["result"]
        require((status == "complete") == data["complete"], "wrapper completion mismatch")
        for key, value in record["config"].items():
            require(data["config"][key] == value, f"wrapper config mismatch for {key}")
    else:
        data = record
    report = check(data)
    if data["complete"]:
        return "PASS", report
    return ("CUTOFF" if allow_incomplete else "INCOMPLETE"), report


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("paths", nargs="+", type=Path)
    parser.add_argument("--allow-incomplete", action="store_true", help="permit consistent virtual cutoffs")
    args = parser.parse_args()
    failures = 0
    for path in args.paths:
        directory = path / "runs" if (path / "runs").is_dir() else path
        files = sorted(directory.glob("*.json")) if directory.is_dir() else [path]
        if not files:
            print(f"FAIL {path} no result files")
            failures += 1
        for file in files:
            try:
                raw = sys.stdin.read() if str(file) == "-" else file.read_text()
                status, message = inspect(json.loads(raw), args.allow_incomplete)
            except (OSError, KeyError, TypeError, ValueError, AttributeError, IndexError) as exc:
                status, message = "FAIL", str(exc)
            print(status, file, message)
            failures += status in ("FAIL", "INCOMPLETE")
    print("Metadata only. Signatures, shard proofs, private timers and progress beyond the cutoff are unverified.")
    return int(failures != 0)


if __name__ == "__main__":
    sys.exit(main())
