"""Seal RS05 inputs and raw RESUME capture without rewriting runtime evidence."""

from collections import Counter
from hashlib import sha256
import json
from pathlib import Path, PurePosixPath
import re

from force_tools import runner as force
from inputs import InputError, load_json, validate
from prepare_inputs import HERE

DATA_ROOT = Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06")
CHECKER = force.REPO / "poc/verification/resume-suite/check.py"
SAMPLES = force.REPO / "poc/docs/resume-suite/rs01/interface-samples"
RUNTIME_INDEX = "runtime/capture.json"
FALLBACK_EVENTS = "runtime/events.jsonl"
FALLBACK_FAULTS = "runtime/fault-receipts.jsonl"
NATIVE_FINAL_INPUTS = "runtime/final-inputs.json"
BOUNDARY_RECEIPTS = "runtime/boundary-receipts.jsonl"
PAIR_STREAMS = ("frames", "controls", "batches", "g_rows", "d_rows", "fault_receipts")
RAW_FIELDS = ("raw_ref", "committed_ack_ref", "outcome_ref")
EVENT_FIELDS = {
    "schema_version", "run_id", "seq", "producer", "recipient", "kind", "delivery", "tie_rank",
    "public_key_us", "replay_position", "l1_position", "local_clock", "outcome", *RAW_FIELDS,
}
REVIEW_FILES = (
    HERE / "schema.json", HERE / "boundary-matrix.json", HERE / "catalog.json", HERE / "schedule.py",
    HERE / "port-plan.json", HERE / "boundary-matrix-serial.json",
    HERE / "run.py", HERE / "bundle.py", HERE / "capture.py", HERE / "inputs.py", HERE / "force_tools.py",
    HERE.parent / "force-suite/run.py", HERE.parent / "force-suite/validate_inputs.py",
    force.REPO / "poc/docs/contracts/resume-suite-v1.md",
    force.REPO / "poc/docs/milestones/RESUME专项测试规范.md",
    force.REPO / "poc/prototypes/i1b-runtime/Cargo.lock",
    force.REPO / "poc/prototypes/i1b-runtime/src/m1_smoke/resume_suite/capture.rs",
    force.REPO / "poc/prototypes/i1b-runtime/src/m1_smoke/resume_suite/boundary.rs",
    force.REPO / "poc/docs/resume-suite/rs06/boundary-api.md",
    force.REPO / "poc/docs/resume-suite/rs06/capture-api.md",
    CHECKER.parent / "checker.md", CHECKER.parent / "report.schema.json",
    CHECKER.parent / "expectations.md", CHECKER.parent / "check.py",
)
POSIX_PATH = re.compile(r"[A-Za-z0-9._/-]+")


def valid_sha(value):
    return isinstance(value, str) and bool(force.DIGEST.fullmatch(value)) and value != "0" * 64


def decode(raw):
    from validate_inputs import reject_number, unique_object
    return json.loads(raw, object_pairs_hook=unique_object, parse_constant=reject_number)


def attempt_path(output):
    parent = output.parent.resolve(strict=True)
    if not parent.is_relative_to(DATA_ROOT.resolve(strict=True)) or not force.LABEL.fullmatch(output.name):
        raise InputError(f"attempt must have a simple new name in {DATA_ROOT}")
    path = parent / output.name
    path.mkdir(exist_ok=False)
    return path


def archive_path(root, name):
    if not isinstance(name, str) or not POSIX_PATH.fullmatch(name):
        raise InputError(f"invalid artifact locator {name!r}")
    rel = PurePosixPath(name)
    target = root / rel
    if rel.is_absolute() or rel.as_posix() != name or name == "." or ".." in rel.parts:
        raise InputError(f"noncanonical artifact locator {name!r}")
    if target.resolve() != target or not target.is_relative_to(root):
        raise InputError(f"artifact must stay inside the attempt without symlinks: {name}")
    return target


def file_ref(root, name):
    return {"path": name, "sha256": force.hash_file(archive_path(root, name))}


def checked_ref(root, ref):
    if not isinstance(ref, dict) or set(ref) != {"path", "sha256"} or not valid_sha(ref["sha256"]):
        raise InputError(f"invalid FileRef {ref!r}")
    if file_ref(root, ref["path"]) != ref:
        raise InputError(f"stale evidence digest: {ref['path']}")
    return archive_path(root, ref["path"])


