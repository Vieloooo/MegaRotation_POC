"""Run the frozen K=1/K=2 matrix serially or verify the portable records."""
import argparse
import csv
import fcntl
import gzip
import json
import statistics
from math import ceil
from pathlib import Path

import check_results
import evaluate
from report import archive


def cases():
    r2 = dict(evaluate.DEFAULT, topology="r2", mode="os-coded",
              blocks=16, bytes=131072, lookahead=2)
    for topology in ("r1", "r2"):
        for mode in ("os-full", "os-coded"):
            for k in (1, 2):
                yield dict(r2, topology=topology, mode=mode, lookahead=k)
    for mode in ("os-full", "os-coded"):
        for w in (1, 3):
            yield dict(r2, mode=mode, window=w)
        for extra in (dict(silent=4), dict(withhold_view=1, timeout_us=60000),
                      dict(window=0), dict(lease=6, tail=1)):
            yield dict(r2, blocks=6, mode=mode, bytes=4096, **extra)
    for w in (2, 3):
        yield dict(r2, window=w, ac_delay_us=8000)
    for k in (1, 2):
        yield dict(r2, leader=1, seed=73, lookahead=k)
    yield dict(r2, byte_limit=131072)
    yield dict(r2, exec_us=12000, window=3)
    yield dict(r2, blocks=500)


def summary(record):
    status, _ = check_results.inspect(record, True)
    c, rows = record["config"], record["result"]["rows"]
    info = dict(case=evaluate.case_id(c), status=status, **c)
    info["displaced"] = len(record["result"]["displaced"])
    if status != "PASS":
        return info
    leader = c["leader"]
    lookup = {r["view"]: r for r in rows + record["result"]["displaced"]}
    for name, attempts in (("selected", rows), ("displaced", record["result"]["displaced"])):
        info[f"{name}_early_headers"] = sum(
            r["parent_view"] != 0 and r["proposal_ns"] is not None and not check_results.by(
                r["proposal_ns"], lookup[r["parent_view"]]["nc_by_node_ns"][leader])
            for r in attempts)
    gaps = [b["proposal_ns"] - a["proposal_ns"] for a, b in zip(rows, rows[1:])
            if b["parent_view"] == a["view"]]
    info["gap_ms"] = statistics.mean(gaps) / 1e6 if gaps else None
    info["last_lag_ms"] = (rows[-1]["proposal_ns"] - rows[-1]["release_ns"]) / 1e6
    for kind in ("nc", "decision"):
        for name, i in (("leader", leader), ("peer", 1 - leader)):
            values = [r[kind + "_by_node_ns"][i] - r["proposal_ns"] for r in rows]
            info[f"{name}_{kind}_ms"] = statistics.mean(values) / 1e6
            latencies = [r[kind + "_by_node_ns"][i] - r["release_ns"] for r in rows]
            info[f"{name}_input_to_{kind}_ms"] = statistics.mean(latencies) / 1e6
            info[f"{name}_last_input_to_{kind}_ms"] = latencies[-1] / 1e6
            info[f"{name}_p95_input_to_{kind}_ms"] = sorted(latencies)[ceil(len(rows)*0.95)-1] / 1e6
    return {key: round(value, 6) if isinstance(value, float) else value
            for key, value in info.items()}


def run(out):
    out.mkdir(parents=True, exist_ok=False)
    binary = evaluate.BINARY
    meta = evaluate.provenance(binary)
    for name in ("LOOKAHEAD.md", "lookahead.py", "check_results.py", "test_lookahead.py",
                 "report.py", "../../formalization_v11/confirmation/07_rtt_en.md"):
        p = (evaluate.HERE / name).resolve()
        meta["sources"][str(p.relative_to(evaluate.ROOT))] = evaluate.sha256(p)
    evaluate.write_json(out / "manifest.json", meta)
    lock = Path("/tmp/megaroation-poc-heavy.lock")
    with lock.open("a") as handle, (out / "records.jsonl.gz").open("xb") as raw:
        fcntl.flock(handle, fcntl.LOCK_EX)
        for cfg in cases():
            if evaluate.sha256(binary) != meta["binary_sha256"]:
                raise RuntimeError("binary changed during matrix")
            record = evaluate.execute(binary, meta["binary_sha256"], cfg, 1200)
            # A gzip member per case keeps completed cases readable on interruption.
            raw.write(gzip.compress(json.dumps(record, sort_keys=True).encode() + b"\n", mtime=0))
            raw.flush()
            info = summary(record)
            print(info["case"], info["status"], cfg["mode"], cfg["blocks"],
                  "K", cfg["lookahead"], "W", cfg["window"], info.get("gap_ms"), flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("output", type=Path)
    p.add_argument("--run", action="store_true", help="create a new result directory")
    args = p.parse_args()
    out = args.output
    if args.run:
        run(out)
    meta = json.loads((out / "manifest.json").read_text())
    records = list(archive(out))
    if [r["config"] for r in records] != list(cases()):
        raise ValueError("missing, reordered or unexpected cases")
    if any(r["binary_sha256"] != meta["binary_sha256"] for r in records):
        raise ValueError("multiple binaries")
    rows = [summary(r) for r in records]
    table = out / "summary.csv"
    if args.run:
        evaluate.write_csv(table, rows, ["case", "status"])
    with table.open() as f:
        data = list(csv.DictReader(f))
    if len(data) != len(rows) or any(
            {k: str(v) for k, v in row.items() if v is not None} !=
            {k: v for k, v in line.items() if v} for row, line in zip(rows, data)):
        raise ValueError("summary differs from records")
    completed = sum(r["status"] == "PASS" for r in rows)
    print(f"{completed}/{len(rows)} complete, including {sum(r['blocks'] for r in rows if r['status'] == 'PASS')} inputs")
    return int(completed != len(rows))


if __name__ == "__main__":
    raise SystemExit(main())
