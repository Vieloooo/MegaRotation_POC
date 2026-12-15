#!/usr/bin/env python3
"""Reproduce and audit the fixed OK-1 campaign with Python's standard library.

  python3 poc/kudzu_variant/evaluate.py list
  python3 poc/kudzu_variant/evaluate.py run
  python3 poc/kudzu_variant/evaluate.py check
  python3 poc/kudzu_variant/evaluate.py run --long
  python3 poc/kudzu_variant/evaluate.py check --long
  python3 poc/kudzu_variant/evaluate.py run --case 'paced-r2-*-4096-w4' \
      --output /tmp/ok1-repeat --against poc/kudzu_variant/results

Use a fresh output directory for each run. Check reads only the archive. Against
also checks every selected raw result against a previously checked campaign.
Times are virtual. Latencies use observed pairs and nearest-rank quantiles.
Observer 0 is the leader. Observer 1 is remote in R2 and local in R1. All
means the last active observer, excluding trailing silent replicas. A burst
counts consecutive indices covered at the same timestamp. A gap is between
adjacent indices. Span is the time between first and last observed coverage.
"""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import csv
import fcntl
from fnmatch import fnmatchcase
import gzip
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BINARY = ROOT / ".build/simplex_variant/target/release/kudzu-variant"
LOCK = Path("/tmp/megaroation-poc-heavy.lock")
RAW = "records.jsonl.gz"
SUMMARY = "summary.csv"
N = 15
EVENTS = ("pc", "ac", "ready", "complete", "fast", "slow", "tc", "cover")


def cases():
    defaults = dict(seed=42, blocks=16, mbps=1000, pace_us=10000, grid_us=10000,
                    exec_us=250, timeout_us=3000000, silent=0, withhold=0)
    for suite in ("paced", "saturated"):
        settings = defaults if suite == "paced" else dict(defaults, pace_us=0, grid_us=1000, exec_us=0)
        for topology in ("r1", "r2"):
            for mode in ("full", "coded"):
                for size in (4096, 131072):
                    for w in ((1, 2, 4) if suite == "paced" else (4,)):
                        yield f"{suite}-{topology}-{mode}-{size}-w{w}", dict(
                            settings, topology=topology, mode=mode, bytes=size, window=w)
    edge = dict(defaults, topology="r2", mode="full", bytes=4096, window=4)
    for silent in (1, 2):
        yield f"silent{silent}-r2-full-4096-w4", dict(edge, silent=silent)
    yield "withhold2-r2-coded-4096-w4", dict(
        edge, mode="coded", blocks=6, withhold=2, timeout_us=200000)
    for mode in ("full", "coded"):
        yield f"long-r2-{mode}-4096-w4", dict(edge, mode=mode, blocks=500)


PLAN = dict(cases())


def require(test, message):
    if not test:
        raise ValueError(message)


def encode(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":"), allow_nan=False)


def selected(patterns, long=False):
    group = [k for k in PLAN if k.startswith("long-") == long]
    for pattern in patterns:
        require(any(fnmatchcase(k, pattern) for k in group), f"no case matches {pattern}")
    return [k for k in group if not patterns or any(fnmatchcase(k, p) for p in patterns)]


def first(*times):
    return min((v for v in times if v is not None), default=None)


def validate(config, result):
    """Check trace semantics using only observations and the planned input."""
    require(encode(result["config"]) == encode(config), "unexpected engine config")
    require(type(result["finished"]) is bool, "invalid termination flag")
    for k in ("elapsed_ns", "observed_until_ns", "wire_bytes", "leader_bytes", "control_bytes"):
        require(type(result[k]) is int and result[k] >= 0, f"invalid {k}")
    require(max(result["leader_bytes"], result["control_bytes"]) <= result["wire_bytes"],
            "byte components exceed total traffic")
    live = N - config["silent"]
    rows = result["rows"]
    require(isinstance(rows, list) and len(rows) == config["blocks"], "wrong trace length")
    cutoff = result["observed_until_ns"]
    require(cutoff == ((len(rows) - 1) * config["pace_us"] + config["timeout_us"]) * 1000 + 5_000_000_000,
            "wrong observation cutoff")
    window = config["window"]
    previous = 0
    for i, row in enumerate(rows, 1):
        require(type(row["index"]) is int and row["index"] == i, "out-of-order index")
        issue = row["issue"]
        release = (i - 1) * config["pace_us"] * 1000
        if issue is not None:
            require(type(issue) is int and release <= issue < release + config["timeout_us"] * 1000,
                    f"{i} invalid issue")
            require(previous is not None and issue >= previous, f"{i} issue order/execution")
            # Earlier admission checks already enforced all older ancestors.
            if i > window:
                at = rows[i - window - 1]["complete"][0]
                require(at is not None and at <= issue, f"{i} exceeded issue window")
        previous = None if issue is None else issue + max(config["exec_us"], config["pace_us"]) * 1000
        for field in EVENTS:
            obs = row[field]
            require(isinstance(obs, list) and len(obs) == N, f"{i} invalid {field} array")
            for node, t in enumerate(obs):
                if t is None:
                    continue
                lower = release + config["timeout_us"] * 1000 if field == "tc" else issue
                require(node < live and type(t) is int and lower is not None and lower <= t < cutoff,
                        f"{i}/{node} invalid {field} timestamp")
        decision = any(t is not None for k in ("fast", "slow") for t in row[k])
        require(not decision or all(t is None for t in row["tc"]), f"{i} direct decision and TC")
        if live < 14:
            require(all(t is None for t in row["fast"]), f"{i} fast decision with <14 senders")

    resolution, termination = [], []
    for node in range(live):
        cover = None
        for row in reversed(rows):
            i = row["index"]
            ready, complete, fast, slow, tc = (row[k][node] for k in ("ready", "complete", "fast", "slow", "tc"))
            if ready is not None:
                for key in ("pc", "ac"):
                    t = row[key][node]
                    require(t is not None and t <= ready, f"{i}/{node} ready before {key}")
                if i > 1:
                    parent = rows[i - 2]["ready"][node]
                    require(parent is not None and parent <= ready, f"{i}/{node} skipped ancestor")
            if complete is not None:
                require(ready is not None and ready <= complete, f"{i}/{node} unready Complete")
            direct = first(fast, slow)
            if direct is not None:
                require(complete is not None and complete <= direct, f"{i}/{node} incomplete decision")
            cover = first(cover, direct)
            require(row["cover"][node] == cover, f"{i}/{node} inconsistent indirect coverage")
            resolution.append(first(complete, tc))
            termination.append(first(direct, tc))
    require(result["resolved_ns"] == (None if None in resolution else max(resolution)),
            "resolved_ns disagrees with Complete and TC times")
    require(result["finished"] == (None not in termination), "finished disagrees with direct decisions and TCs")
    require(result["elapsed_ns"] == (cutoff if None in termination else max(termination)),
            "elapsed_ns disagrees with direct decisions and TCs")


