"""FS04 P2 report construction and semantic validation."""

from copy import deepcopy
import json
from pathlib import Path
import re
import subprocess

from evidence import ADAPTER, E9, HERE, OUTCOMES, Intake, Invalid, digest, require, schema_check, strict_json

AXES = ("correctness", "service_commitments", "evidence", "coverage")
INTAKE_ASSERTIONS = {"bundle-inputs": "evidence", "ordered-trace": "evidence", "archive-integrity": "evidence"}
REQUIRED = {
    **INTAKE_ASSERTIONS,
    "controlled-grant-ack-journal-joins": "evidence",
    "governance-snapshot-replay": "evidence",
    "crypto-terminal-new-cid": "correctness",
    "g-inbox-d-frozen-prefix": "correctness",
    "service-commitments": "service_commitments",
    **{case: "coverage" for case in (
        "K1", "K2", "K3", "K4", "long-run", "paired-replay", "mask-32768-and-label-orders",
        "reachability-64-atomic-128-ordered", "F1-boundaries",
    )},
}
CODE_FILES = ("check.py", "evidence.py", "report.py")
NO_SOURCE_COVERAGE = "No SUT cases established by the P2 archive and ordered-trace checks."


def _checker_binding():
    args = ["git", "-C", str(HERE)]
    revision = subprocess.check_output([*args, "rev-parse", "--verify", "HEAD"], text=True).strip()
    state = subprocess.check_output([*args, "status", "--porcelain", "--", *CODE_FILES], text=True)
    return {
        "checker_sha": revision,
        "checker_dirty": bool(state),
        "checker_code_sha256": {name: digest((HERE / name).read_bytes()) for name in CODE_FILES},
    }


def _scope(intake):
    return {
        "consumer": "fs04-light-v1",
        "stream_adapter": ADAPTER,
        "interface_revision_status": "ORIGINAL_E9_HISTORICAL_READ_ONLY_REVIEWED" if intake.revision == E9
        else "R2_STATIC_REVIEW_COMPONENT_SEMANTICS_CONSUMABLE",
        "archive_provenance": "RECORDED_LABEL_ONLY",
        "f1_conformance": "UNVERIFIED",
    }


def _aggregate(verdicts):
    verdicts = set(verdicts)
    if "FAIL" in verdicts:
        return "FAIL"
    return "PASS" if verdicts == {"PASS"} else "INCONCLUSIVE"


def _counts(intake):
    return {
        "trace_attempts": len(intake.rows),
        "trace_outcomes": {status: sum(row[0]["outcome"] == status for row in intake.rows.values()) for status in OUTCOMES},
        "sut_cases_executed": 0,
    }


def _derive(assertions, intake):
    by_id = {row["id"]: row for row in assertions}
    require(len(by_id) == len(assertions), "assertions.id", "unique IDs", [row["id"] for row in assertions])
    for assertion_id, row in by_id.items():
        require(row["axis"] == REQUIRED.get(assertion_id), f"assertions.{assertion_id}.axis", REQUIRED.get(assertion_id), row["axis"])
    verdicts = {assertion_id: by_id.get(assertion_id, {}).get("verdict", "INCONCLUSIVE") for assertion_id in REQUIRED}
    executed = [key for key, status in verdicts.items() if status in ("PASS", "FAIL")]
    passed = [key for key in executed if verdicts[key] == "PASS"]
    missing = [key for key in REQUIRED if key not in executed]
    axes = {axis: _aggregate(verdicts[key] for key in REQUIRED if REQUIRED[key] == axis) for axis in AXES}
    coverage = {
        "required_count": len(REQUIRED), "executed_count": len(executed), "passed_count": len(passed),
        "required_ids": list(REQUIRED), "executed_ids": executed, "passed_ids": passed, "missing_ids": missing,
        "actual_counts": _counts(intake),
    }
    return axes, coverage


def _resource(intake):
    if intake.manifest and intake.manifest["stop_reason"] == "RESOURCE_LIMIT":
        return {"last": intake.manifest["last"], "limits": intake.manifest["limits"]}
    return None


