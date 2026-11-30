"""Project the two retired cases out of current short acceptance, retaining old seals."""

import argparse
import ast
from collections import Counter
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

from review_matrix import bind_report, fingerprint, receipt, timestamp, write


RETIRED = {"E2-one-signer", "E2-one-offline"}
CORPUS = "poc/scenarios/resume-suite/"


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def source_json(path):
    raw = path.read_bytes()
    return json.loads(raw), {"path": str(path), "sha256": sha(raw)}


def git(checkout, *args):
    return subprocess.check_output(["git", "-C", str(checkout), *args])


def n64_required(checkout, revision):
    def source(name):
        return ast.parse(git(checkout, "show", f"{revision}:{CORPUS}{name}"))

    def assignment(module, name):
        return next(node.value for node in module.body if isinstance(node, ast.Assign)
                    and any(isinstance(target, ast.Name) and target.id == name for target in node.targets))

    builder = source("prepare_inputs.py")
    gate = assignment(source("run.py"), "SHORT_REQUIRED")
    names = set()
    for entry in gate.elts:
        if isinstance(entry, ast.Starred):
            names.update(ast.literal_eval(assignment(builder, entry.value.id)))
        else:
            names.add(ast.literal_eval(entry))
    return names


def inspect(args):
    revision = git(args.checkout, "rev-parse", f"{args.policy_commit}^{{commit}}").decode().strip()
    parent = git(args.checkout, "rev-parse", f"{revision}^").decode().strip()
    previous_catalog = json.loads(git(args.checkout, "show", f"{parent}:{CORPUS}catalog.json"))["cases"]
    catalog_raw = git(args.checkout, "show", f"{revision}:{CORPUS}catalog.json")
    catalog = json.loads(catalog_raw)["cases"]
    files = git(args.checkout, "ls-tree", "-r", "--name-only", revision, CORPUS + "cases").decode().splitlines()
    if (set(previous_catalog) - set(catalog) != RETIRED or set(catalog) - set(previous_catalog)
            or any(previous_catalog[name] != item for name, item in catalog.items())
            or any(CORPUS + f"cases/{name}.json" in files for name in RETIRED)):
        raise ValueError("policy commit must remove exactly the two retired cases and their original inputs")

    root = args.job / "rs06"
    full_root = root / "b813a51-short-matrix"
    split_root = root / "e461f90-independent-short-matrix"
    old, old_ref = source_json(full_root / "queue-before-withdrawal.json")
    split, split_ref = source_json(split_root / "queue-before-withdrawal.json")
    active, active_ref = source_json(full_root / "queue.json")
    active_split, active_split_ref = source_json(split_root / "queue.json")
    old_order = [row["case_id"] for row in old["ordered_cases"]]
    admitted = [row["case_id"] for row in split["ordered_cases"]]
    held = split["held_cases"]
    if (admitted[13:15] != ["E2-one-signer", "E2-one-offline"] or len(old_order) != 39
            or len(admitted) != 21 or len(held) != 18 or not RETIRED <= set(admitted)
            or set(admitted) & set(held) or set(admitted) | set(held) != set(old_order)):
        raise ValueError("original 39-case queue and 21/18 partition do not support this scope change")
    ordered = [name for name in old_order if name not in RETIRED]
    eligible = [name for name in admitted if name not in RETIRED]
    if ([row["case_id"] for row in active["ordered_cases"]] != ordered
            or [row["case_id"] for row in active_split["ordered_cases"]] != eligible
            or active_split["held_cases"] != held):
        raise ValueError("effective queues change the order or cases beyond the retirement")
    for plan in (old, split, active, active_split):
        card, card_ref = source_json(Path(plan["review_card"]["path"]))
        card_order = [row["case_id"] for row in plan["ordered_cases"]]
        if card_ref != plan["review_card"] or card["ordered_remaining_cases"] != card_order:
            raise ValueError("effective review card is not bound to its queue")
    gate = n64_required(args.checkout, revision)
    if (gate != n64_required(args.checkout, parent) - RETIRED or gate & RETIRED
            or not set(ordered) <= catalog.keys() or not gate <= catalog.keys()):
        raise ValueError("short acceptance or the N64 gate changed outside the authorized retirement")

    boundary_path = Path(__file__).resolve().parents[1] / "boundary-coverage.json"
    boundary, boundary_ref = source_json(boundary_path)
    arms = [arm for case in boundary["matrix"] for arm in case["arms"]]
    if any(name in json.dumps(arms, ensure_ascii=False) for name in RETIRED):
        raise ValueError("retired cases occur in the independent T/X arm ledger")
    return {
        "policy_commit": revision, "previous_policy_commit": parent, "catalog_sha256": sha(catalog_raw),
        "archived_full_queue": old_ref, "archived_split_queue": split_ref,
        "active_full_queue": active_ref, "active_split_queue": active_split_ref,
        "retired_end_to_end": admitted[13:15],
        "counts": {"catalog_cases": len(catalog), "corpus_case_files": len(files),
                   "remaining_short": len(ordered), "non_b1_dependency": len(eligible), "b1_dependency": len(held)},
        "ordered_remaining_short": ordered, "ordered_non_b1_dependency": eligible, "ordered_b1_dependency": held,
        "n64": {"required_short_acceptance": sorted(gate), "requires_e2_pause_pair": True,
                "formal_admission": "HELD"},
        "boundary_coverage": {"arm_count": len(arms), "source": boundary_ref},
        "argv": sys.argv,
    }


