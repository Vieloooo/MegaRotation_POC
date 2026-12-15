"""Extract the fixed native controls from complete, freshly checked traces."""
from collections import defaultdict
import csv
import hashlib
import json
from pathlib import Path
import statistics
import sys

from run import CASES, HEIGHTS, commands, sha, validate_build, validate_case


def read(path):
    return json.loads(path.read_bytes())


def require(ok, message):
    if not ok:
        raise ValueError(message)


def completion_records(evidence):
    """Map the pinned native complete-tree witness record to its application block."""
    records = {}
    with (evidence / "objects.bin").open("rb") as pack, (evidence / "records.ndjson").open("rb") as src:
        for line in src:
            record = json.loads(line)
            if record["kind"] not in (6, 0x206):
                continue
            obj = record["object"]
            pack.seek(obj["offset"])
            raw = pack.read(obj["length"])
            require(hashlib.sha256(raw).digest() == bytes(obj["sha256"]), "damaged witness")
            if record["kind"] == 6:
                require(len(raw) == 32 * (2 + 6), "wrong coded witness")
                body = raw[:32]
            else:
                require(raw[:4] == b"KF\x02\x06", "wrong full witness")
                body = bytes(json.loads(raw[4:])["body"])
            records[bytes(record["id"])] = body
    return records


def observations(evidence, check):
    """Keep the checker timestamps, including proofs that preceded local binding."""
    proofs, complete = {}, {}
    records = completion_records(evidence)
    by_sequence = {o["sequence"]: o for o in check["verified_observations"]}
    submitted = leader = transport = 0
    with (evidence / "events.ndjson").open("rb") as events:
        for line in events:
            event = json.loads(line)
            kind = event["kind"]
            if kind["event"] == "transport" and kind["stage"] == "Submitted":
                submitted += kind["payload_bytes"]
                transport += kind["transport_bytes"]
                if kind["sender"] == 0:
                    leader += kind["payload_bytes"]
            if kind["event"] == "proof_observed":
                proof = by_sequence.pop(event["sequence"])
                require((event["observer"], event["virtual_ns"]) ==
                        (proof["observer"], proof["virtual_ns"]), "wrong observation")
                proofs[event["observer"], bytes(kind["proof_record"])] = proof
            if kind["event"] == "native_record_created":
                block = records.get(bytes(kind["record_id"]))
                if block is not None:
                    key = (event["observer"], block)
                    require(key not in complete, "duplicate complete-tree transition")
                    complete[key] = event["virtual_ns"]
    require(not by_sequence, "unmatched checked proof")
    return proofs, complete, dict(submitted_bytes=submitted, leader_bytes=leader, transport_bytes=transport)