def _summary(intake, assertions, axes, coverage):
    first_difference = next((row["first_difference"] for row in assertions if row["first_difference"] is not None), None)
    flags = [*intake.gaps, "CONTROLLED_JOINS_AND_COMPLETENESS_UNVERIFIED", "PROTOCOL_ASSERTIONS_UNVERIFIED", "P2_COVERAGE_SHORTAGE"]
    resource = _resource(intake)
    if resource and "RESOURCE_LIMIT" not in flags:
        flags.append("RESOURCE_LIMIT")
    if intake.problem:
        flags.insert(0, "EVIDENCE_REJECTED")
    return {
        "verdict": _aggregate(axes.values()), "reason_codes": flags, "first_difference": first_difference,
        "missing_intervals": [], "missing_assertions": coverage["missing_ids"],
        "configuration_failures": [str(intake.problem)] if intake.problem else [],
        "limits": [NO_SOURCE_COVERAGE, "Raw controlled, protocol and replay codecs remain open."],
        "resource_boundary": resource,
    }


def _intake_assertions(intake):
    manifest_ref = intake.bundle.locate("json:/manifest")
    stream_ref = intake.bundle.locate("json:/streams/trace")
    metadata = intake.bundle.locate("json:/manifest/inputs")
    problem = intake.problem
    position = intake.position
    rejection = position if isinstance(position, dict) else intake.bundle.locate(position) if position else manifest_ref
    failure = {"field": problem.field, "expected": problem.expected, "observed": problem.observed,
               "evidence_refs": [rejection]} if problem else None

    def assertion(key, source, guard, ref, expected, observed, status, reasons=(), difference=None):
        return {
            "id": key, "case_id": intake.case_id, "axis": INTAKE_ASSERTIONS[key], "source_ref": [source],
            "input_position": ref, "guard": {"statement": guard, "assumptions": []},
            "expected": expected, "observed": observed, "verdict": status, "reason_codes": list(reasons),
            "evidence_refs": [ref], "first_difference": difference,
        }

    good_inputs = intake.inputs_complete
    good_trace = intake.trace_complete and intake.trace_raw_complete and not problem
    rows = list(intake.rows.values())
    return [
        assertion("bundle-inputs", "FS01-I §§2,5", "Check approved input pins and original input bindings",
                  metadata, True, good_inputs, "PASS" if good_inputs else "INCONCLUSIVE"),
        assertion("ordered-trace", "FS01-I §§3,5", "Check e9/r2 row order, raw references and declared cuts",
                  rows[0][2] if good_trace and rows else stream_ref, "bound ordered trace", _counts(intake),
                  "PASS" if good_trace else "INCONCLUSIVE"),
        assertion("archive-integrity", "FS01-I §5", "Check declared artifacts through the local archive adapter",
                  rejection if problem else manifest_ref, "consistent declared evidence", intake.known_empty,
                  "FAIL" if problem else "INCONCLUSIVE" if intake.gaps else "PASS", tuple(intake.gaps), failure),
    ]


def build_report(intake):
    if intake.binding is None:
        problem = intake.problem
        return {
            "report_version": "fs04-intake-diagnostic-v1",
            "manifest_sha256": intake.bundle.sha256 if intake.bundle else None,
            "summary": {
                "verdict": "FAIL" if problem else "INCONCLUSIVE",
                "reason_codes": (["EVIDENCE_REJECTED"] if problem else ["MISSING_REPORT_BINDING"]) + intake.gaps,
                "diagnostic": str(problem) if problem else "Required original binding bytes unavailable.",
            },
        }
    assertions = _intake_assertions(intake)
    axes, coverage = _derive(assertions, intake)
    return deepcopy({
        "report_version": "fs04-report-v1", "binding": {**intake.binding, **_checker_binding()},
        "scope": _scope(intake), "assertions": assertions, "axes": axes, "coverage": coverage,
        "summary": _summary(intake, assertions, axes, coverage), "normalization_whitelist": [],
    })


