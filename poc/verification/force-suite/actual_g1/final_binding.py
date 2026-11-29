"""Admission of one sealed attempt of the approved final-capacity suite."""
from itertools import groupby
from pathlib import Path

from common import Missing, need, read
from evidence import FIXED_SCHEDULE, HASH

DATA = Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128")
POLICIES = DATA / "fs04/final-suite/registrations"
CAPACITY = DATA / "fs01/final-capacity/handoff.json"
CAPACITY_SHA = "255de5606e91e81f842abf73125880869db1fcbeee52b3339a5e96bcf697874d"
FINAL_RECORD = DATA / "fs04/actual-g1-009/final-builder-01/build-record.json"
FINAL_RECORD_HASH = "1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c"
CASE_HASHES = {
    "K1": "f4919543a0cccb9d5cddbdac411821879095616fe8b1d4443515c1fdadc21ef4",
    "K2": "5f3d0033e15eaf9f4a15286bd24985430bfcd43f9d9a1115b0b9506b2056a9a7",
    "K3": "8e8f09ebbfd7d45e1f527336fb91640c6da6970c46096666aea475e769ce6bc3",
    "K4": "021039a9395d8b9b30bb05738a0a5f1f9c181b66a3720dac97dc831f673df92d",
    "long": "f961d7f3dc9b50a85d677dafb2cce268a250126a5d2c945cb01a72d067e414ce",
}


def checked(ref, path):
    need(isinstance(ref, dict) and ref.get("path") == str(path) and path.is_absolute() and path == path.resolve()
         and isinstance(ref.get("sha256"), str) and HASH.fullmatch(ref["sha256"]), "invalid final suite source pin")
    blob = read(path)
    need(blob.sha256 == ref["sha256"] and len(blob.raw) == ref.get("bytes", len(blob.raw)),
         "final suite source digest/size", blob)
    return blob


def approved(archive, bundle, external_sha):
    """The caller pins an FS04 admission; no manifest may authorize its own input."""
    need(isinstance(external_sha, str) and HASH.fullmatch(external_sha), "expected trusted input policy SHA-256")
    need(archive.overlay is None and archive.root.is_relative_to(DATA / "fs05"), "expected original FS05 final suite archive")
    path = POLICIES / f"{bundle.sha256}.json"
    source = checked({"path":str(path), "sha256":external_sha}, path)
    pins = source.json()
    need(pins.get("version") == "fs04-final-suite-input-v1" and pins.get("final_suite") is True
         and pins.get("case_id") in CASE_HASHES and pins.get("variant") in ("baseline", "pause")
         and (pins["variant"] == "baseline" or pins["case_id"] in ("K2", "long")),
         "unsupported final suite case/variant", source)
    need(len(pins["input_files"]) == 2 and pins["input_files"][0] == {
        "path":str(bundle.path), "sha256":bundle.sha256, "bytes":len(bundle.raw)}
        and pins["input_files"][1]["path"] == str(archive.root/"manifest.json"),
        "final registration selects a different archive", source)
    capacity = checked(pins["capacity_handoff"], CAPACITY)
    need(capacity.sha256 == CAPACITY_SHA, "unapproved final capacity handoff", source)
    validate_release(pins, capacity.json(), source)
    need(pins["case_sha256"] == CASE_HASHES[pins["case_id"]]
         and pins["final_build_record"] == {"path":str(FINAL_RECORD),"sha256":FINAL_RECORD_HASH},
         "final case/Final executable policy", source)
    return source


def validate_release(pins, capacity, loc):
    need(capacity["status"] == "FINAL_CAPACITY_COMPONENT_ACCEPTED" and capacity["checkout_clean_at_seal"] is True
         and capacity["candidate"] == pins["producer_candidate"] and capacity["binary"] == capacity["release_binary"]
         and capacity["binary"]["sha256"] == pins["producer_binary_sha256"],
         "registered final producer or released binary differs from the approved capacity handoff", loc)
    recipe = pins["recipe"]
    expected = {str(CAPACITY): CAPACITY_SHA, capacity["producer_recipe"]["path"]: capacity["producer_recipe"]["sha256"]}
    need(recipe["path"] in expected and recipe["sha256"] == expected[recipe["path"]],
         "registered runner recipe differs from approved final release", loc)
    checked(recipe, Path(recipe["path"]))


