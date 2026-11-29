"""Run one fresh native long case under a physical deadline and publish its prefix."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
from datetime import datetime, timezone

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
DATA = ROOT / ".build/commander-jobs/force-suite-20261128"
sys.path.insert(0, str(ROOT / "poc/web/force-overview"))
from project import render_timed_run


def timestamp():
    return datetime.now(timezone.utc).isoformat()


def read(path):
    return json.loads(path.read_bytes())


def save(path, data):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n")
    tmp.replace(path)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args], text=True).strip()


def relocate(value, old):
    return str(ROOT) + value[len(old):] if value.startswith(old + "/") else value


def latest_event(trace):
    if not trace.is_file():
        return None
    with trace.open("rb") as f:
        f.seek(max(0, trace.stat().st_size - 65536))
        for line in reversed(f.read().splitlines(keepends=True)):
            if not line.endswith(b"\n"):
                continue
            try:
                row = json.loads(line)
            except ValueError:
                continue
            return {"seq": row["seq"], "virtual_us": row["delivered_us"]}


def launch(build_record, run_root, seconds):
    handoff = read(DATA / "fs01/final-capacity/handoff.json")
    template = handoff["fs05_case_templates"]["long"]
    build = read(build_record)
    binary = Path(build["binary"]).resolve(strict=True)
    if digest(binary) != build["sha256"]:
        raise ValueError("Compiled binary differs from its build record")
    head = git("rev-parse", "HEAD")
    if git("branch", "--show-current") != "main" or git("status", "--porcelain", "-uall"):
        raise ValueError("Run from the clean integrated main checkout")
    if subprocess.run(["git", "diff", "--quiet", build["source"], head, "--",
                       "poc/crates", "poc/contracts", "poc/prototypes", "poc/vendor", "poc/patches",
                       "poc/Cargo.toml", "poc/Cargo.lock"], cwd=ROOT).returncode:
        raise ValueError("Runtime sources changed since release build")
    old = handoff["source_checkout"]
    argv = [relocate(v, old) for v in template["argv"]]
    argv[argv.index("--candidate") + 1] = head
    argv[argv.index("--binary") + 1] = str(binary)
    argv[argv.index("--binary-sha256") + 1] = build["sha256"]
    for dep in handoff["runtime_dependencies"]:
        if dep["path"] == handoff["binary"]["path"]:
            continue
        if digest(Path(relocate(dep["path"], old))) != dep["sha256"]:
            raise ValueError("Runtime dependency differs: " + dep["path"])
    run_root.mkdir(exist_ok=False)
    folder = run_root / "long-001"
    tmp = run_root / "tmp"
    tmp.mkdir()
    argv[argv.index("--output") + 1] = str(folder)
    env = {key:relocate(val, old) for key,val in template["environment"].items()}
    env["TMPDIR"] = str(tmp)
    start = time.monotonic()
    deadline = start + seconds
    result = {"candidate":head, "binary_sha256":build["sha256"], "build_revision":build["source"],
              "wall_limit_s":seconds, "started_utc":timestamp(), "argv":argv,
              "environment_overrides":env, "outcome":"RUNNING"}
    trace = folder / "runtime/controlled-trace.jsonl"
    with (run_root/"stdout.log").open("xb") as out, (run_root/"stderr.log").open("xb") as err:
        proc = subprocess.Popen(argv, cwd=ROOT, env={**os.environ, **env}, stdout=out,
                                stderr=err, start_new_session=True)
        result["runner_pid"] = proc.pid
        try:
            while proc.poll() is None:
                left = deadline - time.monotonic()
                if left <= 0:
                    result["outcome"] = "WALL_TIME_LIMIT"
                    result["stop_requested_utc"] = timestamp()
                    # This new session belongs solely to this attempt.
                    os.killpg(proc.pid, signal.SIGTERM)
                    break
                result["elapsed_s"] = round(seconds-left, 3)
                result["last_complete_event"] = latest_event(trace)
                save(run_root/"status.json", result)
                try:
                    proc.wait(timeout=max(0, min(deadline - time.monotonic(), 30)))
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if proc.poll() is None:
                try:
                    if result["outcome"] != "WALL_TIME_LIMIT":
                        os.killpg(proc.pid, signal.SIGTERM)
                    proc.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGKILL)
                    proc.wait()
    result.update(exit_code=proc.returncode, finished_utc=timestamp(),
                  elapsed_s=round(time.monotonic()-start,3), last_complete_event=latest_event(trace))
    if result["outcome"] == "RUNNING":
        result["outcome"] = "RUN_FINISHED" if proc.returncode == 0 else "RUN_FAILED"
    if trace.is_file():
        result["trace_sha256"] = digest(trace)
    save(run_root/"status.json",result)
    if result["last_complete_event"]:
        case = render_timed_run(folder, result)
        result.update(replay=str(folder/"replay.html"),last_G=case["series"]["G"][-1:] or None,
                      last_D_A=case["series"]["d-a"][-1:] or None,last_D_B=case["series"]["d-b"][-1:] or None)
        save(run_root/"status.json",result)
    return 0 if result["outcome"] in ("WALL_TIME_LIMIT","RUN_FINISHED") else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-record", type=Path, required=True)
    parser.add_argument("--run-root", type=Path, required=True)
    parser.add_argument("--seconds", type=int, default=3600)
    args = parser.parse_args()
    if not 1 <= args.seconds <= 3600:
        parser.error("physical time limit must be between 1 and 3600 seconds")
    directory = args.run_root.resolve()
    if not directory.parent.is_relative_to((DATA/"fs05").resolve()):
        parser.error("run root must be a fresh directory below FS05's evidence root")
    with open("/tmp/megaroation-poc-heavy.lock","a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX | fcntl.LOCK_NB)
        sys.exit(launch(args.build_record.resolve(strict=True), directory, args.seconds))
