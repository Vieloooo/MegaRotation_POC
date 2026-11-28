"""Intake and viewer projection for the FS04 actual-G1 companion only."""

from dataclasses import dataclass
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory


VERSION = "fs04-actual-g1-prefix-v1"
CHECKER_DIR = Path("poc/verification/force-suite/actual_g1")
CHECKER_EXIT = {"FAIL": 1, "INCONCLUSIVE": 2}
PREVIEW_BYTES = 256
DEADLINE_ASSERTION = "C2_WAIT_FIRST_G_PUBLIC_DEADLINE"


@dataclass(frozen=True)
class ActualPin:
    checker_revision: str
    checker_files: dict[str, str]
    bundle_path: Path
    bundle_sha256: str
    report_path: Path
    report_sha256: str


# Independently verified handoff:
# /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-630/tester-8b308e6/fs06-pins.json
# SHA-256 52ff3647c2e659e7a9338bcd9ab9443b0c5b47dc71f77399b3d0ba5dfa560904
ACTUAL_PIN = ActualPin(
    checker_revision="8b308e6361f0d3f007b9995757e44ed4280d9730",
    checker_files={
        "poc/verification/force-suite/actual_g1/controls.py": "f224a180d2326d245e2bf7a919e816392ecd35bdf941c1b2d58e671c3bd698d2",
        "poc/verification/force-suite/actual_g1/intake.py": "91156f1b22f211d070fd5775a43e7d2767dfb1e51a1e3e83dda3481cdb7b0186",
        "poc/verification/force-suite/actual_g1/native.py": "6c59cac2ed2f0e08ee31494042bd798c0e699079538f43ed8490fdfcf6fb60ee",
        "poc/verification/force-suite/actual_g1/probes.py": "d16fef7eceb012d8c530c362968e3fc0797168f571c7909fd542811352cac309",
        "poc/verification/force-suite/actual_g1/test_intake.py": "2baf2da1be8a27f66a1cf52c64d609907745d493bc8c89900de28de068792066",
        "poc/verification/force-suite/independent/actual-g1-496/input-bindings.json":
            "3300929c70524725c1cff48fdf75c1ffdd6250cbf7d1ba78703a2ec33a3a638c",
        "poc/verification/force-suite/independent/actual-g1-630/input-bindings.json":
            "0e61446e69b4b68d9a21eb1ed7b6b26fc2d04cd9439d234a8c17b51e387c337b",
    },
    bundle_path=Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128"
                     "/fs01/g1/k4-control-630b5ef-1/evidence-bundle.json"),
    bundle_sha256="b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14",
    report_path=Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128"
                     "/fs04/actual-g1-630/tester-8b308e6/630-report.json"),
    report_sha256="67c1cc8e4af6aabc05d1c8970f4f8562344ba2bb2f8cc0f04a686aeb4f42d831",
)


def need(condition, message):
    if not condition:
        raise ValueError(message)


def strict_json(raw):
    def unique(pairs):
        obj = {}
        for key, value in pairs:
            need(key not in obj, f"duplicate JSON key: {key}")
            obj[key] = value
        return obj

    def finite(value):
        number = float(value)
        need(math.isfinite(number), f"invalid JSON number: {value}")
        return number

    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique, parse_constant=finite, parse_float=finite)


def same_json(left, right):
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(same_json(value, right[key]) for key, value in left.items())
    if isinstance(left, list):
        return len(left) == len(right) and all(same_json(a, b) for a, b in zip(left, right))
    return left == right


def pinned_path(path, expected, role):
    absolute = path.absolute()
    need(absolute == expected and absolute.resolve() == absolute and absolute.is_file(),
         f"actual-G1 {role} path differs from its final pin")
    return absolute


