"""Generate a standalone FS06 replay from a pinned FS04 intake and report."""

import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import NamedTemporaryFile

import actual_companion


CHECKER_SHA = "8a4d18f76c72842ef8f422896682cbb72df85291"
CHECKER_PATH = "poc/verification/force-suite"
CHECKER_FILES = {
    "check.py": "2835473b01a8f201c72957926a7e4de982d9106d48eb249f16c9e576f6ac771d",
    "evidence.py": "29bb6223138485df32f5cfaa534a5f3a0a54fcadf48e6d517e070d0cecb0d637",
    "report.py": "eec26ac5273222806a60fdd1e4533fecc3372e2b9b2461445a2f4907a4a5ae11",
    "check_report_schema.json": "2b711928f402033d1506e1804a5f9035caac82690aae6bc294154e2065a0c2c1",
}
WEB = Path(__file__).resolve().parents[3] / "web" / "force-suite"
TEXT_PREVIEW = 4096
BYTE_PREVIEW = 256
SAMPLE_IDENTIFIERS = ("region", "pid", "cid", "request_id", "height")


def digest(raw):
    return sha256(raw).hexdigest()


def git(root, *args):
    result = subprocess.run(
        ["git", "--no-optional-locks", "-C", root, *args],
        capture_output=True, text=True, check=True,
    )
    return result.stdout.strip()


def load_checker(root):
    """Load only the checked source bytes, including when a local bytecode cache exists."""
    if Path(git(root, "rev-parse", "--show-toplevel")) != root:
        raise ValueError("--fs04-root must be the checker checkout root")
    if git(root, "rev-parse", "--verify", "HEAD") != CHECKER_SHA:
        raise ValueError(f"FS04 checker revision must be {CHECKER_SHA}")
    state = git(root, "status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none")
    if state:
        raise ValueError(f"FS04 checker checkout is dirty\n{state}")

    package = root / CHECKER_PATH
    sources = {}
    for name, expected in CHECKER_FILES.items():
        path = package / name
        if path.resolve() != path or not path.is_file():
            raise ValueError(f"FS04 checker content is not a regular in-checkout file for {name}")
        raw = path.read_bytes()
        if digest(raw) != expected:
            raise ValueError(f"FS04 checker content differs from its pin for {name}")
        sources[name] = raw

    def load(name, filename):
        path = package / filename
        module = importlib.util.module_from_spec(importlib.util.spec_from_file_location(name, path))
        sys.modules[name] = module
        try:
            exec(compile(sources[filename], str(path), "exec"), module.__dict__)
        finally:
            del sys.modules[name]
        return module

    sys.dont_write_bytecode = True
    os.environ["GIT_OPTIONAL_LOCKS"] = "0"
    # report.py imports its sibling by bare name. Give it the verified module for that import.
    previous_evidence = sys.modules.get("evidence")
    evidence = load("_fs06_pinned_evidence", "evidence.py")
    sys.modules["evidence"] = evidence
    try:
        report = load("_fs06_pinned_report", "report.py")
    finally:
        if previous_evidence is None:
            del sys.modules["evidence"]
        else:
            sys.modules["evidence"] = previous_evidence
    return evidence, report


def pretty(value):
    # Preserve integers in display text before passing data to JavaScript.
    return json.dumps(value, ensure_ascii=False, indent=2)


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def fixture_label(bundle, intake, evidence, sample):
    try:
        raw = evidence._rooted_read(intake.root, ("fixture-notice.txt",))
    except FileNotFoundError:
        raw = None
    notice = raw[:TEXT_PREVIEW].decode("utf-8", errors="replace") if raw is not None else None
    manifest = bundle.get("manifest")
    command = manifest.get("command", []) if isinstance(manifest, dict) else []
    flags = [bundle.get("provenance"), *(command if isinstance(command, list) else [])]
    flags = {flag.lower() for flag in flags if isinstance(flag, str)}
    synthetic = bool(flags & {"synthetic", "rule-fixture"}) or bool(
        notice and re.search(r"\b(?:synthetic|rule.fixture)\b", notice, re.IGNORECASE)
    )
    fixture = raw is not None or synthetic or bool(flags & {"sample", "fixture-only", "test only"})
    if fixture and not sample:
        raise ValueError("fixture inputs require --sample")
    return {"sample": sample, "synthetic": synthetic, "notice": notice,
            "notice_sha256": digest(raw) if raw is not None else None}