def extract(folder, layout, size, mode):
    run, check = validate_case(folder, layout, size, mode)
    evidence = folder / "evidence"
    submissions = read(evidence / "submissions.json")
    require(len(submissions) == HEIGHTS and all(s["replica"] == 0 for s in submissions),
            "expected one leader-0 submission per height")
    proofs, complete, traffic = observations(evidence, check)
    decisions = defaultdict(list)
    native = {}
    for d in check["completed_decisions"]:
        b = d["binding"]
        proof = proofs[d["observer"], bytes(d["proof_record"])]
        require(proof["kind"] in ("kudzu_first", "kudzu_final")
                and b["native_id"] == proof["native_id"] and b["view"] == proof["view"]
                and proof["sequence"] < d["sequence"], "wrong finality proof")
        block = bytes(b["block_id"])
        require(native.setdefault(block, b["native_id"]) == b["native_id"], "ambiguous binding")
        decisions[d["observer"], block].append((d["sequence"], d["virtual_ns"], proof["kind"]))
    rows = []
    for h, submission in enumerate(submissions, 1):
        release = submission["virtual_ns"]
        block = bytes(submission["block_id"])
        require(submission["view"] == h, "unexpected slot skip")
        # This bounded healthy matrix requires direct completion on every block.
        # A different workload could instead need a checked descendant witness.
        finals, deliveries, basis = [], [], []
        for obs in range(15):
            eligible = check["eligible_prefixes"][obs][h - 1]
            delivered = check["delivered_prefixes"][obs][h - 1]
            require(all(bytes(r["block_id"]) == block and r["height"] == h
                        for r in (eligible, delivered)), "inconsistent checked chain")
            seq, when, kind = min(decisions[obs, block])
            require(eligible["sequence"] <= seq <= delivered["sequence"] and
                    release <= complete[obs, block] <= eligible["virtual_ns"] <= when <= delivered["virtual_ns"],
                    "inconsistent local completion")
            finals.append(when)
            deliveries.append(delivered["virtual_ns"])
            basis.append(kind)
        local = [p for (observer, _), p in proofs.items()
                 if observer == 0 and p["native_id"] == native[block] and p["view"] == h]
        notar = min(p["virtual_ns"] for p in local if p["kind"] == "kudzu_notar")
        require(release <= notar <= complete[0, block], "inconsistent local notarization")
        rows.append(dict(topology=layout, bytes=size, mode=mode, height=h, block_id=block.hex(),
                         proposal_ns=release, notar_ns=notar, final_ns=finals[0],
                         complete_ns=complete[0, block],
                         eligible_ns=check["eligible_prefixes"][0][h - 1]["virtual_ns"],
                         remote_ns=finals[1], first_ns=min(finals), all_ns=max(finals),
                         delivered0_ns=deliveries[0], delivered_ns=max(deliveries),
                         leader_basis=basis[0], first_decisions=basis.count("kudzu_first")))
    require(all(a["proposal_ns"] < b["proposal_ns"] for a, b in zip(rows, rows[1:])),
            "out-of-order releases")
    gap = (rows[-1]["proposal_ns"] - rows[0]["proposal_ns"]) / (HEIGHTS - 1)
    summary = dict(topology=layout, bytes=size, mode=mode, samples=HEIGHTS, gap_ms=round(gap/1e6, 6))
    for label in ("notar", "complete", "final", "remote", "first", "all", "delivered"):
        values = [r[label + "_ns"] - r["proposal_ns"] for r in rows]
        summary[label + "_ms"] = round(statistics.mean(values) / 1e6, 6)
        summary[label + "_p95_ms"] = round(max(values) / 1e6, 6)  # nearest rank for n=16
    transport = check["transport"]
    summary.update(first_decisions=sum(r["first_decisions"] for r in rows),
                   **traffic, pending_frames=transport["pending_frames"],
                   overdue_frames=transport["overdue_frames"], bound_status=transport["bound_status"],
                   trace_digest=run["trace_digest"])
    return rows, summary


def main(root, output):
    manifest = dict(build=validate_build(root), cases={})
    summary, heights = [], []
    for layout, size, mode in CASES:
        folder = root / f"{layout}-{size}-{mode}"
        logs = {}
        for stage, command in commands(layout, size, mode).items():
            log = read(folder / f"{stage}-log.json")
            require(log["argv"] == command and log["exit_code"] == 0, f"failed {stage}")
            logs[stage] = log
        rows, report = extract(folder, layout, size, mode)
        heights.extend(rows)
        summary.append(report)
        check = read(folder / "check.json")
        manifest["cases"][folder.name] = dict(
            commands=logs, run=read(folder / "run.json"),
            checked={k: check[k] for k in ("complete", "common_delivered", "context", "coding",
                                          "profile", "target_met", "trace_digest", "transport")},
            hashes={f: sha(folder / f) for f in ("check.json", "evidence/seal.json",
                                                 "evidence/objects.bin")})
        print(folder.name, report["gap_ms"], report["final_ms"], report["all_ms"], flush=True)
    output.mkdir(parents=True)
    for name, rows in (("summary", summary), ("heights", heights)):
        with (output / f"{name}.csv").open("x", newline="") as out:
            writer = csv.DictWriter(out, fieldnames=rows[0], lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
    manifest["hashes"] = {f: sha(output / f) for f in ("summary.csv", "heights.csv")}
    manifest["scripts"] = {f: sha(Path(__file__).with_name(f)) for f in ("run.py", "export.py")}
    (output / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main(*(Path(p).resolve() for p in sys.argv[1:]))
