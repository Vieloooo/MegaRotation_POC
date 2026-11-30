#!/usr/bin/env python3
"""Prepare, capture, seal and independently replay RESUME suite attempts."""

import argparse
from datetime import datetime, timezone
import fcntl
import os
import re
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

from bundle import (
    CHECKER, PAIR_STREAMS, REVIEW_FILES, attempt_path, bind_corpus, check_bundle,
    checked_ref, collect_capture, compare_events, copy_inputs, decode, file_ref, index_runtime,
    make_interface, read_manifest, valid_sha, verify_grant_pause,
)
from capture import AUTHORITY, native_resume
from force_tools import runner as force
from inputs import InputError, HERE, load_json
from prepare_inputs import B_FIRST_BACKLOG_ADAPTER, OLD_BATCH_DRAIN_ADAPTER, POSITIONED_END_TO_END, STATE_MACHINE_CASES
from schedule import SCHEDULE

LOCK = Path("/tmp/megaroation-poc-heavy.lock")
AUTHORITY_TOOL = "RESUME_SUITE_AUTHORITY_ARTIFACT"
NATIVE_TOOLS = {"RESUME_SUITE_PYTHON", "RESUME_SUITE_L1_PORT", "RESUME_SUITE_ANVIL", AUTHORITY_TOOL}
WALL_PAUSE = {"grant_boundary": force.PAUSE_GRANT, "duration_us": 650_000}
SHORT_REQUIRED = {
    "E1", "E2", "E2-freeze-theta", "E3a", "E3b", "P1", "P1-path-late", "B1",
    "B1-batcher-b30", "B1-batcher-b31", "B1-certifier-b32", "E2-E-first", "E2-B-first",
    "E2-late-control", "B1-late-control", "B1-recovery-b60", "B1-recovery-b61", "B1-recovery-b62",
    *POSITIONED_END_TO_END, *STATE_MACHINE_CASES,
}
SHORT_COMPONENT_ALTERNATIVES = {"P1-path-late", "B1-certifier-b32"}


class Pending(ValueError):
    pass


def now():
    return datetime.now(timezone.utc).isoformat()


def manifest_base(path, mode):
    return {"schema_version": 1, "attempt_id": path.name, "mode": mode, "candidate_commit": None,
            "layer": "independent_replay", "input_status": "PENDING", "execution": "NOT_RUN",
            "termination": None, "scenario": None, "events": None,
            "last_tick_us": None, "last_committed_event": None, "positions": None, "binary_sha256": {},
            "capture_argv": [sys.executable, *sys.orig_argv[1:]], "runtime": None, "pending": [],
            "stop_reason": None, "wall_pause": None, "error": None, "started_utc": now()}


def bind_sources(archive):
    for path in REVIEW_FILES:
        relative = path.relative_to(force.REPO).as_posix()
        archive.copy(relative, f"inputs/source/{relative}", path)


def bind_binary(args, archive, manifest):
    if getattr(args, "native_checkout", None):
        checkout = args.native_checkout.resolve(strict=True)
        git = lambda *argv: subprocess.check_output(["git", "-C", str(checkout), *argv])
        if Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve() != checkout:
            raise InputError("native checkout must be its Git root")
        actual = {"head": git("rev-parse", "HEAD").decode().strip(),
                  "dirty": bool(git("status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=none"))}
        manifest["native_checkout"] = str(checkout)
    elif args.command in ("native-preflight", "develop"):
        source = force.git("rev-parse", "--verify", f"{args.candidate}^{{commit}}").decode().strip()
        if source != args.candidate:
            raise InputError("bind a full native source commit for the archived development binary")
        # These modes replay a pinned binary and do not claim an integrated checkout.
        actual = None
    else:
        actual = force.candidate_state()
    if actual is not None:
        force.require_candidate(args.candidate, actual)
    manifest.update(candidate_commit=args.candidate, checkout_before=actual)
    if not valid_sha(args.binary_sha256) or args.binary.name != "m1-smoke":
        raise InputError("bind m1-smoke using its full SHA-256")
    ref = archive.copy("m1-smoke", "inputs/bin/m1-smoke", args.binary)
    if ref["sha256"] != args.binary_sha256:
        raise InputError("archived m1-smoke bytes differ from supplied SHA-256")
    archived = checked_ref(archive.root, ref)
    archived.chmod(0o755)
    manifest["binary_sha256"]["m1-smoke"] = ref["sha256"]
    return archived


def read_pinned(path, sha, label):
    if not valid_sha(sha):
        raise InputError(f"pin a full SHA-256 for {label}")
    raw = force.regular_file(path).read_bytes()
    if force.digest(raw) != sha:
        raise InputError(f"SHA-256 mismatch for {label}")
    return decode(raw)