def index_members(artifact, intake, evidence, chain):
    """Follow ordered FileRef arrays whose members also use the index convention."""
    members = []
    if artifact.path.endswith(".json"):
        index = evidence.strict_json(artifact.raw, artifact.path)
        if len(chain) > 1 and not (
            isinstance(index, list) and all(
                isinstance(ref, dict) and set(ref) == {"path", "sha256"} for ref in index
            )
        ):
            return members  # Direct JSON member, with no declared index.
        for ref in index:
            child = intake.ref(ref, f"{artifact.path} member")
            if child is None:
                raise ValueError(f"referenced artifact is unavailable: {ref['path']}")
            if child.path in chain:
                raise ValueError(f"cyclic archive index at {child.path}")
            members.append({"ref": ref, "members": index_members(child, intake, evidence, (*chain, child.path))})
    return members


def artifact_previews(intake):
    previews = {}
    for path, artifact in intake.artifacts.items():
        raw = artifact.raw
        binary = not path.endswith((".json", ".jsonl", ".md", ".txt", ".lock"))
        limit = BYTE_PREVIEW if binary else TEXT_PREVIEW
        excerpt = raw[:limit]
        previews[path] = {
            "sha256": artifact.sha256,
            "size": str(len(raw)),
            "format": "hex" if binary else "UTF-8",
            "preview": excerpt.hex(" ") if binary else excerpt.decode("utf-8", errors="replace"),
            "truncated": len(raw) > limit,
        }
    return previews


def locator_preview(ref, intake, evidence):
    # FS04 validates each reference before this presentation step.
    artifact = intake.artifacts[ref["artifact"]]
    locator = ref["locator"]
    if locator.startswith("line:"):
        line = artifact.raw.split(b"\n")[int(locator[5:]) - 1]
        return {"format": "UTF-8", "preview": line[:TEXT_PREVIEW].decode("utf-8", errors="replace"),
                "truncated": len(line) > TEXT_PREVIEW}
    if locator.startswith("bytes:"):
        _, start, stop = locator.split(":")
        start, stop = int(start), int(stop)
        return {"format": "hex", "preview": artifact.raw[start:min(stop, start + BYTE_PREVIEW)].hex(" "),
                "truncated": stop - start > BYTE_PREVIEW}
    value = evidence.strict_json(artifact.raw, artifact.path)
    for part in locator[6:].split("/"):
        key = part.replace("~1", "/").replace("~0", "~")
        value = value[key] if isinstance(value, dict) else value[int(key)]
    contents = pretty(value)
    return {"format": "JSON value", "preview": contents[:TEXT_PREVIEW], "truncated": len(contents) > TEXT_PREVIEW}


def assertions_view(report, intake, evidence):
    locations = {}

    def remember(ref):
        key = (ref["artifact"], ref["locator"])
        if key not in locations:
            locations[key] = {**ref, **locator_preview(ref, intake, evidence)}

    assertions = []
    for row in report["assertions"]:
        refs = [row["input_position"], *row["evidence_refs"]]
        for assumption in row["guard"]["assumptions"]:
            refs.extend(assumption["evidence_refs"])
        if row["first_difference"] is not None:
            refs.extend(row["first_difference"]["evidence_refs"])
        for ref in refs:
            remember(ref)
        assertions.append({"id": row["id"], "axis": row["axis"], "verdict": row["verdict"],
                           "raw": pretty(row), "refs": refs})
    for ref in report["summary"]["missing_intervals"]:
        remember(ref)
    return assertions, list(locations.values())