def recompute(entry, archive, verdict):
    # Separate module namespace for FS04's bare imports. A fresh bytecode prefix
    # and -B ensure only source files are used for the pinned Python modules.
    command = """
import json
from pathlib import Path
import runpy
import sys

check_prefix = runpy.run_path(sys.argv[1])["check_prefix"]
report = check_prefix(Path(sys.argv[2]))
json.dump(report, sys.stdout, allow_nan=False)
sys.exit({"FAIL": 1, "INCONCLUSIVE": 2}[report["verdict"]])
"""
    with TemporaryDirectory(prefix="fs06-checker-") as cache:
        result = subprocess.run(
            [sys.executable, "-I", "-B", "-X", f"pycache_prefix={cache}", "-c", command, str(entry), str(archive)],
            cwd=cache, env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"}, capture_output=True, check=False,
        )
    need(result.returncode == CHECKER_EXIT[verdict] and result.stdout,
         "actual-G1 checker did not return the declared report outcome: "
         f"exit {result.returncode}; {result.stderr[:1024].decode('utf-8', errors='replace').strip()}")
    return strict_json(result.stdout)


def verify_checker(checker_root, pin, git):
    need(Path(git(checker_root, "rev-parse", "--show-toplevel")) == checker_root,
         "--fs04-root must be the checker checkout root")
    need(git(checker_root, "rev-parse", "--verify", "HEAD") == pin.checker_revision,
         f"actual-G1 FS04 checker revision must be {pin.checker_revision}")
    state = git(checker_root, "status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none")
    need(not state, f"actual-G1 FS04 checker checkout is dirty\n{state}")
    for name, checksum in pin.checker_files.items():
        path = checker_root / name
        need(path.is_relative_to(checker_root) and path.resolve() == path and path.is_file(),
             f"actual-G1 checker content is not a regular in-checkout file for {name}")
        need(sha256(path.read_bytes()).hexdigest() == checksum, f"actual-G1 checker content differs from its pin for {name}")


def admit(bundle_path, report_path, report, report_raw, checker_root, git):
    pin = ACTUAL_PIN
    bundle_path = pinned_path(bundle_path, pin.bundle_path, "original bundle")
    report_path = pinned_path(report_path, pin.report_path, "detached report")
    need(sha256(report_raw).hexdigest() == pin.report_sha256, "actual-G1 detached report SHA-256 differs from its final pin")
    bundle_raw = bundle_path.read_bytes()
    need(sha256(bundle_raw).hexdigest() == pin.bundle_sha256, "actual-G1 original bundle SHA-256 differs from its final pin")
    verify_checker(checker_root, pin, git)
    entry = CHECKER_DIR / "intake.py"
    need(str(entry) in pin.checker_files, "actual-G1 intake.py content pin is missing")
    checker = report.get("checker", {})
    need(isinstance(checker, dict) and checker.get("revision") == pin.checker_revision and checker.get("dirty") is False,
         "actual-G1 report checker identity differs from its final pin")
    code = checker.get("code", {})
    need(isinstance(code, dict) and code.get("intake.py") == pin.checker_files[str(entry)]
         and all(pin.checker_files.get(str(CHECKER_DIR / name)) == checksum for name, checksum in code.items()),
         "actual-G1 report checker content differs from its final pin")
    status = report.get("verdict")
    need(isinstance(status, str) and status in CHECKER_EXIT and report.get("fixture_only") is False,
         "invalid actual-G1 scoped verdict or fixture flag")
    checked = recompute(checker_root / entry, bundle_path.parent, status)
    need(same_json(report, checked), "actual-G1 report differs from the pinned checker result")
    verify_checker(checker_root, pin, git)
    need(bundle_path.read_bytes() == bundle_raw and report_path.read_bytes() == report_raw,
         "actual-G1 pinned bundle or companion changed during checking")
    return bundle_path, bundle_raw