def approved_tools(args, archive, manifest):
    # The same coordinator card binds the reviewed revision, binary and installed ports.
    card = read_pinned(args.review_card, args.review_card_sha256, "independent review card")
    if (card.get("status"), card.get("candidate_commit"), card.get("m1_smoke_sha256")) != (
        "VERIFIED", args.candidate, args.binary_sha256
    ):
        raise Pending("independent review does not cover this named candidate and binary")
    checker_pin = card.get("checker_sha256")
    if checker_pin != checker_fingerprint():
        raise Pending("RS05 checker bytes differ from independent review card")
    if not (HERE / "l1.py").is_file() or card.get("runtime_capture_v1") is not True:
        raise Pending("RS01 --resume-suite, L1 driver or native capture adapter is not registered")
    for item in manifest["requested_adapters"]:
        if item not in card.get("verified_adapters", []):
            raise Pending(f"scenario adapter has no same-candidate review: {item}")
    ref = archive.copy("review_card", "inputs/review-card.json", args.review_card)
    if ref["sha256"] != args.review_card_sha256:
        raise InputError("review card changed during intake")
    if card.get("final_helper"):
        helper = card["final_helper"]
        ref = archive.copy("final_helper", "inputs/bin/final-helper", Path(helper["path"]))
        if ref["sha256"] != helper["sha256"]:
            raise InputError("independent Final helper digest differs from review card")
        checked_ref(archive.root, ref).chmod(0o755)
        manifest["binary_sha256"]["final_helper"] = ref["sha256"]
    return card, bind_runtime_tools(archive, manifest, card.get("runtime_tools", {}))


def bind_runtime_tools(archive, manifest, pins):
    if not NATIVE_TOOLS <= pins.keys():
        raise Pending("missing native tool bindings: " + ", ".join(sorted(NATIVE_TOOLS - pins.keys())))
    bindings = {}
    for variable, tool in pins.items():
        if not variable.startswith(("RESUME_SUITE_", "FORCE_SUITE_")) or variable in (
            "RESUME_SUITE_INVOCATION", "RESUME_SUITE_INVOCATION_SHA256"
        ):
            raise InputError(f"unexpected runtime dependency variable: {variable}")
        declared = Path(tool["path"])
        if not declared.is_absolute():
            raise InputError(f"runtime dependency path must be absolute: {variable}")
        source = declared.resolve(strict=True)
        if not valid_sha(tool["sha256"]) or force.hash_file(source) != tool["sha256"]:
            raise InputError(f"runtime dependency SHA-256 differs: {variable}")
        item = {"source_path": str(source), "path": str(source), "sha256": tool["sha256"]}
        if variable == AUTHORITY_TOOL:
            if not str(source).endswith("/" + AUTHORITY):
                raise InputError("bind the original CommitteeControlAuthority Forge artifact")
            ref = archive.copy("committee_artifact", "inputs/tools/" + AUTHORITY, source)
            if ref["sha256"] != tool["sha256"]:
                raise InputError("Authority artifact bytes changed during binding")
            item.update(path=str(archive.root / ref["path"]), file=ref)
        bindings[variable] = item
        manifest["binary_sha256"][variable] = item["sha256"]
    manifest["runtime_tool_bindings"] = bindings
    return {name: item["path"] for name, item in bindings.items()}


def verify_runtime_tools(manifest):
    for variable, item in manifest["runtime_tool_bindings"].items():
        for name in ("source_path", "path"):
            if force.hash_file(Path(item[name])) != item["sha256"]:
                raise InputError(f"runtime dependency changed: {variable} ({name})")



def verify_directed_name(named, manifest):
    fields = {"schema_version", "case_id", "run_id", "scenario_sha256", "raw_tx_ref", "request_ref"}
    if (not isinstance(named, dict) or not fields <= named.keys()
            or type(named["schema_version"]) is not int or named["schema_version"] != 1
            or (named["case_id"], named["run_id"], named["scenario_sha256"]) != (
                manifest["case_id"], manifest["run_id"], manifest["scenario"]["sha256"])):
        raise InputError("directed input does not identify the same frozen T11 scenario")


def bind_directed_input(source, archive, manifest):
    """Archive the named original request and raw transaction without signing or rebuilding either."""
    if manifest["case_id"] not in STATE_MACHINE_CASES:
        if source is not None:
            raise InputError("--directed-input is for a registered T11 state-machine case")
        return
    if source is None:
        manifest["pending"].append("named T11 original raw transaction and request")
        return
    source = source.resolve(strict=True)
    source_root = source.parent
    input_bytes = force.regular_file(source).read_bytes()
    named = decode(input_bytes)
    verify_directed_name(named, manifest)
    output = {"input": archive.put("directed_input", "inputs/directed-input.json", input_bytes, source)}
    for key, rel in (("raw_tx_ref", "inputs/directed/raw-tx.bin"), ("request_ref", "inputs/directed/request.json")):
        path = checked_ref(source_root, named[key])
        if path.stat().st_size == 0:
            raise InputError(f"empty directed original: {key}")
        ref = archive.copy(f"directed_{key}", rel, path)
        if ref["sha256"] != named[key]["sha256"]:
            raise InputError(f"directed original changed during archival: {key}")
        output[key] = ref
    manifest["directed_resume"] = output
    manifest["directed_authorization"] = {
        "raw_tx_sha256": output["raw_tx_ref"]["sha256"],
        "request_sha256": output["request_ref"]["sha256"],
        "request_ref": output["request_ref"],
    }