def trace_view(intake, evidence, label):
    rows = []
    lines = {}
    for row, line_hash, location in intake.rows.values():
        fixture_ids = {}
        path = row["raw_ref"]["path"]
        # The fixture JSON convention is for interaction tests. FS04 trace frames remain opaque.
        if label["synthetic"] and path.endswith(".json"):
            try:
                obj = evidence.strict_json(intake.artifacts[path].raw, path)
            except evidence.Invalid:
                obj = None
            if isinstance(obj, dict):
                fixture_ids = {
                    key: compact(obj[key]) for key in SAMPLE_IDENTIFIERS
                    if key in obj and (type(obj[key]) in (str, int))
                }
        chunk = location["artifact"]
        if chunk not in lines:
            lines[chunk] = intake.artifacts[chunk].raw.split(b"\n")
        line = lines[chunk][int(location["locator"][5:]) - 1]
        rows.append({
            **{key: str(row[key]) for key in ("seq", "event_id", "source", "source_seq", "produced_us",
                                            "delivered_us", "recipient", "kind", "outcome")},
            "filterIds": {key: compact(row[key]) for key in ("event_id", "source", "recipient")},
            "file": location, "lineSha256": line_hash, "rawRef": row["raw_ref"],
            "raw": line.decode("utf-8"), "fixtureIds": fixture_ids,
        })
    return rows


def check_intake(intake, bundle):
    if intake.problem is None:
        return
    # These FS04 cut findings occur after the trace artifacts and their references
    # are checked. Other intake errors can leave original evidence unverified.
    if not (intake.inputs_complete and intake.trace_complete and intake.trace_raw_complete):
        raise intake.problem
    if intake.problem.field == "trace.delivered_us" and isinstance(intake.position, dict):
        return  # The pinned intake checks the scenario horizon after all cuts.
    if intake.problem.field == "manifest.last.event_sha256" and intake.position == "json:/manifest/last":
        last = bundle["manifest"]["last"]
        if intake.problem.expected == intake.rows[last["seq"]][1]:
            # FS04 stops at this cut conflict. Bind the remaining raw references.
            if bundle["snapshot"] is not None:
                for name, ref in bundle["snapshot"]["components"].items():
                    intake.ref(ref, f"snapshot.components.{name}")
            if bundle["frozen_prefix"] is not None:
                intake.ref(bundle["frozen_prefix"]["rows"], "frozen_prefix.rows")
            return
    raise intake.problem