def check_outcomes(config, result):
    """Scenario expectations are separate from general event-order checks."""
    require(result["finished"], "unresolved campaign fixture")
    for row in result["rows"]:
        i = row["index"]
        blocked = config["withhold"] and i >= config["withhold"]
        if blocked:
            require(all(t is None for t in row["cover"] + row["ready"]), f"{i} crossed missing AC")
            if i == config["withhold"]:
                require(row["issue"] is not None and row["pc"][0] is not None
                        and all(t is None for t in row["ac"]), "missing withholding witness")
        else:
            require(all(t is None for t in row["tc"]), f"{i} unexpected timeout")
    if config["silent"] == 1:
        require(any(r["fast"][0] is not None for r in result["rows"]), "14-voter fast path unseen")


def durations(stats, key, values):
    samples = sorted(t for t in values if t is not None)
    count = len(samples)
    stats[key + "_n"] = count
    if samples:
        require(samples[0] >= 0, f"negative duration for {key}")
    stats[key + "_mean_ms"] = sum(samples) / count / 1e6 if count else None
    for rank in (50, 95, 100):
        label = "max" if rank == 100 else f"p{rank}"
        stats[f"{key}_{label}_ms"] = samples[(count * rank + 99) // 100 - 1] / 1e6 if count else None


def delta(start, end):
    return None if start is None or end is None else end - start


def gaps(values):
    return [delta(a, b) for a, b in zip(values, values[1:])]


def summarize(name, result):
    config = PLAN[name]
    validate(config, result)
    rows = result["rows"]
    live = N - config["silent"]
    release = [j * config["pace_us"] * 1000 for j in range(len(rows))]
    issue = [r["issue"] for r in rows]
    stats = dict(case=name, suite=name.split("-")[0], **config)
    for key in ("finished", "elapsed_ns", "resolved_ns", "observed_until_ns",
                "wire_bytes", "leader_bytes", "control_bytes"):
        stats[key] = result[key]
    stats["issued"] = sum(t is not None for t in issue)
    stats["skipped"] = len(rows) - stats["issued"]
    for key in ("wire_bytes", "leader_bytes", "control_bytes"):
        stats[key + "_per_issue"] = result[key] / stats["issued"] if stats["issued"] else None
    times = {key: [r[key][0] for r in rows] for key in EVENTS}
    times["direct"] = [first(a, b) for a, b in zip(times["fast"], times["slow"])]
    times["cover_remote"] = [r["cover"][1] for r in rows]
    times["cover_all"] = [max(r["cover"][:live]) if None not in r["cover"][:live] else None for r in rows]
    for key in ("fast", "slow"):
        # Compare direct paths only. Report equal timestamps separately.
        stats[key + "_first"] = sum(t is not None and t == d for t, d in zip(times[key], times["direct"]))
    stats["direct_ties"] = sum(a == b and a is not None for a, b in zip(times["fast"], times["slow"]))
    stats["indirect_first"] = sum(c is not None and c != d for c, d in zip(times["cover"], times["direct"]))
    stats["missing"] = times["cover"].count(None)
    stats["missing_all"] = times["cover_all"].count(None)
    stats["tc_count"] = len(rows) - times["tc"].count(None)
    durations(stats, "gap", gaps(issue))
    durations(stats, "release_issue", map(delta, release, issue))
    durations(stats, "release_tc", map(delta, release, times["tc"]))
    for key, values in times.items():
        if key != "tc":
            durations(stats, "issue_" + key, map(delta, issue, values))
        if key.startswith("cover"):
            durations(stats, "release_" + key, map(delta, release, values))
            durations(stats, key + "_gap", gaps(values))
            bursts = Counter(t for t in values if t is not None)
            stats[key + "_burst_max"] = max(bursts.values(), default=0)
            stats[key + "_gap_zero"] = sum(n - 1 for n in bursts.values())
            stats[key + "_span_ms"] = (max(bursts) - min(bursts)) / 1e6 if bursts else None
            stats[key + "_last_ms"] = max(bursts) / 1e6 if bursts else None
    check_outcomes(config, result)
    return stats


def summary_bytes(records):
    out = io.StringIO()
    writer = None
    for name, result in records.items():
        try:
            stats = summarize(name, result)
        except (ValueError, TypeError, KeyError) as exc:
            raise ValueError(f"{name} {exc}") from exc
        if writer is None:
            writer = csv.DictWriter(out, fieldnames=list(stats), lineterminator="\n")
            writer.writeheader()
        writer.writerow(stats)
    return out.getvalue().encode()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inputs():
    files = [Path(__file__).resolve()]
    for crate in (HERE, HERE.parent / "simplex_variant"):
        files.extend(crate / k for k in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml"))
        files.extend(sorted((crate / "src").rglob("*.rs")))
    return {str(p.relative_to(ROOT)): digest(p) for p in files}


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def run(args):
    names = selected(args.case, args.long)
    out = args.output
    binary = args.binary.resolve()
    with LOCK.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        manifest = dict(cases=names, patterns=args.case, long=args.long,
                        binary=str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT)
                        else str(binary), binary_sha256=digest(binary), inputs=inputs(),
                        revision=git("rev-parse", "HEAD"),
                        regional_revision=git("-C", "regional_BFT_sim", "rev-parse", "HEAD"),
                        status=git("status", "--short", "--", "poc/kudzu_variant", "poc/simplex_variant",
                                   "regional_BFT_sim"), jobs=args.jobs, python=sys.version,
                        argv=[sys.executable, *sys.argv])
        out.mkdir(parents=True, exist_ok=True)
        require(not any(out.iterdir()), f"choose a fresh output directory, found contents in {out}")

        def execute(name):
            proc = subprocess.run([binary, encode(PLAN[name])], cwd=ROOT, capture_output=True, timeout=600)
            require(proc.returncode == 0, f"{name} exit {proc.returncode} {proc.stderr.decode(errors='replace')}")
            return json.loads(proc.stdout)

        records = {}
        with ThreadPoolExecutor(max_workers=args.jobs) as pool, (out / RAW).open("xb") as raw, \
                gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as trace:
            for pos in range(0, len(names), args.jobs):
                batch = names[pos:pos + args.jobs]
                for name, result in zip(batch, pool.map(execute, batch)):
                    records[name] = result
                    trace.write((encode(dict(case=name, result=result)) + "\n").encode())
                    print(f"[{len(records)}/{len(names)}] {name} finished={result['finished']}", flush=True)
        require(manifest["binary_sha256"] == digest(binary) and manifest["inputs"] == inputs(),
                "binary or source changed during campaign")
    (out / SUMMARY).write_bytes(summary_bytes(records))
    manifest["sha256"] = {k: digest(out / k) for k in (RAW, SUMMARY)}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n")


def check(folder):
    manifest = json.loads((folder / "manifest.json").read_bytes())
    names = manifest["cases"]
    require(names and names == selected(manifest["patterns"], manifest["long"]), "invalid case selection")
    for path in (RAW, SUMMARY):
        require(digest(folder / path) == manifest["sha256"][path], f"hash mismatch for {path}")
    records = {}
    with gzip.open(folder / RAW, "rb") as stream:
        for name, line in zip(names, stream, strict=True):
            record = json.loads(line)
            require(record["case"] == name, f"expected {name} in raw trace")
            records[name] = record["result"]
    require(summary_bytes(records) == (folder / SUMMARY).read_bytes(), "summary differs from raw trace")
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("action", choices=("list", "run", "check"))
    parser.add_argument("--case", action="append", default=[], help="repeatable case name or glob")
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--long", action="store_true", help="only two 500-block runs, default output results/long")
    parser.add_argument("--against", type=Path, help="require identical raw results for matching cases")
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=4)
    args = parser.parse_args()
    if args.output is None:
        args.output = HERE / "results" / ("long" if args.long else "")
    if args.action == "list":
        for name in selected(args.case, args.long):
            print(name, encode(PLAN[name]))
        return
    if args.action == "run":
        run(args)
    records = check(args.output)
    if args.case:
        require(list(records) == selected(args.case, args.long), "archive does not match requested case selection")
    if args.against:
        reference = check(args.against)
        for name, record in records.items():
            require(name in reference and encode(reference[name]) == encode(record), f"replay differs for {name}")
    print(f"Checked {len(records)} cases in {args.output}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, TypeError, KeyError, OSError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