def check_directed_originals(root, old):
    directed = old.get("directed_resume")
    if directed is None:
        raise Pending(f"state-machine evidence lacks named T11 input: {old['case_id']}")
    bound = decode(checked_ref(root, directed["input"]).read_bytes())
    verify_directed_name(bound, old)
    for key in ("raw_tx_ref", "request_ref"):
        if directed[key]["sha256"] != bound[key]["sha256"]:
            raise InputError(f"state-machine evidence changed original {key}")
        checked_ref(root, directed[key])
    if "directed_authorization" in old and old["directed_authorization"] != {
        "raw_tx_sha256": directed["raw_tx_ref"]["sha256"],
        "request_sha256": directed["request_ref"]["sha256"],
        "request_ref": directed["request_ref"],
    }:
        raise InputError("checker authorization view differs from named originals")


def old_batch_drain_input(spec, scenario, profile, verification_scope):
    if not isinstance(spec, dict) or set(spec) != {"reopen_batch_id", "service"}:
        raise InputError("old-batch drain requires a named service and reopen fault batch")
    role = spec["service"]
    restore = spec["reopen_batch_id"]
    if (role not in ("batcher", "certifier") or type(restore) is not int or restore <= 0
            or profile["sequence_window_blocks"] != 28 or verification_scope != "case"
            or scenario["end"]["freeze"]["kind"] != "none"):
        raise InputError("old-batch drain requires an N28 Batcher or Certifier outage")
    edges = [(batch["id"], batch["trigger"]["kind"], op["running"])
             for batch in scenario["fault_batches"] for op in batch["operations"]
             if op["op"] == "service" and op["role"] == role]
    if (len(edges) != 2 or edges[0][0] >= restore or edges[0][1:] != ("tick", False)
            or edges[1] != (restore, "tick", True)):
        raise InputError("old-batch drain restore differs from the original Scenario")
    return {"kind": "first_committed_fifo_range", **spec}


def bound_port_plan(archive):
    plan_file = HERE / "port-plan.json"
    plan_key = plan_file.relative_to(force.REPO).as_posix()
    source = archive.files.get(plan_key)
    return load_json(checked_ref(archive.root, source) if source else plan_file)


def bind_resume_backlog_delay(archive, manifest, plan):
    case_id = manifest["case_id"]
    delays = plan.get("resume_backlog_delay_us", {})
    if not isinstance(delays, dict) or set(delays) - {"E2-B-first"}:
        raise InputError("resume backlog delay is scoped to E2-B-first")
    if case_id != "E2-B-first":
        return None
    delay = delays.get(case_id)
    if type(delay) is not int or delay != 152_000:
        raise InputError("E2-B-first requires the frozen 152000 us resume backlog delay")
    scenario = load_json(checked_ref(archive.root, manifest["scenario"]))
    profile = load_json(checked_ref(archive.root, scenario["profile"]))
    ordering_edges = [(batch["trigger"], op["mode"]) for batch in scenario["fault_batches"]
                      for op in batch["operations"] if op["op"] == "espresso"]
    if (scenario["case_id"] != case_id or scenario["run_id"] != manifest["run_id"]
            or profile["sequence_window_blocks"] != 28 or manifest.get("verification_scope", "case") != "case"
            or ordering_edges != [({"kind": "tick", "tick_us": 11_250_000}, "stop_finalized"),
                                  ({"kind": "tick", "tick_us": 63_600_000}, "running")]):
        raise InputError("E2-B-first resume backlog delay does not match the original N28 restoration")
    manifest["resume_backlog_delay_us"] = delay
    return delay


def bind_boundary_plan(archive, manifest, plan):
    case_id = manifest["case_id"]
    rule = plan["routing"].get(case_id)
    drain = plan.get("old_batch_drain", {}).get(case_id)
    directed = manifest.get("directed_resume")
    if directed is not None:
        check_directed_originals(archive.root, manifest)
        rule = {**rule, "directed_authorization": {
            "raw_tx_sha256": directed["raw_tx_ref"]["sha256"],
            "request_sha256": directed["request_ref"]["sha256"],
        }}
    if rule is None and drain is None:
        return None
    if manifest.get("scenario") is None:
        raise InputError("bound boundary plan requires the original Scenario FileRef")
    scenario_file = checked_ref(archive.root, manifest["scenario"])
    document = {"schema_version": 1, "case_id": case_id, "rule": rule or {"kind": "old_batch_drain_only"}}
    if drain is not None:
        scenario = load_json(scenario_file)
        profile = load_json(checked_ref(archive.root, scenario["profile"]))
        authorization = old_batch_drain_input(drain, scenario, profile, manifest.get("verification_scope", "case"))
        document.update(scenario_sha256=manifest["scenario"]["sha256"], old_batch_drain=authorization)
    ref = archive.put("boundary_plan", "inputs/boundary-plan.json", force.json_bytes(document))
    manifest["boundary_plan"] = ref
    return ref


