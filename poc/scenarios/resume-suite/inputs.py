"""Validate frozen v1 scenarios, role byte bindings and RS06 material limits."""

import argparse
import json
from pathlib import Path
import sys

from force_tools import runner as force
from prepare_inputs import HERE
from schedule import END_US, FREEZE_US, SCHEDULE, SEEDS, check_published_schedule

from validate_inputs import InputError, StrictValidator, check_schema, parse_json, read_reference, reject_number, unique_object

sys.path.append(str(force.REPO / "poc/verification/m1-gfr-replay"))
from wire import decode_config, decode_dep, decode_l1, domain_hash

SCHEMA = HERE / "schema.json"


def load_json(path):
    return parse_json(force.regular_file(path).read_bytes(), str(path))


def validate_profile(profile, materials):
    window, expiry = profile["sequence_window_blocks"], profile["expire_us"]
    limits = profile["limits"]
    if (window, expiry) not in ((28, 12_000_000), (28, 30_000_000), (64, 30_000_000)):
        raise InputError("unsupported window/expiry combination")
    dep_min, l1_min = (160, 100) if window == 28 else (2048, 1024)
    if min(limits["max_events"], limits["max_evidence_bytes"]) <= 0:
        raise InputError("event and byte limits must be positive")
    if limits["dep_through_height"] < dep_min or limits["l1_through_block"] < l1_min:
        raise InputError("declared DEP or L1 coverage below the frozen minimum")

    config = decode_config(materials["public_config"], "public_config")
    if config["ref"] != profile["config_ref"]:
        raise InputError("public_config config_ref differs from Profile")
    if (config["chain_id"], config["genesis"]["height"], config["genesis"]["origin"],
            config["genesis"]["timestamp_us"], config["l2_slot_us"], config["l1_block_us"],
            config["t_dep_us"], config["t_drift_us"]) != (
                31337, 0, 3, 10_000_000, 1_000_000, 2_000_000, 5_000_000, 15_000_000):
        raise InputError("public config parameters differ from frozen P0")
    for role, key, domain in (
        ("registry", "registry_hash", "PoC/Registry/v1"),
        ("dep", "dep_fixture_hash", "PoC/DepFixture/v1"),
        ("l1_headers", "l1_fixture_hash", "PoC/L1Fixture/v1"),
    ):
        if domain_hash(domain, materials[role]) != config[key]:
            raise InputError(f"{role} domain commitment differs from native config")
    deposits = decode_dep(materials["dep"], "dep")
    l1 = decode_l1(materials["l1_headers"], "l1_headers")
    if len(deposits) != limits["dep_through_height"] or any(
        height != index or not credits for index, (height, credits) in enumerate(deposits.items(), 1)
    ):
        raise InputError("DEP rows must cover the declared interval with a deposit at each height")
    if len(l1) != limits["l1_through_block"] + 1 or any(
        row["timestamp_s"] != 2 * b or row["finalized_us"] != 2_000_000 * b + 1_500_000
        for b, row in enumerate(l1)
    ):
        raise InputError("L1 fixture coverage, slot, or finalization differs")
    clock = json.loads(materials["clock_and_links"], object_pairs_hook=unique_object,
                       parse_float=reject_number, parse_constant=reject_number)
    expected_clock = {
        "format": "force-clock-links-v1", "replica_offsets_us": [-1000, -500, 0, 500, 1000] * 3,
        "rpc_one_way_us": 250, "replica_refresh_us": 80_000, "replica_lease_us": 180_000,
        "public_reader_delivery_us": profile["reader_delays_us"]["gfr"],
        "delivery_reader_delivery_us": profile["reader_delays_us"]["d"],
        "signer_reader_delivery_us": profile["reader_delays_us"]["signer"],
        "region_link_us": 4_000, "publisher_link_us": 5_000,
        "espresso_heartbeat_us": 250_000, "espresso_finalize_us": 1_000,
        "probe_round_us": 1_000_000, "probe_response_us": 10_000, "probe_close_us": 300_000,
        "governance_poll_us": 100_000, "l1_finality_us": 1_500_000,
    }
    if any(force.json_bytes(clock.get(key)) != force.json_bytes(value) for key, value in expected_clock.items()):
        raise InputError("clock/link parameters disagree with frozen profile")
    workload = parse_json(materials["workload"], "workload")
    if (workload["rule"] != "p0-transfer-1-plus-seed-plus-height-mod-3-v1"
            or any(type(workload[key]) is not int or workload[key] != value for key, value in (
                ("seed", 42), ("payer", 1), ("payee", 2)
            )) or type(workload["initial_balance"]) is not int or workload["initial_balance"] < 3 * len(deposits)):
        raise InputError("workload lacks the frozen transfer rule or funded payer")
    policy = parse_json(materials["policy_history"], "policy_history")
    if force.json_bytes(policy) != force.json_bytes({
        "format": "resume-genesis-policy-v1",
        "initial": {"branch": 0, "administrative_mask": 7, "enabled_mask": 7, "order": [0, 1, 2], "floor": 3},
        "resume_region_order": [2, 0, 1],
    }):
        raise InputError("wrong initial or recovery policy")