@dataclass(frozen=True)
class Original:
    path: Path
    relative: str
    sha256: str
    size: int
    prefix: bytes

    def ref(self):
        return {"path": self.relative, "sha256": self.sha256}

    def preview(self):
        binary = self.path.suffix not in (".json", ".jsonl", ".md", ".txt", ".lock")
        return {"sha256": self.sha256, "size": str(self.size), "format": "hex" if binary else "UTF-8",
                "preview": self.prefix.hex(" ") if binary else self.prefix.decode("utf-8", errors="replace"),
                "truncated": self.size > len(self.prefix)}


class Originals:
    def __init__(self, root, frame_ref):
        self.root = root
        self.frame_ref = frame_ref
        self.files = {}
        self.trace = None
        self.rows = {}

    def file(self, path, checksum):
        need(isinstance(path, str) and Path(path).is_absolute(), "actual-G1 original path must be absolute")
        if path not in self.files:
            absolute = Path(path)
            need(absolute.is_relative_to(self.root) and str(absolute) == path and absolute.resolve() == absolute,
                 f"actual-G1 original path escapes the archive or crosses a symlink: {path}")
            need(absolute.is_file(), f"actual-G1 original is not a regular file: {path}")
            hasher = sha256()
            size = 0
            with absolute.open("rb") as stream:
                prefix = stream.read(PREVIEW_BYTES)
                hasher.update(prefix)
                for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                    hasher.update(chunk)
                    size += len(chunk)
            self.files[path] = Original(absolute, absolute.relative_to(self.root).as_posix(),
                                        hasher.hexdigest(), size + len(prefix), prefix)
        original = self.files[path]
        need(original.sha256 == checksum, f"actual-G1 original SHA-256 mismatch: {original.relative}")
        return original

    def file_ref(self, ref):
        need(isinstance(ref, dict) and ref.keys() == {"path", "sha256"} and isinstance(ref["path"], str),
             "invalid actual-G1 FileRef")
        path = Path(ref["path"])
        need(not path.is_absolute() and str(path) == ref["path"], "invalid actual-G1 relative FileRef path")
        return self.file(str(self.root / path), ref["sha256"])

    def location(self, loc, *, require_payload=False):
        need(isinstance(loc, dict) and {"absolute_original_path", "sha256", "byte_offset", "byte_length"} <= loc.keys(),
             "invalid actual-G1 original locator")
        original = self.file(loc["absolute_original_path"], loc["sha256"])
        start, length = loc["byte_offset"], loc["byte_length"]
        need(type(start) is int and type(length) is int and 0 <= start <= start + length <= original.size,
             f"actual-G1 byte range outside original: {original.relative}")
        stop = start + length
        ref = {"artifact": original.relative, "sha256": original.sha256, "locator": f"bytes:{start}:{stop}"}
        need(not require_payload or "trace_seq" in loc, "actual-G1 deadline requires a trace payload locator")
        if "trace_seq" in loc:
            seq = loc["trace_seq"]
            need(type(seq) is int and seq in self.rows, "actual-G1 original locator has an unknown trace sequence")
            file, raw_ref = self.rows[seq]
            if original == self.trace:
                need(not require_payload and file == ref, "actual-G1 original locator differs from its trace row")
            elif raw_ref != original.ref():
                # The exactly matched FS04 result supplies these associations.
                ancillary = (
                    ("payload_sha256" in loc and original.ref() == self.frame_ref)
                    or ("root_seq" in loc and "logical_step" in loc
                        and re.fullmatch(r"runtime/worker-[0-9]+/root-step", original.relative))
                    or re.fullmatch(r"runtime/governance/[0-9]{8}-(?:ack|decision)\.json", original.relative)
                )
                need(not require_payload and ancillary, "actual-G1 original locator differs from its event raw_ref")
                ref["traceAssociation"] = "Reported by the pinned FS04 checker"
            ref["trace_seq"] = str(seq)
        return original, ref

    def trace_rows(self, file_ref, run, compact):
        self.trace = trace = self.file_ref(file_ref)
        offset = 0
        with trace.path.open("rb") as stream:
            for seq, line in enumerate(stream, 1):
                need(line.endswith(b"\n"), "actual-G1 trace has a row without LF")
                row = strict_json(line)
                need(type(row["seq"]) is int and row["seq"] == seq and row["run_id"] == run,
                     "actual-G1 trace row sequence or run ID mismatch")
                stop = offset + len(line)
                file = {"artifact": trace.relative, "sha256": trace.sha256, "locator": f"bytes:{offset}:{stop}"}
                raw_ref = self.file_ref(row["raw_ref"]).ref()
                self.rows[seq] = file, raw_ref
                yield {
                    **{key: str(row[key]) for key in ("seq", "event_id", "source", "source_seq", "produced_us",
                                                    "delivered_us", "recipient", "kind", "outcome")},
                    "filterIds": {key: compact(row[key]) for key in ("event_id", "source", "recipient")},
                    "file": file, "lineSha256": sha256(line).hexdigest(), "rawRef": raw_ref,
                    "raw": line[:-1].decode("utf-8"), "fixtureIds": {},
                }
                offset = stop