def write_native_invocation(args, archive, manifest, tools):
    genesis = archive.files["genesis"]
    checked_ref(archive.root, genesis)
    plan = bound_port_plan(archive)
    case_id = manifest["case_id"]
    invocation = {
        "candidate": args.candidate, "attempt_id": manifest["attempt_id"], "run_id": manifest["run_id"],
        "case_id": case_id, "scenario": manifest.get("scenario"),
        "verification_scope": manifest.get("verification_scope", "case"),
        "wall_pause": manifest["wall_pause"], "inputs": manifest["materials"], "runtime_tools": tools,
        "runtime_tool_sha256": {key: manifest["binary_sha256"][key] for key in tools},
        "genesis": genesis, "boundary_plan": plan["cases"].get(case_id),
        "limits": manifest["limits"],
    }
    ref = bind_boundary_plan(archive, manifest, plan)
    if ref is not None:
        invocation["boundary_plan_ref"] = ref
    delay = bind_resume_backlog_delay(archive, manifest, plan)
    if delay is not None:
        invocation["resume_backlog_delay_us"] = delay
    directed = manifest.get("directed_resume")
    if directed is not None:
        invocation["directed_resume"] = directed
    projection = archive.files.get("public_config_projection")
    if projection is not None and not getattr(args, "omit_projection", False):
        checked_ref(archive.root, projection)
        invocation["public_config_projection"] = projection
    return archive.put("runtime_invocation", "inputs/runtime-invocation.json", force.json_bytes(invocation))


def checker_fingerprint():
    files = {path.name: force.hash_file(path) for path in CHECKER.parent.glob("*.py")
             if not path.name.startswith("test_")}
    return force.digest(force.json_bytes(files).rstrip(b"\n"))


def checker_pass(record, manifest, case):
    manifest_path = Path(record["manifest"]).resolve(strict=True)
    old = read_manifest(manifest_path, record["manifest_sha256"])
    report = read_pinned(Path(record["report"]), record["report_sha256"], "RS05 report")
    provenance = report["provenance"]
    layer = old["layer"]
    allowed = ("component",) if case in STATE_MACHINE_CASES else (
        ("end_to_end", "component") if case in SHORT_COMPONENT_ALTERNATIVES else ("end_to_end",)
    )
    producer = old.get("candidate_commit")
    binaries = old.get("binary_sha256")
    if not (old["termination"] == "complete" and old["execution"] in ("EXECUTED", "ARCHIVED_EXISTING")
            and old.get("synthetic") is False and old["case_id"] == case
            and layer in allowed and isinstance(producer, str) and re.fullmatch(r"[0-9a-f]{40}", producer)
            and isinstance(binaries, dict) and binaries and all(valid_sha(v) for v in binaries.values())
            and report["status"] == "PASS" and report["layer"] == layer and report["case_id"] == case
            and report["run_id"] == old["run_id"] and provenance["candidate_commit"] == producer
            and provenance["binary_sha256"] == binaries
            and provenance["evidence_manifest_sha256"] == record["manifest_sha256"]
            and provenance["checker_sha256"] == checker_fingerprint()):
        raise Pending(f"short acceptance lacks same-revision RS05 PASS or binding at its required layer: {case}")
    if layer == "end_to_end" and (old["execution"] != "EXECUTED" or producer != manifest["candidate_commit"]
                                   or binaries != manifest["binary_sha256"]):
        raise Pending(f"short acceptance lacks same-revision RS05 PASS: {case}")
    checked_ref(manifest_path.parent, old["scenario"])
    if case in STATE_MACHINE_CASES:
        if old.get("verification_scope") != "state_machine":
            raise Pending(f"short acceptance lacks state-machine scope: {case}")
        check_directed_originals(manifest_path.parent, old)

    return manifest_path.parent, old


def long_preflight(card, manifest):
    records = card.get("short_acceptance", {})
    if not SHORT_REQUIRED <= records.keys():
        raise Pending("N64 requires passing short attempts: " + ", ".join(sorted(SHORT_REQUIRED - records.keys())))
    for case in sorted(SHORT_REQUIRED):
        checker_pass(records[case], manifest, case)
    if "e2_pause" not in card:
        raise Pending("N64 requires the same revision E2 650 ms acceptance attempt")
    paused_root, paused = checker_pass(card["e2_pause"], manifest, "E2")
    normal_root, normal = checker_pass(records["E2"], manifest, "E2")
    outcome = pair_capture(normal_root, normal, paused_root, paused)
    if outcome["status"] != "MATCH":
        raise Pending("N64 requires a complete E2 wall-pause comparison")
    calibration = card.get("long_resource_calibration")
    if calibration is None:
        raise Pending("N64 requires measured event, byte and wall-time projection from short attempts")
    _root, short = checker_pass(records[calibration["short_case"]], manifest, calibration["short_case"])
    metrics = calibration["projections"]
    for name in ("estimated_events", "estimated_evidence_bytes", "free_floor_bytes", "host_wall_limit_s"):
        if type(metrics.get(name)) is not int or metrics[name] <= 0:
            raise InputError(f"invalid measured N64 resource field: {name}")
    if (short["layer"] != "end_to_end" or not short["event_count"] or not short["indexed_payload_bytes"]
            or not short["runtime"]["elapsed_us"]):
        raise Pending("the N64 calibration source lacks short runtime measurements")
    if (metrics["estimated_events"] > manifest["limits"]["max_events"]
            or metrics["estimated_evidence_bytes"] > manifest["limits"]["max_evidence_bytes"]):
        raise Pending("N64 projection exceeds the frozen event or archive cap")
    manifest["resource_calibration"] = {"source_attempt": short["attempt_id"], **metrics}
    return metrics