def _locator(reference, intake):
    artifact = intake.artifacts.get(reference["artifact"])
    field = "evidence locator"
    require(artifact is not None and reference["sha256"] == artifact.sha256, field, "verified original artifact", reference)
    locator = reference["locator"]
    if locator.startswith("json:/"):
        value = strict_json(artifact.raw, artifact.path)
        for token in locator[6:].split("/"):
            require(not re.search(r"~(?![01])", token), field, "escaped RFC6901 pointer", locator)
            token = token.replace("~1", "/").replace("~0", "~")
            if isinstance(value, dict) and token in value:
                value = value[token]
            elif isinstance(value, list) and re.fullmatch(r"0|[1-9][0-9]*", token) and len(token) <= len(str(len(value))) and int(token) < len(value):
                value = value[int(token)]
            else:
                raise Invalid(field, "existing RFC6901 pointer", locator)
        return
    match = re.fullmatch(r"line:([1-9][0-9]{0,19})", locator)
    if match:
        line_count = artifact.raw.count(b"\n") + int(bool(artifact.raw) and not artifact.raw.endswith(b"\n"))
        require(int(match[1]) <= line_count, field, "existing LF-delimited line", locator)
        return
    match = re.fullmatch(r"bytes:(0|[1-9][0-9]{0,19}):(0|[1-9][0-9]{0,19})", locator)
    require(match and 0 <= int(match[1]) < int(match[2]) <= len(artifact.raw), field, "existing nonempty byte range", locator)


def validate_report(report, bundle):
    """Raise Invalid on a semantic or locator mismatch against an Intake or bundle path."""
    intake = bundle if isinstance(bundle, Intake) else Intake(Path(bundle))
    schema = strict_json((HERE / "check_report_schema.json").read_bytes(), "report schema")
    schema_check(report, schema, "report")
    require(intake.binding is not None, "binding", "verified original P2 bundle binding", report["binding"])
    for key, value in {**intake.binding, **_checker_binding()}.items():
        require(report["binding"].get(key) == value, f"binding.{key}", value, report["binding"].get(key))
    require(type(report["binding"].get("checker_dirty")) is bool, "binding.checker_dirty", "boolean", report["binding"].get("checker_dirty"))
    require(report.get("scope") == _scope(intake), "scope", _scope(intake), report.get("scope"))
    # P2 registers no field paths for normalization.
    require(not report["normalization_whitelist"], "normalization_whitelist", [], report["normalization_whitelist"])
    assertions = report["assertions"]
    original = {row["id"]: row for row in _intake_assertions(intake)}
    ids = [row["id"] for row in assertions]
    require(len(ids) == len(original) and set(ids) == original.keys(), "assertions.id", list(original), ids)
    for row in assertions:
        refs = [row["input_position"], *row["evidence_refs"]]
        for assumption in row["guard"]["assumptions"]:
            refs.extend(assumption["evidence_refs"])
        difference = row["first_difference"]
        if difference is not None:
            require(row["verdict"] == "FAIL", f"{row['id']}.difference", "FAIL row", row["verdict"])
            require(json.dumps(difference["expected"], sort_keys=True) != json.dumps(difference["observed"], sort_keys=True),
                    f"{row['id']}.difference", "distinct expected and observed", difference)
            refs.extend(difference["evidence_refs"])
        for ref in refs:
            _locator(ref, intake)
        for field, expected in original[row["id"]].items():
            observed = row[field]
            require(json.dumps(observed, sort_keys=True) == json.dumps(expected, sort_keys=True),
                    f"assertions.{row['id']}.{field}", expected, observed)
    axes, coverage = _derive(assertions, intake)
    require(not intake.problem or axes["evidence"] == "FAIL", "axes.evidence", "FAIL", axes["evidence"])
    require(report["axes"] == axes, "axes", axes, report["axes"])
    require(json.dumps(report["coverage"], sort_keys=True) == json.dumps(coverage, sort_keys=True),
            "coverage", coverage, report["coverage"])
    summary = _summary(intake, assertions, axes, coverage)
    for key in ("verdict", "reason_codes", "first_difference", "missing_assertions", "resource_boundary"):
        observed = report["summary"].get(key)
        require(json.dumps(observed, sort_keys=True) == json.dumps(summary[key], sort_keys=True),
                f"summary.{key}", summary[key], observed)
    for ref in report["summary"]["missing_intervals"]:
        _locator(ref, intake)
    return report
