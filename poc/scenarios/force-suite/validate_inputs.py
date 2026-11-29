#!/usr/bin/env python3
"""Validate split FS05 inputs and group the pinned long-run fault schedule."""

import argparse
from collections.abc import Callable
from hashlib import sha256
from itertools import groupby
import json
from pathlib import Path
import re
import stat
import subprocess
import sys

from jsonschema import Draft202012Validator, ValidationError, validators


HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
SCHEMA = HERE / "schema.json"
GENERATOR = HERE.parent / "force-long-run/make_schedule.py"
GENERATOR_HASH = "6fb9c8bae4a78e832ddccff3df3ca3b8f97dc85d088bcdcb46bb336cba5279c5"
SCHEDULE_HASH = "952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2"
ROLE_NAMES = ("registry", "public_config", "policy_history", "dep", "workload", "clock_and_links")
ZERO_HASH = "0" * 64


class InputError(ValueError):
    pass


def digest(data):
    return sha256(data).hexdigest()


def json_bytes(value):
    return (json.dumps(value, sort_keys=True, separators=(",", ":")) + "\n").encode("ascii")


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise InputError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def unsigned_integer(token):
    if token.startswith("-") or len(token) > 20 or int(token) >= 2**64:
        raise InputError(f"JSON integer outside u64: {token[:24]}")
    return int(token)


def reject_number(token):
    raise InputError(f"JSON number must use u64 integer syntax: {token[:24]}")


def parse_json(data, label):
    try:
        return json.loads(
            data.decode("utf-8"),
            object_pairs_hook=unique_object,
            parse_int=unsigned_integer,
            parse_float=reject_number,
            parse_constant=reject_number,
        )
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise InputError(f"{label}: {exc}") from exc


def anchored_pattern(validator, pattern, value, schema):
    # The shared patterns are anchored. Python's $ also matches before a trailing LF.
    if isinstance(value, str) and re.fullmatch(pattern, value) is None:
        yield ValidationError(f"{value!r} does not match {pattern!r}")


StrictValidator = validators.extend(Draft202012Validator, {"pattern": anchored_pattern})


def check_schema(schema, value, definition):
    validator = StrictValidator({"$defs": schema["$defs"], "$ref": f"#/$defs/{definition}"})
    error = next(validator.iter_errors(value), None)
    if error is not None:
        raise InputError(f"{definition} {error.json_path}: {error.message}")


def rooted_path(root, path):
    relative = Path(path)
    if relative.is_absolute() or ".." in relative.parts:
        raise InputError(f"path escapes {root}: {path}")
    try:
        target = (root / relative).resolve()
    except RuntimeError as exc:
        raise InputError(f"cannot resolve {path!r}: {exc}") from exc
    if not target.is_relative_to(root):
        raise InputError(f"path escapes {root}: {path}")
    return target


def regular_file(path):
    if not stat.S_ISREG(path.stat().st_mode):
        raise InputError(f"expected a regular file: {path}")
    return path


def reference_path(schema, root, reference):
    check_schema(schema, reference, "FileRef")
    return rooted_path(root, reference["path"])


def read_reference(schema, root, reference):
    path = reference_path(schema, root, reference)
    data = regular_file(path).read_bytes()
    if digest(data) != reference["sha256"]:
        raise InputError(f"SHA-256 mismatch for {reference['path']}")
    return data


def assemble(schema, profile, case):
    check_schema(schema, profile, "SuiteProfile")
    if not isinstance(case, dict) or "profile" in case:
        raise InputError("case must be a ScenarioInput object with its profile supplied separately")
    scenario = {**case, "profile": profile}
    check_schema(schema, scenario, "ScenarioInput")
    freeze = scenario["end"]["freeze"]
    hard_end = scenario["end"]["hard_end_us"]
    if freeze["kind"] == "none" and scenario["end"]["stop"] == "both_d_cover_frozen_prefix":
        raise InputError("both-D stop requires a freeze")
    if freeze["kind"] == "at_tick" and freeze["tick_us"] > hard_end:
        raise InputError("freeze tick is after hard end")
    if freeze["kind"] == "first_g_covering" and freeze["height"] > profile["limits"]["dep_through_height"]:
        raise InputError("freeze height exceeds declared DEP coverage")
    return scenario


def operation_target(operation):
    op = operation["op"]
    if op in ("reachability", "participation", "production", "publication"):
        return op, operation["region"]
    if op == "reader_material":
        return op, operation["reader"], operation["stream"], operation["object_key"]
    if op == "service":
        return op, operation["service"]
    return op, operation["lane"]