def shutdown(proc):
    """Signal only the session created for this attempt."""
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        proc.wait(timeout=15)
    except subprocess.TimeoutExpired:
        pass
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait()


def live_progress(root, manifest, runtime, started):
    hint = None
    path = root / "runtime/events.jsonl"
    if path.is_file():
        with path.open("rb") as stream:
            stream.seek(max(0, path.stat().st_size - 65536))
            for raw in reversed(stream.read(65536).splitlines(keepends=True)):
                if not raw.endswith(b"\n"):
                    continue
                try:
                    row = decode(raw)
                    if row["run_id"] == manifest["run_id"] and row["outcome"] == "COMMITTED":
                        hint = {"seq": row["seq"], "tick_us": row["delivery"]["delivered_tick_us"],
                                "reader": row["recipient"], "replay_position": row["replay_position"]}
                        break
                except (ValueError, KeyError, TypeError):
                    continue
    snapshot = {"attempt_id": manifest["attempt_id"], "candidate_commit": manifest["candidate_commit"],
                "host_elapsed_us": (time.monotonic_ns() - started) // 1000, "runtime_pid": runtime["pid"],
                "host_observed_utc": now(), "candidate_emitted_hint": hint,
                "disk_free_bytes": shutil.disk_usage(root).free}
    temp = root / "live.tmp"
    temp.write_bytes(force.json_bytes(snapshot))
    temp.replace(root / "live.json")