def copy_inputs(archive, root, scenario_path, interface_only=False):
    scenario, raw, profile, profile_raw, materials = validate(root, scenario_path, interface_only=interface_only)
    archive.limit = profile["limits"]["max_evidence_bytes"]
    scenario_name = scenario_path.resolve().relative_to(root.resolve()).as_posix()
    scenario_ref = archive.put("scenario", scenario_name, raw, scenario_path)
    profile_name = scenario["profile"]["path"]
    archive.put("profile", profile_name, profile_raw, root / profile_name)
    for role, data in materials.items():
        name = profile["materials"][role]["path"]
        archive.put(role, name, data, root / name)
    return scenario_ref, scenario, profile


def bind_corpus(archive, scenario, root):
    catalog = load_json(HERE / "catalog.json")
    entry = catalog["cases"].get(scenario["case_id"])
    if entry is None:
        raise InputError("scenario is not a registered RS06 case")
    path = entry["scenario"]
    if archive.files["scenario"] != file_ref(HERE, path):
        raise InputError(f"{scenario['case_id']} differs from frozen corpus bytes")
    for role in ("genesis", "public_config_projection"):
        ref = catalog[role]
        source = checked_ref(root, ref)
        archive.copy(role, ref["path"], source)
    return entry


def make_interface(archive):
    ref, scenario, profile = copy_inputs(
        archive, SAMPLES, SAMPLES / "scenario.synthetic.json", interface_only=True)
    original_order = archive.copy("synthetic_order", "inputs/order.synthetic.json",
                                  SAMPLES / "resume-order.synthetic.json")
    rows = decode(checked_ref(archive.root, original_order).read_bytes())["events"]
    for row in rows:
        for key in RAW_FIELDS:
            ref_value = row[key]
            if ref_value is not None and not (archive.root / ref_value["path"]).exists():
                source = checked_ref(SAMPLES, ref_value)
                archive.copy(f"sample_{len(archive.files)}", ref_value["path"], source)
        row["run_id"] = scenario["run_id"]  # Bind two independent interface shape fixtures.
    events = archive.put("events", "evidence/events.synthetic.jsonl",
                         b"".join(force.json_bytes(row) for row in rows))
    return ref, scenario, profile, events


def event_rows(path, allow_open_tail=False):
    with path.open("rb") as stream:
        for lineno, raw in enumerate(stream, 1):
            if not raw.endswith(b"\n"):
                if allow_open_tail:
                    break
                raise InputError(f"{path.name} has an open row at line {lineno}")
            yield lineno, raw, decode(raw)


def compare_events(first, second):
    from itertools import zip_longest

    def project(root, ref):
        verified = set()
        for lineno, _, row in event_rows(checked_ref(root, ref)):
            for field in RAW_FIELDS:
                source = row[field]
                if source is None:
                    continue
                identity = (source["path"], source["sha256"])
                if identity not in verified:
                    checked_ref(root, source)
                    verified.add(identity)
                row[field] = source["sha256"]
            yield lineno, row

    for left, right in zip_longest(project(*first), project(*second)):
        if left != right:
            return {"baseline": left, "paused": right}
    return None


def committed_prefix(root, input_path, run_id, max_events, allow_open_tail):
    """Return the last framed committed event and preserve any open tail separately."""
    source = archive_path(root, input_path)
    last, previous_seq, count, complete_bytes = None, -1, 0, 0
    over_limit = False
    for lineno, raw, row in event_rows(source, allow_open_tail):
        if lineno > max_events:
            over_limit = True
            break
        seq = row.get("seq")
        tick = row.get("delivery", {}).get("delivered_tick_us")
        if (set(row) != EVENT_FIELDS or type(row["schema_version"]) is not int or row["schema_version"] != 1
                or row["run_id"] != run_id or type(seq) is not int or not previous_seq < seq < 2**64
                or type(tick) is not int or not 0 <= tick < 2**64):
            raise InputError(f"event identity, seq or tick invalid at {input_path}:{lineno}")
        complete_bytes += len(raw)
        previous_seq, count = seq, lineno
        if row["outcome"] == "COMMITTED":
            last = {"seq": seq, "tick_us": tick, "reader": row["recipient"],
                    "public_key_us": row["public_key_us"], "replay_position": row["replay_position"],
                    "l1_position": row["l1_position"]}
    ref, original = framed_prefix(root, input_path, "evidence/events-complete-rows.jsonl", complete_bytes)
    return ref, count, last, original, over_limit