def validate_original(archive, pins, manifest, outer, files, scenario):
    need(files["case"]["sha256"] == CASE_HASHES[pins["case_id"]] and
         files["binary"]["sha256"] == outer["binary"]["actual_sha256"] == pins["producer_binary_sha256"]
         and outer["binary"]["expected_sha256"] == pins["producer_binary_sha256"], "final case or binary bytes")
    case = archive.ref(files["case"]).json()
    need(scenario == {**case, "profile": scenario["profile"]}, "assembled final scenario differs from pinned original case")
    capacity = checked(pins["capacity_handoff"], CAPACITY).json()
    released = {item["runner_archive_path"]: item["sha256"] for item in capacity["runtime_dependencies"]}
    used = {item["path"]: item["sha256"] for role, item in files.items() if role == "binary" or role.startswith("binary_")}
    inputs = capacity["input_bindings"]
    need(len(released) == 19 and used == released and files["profile"]["sha256"] == inputs["profile"]["sha256"]
         and all(files[k]["sha256"] == v["sha256"] for k, v in inputs["prepared_roles"].items()),
         "sealed runtime tools or input roles differ from final release")
    pause = {"duration_us":650000, "grant_boundary":"before-first-controlled-grant"} if pins["variant"] == "pause" else None
    need(manifest["wall_pause"] == pause and manifest["seeds"] == {"fault":20261128,"scheduler":42,"workload":42},
         "final suite seed or pause boundary")
    if pause:
        paired = archive.ref(files["paired_manifest"])
        baseline = paired.json()
        need(paired.sha256 == pins["paired_baseline_outer_sha256"] and baseline["execution"] == "COMPLETED"
             and baseline["requested_candidate"] == pins["producer_candidate"]
             and baseline["run_id"] == manifest["run_id"] and baseline["wall_pause"] is None
             and baseline["case_id"] == pins["case_id"], "paired baseline is not the accepted plain attempt", paired)
    else:
        need("paired_manifest" not in files, "unexpected baseline pairing input")


def expected_faults(archive, bundle, scenario, files, outer):
    plan = [{"batch":batch,"source_data_lines":[]} for batch in scenario["fault_batches"]]
    if scenario["case_id"] == "long":
        material = archive.ref(files["schedule"])
        ref = scenario["schedule"]["file"]
        need(scenario["schedule"]["format"] == "force-long-v1" and material.sha256 == ref["sha256"] == FIXED_SCHEDULE
             and outer["references"]["schedule"]["archived"] == files["schedule"] and
             outer["references"]["schedule"]["declared"] == ref, "long schedule SHA-256/role", material)
        from common import json_value
        header, *rows = (json_value(line) for line in material.raw.splitlines())
        need(header["fault_seed"] == 20261128 and header["initial_masks"] == [31,31,31]
             and header["active_until_us"] == 1800000000 and header["drain_until_us"] == 1860000000
             and len(rows) == 60 and not plan, "fixed long schedule size, seeds, endpoints", material)
        for tick, group in groupby(enumerate(rows,1), key=lambda pair:pair[1]["tick_us"]):
            items = list(group)
            plan.append({"batch":{"batch_id":items[0][0],"tick_us":tick,"operations":[
                {"op":op,"region":row["region"],"mask":row["online_mask"]} for _,row in items
                for op in ("reachability","participation")]}, "source_data_lines":[i for i,_ in items]})
        need(len(plan) == 54, "fixed long schedule requires 54 physical atomic ticks", material)
    plan_file = archive.ref(files["fault_plan"])
    need(plan_file.json() == plan and outer["fault_batch_count"] == len(plan), "pinned original fault plan and grouped schedule", plan_file)
    return [item["batch"] for item in plan]