def long_batches(scenario, data):
    schedule = scenario["schedule"]
    if schedule["file"]["sha256"] != SCHEDULE_HASH or digest(data) != SCHEDULE_HASH:
        raise InputError("expected the pinned force-long-v1 schedule bytes")
    if scenario["seeds"] != {"fault": 20261128, "scheduler": 42, "workload": 42}:
        raise InputError("force-long-v1 requires fault/scheduler/workload seeds 20261128/42/42")
    if digest(GENERATOR.read_bytes()) != GENERATOR_HASH:
        raise InputError("pinned force-long-v1 generator SHA-256 mismatch")
    regenerated = subprocess.run(
        [sys.executable, "-I", "-B", str(GENERATOR), "--seed", str(scenario["seeds"]["fault"])],
        capture_output=True, check=True,
    ).stdout
    if regenerated != data:
        raise InputError("force-long-v1 regeneration differs from the original bytes")

    header, *rows = (parse_json(line, "force-long-v1") for line in data.splitlines())
    expected_end = {
        "freeze": {"kind": "at_tick", "tick_us": header["active_until_us"]},
        "stop": "at_hard_end",
        "hard_end_us": header["drain_until_us"],
    }
    if scenario["end"] != expected_end:
        raise InputError("force-long-v1 requires the 1800 s freeze and 1860 s hard end")
    if header["fault_seed"] != scenario["seeds"]["fault"] or header["initial_masks"] != [31, 31, 31]:
        raise InputError("force-long-v1 header seed or initial masks mismatch")
    for field, minimum in (("dep_through_height", 2048), ("l1_through_block", 1024), ("payer_initial_balance", 10000)):
        if scenario["profile"]["limits"][field] < minimum:
            raise InputError(f"force-long-v1 requires {field} >= {minimum}")

    grouped = []
    for tick, group in groupby(enumerate(rows, 1), key=lambda item: item[1]["tick_us"]):
        source_lines = []
        operations = []
        for line, row in group:
            source_lines.append(line)
            for op in ("reachability", "participation"):
                operations.append({"op": op, "region": row["region"], "mask": row["online_mask"]})
        batch = {"batch_id": source_lines[0], "tick_us": tick, "operations": operations}
        grouped.append({"batch": batch, "source_data_lines": source_lines})
    if len(rows) != 60 or len(grouped) != 54:
        raise InputError("force-long-v1 requires 60 data rows grouped into 54 atomic batches")
    return grouped


def fault_plan(scenario, schedule_bytes=None):
    records = [{"batch": batch, "source_data_lines": []} for batch in scenario["fault_batches"]]
    if scenario["schedule"] is not None:
        records.extend(long_batches(scenario, schedule_bytes))

    batch_ids = set()
    ticks = set()
    hard_end = scenario["end"]["hard_end_us"]
    for record in records:
        batch = record["batch"]
        batch_id, tick = batch["batch_id"], batch["tick_us"]
        if batch_id in batch_ids:
            raise InputError(f"duplicate fault batch ID {batch_id}")
        if tick in ticks:
            raise InputError(f"tick {tick} must have one atomic fault batch")
        if tick > hard_end:
            raise InputError(f"fault tick {tick} is after hard end {hard_end}")
        batch_ids.add(batch_id)
        ticks.add(tick)
        targets = [operation_target(op) for op in batch["operations"]]
        if len(targets) != len(set(targets)):
            raise InputError(f"batch {batch_id} writes one fault target more than once")
    return sorted(records, key=lambda record: record["batch"]["tick_us"])


def input_references(scenario):
    refs = {role: scenario["profile"][role] for role in ROLE_NAMES}
    if scenario["schedule"] is not None:
        refs["schedule"] = scenario["schedule"]["file"]
    return refs


def load_references(schema, scenario, root, structure_only, consume: Callable, before_read=None):
    if scenario["provenance"] == "synthetic" and not structure_only:
        raise InputError("synthetic scenario requires --structure-only")
    for role, reference in input_references(scenario).items():
        path = reference_path(schema, root, reference)
        if reference["sha256"] == ZERO_HASH:
            if role == "schedule" or not structure_only:
                raise InputError(f"{role}: zero SHA-256 placeholder requires an actual reference")
            consume(role, reference, path, None)
        else:
            try:
                if before_read is not None:
                    before_read(role, regular_file(path).stat().st_size)
                raw = read_reference(schema, root, reference)
            except OSError as exc:
                raise InputError(f"{role}: {exc}") from exc
            consume(role, reference, path, raw)


def add_input_arguments(parser):
    parser.add_argument("--profile", required=True, type=Path)
    parser.add_argument("--case", required=True, type=Path)
    parser.add_argument("--input-root", required=True, type=Path)
    parser.add_argument("--structure-only", action="store_true")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_input_arguments(parser)
    args = parser.parse_args()
    try:
        schema = parse_json(SCHEMA.read_bytes(), str(SCHEMA))
        profile = parse_json(regular_file(args.profile).read_bytes(), str(args.profile))
        case = parse_json(regular_file(args.case).read_bytes(), str(args.case))
        scenario = assemble(schema, profile, case)
        refs = {}

        def collect(role, reference, path, raw):
            refs[role] = raw if role == "schedule" else raw is not None

        root = args.input_root.resolve(strict=True)
        if not root.is_dir():
            raise InputError("--input-root must be a directory")
        load_references(schema, scenario, root, args.structure_only, collect)
        plan = fault_plan(scenario, refs.get("schedule"))
        result = {
            "status": "VALID_STRUCTURE",
            "execution": "NOT_RUN",
            "suite_verdict": "INCONCLUSIVE",
            "scenario_sha256": digest(json_bytes(scenario)),
            "fault_batch_count": len(plan),
            "placeholder_roles": [role for role in ROLE_NAMES if refs[role] is False],
            "role_codecs_verified": False,
        }
        sys.stdout.buffer.write(json_bytes(result))
    except (InputError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
        parser.exit(2, f"REJECT: {exc}\n")


if __name__ == "__main__":
    main()