def framed_prefix(root, input_path, target_name, complete_bytes):
    source = archive_path(root, input_path)
    original = file_ref(root, input_path)
    if complete_bytes == source.stat().st_size:
        return original, None
    target = archive_path(root, target_name)
    target.parent.mkdir(exist_ok=True)
    with source.open("rb") as src, target.open("xb") as dst:
        left = complete_bytes
        while left:
            block = src.read(min(left, 1 << 20))
            if not block:
                raise InputError(f"{input_path} changed during prefix copy")
            dst.write(block)
            left -= len(block)
    return file_ref(root, target_name), original


def bind_partial_inputs(root, manifest, capture):
    sidecar = archive_path(root, NATIVE_FINAL_INPUTS)
    final = capture.get("final_inputs")
    if sidecar.is_file():
        side_ref = file_ref(root, NATIVE_FINAL_INPUTS)
        published = decode(sidecar.read_bytes())
        if final is not None and final != published:
            raise InputError("native Final input sidecar differs from terminal capture")
        final = published
        manifest["native_final_inputs"] = side_ref
    if final is not None:
        if not isinstance(final, dict) or set(final) != {"package_registry", "package_config"}:
            raise InputError("native Final inputs must bind both package roles")
        for ref in final.values():
            checked_ref(root, ref)
        manifest["final_inputs"] = final

    fault_ref = capture.get("fault_receipts")
    if fault_ref is not None:
        checked_ref(root, fault_ref)
    else:
        original = archive_path(root, FALLBACK_FAULTS)
        if original.is_file():
            complete = sum(len(raw) for _, raw, _ in event_rows(original, allow_open_tail=True))
            fault_ref, tail = framed_prefix(root, FALLBACK_FAULTS,
                                            "evidence/fault-receipts-complete-rows.jsonl", complete)
            if tail is not None:
                manifest["original_fault_receipts"] = tail
    if fault_ref is not None:
        manifest["fault_receipts"] = fault_ref
        manifest["fault_timing"] = bind_fault_timing(root, manifest)


def bind_boundary_receipts(root, manifest):
    plan = manifest.get("boundary_plan")
    if plan is None:
        return
    rule = decode(checked_ref(root, plan).read_bytes())["rule"]
    journal = archive_path(root, BOUNDARY_RECEIPTS)
    if not journal.is_file():
        manifest["pending"].append("native boundary selection receipts")
        return
    manifest["boundary_receipts_original"] = file_ref(root, BOUNDARY_RECEIPTS)
    complete, count = 0, 0
    held, released, missed = Counter(), Counter(), Counter()
    readers, windows = set(), set()
    for lineno, raw, row in event_rows(journal, allow_open_tail=True):
        if (type(row.get("schema_version")) is not int or row["schema_version"] != 1
                or row.get("run_id") != manifest["run_id"] or row.get("case_id") != manifest["case_id"]
                or row.get("plan") != plan or row.get("status") not in ("hit", "release", "miss")
                or type(row.get("tick_us")) is not int or not 0 <= row["tick_us"] <= manifest["end"]["hard_end_us"]):
            raise InputError(f"native boundary receipt binding differs at line {lineno}")
        status, reason = row["status"], row.get("reason")
        if status == "miss":
            missed[str(reason)] += 1
        elif status == "hit" and reason == "one_finalized_empty_heartbeat":
            windows.add((row["object"]["start_tick_us"], row["object"]["end_tick_us"]))
        elif status == "hit" and reason in ("original_tx_held", "named_reader_hold", "ordering_offer_kept_queued"):
            held[boundary_identity(row)] += 1
            if reason == "named_reader_hold":
                readers.add(row["object"]["reader"])
        elif status == "release" and reason == "same_object_reoffered":
            released[boundary_identity(row)] += 1
        else:
            raise InputError(f"unknown native boundary receipt disposition at line {lineno}")
        count += 1
        complete += len(raw)
    ref, tail = framed_prefix(root, BOUNDARY_RECEIPTS, "evidence/boundary-receipts-complete-rows.jsonl", complete)
    manifest["boundary_receipts"] = ref
    manifest["boundary_receipt_count"] = count
    manifest["boundary_receipt_misses"] = dict(missed)
    kind = rule["kind"]
    complete_rule = bool(held)
    if kind == "hold_resume_reader":
        complete_rule = rule["reader"] in readers
    if kind == "hold_accepted_da":
        complete_rule = set(rule["readers"]) == readers
    if kind == "heartbeat_windows":
        scenario = decode(checked_ref(root, manifest["scenario"]).read_bytes())
        edges = [batch["trigger"]["tick_us"] for batch in scenario["fault_batches"]
                 if batch["trigger"]["kind"] == "tick"
                 and batch["trigger"]["tick_us"] <= rule["sustained_from_us"]
                 and any(item["op"] == "espresso" for item in batch["operations"])]
        complete_rule = windows == set(zip(edges[1:-1:2], edges[2:-1:2], strict=True))
    manifest["boundary_receipts_complete"] = (
        tail is None and not missed and complete_rule and held == released
    )
    if not manifest["boundary_receipts_complete"]:
        manifest["pending"].append("boundary selection missed, did not release all original objects, or lacks coverage")


