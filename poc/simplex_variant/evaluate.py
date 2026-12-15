#!/usr/bin/env python3
"""Run matched OS-1 cases. One process per case, serial by default. Reuse --output to append suites or resume.

Example after a release build:
  python3 poc/simplex_variant/evaluate.py --suite quick --output /tmp/os1
  python3 poc/simplex_variant/evaluate.py --suite core window --output /tmp/os1
  python3 poc/simplex_variant/evaluate.py --summarize-only --output /tmp/os1

runs/*.json contain the command, raw engine result, stderr and host diagnostics.
An existing record, even a failed one, is retained. Retry in a fresh directory.
Quantiles use nearest rank over observed samples. Paired deltas are differences
of run statistics (candidate minus reference), only for two completed runs.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
import fcntl
import hashlib
import json
import math
from pathlib import Path
import statistics
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BINARY = ROOT / ".build/simplex_variant/target/release/simplex-variant"
SUITES = ("tune","quick", "core", "window", "sensitivity", "saturated", "long")
MODES = ("full", "coded", "os-full", "os-coded", "auto")
DEFAULT = dict(seed=42, pace_us=10000, exec_us=250, mbps=1000, window=2,
               lease=500, leader=0, grid_us=10000, tail=0, adaptive=False, ac_delay_us=0)


def cases(args):
    for suite in args.suite:
        blocks = args.blocks or {"quick": 8, "long": 500}.get(suite, 16)
        for topology in ("r1", "r2"):
            sizes = {
                "tune": [32768, 131072, 1000000], "quick": [4096], "core": [4096, 131072, 1000000],
                "window": [4096] if topology == "r1" else [4096, 131072],
                "sensitivity": [131072], "saturated": [4096, 131072],
                "long": [4096] if topology == "r1" else [131072],
            }
            for size in args.sizes or sizes[suite]:
                base = dict(DEFAULT, topology=topology, bytes=size, blocks=blocks, seed=args.seed)
                if suite == "tune":
                    for mode in ("os-full","os-coded","auto"):
                        for width in (1,2,4):
                            yield dict(base, mode=mode, window=width, adaptive=mode=="auto")
                    continue
                if suite == "window":
                    for delay in (0, 18000):
                        for mode in ("os-full", "os-coded"):
                            for window in (1, 2, 4):
                                yield dict(base, mode=mode, window=window, ac_delay_us=delay)
                        yield dict(base, mode="auto", adaptive=True, ac_delay_us=delay)
                    continue
                variants = {
                    "sensitivity": [{}, dict(exec_us=4000), dict(mbps=10000)],
                    "saturated": [dict(pace_us=0, grid_us=1000)],
                }
                for variant in variants.get(suite, [{}]):
                    for mode in (("full", "auto") if suite == "long" else MODES):
                        yield dict(base, **variant, mode=mode, adaptive=mode == "auto")


def case_id(config):
    return hashlib.sha256(json.dumps(config, sort_keys=True).encode()).hexdigest()[:16]


def command(binary, config):
    argv = [str(binary)]
    for key, value in config.items():
        flag = "--" + key.replace("_", "-")
        if key == "adaptive":
            if value:
                argv.append(flag)
        else:
            argv.extend([flag, str(value)])
    return argv


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, obj):
    temp = path.with_suffix(".tmp")
    temp.write_text(json.dumps(obj, indent=2, allow_nan=False) + "\n")
    temp.replace(path)


def provenance(binary):
    def git(directory, *args):
        return subprocess.check_output(["git", *args], cwd=directory, text=True).strip()

    sources = [HERE / f for f in ("Cargo.toml", "Cargo.lock", "CONTRACT.md", "evaluate.py")]
    sources += sorted((HERE / "src").rglob("*.rs"))
    sources.append(ROOT / "formalization_v11/confirmation/06_optimized_simplex_en.md")
    return dict(binary=str(binary), binary_sha256=sha256(binary),
                revision=git(ROOT, "rev-parse", "HEAD"),
                status=git(ROOT, "status", "--short", "--", "poc/simplex_variant", "regional_BFT_sim"),
                regional_revision=git(ROOT / "regional_BFT_sim", "rev-parse", "HEAD"),
                sources={str(p.relative_to(ROOT)): sha256(p) for p in sources})


# Every time here is virtual. The optional remote observer is separate from obs0.
METRICS = {
    "gap": ("proposal", "next"), "lag": ("release", "proposal"),
    "proposal_ac": ("proposal", "ac"), "proposal_first": ("proposal", "first"),
    "proposal_all": ("proposal", "all"),
    **{f"{start}_{end}": (start, end) for start in ("proposal", "release")
       for end in ("nc", "final", "nc_remote", "final_remote")},
}


def measure(config, data):
    rows = data["rows"]
    if not isinstance(rows, list) or not isinstance(data["complete"], bool):
        raise ValueError("invalid rows or completion flag")
    for key, value in config.items():
        if data["config"][key] != value:
            raise ValueError(f"config mismatch for {key}")
    indexes = [r["index"] for r in rows]
    if len(set(indexes)) != len(rows) or any(not 1 <= i <= config["blocks"] for i in indexes):
        raise ValueError("duplicate or out-of-range input index")
    stats = dict(rows=len(rows), elapsed_ns=data["elapsed_ns"], wire_bytes=data["wire_bytes"])
    for name, (start, end) in METRICS.items():
        durations = []
        for row in rows:
            a, b = row[start + "_ns"], row[end + "_ns"]
            if a is not None and b is not None:
                if end == "ac" and row.get("prestore_ns") is not None:
                    b = max(a, b)  # residual wait after proposal
                if not 0 <= a <= b:
                    raise ValueError(f"invalid {name} times for input {row['index']}")
                durations.append((b - a) / 1e6)
        durations.sort()
        n = stats[name + "_n"] = len(durations)
        for p in (50, 95):
            stats[f"{name}_p{p}_ms"] = durations[math.ceil(p * n / 100) - 1] if n else None
        stats[name + "_mean_ms"] = statistics.fmean(durations) if n else None
    if data["complete"]:
        if stats["release_final_n"] != config["blocks"]:
            raise ValueError("complete run lacks a final observation for every input")
        stats["wire_bytes_per_block"] = data["wire_bytes"] / len(rows)
        if not config["pace_us"]:
            span = max(r["final_ns"] for r in rows) - min(r["release_ns"] for r in rows)
            if span:
                stats["unpaced_final_per_s"] = len(rows) * 1e9 / span
            if stats["gap_mean_ms"]:
                stats["unpaced_proposal_per_s"] = 1000 / stats["gap_mean_ms"]
    return stats


def execute(binary, digest, config, timeout):
    argv = command(binary, config)
    record = dict(binary_sha256=digest, config=config, argv=argv, timeout_s=timeout)
    start = time.monotonic()
    try:
        process = subprocess.run(argv, capture_output=True, timeout=timeout)
        record.update(exit_code=process.returncode, stderr=process.stderr.decode(errors="replace"))
        try:
            record["result"] = json.loads(process.stdout)
            measure(config, record["result"])
            record["status"] = "complete" if record["result"]["complete"] else "incomplete"
        except (ValueError, KeyError, TypeError) as exc:
            record.pop("result", None)
            record.update(status="invalid", error=str(exc), stdout=process.stdout.decode(errors="replace"))
        if process.returncode:
            record["status"] = "failed"
    except subprocess.TimeoutExpired as exc:
        record.update(status="timeout", stdout=(exc.stdout or b"").decode(errors="replace"),
                      stderr=(exc.stderr or b"").decode(errors="replace"))
    record["wall_s"] = time.monotonic() - start
    if sha256(binary) != digest:
        raise ValueError("binary changed during the run")
    return record


def comparisons(rows):
    # Match every workload parameter including the seed. Vary one setting
    # or compare against the corresponding full/coded and W1 controls.
    for ident, row in rows.items():
        config = row["config"]
        mode = config["mode"]
        references = []
        if mode == "coded":
            references.append(dict(mode="full"))
        for profile in ("full", "coded"):
            if mode in ("os-" + profile, "auto"):
                references.append(dict(mode=profile, adaptive=False, window=2))
                references.append(dict(mode="os-" + profile, adaptive=False, window=1))
        for key in ("exec_us", "mbps", "ac_delay_us"):
            if config[key] != DEFAULT[key]:
                references.append({key: DEFAULT[key]})
        for change in references:
            ref = case_id(dict(config, **change))
            if ref == ident or ref not in rows:
                continue
            other = rows[ref]
            pair = dict(candidate=ident, reference=ref, mode=mode, ref_mode=other["config"]["mode"],
                        status=row["status"], ref_status=other["status"], **{
                            k: v for k, v in config.items() if k != "mode"})
            for key in change:
                if key != "mode":
                    pair["ref_" + key] = other["config"][key]
            if row["status"] == other["status"] == "complete":
                for key, val in row["stats"].items():
                    if key.endswith(("_ms", "_per_s", "_per_block")) and val is not None:
                        base = other["stats"].get(key)
                        if base is not None:
                            pair["delta_" + key] = val - base
            yield pair


def write_csv(path, rows, columns):
    rows = list(rows)
    fields = dict.fromkeys(columns)
    for row in rows:
        fields.update(row)
    temp = path.with_suffix(".tmp")
    with temp.open("w", newline="") as stream:
        writer = csv.DictWriter(stream, fields, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    temp.replace(path)


def run(args):
    out = args.output
    runs = out / "runs"
    manifest = out / "manifest.json"
    if not manifest.exists():
        if args.summarize_only or any(out.iterdir()):
            raise ValueError("expected manifest.json in existing output directory")
        write_json(manifest, provenance(args.binary))
    digest = json.loads(manifest.read_text())["binary_sha256"]
    if not args.summarize_only and sha256(args.binary) != digest:
        raise ValueError("binary SHA-256 differs from manifest, use a fresh output directory")
    runs.mkdir(exist_ok=True)
    if not args.summarize_only:
        plan = {case_id(c): c for c in cases(args)}
        def run_one(item):
            i, (ident, config) = item
            path = runs / (ident + ".json")
            if not path.exists():
                record = execute(args.binary, digest, config, args.timeout)
                write_json(path, record)
                print(f"[{i}/{len(plan)}] {ident} {config['topology']} {config['mode']} "
                      f"{config['bytes']} B {record['status']} ({record['wall_s']:.2f} s)", flush=True)
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            list(pool.map(run_one,enumerate(plan.items(),1)))
    rows = {}
    for path in sorted(runs.glob("*.json")):
        record = json.loads(path.read_text())
        config = record["config"]
        if record["binary_sha256"] != digest or case_id(config) != path.stem:
            raise ValueError(f"unexpected binary or case in {path}")
        stats = measure(config, record["result"]) if "result" in record else {}
        rows[path.stem] = dict(config=config, stats=stats, status=record["status"], wall_s=record["wall_s"])
    summary = (dict(case=ident, status=r["status"], wall_s=r["wall_s"], **r["config"], **r["stats"])
               for ident, r in rows.items())
    write_csv(out / "summary.csv", summary, ["case", "status"])
    write_csv(out / "pairs.csv", comparisons(rows), ["candidate", "reference"])
    complete = sum(r["status"] == "complete" for r in rows.values())
    print(f"{complete}/{len(rows)} complete in {out}")
    return int(not rows or complete != len(rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--suite", choices=SUITES, nargs="+", default=["quick"])
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sizes", type=int, nargs="+", help="override payload sizes in bytes")
    parser.add_argument("--blocks", type=int, help="override block count")
    parser.add_argument("--jobs", type=int, default=1, choices=range(1,9))
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--timeout", type=int, default=600, help="host seconds per run")
    parser.add_argument("--summarize-only", action="store_true", help="recompute CSVs offline")
    args = parser.parse_args()
    if args.seed < 0 or args.timeout <= 0 or (args.blocks is not None and args.blocks <= 0) or any(
        s <= 0 for s in args.sizes or []
    ):
        parser.error("expected nonnegative seed and positive sizes, blocks and timeout")
    args.binary = args.binary.resolve()
    if not args.summarize_only:
        args.output.mkdir(parents=True, exist_ok=True)
    with Path("/tmp/megaroation-poc-heavy.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return run(args)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