def observe(job, scope):
    queue_root = job / "rs06/e461f90-independent-short-matrix"
    state, state_ref = source_json(queue_root / "state.json")
    plan, plan_ref = source_json(queue_root / "queue.json")
    owner = plan["independent_checker"]
    checker_checkout = Path(owner["checkout"])
    if (plan_ref != scope["active_split_queue"] or state["candidate_commit"] != plan["candidate_commit"]
            or git(checker_checkout,"rev-parse","HEAD").decode().strip() != owner["revision"]
            or fingerprint(checker_checkout / "poc/verification/resume-suite/check.py") != owner["module_sha256"]):
        raise ValueError("active queue, candidate or independent checker changed")
    current = state["current"] or {}
    cases = {}
    for row in plan["ordered_cases"]:
        name = row["case_id"]
        result = state["results"].get(name)
        hold = state["hold_groups"].get("all") or state["hold_groups"].get(row["group"])
        if result is None:
            cases[name] = {"status": "RUNNING" if current.get("case") == name else "HELD" if hold else "NOT_RUN",
                           "hold": hold}
            continue
        entry = {"status": result["status"], "attempt": result["attempt"],
                 "pending": result.get("pending", []), "issue": result.get("issue")}
        try:
            attempt = Path(result["attempt"]).resolve(strict=True)
            manifest, pin = receipt(attempt)
            if (not attempt.is_relative_to(queue_root / "attempts") or manifest["case_id"] != name
                    or manifest["candidate_commit"] != plan["candidate_commit"] or manifest["run_id"] != row["run_id"]
                    or result["manifest"] != {"path": str(attempt / "manifest.json"), "sha256": pin}):
                raise ValueError("actual attempt differs from the active case and manifest seal")
            entry["manifest_sha256"] = pin
            if (manifest["scenario"]["sha256"] != row["scenario"]["sha256"]
                    or manifest["profile"]["sha256"] != row["profile"]["sha256"]
                    or manifest["binary_sha256"]["m1-smoke"] != plan["binary"]["sha256"]
                    or manifest["files"]["review_card"]["sha256"] != plan["review_card"]["sha256"]):
                raise ValueError("actual short case inputs differ from the effective review card")
            for label, record, checker, revision in (
                    ("runner", result.get("card_checker"), plan["card_checker_sha256"], plan["candidate_commit"]),
                    ("independent", result.get("independent_checker"), owner["module_sha256"], owner["revision"])):
                if record is None:
                    continue
                ref = record["report"]
                path = Path(ref["path"])
                report = bind_report(path, manifest, pin, checker)
                if report is None or report["sha256"] != ref["sha256"] or report["checker_commit"] != revision:
                    raise ValueError(f"{label} report differs from the bound original")
                entry[label] = report
            independent = entry.get("independent")
            if result["status"] == "PASS" and (not independent or independent["status"] != "PASS"
                    or manifest["termination"] != "complete" or independent["layer"] != row["layer"]):
                raise ValueError("active PASS lacks a complete sealed independent result at the required layer")
        except (KeyError, OSError, TypeError, ValueError) as error:
            entry["status"] = "INCONCLUSIVE"
            entry["intake_gap"] = str(error)
        cases[name] = entry
    return {"scope_commit": scope["policy_commit"], "candidate_commit": plan["candidate_commit"],
            "checker_sha256": owner["module_sha256"], "state": state_ref, "queue_phase": state["phase"],
            "cases": cases, "case_status_counts": dict(Counter(item["status"] for item in cases.values())),
            "held_b1_dependency": scope["ordered_b1_dependency"],
            "retired_historical_only": scope["retired_end_to_end"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--checkout", type=Path, required=True)
    parser.add_argument("--policy-commit", required=True)
    parser.add_argument("--job", type=Path, required=True)
    parser.add_argument("--watch-output", type=Path)
    args = parser.parse_args()
    scope = inspect(args)
    if args.watch_output is None:
        print(json.dumps(scope, ensure_ascii=False, indent=2))
        return
    previous, published = None, 0
    while True:
        snapshot = observe(args.job, scope)
        if snapshot != previous:
            write(args.watch_output / "matrix-index.json", {"updated_utc": timestamp(), **snapshot})
            previous = snapshot
        if time.monotonic() - published >= 1_200 or snapshot["queue_phase"] == "COMPLETE":
            write(args.watch_output / "coordinator-merge.json", {"updated_utc": timestamp(), **snapshot})
            published = time.monotonic()
        if snapshot["queue_phase"] == "COMPLETE":
            break
        time.sleep(20)


if __name__ == "__main__":
    main()