def boundary_identity(row):
    return force.json_bytes({key: value for key, value in row["object"].items()
                             if key not in ("reference_first_block", "actual_next_block", "actual_resume_anchor")})



def collect_capture(root, manifest):
    """Bind the native index when present and otherwise retain a framed raw prefix."""
    index_path = archive_path(root, RUNTIME_INDEX)
    capture = {}
    if index_path.is_file():
        manifest["runtime_capture"] = file_ref(root, RUNTIME_INDEX)
        capture = decode(index_path.read_bytes())
        if (type(capture.get("schema_version")) is not int or capture["schema_version"] != 1
                or capture.get("run_id") != manifest["run_id"]):
            raise InputError("runtime capture version or actual run ID differs")
    else:
        manifest["pending"].append("runtime/capture.json")
    runtime = manifest["runtime"]
    limited = runtime["wall_limited"] or runtime["disk_limited"] or manifest["termination"] == "truncated"
    can_complete = not limited and runtime["exit_code"] == 0 and capture.get("termination") == "complete"
    manifest["termination"] = "truncated" if limited or capture.get("termination") == "truncated" else "infrastructure_error"
    events = capture.get("events")
    if events is not None:
        source_name = checked_ref(root, events).relative_to(root).as_posix()
    else:
        source_name = FALLBACK_EVENTS
    if not archive_path(root, source_name).is_file():
        manifest["pending"].append("EventRecord JSONL")
        bind_partial_inputs(root, manifest, capture)
        bind_boundary_receipts(root, manifest)
        return
    manifest["events"] = file_ref(root, source_name)
    events, count, last, original, over_limit = committed_prefix(
        root, source_name, manifest["run_id"], manifest["limits"]["max_events"], allow_open_tail=not can_complete)
    manifest.update(events=events, event_count=count, last_committed_event=last, original_events=original)
    if over_limit:
        can_complete = False
        manifest["termination"] = "truncated"
        manifest["pending"].append("event count exceeds frozen profile cap")
    if last is not None:
        manifest["last_tick_us"] = last["tick_us"]
    if "last_tick_us" in capture:
        tick = capture["last_tick_us"]
        if (type(tick) is not int or not 0 <= tick <= manifest["end"]["hard_end_us"]
                or (last is not None and tick < last["tick_us"])):
            raise InputError("native committed stop tick disagrees with captured prefix")
        if not over_limit:
            manifest["last_tick_us"] = tick
    if over_limit:
        manifest["stop_reason"] = "event_limit"
    elif runtime["wall_limited"]:
        manifest["stop_reason"] = "wall_time_limit"
    elif runtime["disk_limited"]:
        manifest["stop_reason"] = "disk_free_floor"
    else:
        manifest["stop_reason"] = capture.get("stop_reason")
    manifest["positions"] = capture.get("last_public_positions")
    bind_partial_inputs(root, manifest, capture)
    bind_boundary_receipts(root, manifest)
    for item in ("native_roots", "final_inputs", "derivation_inputs"):
        if item not in capture and item not in manifest:
            manifest["pending"].append(f"runtime evidence adapter: {item}")
    for field in ("frozen_prefix", "calibration"):
        if field in capture:
            checked_ref(root, capture[field])
            manifest[field] = capture[field]
    for field in ("derivation_inputs", "pair_streams", "native_roots"):
        if field not in capture:
            continue
        refs = capture[field].values()
        if field == "native_roots":
            refs = (ref for record in refs for ref in record.values())
        for ref in refs:
            checked_ref(root, ref)
        manifest[field] = capture[field]
    actual_pause = capture.get("wall_pause_receipt")
    if actual_pause is not None:
        checked_ref(root, actual_pause)
        manifest["wall_pause_receipt"] = actual_pause
    if can_complete and (manifest["event_count"] > 0 and last and manifest["positions"] is not None
            and (manifest["end"]["stop"] != "at_hard_end" or manifest["last_tick_us"] == manifest["end"]["hard_end_us"])
            and manifest["stop_reason"] and (not manifest["fault_batch_count"] or manifest.get("fault_receipts"))
            and (manifest["end"]["freeze"]["kind"] == "none" or manifest.get("frozen_prefix"))
            and (not manifest.get("boundary_plan") or manifest.get("boundary_receipts_complete") is True)):
        manifest["termination"] = "complete"
    elif can_complete:
        manifest["termination"] = "truncated"
        manifest["pending"].append("committed endpoint, reader positions, fault receipts or frozen G prefix")