CODE_ATTRIBUTION = {
    ("binding", "pins"), ("binding", "native_proto"), ("binding", "producer_codec_sources"),
    ("checker", "shared_primitives"), ("checked_prefix", "controls", "shared_primitives"),
}


def check_locations(report, originals, path=()):
    if path in CODE_ATTRIBUTION:
        return
    if isinstance(report, dict):
        if "absolute_original_path" in report:
            originals.location(report)
        else:
            for key, value in report.items():
                check_locations(value, originals, (*path, key))
    elif isinstance(report, list):
        for item in report:
            check_locations(item, originals, path)


def whole_original(originals, loc, path):
    original, ref = originals.location(loc)
    need(original.path == path and ref["locator"] == f"bytes:0:{original.size}" and "trace_seq" not in ref,
         f"actual-G1 report binding differs from original: {path.name}")
    return original


def view(bundle_path, bundle_raw, report, report_raw, sample, pretty, compact):
    root = bundle_path.parent
    bundle = strict_json(bundle_raw)
    manifest = bundle["manifest"]
    originals = Originals(root, bundle["streams"].get("frames"))
    binding = report["binding"]
    official = whole_original(originals, binding["official_bundle"], bundle_path)
    whole_original(originals, binding["bundle"], bundle_path)
    outer = whole_original(originals, binding["outer_manifest"], root / "manifest.json")
    runtime = report["runtime"]
    whole_original(originals, runtime["outer_manifest"], outer.path)
    wrapper = strict_json(outer.path.read_bytes())
    need(wrapper["bundle"] == official.ref() and bundle["check_report"] is None and wrapper["check_report"] is None
         and binding["run_id"] == manifest["run_id"] == wrapper["run_id"]
         and binding["attempt_id"] == manifest["attempt_id"] == wrapper["attempt_id"]
         and binding["producer_candidate"] == manifest["candidate"] == wrapper["requested_candidate"],
         "actual-G1 report, bundle and outer manifest identity mismatch")

    rows = list(originals.trace_rows(bundle["streams"]["trace"], manifest["run_id"], compact))
    check_locations(report, originals)

    refs = {}

    def display_location(row):
        loc = row["original"]
        original, ref = originals.location(loc, require_payload=row.get("id") == DEADLINE_ASSERTION)
        key = ref["artifact"], ref["locator"]
        if key not in refs:
            start, length = loc["byte_offset"], loc["byte_length"]
            with original.path.open("rb") as stream:
                stream.seek(start)
                excerpt = stream.read(min(length, PREVIEW_BYTES))
            refs[key] = {**ref, "format": "hex", "preview": excerpt.hex(" "), "truncated": length > len(excerpt)}
        return ref

    assertions = [{"id": row["id"], "verdict": row["verdict"], "raw": pretty(row),
                   "refs": [display_location(row)] if row.get("original") is not None else []}
                  for row in report["protocol_assertions"]]
    difference = report["first_difference"]
    first_difference = [display_location(difference)] if difference and difference.get("original") else []
    streams = []
    for name, entry in report["streams"].items():
        ref = None if entry is None else originals.location(entry["file"])[0].ref()
        need(ref == bundle["streams"][name], f"actual-G1 stream report binding mismatch: {name}")
        availability = ("Missing · declared null" if entry is None else
                        "Verified empty stream" if entry.get("known_empty") else
                        f"{entry['index_entries']} indexed entries" if "index_entries" in entry else
                        "Original trace decoded" if name == "trace" else "Original bytes checked")
        streams.append({"name": name, "ref": ref, "members": [], "availability": availability})

    controls = report["checked_prefix"].get("controls", {})
    observations = report.get("producer_observations", {})
    synthetic = report.get("fixture_only") is True
    preview_paths = {ref["artifact"] for ref in refs.values()}
    preview_paths.update(stream["ref"]["path"] for stream in streams if stream["ref"] is not None)
    deadline = None
    if difference and difference.get("id") == DEADLINE_ASSERTION:
        deadline = {"Expected deadline (virtual µs)": str(difference["expected"]),
                    "Observed deadline (virtual µs)": str(difference["observed"])}
    return {
        "actualCompanion": {
            "suiteVerdict": report["f1_suite_verdict"], "evidenceIntegrity": report["evidence_integrity"],
            "deadline": deadline,
            "runtime": {"Runtime status": runtime["status"], "Runtime exit code": str(runtime["exit_code"]),
                        "Terminal virtual time (µs)": str(runtime.get("trace_endpoint", {}).get("tick_us", "Unknown"))},
            "controls": {"Authorized authority records": str(controls["authorized_authority_records"]),
                         "Governance releases": str(len(controls["governance"]["releases"])),
                         "Producer Force resolutions": str(controls["producer_force_resolutions"]),
                         "Independent GFR effective controls verified": compact(controls["independent_gfr_effective_controls_verified"])}
                        if controls else None,
            "producerObservations": {name: str(count) for name, count in observations.get("counts", {}).items()},
            "codeAttribution": pretty({"input_pins": binding.get("pins"), "native_proto": binding.get("native_proto"),
                                       "producer_codec_sources": binding.get("producer_codec_sources"),
                                       "checker_shared_primitives": report["checker"].get("shared_primitives"),
                                       "control_shared_primitives": controls.get("shared_primitives")}),
        },
        "case": wrapper["case_id"],
        "sample": {"sample": sample or synthetic, "synthetic": synthetic, "notice": None, "notice_sha256": None},
        "provenance": bundle["provenance"], "verdict": report["verdict"],
        "binding": {"Producer candidate SHA": binding["producer_candidate"], "Checker SHA": report["checker"]["revision"],
                    "Run ID": binding["run_id"], "Attempt ID": binding["attempt_id"],
                    "Archive backend": manifest["backend_kind"], "Original archive": str(root),
                    "Original bundle SHA-256": official.sha256, "Outer manifest SHA-256": outer.sha256,
                    "Companion report SHA-256": sha256(report_raw).hexdigest()},
        "reportBinding": pretty(binding), "archive": pretty(bundle), "report": report_raw.decode("utf-8"),
        "summary": pretty({key: report[key] for key in ("verdict", "f1_suite_verdict", "evidence_integrity",
                                                       "runtime_attempts_observed", "completed_f1_cases", "passed_f1_cases",
                                                       "effective_control_total", "control_completeness") if key in report}),
        "limits": pretty(manifest["limits"]), "wallPause": pretty(manifest["wall_pause"]),
        "assertions": assertions, "refs": list(refs.values()), "missingIntervals": [],
        "firstDifference": first_difference, "firstDifferenceValue": pretty(difference), "cutConflict": None,
        "gaps": report["missing_facts"], "rows": rows, "streams": streams,
        "artifacts": {original.relative: original.preview() for original in originals.files.values()
                      if original.relative in preview_paths},
    }