def project_p2(bundle_path, report_path, checker_root, sample):
    evidence, validator = load_checker(checker_root)
    intake = evidence.Intake(bundle_path)
    if intake.bundle is None:
        raise ValueError(f"original bundle unavailable: {intake.problem or intake.gaps}")
    bundle = evidence.strict_json(intake.bundle.raw, "bundle")
    if not isinstance(bundle, dict):
        raise ValueError("expected the original pre-report EvidenceBundle object")
    if bundle.get("check_report") is not None:
        raise ValueError("final index unsupported; supply the hash-linked original pre-report bundle "
                         "(check_report=null) and detached CheckReport as --bundle and --report")
    label = fixture_label(bundle, intake, evidence, sample)
    check_intake(intake, bundle)
    missing = [gap for gap in intake.gaps if gap.startswith("ARTIFACT_UNAVAILABLE:")]
    if missing:
        raise ValueError(f"referenced artifact unavailable: {', '.join(missing)}")
    report_raw = evidence._rooted_read(report_path.parent.resolve(), (report_path.name,))
    report = evidence.strict_json(report_raw, "FS04 report")
    validator.validate_report(report, intake)

    streams = []
    for name, ref in bundle["streams"].items():
        members = index_members(intake.artifacts[ref["path"]], intake, evidence, (ref["path"],)) if ref else []
        streams.append({"name": name, "ref": ref, "members": members,
                        "availability": "Missing · declared null" if ref is None else
                        "Verified empty stream" if name in intake.known_empty else
                        "Trace attempts decoded · FS04 cut conflict" if name == "trace" and intake.problem else
                        "Trace attempts decoded" if name == "trace" and intake.trace_complete else
                        "Unknown · opaque or incomplete codec evidence"})
    for role in ("binaries", "toolchain"):
        ref = bundle["manifest"]["inputs"][role]
        index_members(intake.artifacts[ref["path"]], intake, evidence, (ref["path"],))

    assertions, refs = assertions_view(report, intake, evidence)
    manifest = bundle["manifest"]
    profile = evidence.strict_json(intake.artifacts[manifest["inputs"]["profile"]["path"]].raw, "profile")
    summary = report["summary"]
    coverage = report["coverage"]
    actual = coverage.get("actual_counts", {})
    suite_count = str(actual["sut_cases_executed"]) if "sut_cases_executed" in actual else "Unknown"
    return {
        "case": intake.case_id, "sample": label, "provenance": bundle["provenance"],
        "scope": report["scope"], "axes": report["axes"], "verdict": summary["verdict"],
        "binding": {"Candidate SHA": report["binding"]["candidate_sha"], "Checker SHA": CHECKER_SHA,
                    "Run ID": manifest["run_id"], "Attempt ID": manifest["attempt_id"],
                    "Archive backend": manifest["backend_kind"], "FS04 backend": report["binding"]["backend"],
                    "Profile": profile["id"], "Candidate dirty": compact(manifest["dirty"]),
                    "Seeds": compact(manifest["seeds"]), "Stop reason": manifest["stop_reason"],
                    "Original bundle SHA-256": intake.bundle.sha256, "CheckReport SHA-256": digest(report_raw)},
        "reportBinding": pretty(report["binding"]), "archive": pretty(bundle),
        "report": report_raw.decode("utf-8"), "summary": pretty(summary), "coverage": pretty(coverage),
        "sutCount": suite_count, "limits": pretty(manifest["limits"]), "wallPause": pretty(manifest["wall_pause"]),
        "assertions": assertions, "refs": refs, "missingIntervals": summary["missing_intervals"],
        "firstDifference": summary["first_difference"]["evidence_refs"] if summary["first_difference"] else [],
        "firstDifferenceValue": pretty(summary["first_difference"]),
        "cutConflict": str(intake.problem) if intake.problem else None,
        "gaps": summary["reason_codes"], "rows": trace_view(intake, evidence, label),
        "streams": streams, "artifacts": artifact_previews(intake),
    }


def project(bundle_path, report_path, checker_root, sample, final_build=None, *, sidecars=None):
    report_raw = report_path.read_bytes()
    report = actual_companion.strict_json(report_raw)
    version = report.get("report_version") if isinstance(report, dict) else None
    if version == "fs04-report-v1":
        actual_companion.need(final_build is None, "Final build parameters require the pinned actual-G1 Final bindings")
        return project_p2(bundle_path, report_path, checker_root, sample)
    if version == actual_companion.VERSION:
        try:
            pin = actual_companion.select_pin(bundle_path, report_path)
            if pin.final_build is not None:
                bundle_raw, checked, audit, attribution = actual_companion.admit_k3(
                    pin, report, report_raw, checker_root, final_build, git,
                )
                data = actual_companion.view(pin.bundle_path, bundle_raw, report, report_raw, sample, pretty, compact,
                                             audit=audit, attribution=attribution)
                if sidecars is not None:
                    sidecars.update({
                        audit["official_report"]["path"]: report_raw,
                        audit["raw_recomputed_report"]["path"]: checked,
                        "intake-audit.json": (pretty(audit) + "\n").encode("utf-8"),
                    })
                return data
            actual_companion.need(final_build is None, "Final build parameters require the pinned actual-G1 Final bindings")
            bundle_path, bundle_raw = actual_companion.admit(bundle_path, report_path, report, report_raw, checker_root, git)
            return actual_companion.view(bundle_path, bundle_raw, report, report_raw, sample, pretty, compact)
        except (KeyError, TypeError) as error:
            raise ValueError(f"malformed actual-G1 evidence: {error}") from error
    raise ValueError(f"unsupported FS04 report_version: {version!r}")