def bind_fault_timing(root, manifest):
    """Join scheduled triggers to native FaultReceipts without a protocol verdict."""
    scenario = decode(checked_ref(root, manifest["scenario"]).read_bytes())
    batches = {batch["id"]: batch for batch in scenario["fault_batches"]}
    receipts_ref = manifest["fault_receipts"]
    receipts = {}
    for _, _, row in event_rows(checked_ref(root, receipts_ref)):
        batch = batches.get(row.get("batch_id"))
        if (batch is None or row["run_id"] != manifest["run_id"] or row["trigger"] != batch["trigger"]
                or type(row["resolved_tick_us"]) is not int or row["resolved_tick_us"] < 0
                or row["status"] not in ("committed", "replay", "unhit", "rejected")):
            raise InputError("FaultReceipt does not bind a scheduled batch")
        for key in ("operations_ref", "hit_ref", "before_after_ref"):
            if row[key] is not None:
                checked_ref(root, row[key])
        if row["status"] != "replay":
            if row["batch_id"] in receipts:
                raise InputError(f"multiple original FaultReceipts for batch {row['batch_id']}")
            receipts[row["batch_id"]] = row
    lines = []
    for batch_id, batch in batches.items():
        trigger = batch["trigger"]
        row = receipts.get(batch_id)
        actual = row["resolved_tick_us"] if row is not None else None
        expected = trigger.get("tick_us")
        lines.append({"batch_id": batch_id, "planned_trigger": trigger, "expected_tick_us": expected,
                      "resolved_tick_us": actual, "deviation_us": actual - expected
                      if expected is not None and actual is not None else None,
                      "native_status": row["status"] if row is not None else "receipt_missing",
                      "is_protocol_verdict": False})
        if row is None:
            manifest["pending"].append(f"missing native fault receipt for batch {batch_id}")
    deck = root / "fault-timing.json"
    with deck.open("xb") as output:
        output.write(force.json_bytes(lines))
    return file_ref(root, deck.name)


def index_runtime(archive, manifest):
    root = archive.root
    prefixes = [root / name for name in ("runtime", "raw", "gfr-evidence") if (root / name).is_dir()]
    if not prefixes:
        return
    total = archive.used + sum(
        (root / f"runtime.{suffix}").stat().st_size
        for suffix in ("stdout", "stderr") if (root / f"runtime.{suffix}").is_file()
    )
    target = root / "runtime-files.jsonl"
    with target.open("xb") as out:
        for path in sorted(path for prefix in prefixes for path in prefix.rglob("*")):
            if path.is_symlink():
                raise InputError(f"runtime emitted a symlink: {path.relative_to(root)}")
            if path.is_dir():
                continue
            item = file_ref(root, path.relative_to(root).as_posix())
            item["size_bytes"] = path.stat().st_size
            total += item["size_bytes"]
            out.write(force.json_bytes(item))
    manifest["runtime_files"] = file_ref(root, target.name)
    manifest["indexed_payload_bytes"] = total
    if total > archive.limit:
        manifest["termination"] = "truncated"
        manifest["pending"].append("evidence volume exceeds profile cap")


def read_manifest(path, sha):
    if path.name != "manifest.json" or not valid_sha(sha) or force.hash_file(path) != sha:
        raise InputError(f"manifest does not match supplied pin: {path}")
    return decode(path.read_bytes())


def check_bundle(bundle, manifest_sha, report, scope, checker=CHECKER, helper=None):
    from subprocess import run
    import sys

    argv = [sys.executable, "-B", str(checker), "--bundle", str(bundle),
            "--manifest-sha256", manifest_sha, "--report", str(report), "--scope", scope]
    if helper:
        argv.extend(["--final-helper", str(helper[0]), "--final-helper-sha256", helper[1]])
    return run(argv, cwd=force.REPO, check=False).returncode