def launch(argv, root, name, env, manifest, wall_limit_s, disk_floor, execution_layer):
    limit = time.monotonic() + wall_limit_s
    started = time.monotonic_ns()
    runtime = {"argv": argv, "started_utc": now(), "wall_limit_s": wall_limit_s, "elapsed_us": None,
               "exit_code": None, "wall_limited": False, "disk_limited": False, "stdout": None, "stderr": None}
    manifest["runtime"] = runtime
    with (root / f"{name}.stdout").open("xb") as out, (root / f"{name}.stderr").open("xb") as err:
        proc = subprocess.Popen(argv, cwd=root, env=env, stdout=out, stderr=err, start_new_session=True)
        runtime["pid"] = proc.pid
        if execution_layer:
            manifest.update(execution="EXECUTED", layer=execution_layer, capture_argv=argv,
                            termination="infrastructure_error")
        try:
            while proc.poll() is None:
                left = limit - time.monotonic()
                runtime["wall_limited"] = left <= 0
                runtime["disk_limited"] = shutil.disk_usage(root).free < disk_floor
                if execution_layer:
                    live_progress(root, manifest, runtime, started)
                if runtime["wall_limited"] or runtime["disk_limited"]:
                    break
                try:
                    proc.wait(timeout=max(0, min(5, left)))
                except subprocess.TimeoutExpired:
                    pass
        finally:
            shutdown(proc)
            runtime.update(exit_code=proc.returncode, ended_utc=now(),
                           elapsed_us=(time.monotonic_ns() - started) // 1000)
            runtime["stdout"] = file_ref(root, f"{name}.stdout")
            runtime["stderr"] = file_ref(root, f"{name}.stderr")
    return proc.returncode


def check_preflight(archive, manifest, binary):
    root = archive.root
    receipt = root / "native-input-receipt.json"
    argv = [str(binary), "--resume-suite-check", "--scenario", manifest["scenario"]["path"],
            "--input-root", str(root), "--output", str(receipt)]
    code = launch(argv, root, "preflight", os.environ, manifest, 30, 0, None)
    if code or not receipt.is_file():
        raise Pending("native --resume-suite-check did not produce an input receipt")
    value = load_json(receipt)
    if (value["result"], value["run_id"], value["scenario_sha256"], value["profile_sha256"], value["materials"], value["config_ref"]) != (
        "INTERFACE_INPUT_BOUND", manifest["run_id"], manifest["scenario"]["sha256"],
        manifest["profile"]["sha256"], manifest["materials"], manifest["config_ref"],
    ):
        raise InputError("native input receipt failed version/run/digest binding")
    manifest["native_input_receipt"] = file_ref(root, receipt.name)


def check_native(args, archive, manifest, binary):
    root = archive.root
    ref = write_native_invocation(args, archive, manifest, {})
    receipt = root / "native-material-receipt.json"
    argv = [str(binary), "--resume-suite-check-native", "--scenario", manifest["scenario"]["path"],
            "--input-root", str(root), "--material-manifest", str(root / ref["path"]), "--output", str(receipt)]
    code = launch(argv, root, "native-preflight", os.environ, manifest, 30, 0, None)
    if code or not receipt.is_file():
        raise Pending("named binary did not accept bound native config/genesis; see native-preflight.stderr")
    value = load_json(receipt)
    manifest["native_material_receipt"] = file_ref(root, receipt.name)
    expected = {"result": "NATIVE_INPUT_BOUND", "run_id": manifest["run_id"],
                "scenario_sha256": manifest["scenario"]["sha256"], "config_ref": manifest["config_ref"],
                "public_config": manifest["materials"]["public_config"], "genesis": archive.files["genesis"],
                "public_config_projection": None if args.omit_projection else archive.files.get("public_config_projection")}
    if "resume_backlog_delay_us" in manifest:
        expected["resume_backlog_delay_us"] = manifest["resume_backlog_delay_us"]
    if any(value.get(key) != field for key, field in expected.items()):
        raise InputError("native material receipt disagrees with invocation")


def launch_bound(args, archive, manifest, binary, runtime_env, floor, *, probe=False):
    root = archive.root
    tmp = root / "tmp"
    tmp.mkdir()
    ref = write_native_invocation(args, archive, manifest, runtime_env)
    overrides = {**runtime_env, "RESUME_SUITE_INVOCATION": str(root / ref["path"]),
                 "RESUME_SUITE_INVOCATION_SHA256": ref["sha256"], "TMPDIR": str(tmp),
                 "M1_CANDIDATE": args.candidate, "PYTHONDONTWRITEBYTECODE": "1"}
    manifest["environment_overrides"] = overrides
    mode = "--resume-suite-upstream-probe" if probe else "--resume-suite"
    argv = [str(binary), mode, "--scenario", manifest["scenario"]["path"],
            "--input-root", str(root), "--output", str(root / "runtime")]
    archive.verify()
    with LOCK.open("a") as lease:
        try:
            fcntl.flock(lease, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise Pending(f"host heavy-task lock is busy: {LOCK}") from exc
        verify_runtime_tools(manifest)
        return launch(argv, root, "runtime", {**os.environ, **overrides}, manifest,
                      args.wall_limit_s, floor, "component" if probe else manifest.get("case_layer", "end_to_end"))


def develop(args, archive, manifest, binary):
    if manifest["case_id"] != "E2":
        raise Pending("this development entry is bound to the E2 upstream probe")
    tools = read_pinned(args.runtime_tools, args.runtime_tools_sha256, "development tool pins")
    if archive.copy("tool_pins", "inputs/tool-pins.json", args.runtime_tools)["sha256"] != args.runtime_tools_sha256:
        raise InputError("development tool pins changed during archive")
    env = bind_runtime_tools(archive, manifest, tools)
    cap = manifest["limits"]["max_evidence_bytes"]
    disk_free = shutil.disk_usage(archive.root).free
    manifest["resources"] = {"start_disk_free_bytes": disk_free, "runtime_byte_cap": cap}
    if disk_free < cap:
        raise Pending("insufficient data-disk space for the E2 probe evidence cap")
    code = launch_bound(args, archive, manifest, binary, env, 0, probe=True)
    root = archive.root
    index_runtime(archive, manifest)
    if manifest.get("runtime_files"):
        index = checked_ref(root, manifest["runtime_files"])
        files = {row["path"]: {"path": row["path"], "sha256": row["sha256"]}
                 for _, _, row in event_rows(index)}
        native_resume(root, files, manifest)
    manifest["termination"] = "truncated" if code == 0 or manifest["runtime"]["wall_limited"] else "infrastructure_error"
    manifest["pending"].append("E2 development scope ends before formal G/D and v1 EventRecord evidence")
    manifest["derivation_inputs"] = {"committee_artifact": archive.files["committee_artifact"],
                                    "genesis": archive.files["genesis"]}
    manifest["resources"]["finish_disk_free_bytes"] = shutil.disk_usage(root).free
    verify_runtime_tools(manifest)
    archive.verify()
    return 0 if code == 0 else 3


def reject_unusable_pair(normal, paused):
    for row in (normal, paused):
        if (row["execution"], row["termination"], row["layer"], row["checkout_before"]["dirty"],
                row.get("synthetic")) != (
            "EXECUTED", "complete", "end_to_end", False, False
        ):
            raise InputError("paired attempts must both be complete executions of a clean named candidate")
    keys = ("candidate_commit", "scenario", "profile", "materials", "run_id", "seeds", "binary_sha256")
    if any(normal.get(key) != paused.get(key) for key in keys):
        raise InputError("pair candidate, seeds, binary or exact scenario bytes differ")
    for field in ("genesis", "public_config_projection"):
        if normal["files"][field] != paused["files"][field]:
            raise InputError(f"paired {field} binding differs")
    if normal["wall_pause"] is not None or paused["wall_pause"] != WALL_PAUSE:
        raise InputError("pair requires one baseline and one named 650 ms wall pause")


def pair_capture(normal_root, normal, paused_root, paused):
    reject_unusable_pair(normal, paused)
    for root, manifest in ((normal_root, normal), (paused_root, paused)):
        checked_ref(root, manifest["scenario"])
        for field in ("profile", "genesis", "public_config_projection"):
            checked_ref(root, manifest["files"][field])
        for ref in manifest["materials"].values():
            checked_ref(root, ref)
    pause = paused.get("wall_pause_receipt")
    if pause is None:
        return {"status": "INCONCLUSIVE", "missing": ["actual wall pause receipt"]}
    verify_grant_pause(paused_root, paused, WALL_PAUSE)
    difference = compare_events((normal_root, normal["events"]), (paused_root, paused["events"]))
    if difference is not None:
        return {"status": "DIFFERENT", "stream": "events", "first_difference": difference}
    missing = []
    for name in (*PAIR_STREAMS, "frozen_prefix"):
        if name == "frozen_prefix" and normal["end"]["freeze"]["kind"] == "none":
            continue
        left = normal.get(name) if name == "frozen_prefix" else normal.get("pair_streams", {}).get(name)
        right = paused.get(name) if name == "frozen_prefix" else paused.get("pair_streams", {}).get(name)
        if not left or not right:
            missing.append(name)
            continue
        if not checked_ref(normal_root, left).stat().st_size or not checked_ref(paused_root, right).stat().st_size:
            missing.append(name)
            continue
        if left["sha256"] != right["sha256"]:
            return {"status": "DIFFERENT", "stream": name, "baseline": left, "paused": right}
    return {"status": "INCONCLUSIVE", "missing": missing} if missing else {"status": "MATCH"}


def bind_baseline(args, archive, manifest):
    path = args.paired_manifest.resolve(strict=True)
    baseline = read_manifest(path, args.paired_manifest_sha256)
    root = path.parent
    # Reuse the compatibility gate against a prospective paused attempt.
    reject_unusable_pair(baseline, {**manifest, "files": archive.files, "execution": "EXECUTED",
                                    "termination": "complete", "layer": "end_to_end"})
    checked_ref(root, baseline["scenario"])
    checked_ref(root, baseline["events"])
    ref = archive.copy("baseline", "inputs/baseline-manifest.json", path)
    if ref["sha256"] != args.paired_manifest_sha256:
        raise InputError("baseline manifest changed during binding")
    manifest["paired_baseline"] = {"path": str(path), "sha256": ref["sha256"]}


def execute(args, archive, manifest, binary):
    root = archive.root
    if manifest["case_id"] in STATE_MACHINE_CASES and "directed_resume" not in manifest:
        raise Pending("T11 needs the named original raw/request input from the local test committee")
    card, runtime_env = approved_tools(args, archive, manifest)
    floor = 0
    if manifest["schedule_id"] == SCHEDULE:
        metrics = long_preflight(card, manifest)
        floor = metrics["free_floor_bytes"]
        if args.wall_limit_s != metrics["host_wall_limit_s"]:
            raise Pending("host wall limit differs from approved measured N64 projection")
    if args.paired_manifest:
        manifest["wall_pause"] = WALL_PAUSE
        bind_baseline(args, archive, manifest)
    resource = shutil.disk_usage(root)
    reserve = manifest["limits"]["max_evidence_bytes"]
    manifest["resources"] = {"start_disk_free_bytes": resource.free, "runtime_byte_cap": reserve,
                             "disk_floor_bytes": floor, "reserved_bytes": reserve}
    if resource.free < reserve + floor:
        raise Pending("insufficient data-disk space for evidence cap and calibrated reserve")

    launch_bound(args, archive, manifest, binary, runtime_env, floor)
    try:
        collect_capture(root, manifest)
    finally:
        index_runtime(archive, manifest)
    manifest["resources"]["finish_disk_free_bytes"] = shutil.disk_usage(root).free
    manifest["checkout_after"] = force.candidate_state()
    force.require_candidate(args.candidate, manifest["checkout_after"])
    verify_runtime_tools(manifest)
    archive.verify()


def capture(args):
    root = attempt_path(args.output)
    archive = force.Archive(root)
    manifest = manifest_base(root, args.command)
    exit_status = 0
    try:
        if args.command == "interface":
            scenario_ref, scenario, profile, events = make_interface(archive)
            manifest.update(events=events, synthetic=True, termination="complete")
        else:
            scenario_ref, scenario, profile = copy_inputs(archive, args.input_root, args.case)
            entry = bind_corpus(archive, scenario, args.input_root.resolve(strict=True))
            manifest.update(requested_adapters=entry["required_adapters"], synthetic=False,
                            case_layer=entry["layer"], verification_scope=entry.get("verification_scope", "case"))
            if manifest["verification_scope"] == "state_machine":
                manifest["layer"] = entry["layer"]
            if args.command == "prepare":
                manifest["pending"].extend(entry["required_adapters"])
        manifest.update(scenario=scenario_ref, profile=scenario["profile"], case_id=scenario["case_id"],
                        run_id=scenario["run_id"], seeds=scenario["seeds"], schedule_id=scenario["schedule_id"],
                        limits=profile["limits"], materials=profile["materials"], end=scenario["end"],
                        config_ref=profile["config_ref"],
                        fault_batch_count=len(scenario["fault_batches"]), input_status="PREPARED")
        if args.command != "interface":
            directed = getattr(args, "directed_input", None)
            if directed is None and manifest["case_id"] in STATE_MACHINE_CASES:
                companion = args.input_root / "directed" / f"{manifest['case_id']}.json"
                if companion.is_file():
                    directed = companion
            bind_directed_input(directed, archive, manifest)
        bind_sources(archive)
        if args.command == "prepare":
            if OLD_BATCH_DRAIN_ADAPTER in manifest["requested_adapters"]:
                bind_boundary_plan(archive, manifest, bound_port_plan(archive))
            if B_FIRST_BACKLOG_ADAPTER in manifest["requested_adapters"]:
                bind_resume_backlog_delay(archive, manifest, bound_port_plan(archive))
        archive.verify()
        if args.command in ("preflight", "native-preflight", "develop", "execute"):
            binary = bind_binary(args, archive, manifest)
            if args.command == "preflight":
                check_preflight(archive, manifest, binary)
            elif args.command == "native-preflight":
                check_native(args, archive, manifest, binary)
            elif args.command == "develop":
                exit_status = develop(args, archive, manifest, binary)
            else:
                execute(args, archive, manifest, binary)
                if manifest["termination"] != "complete":
                    exit_status = 3
    except Pending as exc:
        exit_status = 3
        manifest["pending"].append(str(exc))
    except KeyboardInterrupt:
        exit_status = 130
        manifest["pending"].append("runner interrupted")
        if manifest["execution"] == "EXECUTED":
            manifest["termination"] = "truncated"
            try:
                collect_capture(root, manifest)
                index_runtime(archive, manifest)
            except (ValueError, OSError, KeyError) as exc:
                manifest["pending"].append(str(exc))
    except (ValueError, OSError, RuntimeError, KeyError, TypeError, subprocess.SubprocessError) as exc:
        exit_status = 4
        manifest.update(error=str(exc), termination="infrastructure_error")
    finally:
        manifest.update(files=archive.files, finished_utc=now())
        archive.finish(manifest)
    sha = force.hash_file(root / "manifest.json")
    outcome = manifest["termination"] or "not_started"
    print(f"{manifest['input_status']} / {manifest['execution']} / {outcome} {root} {sha}", flush=True)
    if manifest["pending"] or manifest["error"]:
        print(manifest["error"] or "; ".join(manifest["pending"]), file=sys.stderr)
    should_replay = (manifest["events"] is not None and args.command in ("interface", "execute")
                     or args.command == "develop" and manifest["execution"] == "EXECUTED")
    if should_replay:
        helper = None
        if "final_helper" in archive.files:
            ref = archive.files["final_helper"]
            helper = (root / ref["path"], ref["sha256"])
        code = check_bundle(root, sha, root / "rs05-report.json",
                            "interface" if args.command == "interface" else "case", helper=helper)
        return exit_status if args.command == "develop" and code == 2 else exit_status or code
    return exit_status


def positive(token):
    try:
        value = int(token)
        if value > 0:
            return value
    except ValueError:
        pass
    raise argparse.ArgumentTypeError("must be a positive integer")


def main():
    signal.signal(signal.SIGTERM, force.interrupted)
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="command", required=True)
    for name in ("prepare", "preflight", "native-preflight", "interface", "develop", "execute"):
        command = subs.add_parser(name)
        command.add_argument("--output", type=Path, required=True)
        if name != "interface":
            command.add_argument("--case", type=Path, required=True)
            command.add_argument("--input-root", type=Path, default=HERE)
            command.add_argument("--directed-input", type=Path)
        if name in ("preflight", "native-preflight", "develop", "execute"):
            command.add_argument("--candidate", required=True)
            command.add_argument("--binary", type=Path, required=True)
            command.add_argument("--binary-sha256", required=True)
        if name in ("native-preflight", "develop"):
            command.add_argument("--native-checkout", type=Path)
        if name == "native-preflight":
            command.add_argument("--omit-projection", action="store_true")
        if name == "develop":
            command.add_argument("--runtime-tools", type=Path, required=True)
            command.add_argument("--runtime-tools-sha256", required=True)
            command.add_argument("--wall-limit-s", type=positive, required=True)
        if name == "execute":
            command.add_argument("--review-card", type=Path, required=True)
            command.add_argument("--review-card-sha256", required=True)
            command.add_argument("--wall-limit-s", type=positive, required=True)
            command.add_argument("--paired-manifest", type=Path)
            command.add_argument("--paired-manifest-sha256")
    pair = subs.add_parser("pair")
    pair.add_argument("--baseline", type=Path, required=True)
    pair.add_argument("--baseline-sha256", required=True)
    pair.add_argument("--paused", type=Path, required=True)
    pair.add_argument("--paused-sha256", required=True)
    pair.add_argument("--report", type=Path, required=True)
    argv = sys.argv[1:]
    if argv and argv[0] == "--formal":
        argv[0] = "execute"
    args = parser.parse_args(argv)
    try:
        if args.command == "pair":
            baseline, paused = args.baseline.resolve(), args.paused.resolve()
            result = pair_capture(baseline.parent, read_manifest(baseline, args.baseline_sha256),
                                  paused.parent, read_manifest(paused, args.paused_sha256))
            result.update(baseline_manifest=args.baseline_sha256, paused_manifest=args.paused_sha256)
            with args.report.open("xb") as stream:
                stream.write(force.json_bytes(result))
            print(result["status"])
            return {"MATCH": 0, "DIFFERENT": 1, "INCONCLUSIVE": 2}[result["status"]]
        if args.command == "execute" and bool(args.paired_manifest) != bool(args.paired_manifest_sha256):
            parser.error("pair requires both baseline manifest and baseline SHA-256")
        return capture(args)
    except (ValueError, OSError, RuntimeError, KeyError, TypeError, subprocess.SubprocessError) as exc:
        parser.exit(4, f"RS06: {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