def render(data):
    sources = {name: (WEB / name).read_bytes() for name in ("template.html", "replay.css", "replay.js")}
    generator = Path(__file__).resolve()
    try:
        revision = git(generator.parent, "rev-parse", "--verify", "HEAD")
    except subprocess.CalledProcessError:
        revision = "Unknown"
    generator_sources = {generator.name: digest(generator.read_bytes())}
    if "actualCompanion" in data:
        helper = Path(actual_companion.__file__)
        generator_sources[helper.name] = digest(helper.read_bytes())
    data = {**data, "viewerSource": pretty({
        "checkout_head": revision,
        "source_sha256": {**generator_sources,
                          **{name: digest(raw) for name, raw in sources.items()}},
    })}
    values = {
        "STYLE": sources["replay.css"].decode("utf-8"),
        "SCRIPT": sources["replay.js"].decode("utf-8"),
        # Escape HTML delimiters before embedding this data in a script raw-text element.
        "DATA": json.dumps(data, ensure_ascii=True, separators=(",", ":")).replace(
            "<", r"\u003c").replace(">", r"\u003e").replace("&", r"\u0026"),
    }
    template = sources["template.html"].decode("utf-8")
    return re.sub(r"@@(STYLE|DATA|SCRIPT)@@", lambda match: values[match[1]], template).encode("utf-8")


def publish(output, page, sidecars=None):
    # Reserve a new directory atomically. Make the completed page visible last.
    output.mkdir()
    written = []
    temp_path = None
    try:
        for name, raw in (sidecars or {}).items():
            path = output / name
            with path.open("xb") as handle:
                written.append(path)
                handle.write(raw)
        with NamedTemporaryFile(dir=output, prefix=".replay-", delete=False) as handle:
            temp_path = Path(handle.name)
            handle.write(page)
        temp_path.rename(output / "index.html")
    except BaseException:
        if temp_path is not None:
            temp_path.unlink(missing_ok=True)
        for path in written:
            path.unlink(missing_ok=True)
        if not any(output.iterdir()):
            output.rmdir()
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True, help="original sealed pre-report bundle")
    parser.add_argument("--report", type=Path, required=True, help="detached FS04 CheckReport")
    parser.add_argument("--fs04-root", type=Path, required=True, help="read-only, clean pinned FS04 checkout")
    parser.add_argument("--output", type=Path, required=True, help="new export directory")
    parser.add_argument("--sample", action="store_true", help="label this export as a component fixture")
    parser.add_argument("--final-build-record", type=Path, help="pinned external Final build record")
    parser.add_argument("--final-build-record-sha256", help="externally trusted SHA-256 of that record")
    args = parser.parse_args()
    if (args.final_build_record is None) != (args.final_build_record_sha256 is None):
        parser.error("--final-build-record and --final-build-record-sha256 must be supplied together")
    final_build = None if args.final_build_record is None else (args.final_build_record.absolute(), args.final_build_record_sha256)
    try:
        root = args.fs04_root.resolve(strict=True)
        output = args.output.parent.resolve(strict=True) / args.output.name
        if output.exists() or output.is_symlink():
            raise ValueError(f"output directory already exists: {output}")
        if output.is_relative_to(args.bundle.parent.resolve()) or output.is_relative_to(root):
            raise ValueError("output must be outside the input archive and the pinned checker checkout")
        sidecars = {}
        data = project(args.bundle, args.report, root, args.sample, final_build, sidecars=sidecars)
        page = render(data)
        publish(output, page, sidecars)
    except subprocess.CalledProcessError as error:
        parser.exit(1, f"FS06 import rejected: cannot verify FS04 checkout ({error.stderr.strip()})\n")
    except (OSError, ValueError, ImportError, RecursionError) as error:
        parser.exit(1, f"FS06 import rejected: {error}\n")
    unit = "events" if "actualCompanion" in data else "attempts"
    print(f"{output / 'index.html'} ({len(data['rows'])} trace {unit}, {len(page)} bytes, "
          f"FS04 {data['verdict']})")


if __name__ == "__main__":
    main()
