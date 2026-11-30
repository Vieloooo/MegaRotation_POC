"""Offline entry point for the RS05 checker candidate."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

from jsonschema import ValidationError

from archive import Archive, HERE, HASH, NEXT_REGULAR_STOP, REPO, decode, digest, event_row, scenario_files, uint
from authorization import verify_releases
from batch_evidence import verify_batches
from capture_adapter import archived_component
from case_replay import verify_g
from replay import compare_g_anchors, final_and_public, positioned_g, public_inputs, replay_d
from regular_stop import verify_stop
from rules import Results, governance_checks, issue, ordered_public
from suite import DIRECTED_T11, Case, capture, directed_t11, faults, recovery_stop_case, scenario_boundary
from suite import terminal, wall_pair, zero_signatures

EXPECTATIONS = "051f1867ad92ead813f64b30ce45e0b4e54ab656"
SPEC = "c8a923427f7778fef7885f4af2cc53f73ab308aa"
COMMIT = re.compile(r"[0-9a-f]{40}")
ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError, AssertionError)


def evidence_events(archive, event_blob, run_id, results):
    seen, events = {}, []
    last_seq = -1
    for number, line in enumerate(event_blob.raw.splitlines(), 1):
        loc = event_blob.loc(f"line {number}")
        try:
            row = decode(line)
            event = event_row(row, run_id, loc)
            if row["seq"] <= last_seq:
                raise ValueError("archive seq must strictly increase")
            last_seq = row["seq"]
        except ERRORS as error:
            results.differences.append(issue("intake/event", "schedule", "v1 EventRecord",
                                             "canonical event row", str(error), [loc]))
            continue
        delivery = row["delivery"]
        identity = event.reader, delivery["event_id"]
        origin = (row["producer"], delivery["producer_seq"], delivery["produced_tick_us"],
                  row["kind"], row["raw_ref"])
        if identity in seen and seen[identity] != origin:
            results.add(event, "FAIL", "intake/redelivery", "schedule", "immutable redelivery",
                        seen[identity], origin)
        seen[identity] = origin
        for key, attribute in (("raw_ref", "raw"), ("committed_ack_ref", "ack"), ("outcome_ref", "outcome")):
            ref = row[key]
            if ref is None and key != "raw_ref":
                continue
            try:
                setattr(event, attribute, archive.ref(ref))
            except OSError as error:
                results.add(event, "INCONCLUSIVE", "intake/artifact", "schedule", key, ref, str(error))
            except (ValueError, TypeError) as error:
                results.add(event, "FAIL", "intake/artifact", "schedule", key, ref, str(error))
        if event.raw is not None:
            results.ok(event, "intake/event", "schedule")
        events.append(event)
    return events


def checker_id():
    output = subprocess.check_output(["git", "-C", str(REPO), "rev-parse", "HEAD"], text=True)
    file_hashes = {path.name: digest(path.read_bytes()) for path in sorted(HERE.glob("*.py"))
                   if not path.name.startswith("test_")}
    return output.strip(), digest(json.dumps(file_hashes, sort_keys=True, separators=(",", ":")).encode())


def evidence_key(item):
    coord = item["at"]
    record = item["evidence"][0]["record"]
    line = re.fullmatch(r"line ([0-9]+)", record)
    return coord.get("hub_tick_us", -1), int(line[1]) if line else -1


def make_report(manifest, scenario, manifest_blob, input_sha, argv, results, scope, reason):
    differences = sorted(results.differences, key=evidence_key)
    gaps = sorted(results.gaps, key=evidence_key)
    status, reason = (("FAIL", "contradiction") if differences else ("NOT_RUN", "not_run")
                      if reason == "not_run" else ("INCONCLUSIVE", reason) if gaps else ("PASS", "verified"))
    failures = {row["check_id"]: "FAIL" for row in differences}
    missing = {row["check_id"]: "INCONCLUSIVE" for row in gaps}
    coverage = {**dict.fromkeys(results.passed, "PASS"), **missing, **failures}
    rev, checker_sha = checker_id()
    prefix = sorted(results.prefix.values(), key=lambda row: (
        row["stream"], row["through"].get("reader_id", ""), row["through"].get("hub_tick_us", -1)))
    return {
        "report_version": "rs05-report-v1", "case_id": scenario["case_id"],
        "run_id": scenario["run_id"], "layer": ("independent_replay" if scope == "interface" else
                                               "component" if scenario["case_id"] in DIRECTED_T11 else manifest["layer"]),
        "status": status, "reason": reason,
        "provenance": {
            "spec_commit": SPEC, "expectations_commit": EXPECTATIONS,
            "expectations_sha256": "29560f039e5aafabe1260a3eb1cb741f86e82806d65ecf9ef26dbbf1a2a4f3e9",
            "candidate_commit": manifest["candidate_commit"], "binary_sha256": manifest["binary_sha256"],
            "checker_commit": rev, "checker_sha256": checker_sha, "input_sha256": input_sha,
            "evidence_manifest_sha256": manifest_blob.sha256, "capture_argv": manifest["capture_argv"],
            "checker_argv": argv,
        },
        "verified_prefix": prefix, "first_difference": differences[0] if differences else None,
        "first_gap": gaps[0] if gaps else None,
        "coverage": [{"check_id": key, "status": value} for key, value in sorted(coverage.items())],
        "limitations": (["接口模式仅核对证据封套和公共位置形状。"] if scope == "interface"
                        else ["此报告以本次归档的虚拟时间、角色和实际原始证据为限。"]),
        **({"recovery_enter": results.recovery_enter} if results.recovery_enter is not None else {}),
        **({"control_release_evidence": results.release_details} if results.release_details else {}),
        **({"batch_release_evidence": results.batch_evidence} if results.batch_evidence else {}),
        **({"publisher_evidence": results.publisher_evidence} if results.publisher_evidence is not None else {}),
        **({"regular_stop_evidence": results.regular_stop_evidence} if results.regular_stop_evidence is not None else {}),
        **({"long_rounds": results.long_rounds} if results.long_rounds else {}),
    }


def check(bundle, scope, argv, helper=None, expected_manifest_sha=None):
    archive = Archive(bundle)
    manifest_blob = archive.read("manifest.json")
    if expected_manifest_sha is not None and expected_manifest_sha != manifest_blob.sha256:
        raise ValueError("manifest digest differs from supplied pin")
    manifest = decode(manifest_blob.raw)
    candidate = manifest["candidate_commit"]
    if (type(manifest["schema_version"]) is not int or manifest["schema_version"] != 1
            or manifest["layer"] not in ("component", "independent_replay", "end_to_end")
            or (candidate is not None and not COMMIT.fullmatch(candidate))
            or (scope == "case" and manifest["layer"] == "end_to_end"
                and (candidate is None or not manifest["binary_sha256"]))
            or not all(isinstance(value, str) and HASH.fullmatch(value) and value != "0" * 64
                       for value in manifest["binary_sha256"].values())
            or not isinstance(manifest["capture_argv"], list)
            or not all(isinstance(arg, str) and arg for arg in manifest["capture_argv"])
            or manifest["termination"] not in ("complete", "truncated", "infrastructure_error", None)):
        raise ValueError("invalid RS05 manifest provenance")
    scenario, profile, materials, input_sha = scenario_files(archive, manifest["scenario"])
    if any(k in manifest and manifest[k] != scenario[k] for k in ("case_id", "run_id", "end", "seeds", "profile")):
        raise ValueError("manifest identity or endpoint does not bind the scenario")
    results = Results()
    if scope == "case" and manifest["termination"] is None and manifest.get("execution") == "NOT_RUN":
        return make_report(manifest, scenario, manifest_blob, input_sha, argv, results, scope, "not_run")
    if manifest["termination"] is None:
        raise ValueError("termination is unset for an executed run")
    reason = "missing_evidence"
    directed = scenario["case_id"] in DIRECTED_T11
    if scope == "case" and "rs03_directed_t11" in manifest:
        from t11_component import verify

        try:
            verify(archive, manifest, scenario, profile, materials, results)
        except (OSError, KeyError, subprocess.SubprocessError) as error:
            results.gaps.append(issue("T11/archived-originals", "schedule", "original directed T11 component",
                                      "complete raw directed component evidence", str(error), [manifest_blob.loc()]))
        except (ValueError, TypeError) as error:
            results.differences.append(issue("T11/archived-originals", "schedule", "original directed T11 component",
                                             "matching authority, cut and timers", str(error), [manifest_blob.loc()]))
        report = make_report(manifest, scenario, manifest_blob, input_sha, argv, results, scope, reason)
        report["limitations"] = ["由已授权定向夹具复核真实 Anvil、具名 D 和生产 GFR 状态机。区域前缀来自注册 Final 夹具。",
                                 "自动治理 E2 和独立严格 SessionEnd 臂使用各自的原件。"]
        return report
    try:
        if not manifest.get("events"):
            raise FileNotFoundError("captured events.jsonl")
        event_blob = archive.ref(manifest["events"])
        events = evidence_events(archive, event_blob, scenario["run_id"], results)
    except (OSError, ValueError, KeyError) as error:
        results.gaps.append(issue("intake/events", "schedule", "original event stream",
                                  "available hash-bound EventRecord JSONL", str(error), [manifest_blob.loc("events")]))
        events = []
    if not events and not results.gaps:
        results.gaps.append(issue("intake/events", "schedule", "original event stream",
                                  "at least one verifiable delivery", None, [manifest_blob.loc("events")]))
    ordered_public(events, results)
    positioned_g(events, results, profile, archive)
    if scope == "case":
        case = Case(results, manifest)
        reached = False
        try:
            reached = capture(archive, manifest, scenario, case)
        except ERRORS as error:
            case.check(None, "suite/capture-original", "schedule", "raw required capture inputs",
                       "usable original terminal capture", str(error), manifest_blob.loc())
        public = public_inputs(events, results)
        seal_tick = manifest.get("last_tick_us") if reached or manifest["termination"] == "complete" else None
        close_signing = scenario["case_id"] in {"E1", "E1-freeze-theta"}
        stages = (
            ("schedule", lambda: archived_component(archive, manifest, results)
             if manifest.get("execution") == "ARCHIVED_EXISTING" else None),
            ("governance", lambda: governance_checks(events, results, public)),
            ("g", lambda: final_and_public(events, results, public, archive, profile, materials, manifest, helper)),
            ("d", lambda: replay_d(events, results, archive, profile, materials, manifest)),
            ("l1", lambda: verify_batches(archive,events,results,manifest.get("last_tick_us") if reached else None)
             if not directed else None),
            ("g", lambda: compare_g_anchors(events, results, archive)),
            ("g", lambda: verify_g(events, results, public, archive, profile, materials, manifest)),
            ("governance", lambda: verify_releases(events, results, archive, public, profile, materials,
                                                   seal_tick, close_signing=close_signing)
             if not directed else None),
        )
        for stream, run in stages:
            try:
                run()
            except ERRORS as error:
                results.gaps.append(issue(f"{stream}/adapter", stream, "raw adapter inputs",
                                          "usable original evidence for this layer", str(error), [manifest_blob.loc()]))
        stop = manifest["termination"]
        end = manifest.get("last_tick_us")
        if end is not None and not uint(end):
            raise ValueError("invalid stop tick")
        reason = stop if stop != "complete" else "missing_evidence"
        try:
            if reached:
                hits = faults(archive, manifest, scenario, case)
                if directed:
                    directed_t11(archive, manifest, scenario, case, events, profile)
                else:
                    terminal(case, scenario)
                scenario_boundary(archive, manifest, scenario, events, public, case, hits)
                wall_pair(archive, manifest, case)
            else:
                zero_signatures(case, scenario["case_id"])
                if scenario["case_id"] == "resume-long-v2":
                    hits = faults(archive, manifest, scenario, case)
                    scenario_boundary(archive, manifest, scenario, events, public, case, hits)
        except ERRORS as error:
            case.check(None, "suite/endpoint-input", "schedule", "raw required endpoint inputs",
                       "usable independently verifiable originals", str(error), manifest_blob.loc())
        if scenario["end"]["stop"] == NEXT_REGULAR_STOP:
            if case.check(recovery_stop_case(scenario), "stop/positive-recovery-mode", "schedule",
                          "positive recovery arm with no full-observation requirement",
                          "eligible positive recovery", scenario["case_id"]):
                try:
                    verify_stop(archive, manifest, scenario, profile, events, case)
                except (OSError, KeyError, TypeError, AttributeError) as error:
                    case.check(None, "stop/independent-endpoint", "schedule", "sealed independent reader and slot facts",
                               "two GFRs, two D readers and three original signer views", str(error))
                except (ValueError, AssertionError) as error:
                    case.check(False, "stop/independent-endpoint", "schedule", "sealed independent reader and slot facts",
                               "same native and slot endpoint", str(error))
        if reason == "missing_evidence" and any(row["check_id"] == "suite/fault-not-hit" for row in results.gaps):
            reason = "fault_not_hit"
        if reason == "missing_evidence" and {row["check_id"] for row in results.gaps} == {"long/quota"}:
            reason = "coverage_insufficient"
    return make_report(manifest, scenario, manifest_blob, input_sha, argv, results, scope, reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--scope", choices=("interface", "case"), default="case")
    parser.add_argument("--manifest-sha256")
    parser.add_argument("--final-helper", type=Path)
    parser.add_argument("--final-helper-sha256")
    args = parser.parse_args()
    if bool(args.final_helper) != bool(args.final_helper_sha256):
        parser.error("pass both Final verifier path and independently pinned SHA-256")
    helper = (args.final_helper, args.final_helper_sha256) if args.final_helper else None
    try:
        report = check(args.bundle, args.scope, sys.argv, helper, args.manifest_sha256)
        with args.report.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, ensure_ascii=False, sort_keys=True, indent=2)
            stream.write("\n")
    except (*ERRORS, ValidationError) as error:
        print(f"RS05 无法读取入口或保存报告：{error}", file=sys.stderr)
        return 4
    print(f'{report["case_id"]} {report["status"]} [{report["reason"]}] {args.report}')
    first = report["first_difference"] or report["first_gap"]
    if first:
        print(f'{first["check_id"]} {first["rule"]} {first["evidence"][0]}')
    return {"PASS": 0, "FAIL": 1, "INCONCLUSIVE": 2, "NOT_RUN": 2}[report["status"]]


if __name__ == "__main__":
    sys.exit(main())
