"""Run fixed-proposer Kudzu and validate each sealed native trace in a new process."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

PIN = "f5eb72437edbec19c5702e3c440b22da58a681d3"
BINARY = "kudzu-fixed-bench"
SEED, HEIGHTS, CUTOFF = 42, 16, 120_000_000_000
LAYOUT = {"r2": "east1-8_east2-7", "r1": "east1-15"}
CASES = [(t, b, m) for t in LAYOUT for b in (4096, 131072) for m in ("coded", "full_block")]


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate_build(root):
    info = (root / "build-info.txt").read_text().splitlines()
    if info[0] != PIN or not info[1].startswith("rustc 1.95.0 "):
        raise ValueError("wrong revision or Rust toolchain")
    for line in info[3:]:
        digest, name = line.split()
        if name == BINARY:
            path = root / name
        elif name in ("build.sh", "fixed.patch"):
            path = Path(__file__).with_name(name)
        else:
            path = root / "source" / name
        if sha(path) != digest:
            raise ValueError(f"unexpected build input or binary {name}")
    if not info[-1].endswith("  " + BINARY):
        raise ValueError("incomplete build record")
    return info


def commands(layout, size, mode):
    return {
        "run": ["../" + BINARY, "bench-run", "kudzu", mode, "healthy", LAYOUT[layout],
                str(size), str(SEED), str(HEIGHTS), str(CUTOFF), "evidence"],
        "check": ["../" + BINARY, "bench-check", "evidence"],
    }


def validate_case(folder, layout, size, mode):
    run, check = (json.loads((folder / f"{name}.json").read_bytes()) for name in ("run", "check"))
    if (run["stop_reason"] != "target" or not run["target_met"] or not check["complete"]
            or not check["target_met"] or check["unresolved"] or run["workload_seed"] != SEED
            or run["common_delivered"] != HEIGHTS or check["common_delivered"] != HEIGHTS
            or check["delivered_prefix_lengths"] != [HEIGHTS] * 15
            or run["trace_digest"] != check["trace_digest"]
            or (check["n"], check["f"], check["p"], check["data_delivery"]) != (15, 4, 1, mode)):
        raise ValueError(f"incomplete or inconsistent verified evidence in {folder}")
    artifact = json.loads((folder / "evidence/seal.json").read_bytes())["artifact"]
    settings = artifact["settings"]
    scope = settings["benchmark"]
    descriptor = artifact["context"]["value"]["descriptor"]
    if (settings["scenario"] != "healthy" or settings["workload_seed"] != SEED
            or settings["cutoff_ns"] != CUTOFF or scope["topology"] != LAYOUT[layout]
            or scope["payload_bytes"] != size or scope["height_limit"] != HEIGHTS
            or descriptor["leader_policy"] != "fixed-zero-per-slot/v1"
            or descriptor["commonware"] != "2026.10.0" or descriptor["protocol"] != "kudzu_v2"):
        raise ValueError(f"wrong workload, network or signed profile in {folder}")
    return run, check


def main(root):
    validate_build(root)
    env = os.environ.copy()
    env.pop("REGIONAL_BFT_AWS_SOFT_WALL_NS", None)
    for layout, size, mode in CASES:
        folder = root / f"{layout}-{size}-{mode}"
        folder.mkdir()
        print(f"Starting {folder.name}", flush=True)
        for stage, argv in commands(layout, size, mode).items():
            with Path("/tmp/megaroation-poc-heavy.lock").open("a") as lock, \
                    (folder / f"{stage}.json").open("xb") as stdout, \
                    (folder / f"{stage}.stderr").open("xb") as stderr:
                fcntl.flock(lock, fcntl.LOCK_EX)
                start = time.monotonic()
                result = subprocess.run(argv, env=env, cwd=folder, stdout=stdout, stderr=stderr)
                log = dict(argv=argv, exit_code=result.returncode, wall_s=round(time.monotonic() - start, 3))
            (folder / f"{stage}-log.json").write_text(json.dumps(log) + "\n")
            result.check_returncode()
        run, check = validate_case(folder, layout, size, mode)
        print(f"{folder.name} checked {check['common_delivered']} heights {run['trace_digest']}", flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