def operation_target(op):
    fields = {
        "espresso": (), "service": ("role",), "withhold": ("reader", "stream", "object_key"),
        "worker_material": ("pid", "object_key"), "signer": ("signer",), "reachability": ("region",),
        "participation": ("region",), "lose_broadcast_reply": ("lane",),
    }
    return (op["op"], *(op[key] for key in fields[op["op"]]))


def validate_schedule(scenario, profile):
    end = scenario["end"]
    hard = end["hard_end_us"]
    freeze = end["freeze"]
    if hard == 0 or (profile["sequence_window_blocks"] == 28 and (
        hard > 160_000_000 or profile["limits"]["max_events"] > 1_000_000
    )):
        raise InputError("hard stop or N28 event limit differs from frozen bounds")
    if freeze["kind"] == "tick" and freeze["tick_us"] > hard:
        raise InputError("freeze tick is beyond hard stop")
    if freeze["kind"] == "first_g_covering" and not (
        0 < freeze["height"] <= profile["limits"]["dep_through_height"]
    ):
        raise InputError("freeze height outside DEP bounds")
    if end["stop"] == "both_d_verify_next_regular":
        if freeze["kind"] != "none" or profile["sequence_window_blocks"] != 28:
            raise InputError("next regular stop requires N28 and freeze=none")
    elif freeze["kind"] == "none" and end["stop"] != "at_hard_end":
        raise InputError("prefix stop requires a freeze")

    previous = -1
    ids, destinations = set(), set()
    for batch in scenario["fault_batches"]:
        trigger = batch["trigger"]
        start = trigger["tick_us"] if trigger["kind"] == "tick" else trigger["armed_tick_us"]
        if batch["id"] == 0 or batch["id"] in ids or not previous <= start <= hard:
            raise InputError(f"invalid id or trigger order/range at batch {batch['id']}")
        if trigger["kind"] == "publisher_before_submit" and (
            not 0 < trigger["height"] <= profile["limits"]["dep_through_height"]
            or not start <= trigger["deadline_tick_us"] <= hard
        ):
            raise InputError("Publisher arm height or deadline out of bounds")
        for op in batch["operations"]:
            key = (tuple(sorted(trigger.items())), operation_target(op))
            if key in destinations:
                raise InputError(f"conflicting operations at batch {batch['id']}")
            destinations.add(key)
        ids.add(batch["id"])
        previous = start

    if scenario["schedule_id"] == SCHEDULE:
        check_published_schedule(scenario["fault_batches"])
        if (profile["sequence_window_blocks"], hard, freeze, end["stop"], scenario["seeds"]) != (
            64, END_US, {"kind": "tick", "tick_us": FREEZE_US}, "at_hard_end", SEEDS
        ):
            raise InputError("resume-long-v2 profile, seeds or freeze/drain endpoint differs")


def validate(root, scenario_path, *, interface_only=False):
    root = root.resolve(strict=True)
    candidate = scenario_path.resolve(strict=True)
    if not candidate.is_relative_to(root):
        raise InputError("scenario is outside input root")
    schema = load_json(SCHEMA)
    scenario_raw = force.regular_file(candidate).read_bytes()
    scenario = parse_json(scenario_raw, str(candidate))
    error = next(StrictValidator(schema).iter_errors(scenario), None)
    if error is not None:
        raise InputError(f"Scenario {error.json_path}: {error.message}")
    if type(scenario["schema_version"]) is not int:
        raise InputError("schema_version must be an integer")
    profile_raw = read_reference(schema, root, scenario["profile"])
    profile = parse_json(profile_raw, scenario["profile"]["path"])
    check_schema(schema, profile, "Profile")
    if type(profile["profile_version"]) is not int:
        raise InputError("profile_version must be an integer")
    materials = {role: read_reference(schema, root, ref) for role, ref in profile["materials"].items()}
    validate_schedule(scenario, profile)
    if not interface_only:
        validate_profile(profile, materials)
    return scenario, scenario_raw, profile, profile_raw, materials


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input-root", type=Path, default=HERE)
    parser.add_argument("scenario", nargs="*", type=Path, help="default: all first-party cases")
    args = parser.parse_args()
    paths = args.scenario or sorted((args.input_root / "cases").glob("*.json"))
    if not paths:
        parser.error("no scenarios to validate")
    try:
        for path in paths:
            scenario, raw, profile, _, _ = validate(args.input_root, path)
            print(f"{scenario['case_id']} {profile['profile_id']} {force.digest(raw)} PREPARED NOT_RUN")
    except (ValueError, OSError, RuntimeError) as exc:
        parser.exit(2, f"invalid input: {exc}\n")


if __name__ == "__main__":
    main()
