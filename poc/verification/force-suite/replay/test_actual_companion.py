"""Synthetic format-only FS06 checks. No actual archive or FS04 dependency."""

from copy import deepcopy
from dataclasses import replace
import json
from pathlib import Path
from subprocess import run
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import actual_companion as actual
import generate


class FormatOnlyTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory(prefix="fs06-format-only-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.archive = self.root / "archive"
        self.archive.mkdir()
        self.checkout = self.root / "checker"
        self.entry = self.checkout / actual.CHECKER_DIR / "intake.py"
        self.entry.parent.mkdir(parents=True)
        self.entry.write_text(
            "import json, os, sys\n"
            "def check_prefix(root):\n"
            "    assert sys.flags.isolated and sys.dont_write_bytecode\n"
            "    assert os.environ['GIT_OPTIONAL_LOCKS'] == '0'\n"
            "    return json.loads((root.parent / 'checker-result.json').read_bytes())\n",
            encoding="utf-8",
        )
        self.checker_revision = "a" * 40
        self.producer = "b" * 40
        self.code = generate.digest(self.entry.read_bytes())
        self.report_path = self.root / "detached.json"
        self.output = self.root / "output"
        self.output.mkdir()
        (self.output / "index.html").write_bytes(b"earlier view")

        payload_one = self.write("raw/a.json", {"producer": "FORMAT ONLY"})
        self.payload = self.write("raw/b.json", {"deadline_us": 32750000})
        self.frame = self.write("native.frames", b"\x00\x01\x02\x03")
        lines = [self.encode({"seq": seq, "run_id": "same-run", "kind": "ForceResolution", "source": "fixture",
                              "recipient": "fixture", "source_seq": seq, "event_id": seq, "raw_ref": self.ref(payload),
                              "produced_us": 10 + seq, "delivered_us": 10 + seq, "outcome": "COMMITTED"})
                 for seq, payload in enumerate((payload_one, self.payload), 1)]
        self.trace = self.write("trace.jsonl", b"".join(lines))
        self.trace_first = {**self.trace, "byte_length": len(lines[0]), "trace_seq": 1}
        self.bundle = self.write("evidence-bundle.json", {
            "streams": {"trace": self.ref(self.trace), "frames": self.ref(self.frame), "d_rows": None},
            "manifest": {"run_id": "same-run", "attempt_id": "fixture-only", "candidate": self.producer,
                         "backend_kind": "fixture", "limits": {}, "wall_pause": None},
            "check_report": None, "provenance": "synthetic format only",
        })
        self.outer = self.write("manifest.json", {
            "bundle": self.ref(self.bundle), "case_id": "FORMAT ONLY", "attempt_id": "fixture-only",
            "run_id": "same-run", "requested_candidate": self.producer, "check_report": None,
        })
        self.bundle_path = Path(self.bundle["absolute_original_path"])
        attribution = {**self.payload, "absolute_original_path": str(self.entry)}
        assertion = {"id": actual.DEADLINE_ASSERTION, "verdict": "FAIL", "detail": "Synthetic deadline comparison",
                     "expected": 42000000, "observed": 32750000, "original": {**self.payload, "trace_seq": 2}}
        self.report = {
            "report_version": actual.VERSION, "verdict": "FAIL", "f1_suite_verdict": "INCONCLUSIVE",
            "evidence_integrity": "CHECKED_AVAILABLE_PREFIX", "fixture_only": False,
            "checker": {"revision": self.checker_revision, "dirty": False, "code": {"intake.py": self.code}},
            "binding": {"bundle": self.bundle, "official_bundle": self.bundle, "outer_manifest": self.outer,
                        "producer_candidate": self.producer, "run_id": "same-run", "attempt_id": "fixture-only",
                        "pins": attribution},
            "runtime": {"status": "COMPLETED", "exit_code": 0, "outer_manifest": self.outer,
                        "trace_endpoint": {"tick_us": 12}, "trace": self.trace_first},
            "streams": {"trace": {"file": self.trace}, "frames": {"file": self.frame}, "d_rows": None},
            "checked_prefix": {"controls": {"authorized_authority_records": 1, "producer_force_resolutions": 1,
                                            "governance": {"releases": [None] * 7}, "shared_primitives": [attribution],
                                            "independent_gfr_effective_controls_verified": False},
                               "native": {"wire_payload": {**self.frame, "trace_seq": 1, "payload_sha256": self.frame["sha256"]}}},
            "producer_observations": {"counts": {"GAccepted": 1}},
            "first_difference": assertion, "protocol_assertions": [deepcopy(assertion)],
            "missing_facts": ["Independent G/Inbox/DA/D prefix proof"],
        }

    @staticmethod
    def encode(value):
        return (json.dumps(value, ensure_ascii=False) + "\n").encode()

    def write(self, relative, value):
        path = self.archive / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        raw = value if isinstance(value, bytes) else self.encode(value)
        path.write_bytes(raw)
        return {"absolute_original_path": str(path), "sha256": generate.digest(raw), "byte_offset": 0, "byte_length": len(raw)}

    def ref(self, location):
        return {"path": Path(location["absolute_original_path"]).relative_to(self.archive).as_posix(), "sha256": location["sha256"]}

    def fake_git(self, root, *args):
        self.assertEqual(root, self.checkout)
        return {"--show-toplevel": str(root), "HEAD": self.checker_revision,
                "--ignore-submodules=none": ""}[args[-1]]

    def pin(self, report, checked=None):
        raw = self.encode(report)
        self.report_path.write_bytes(raw)
        (self.root / "checker-result.json").write_bytes(self.encode(report if checked is None else checked))
        return actual.ActualPin(self.checker_revision, {str(actual.CHECKER_DIR / "intake.py"): self.code},
                                self.bundle_path, self.bundle["sha256"], self.report_path, generate.digest(raw))

    def project(self, pin, bundle=None, report=None):
        with patch.object(actual, "ACTUAL_PIN", pin), patch.object(generate, "git", side_effect=self.fake_git):
            return generate.project(bundle or self.bundle_path, report or self.report_path, self.checkout, sample=True)

    def test_scoped_fail_round_trips_and_inconclusive_remains_separate(self):
        data = self.project(self.pin(self.report))
        self.assertTrue(data["sample"]["sample"])
        self.assertEqual(data["report"], self.report_path.read_text(encoding="utf-8"))
        self.assertEqual(data["verdict"], "FAIL")
        self.assertEqual(data["actualCompanion"]["suiteVerdict"], "INCONCLUSIVE")
        self.assertEqual(data["actualCompanion"]["evidenceIntegrity"], "CHECKED_AVAILABLE_PREFIX")
        self.assertEqual(data["actualCompanion"]["runtime"]["Runtime exit code"], "0")
        self.assertEqual(data["actualCompanion"]["controls"]["Governance releases"], "7")
        self.assertEqual(list(data["actualCompanion"]["deadline"].values()), ["42000000", "32750000"])
        self.assertEqual(data["binding"]["Checker SHA"], self.checker_revision)
        self.assertEqual(data["binding"]["Producer candidate SHA"], self.producer)
        self.assertNotIn("axes", data)
        self.assertNotIn("coverage", data)
        ref, = data["firstDifference"]
        self.assertEqual((ref["artifact"], ref["trace_seq"], ref["locator"]),
                         ("raw/b.json", "2", f"bytes:0:{self.payload['byte_length']}"))
        self.assertEqual(bytes.fromhex(data["refs"][0]["preview"]), Path(self.payload["absolute_original_path"]).read_bytes())
        self.assertNotIn(str(self.entry), data["artifacts"])
        self.assertIn(str(self.entry), data["actualCompanion"]["codeAttribution"])
        self.assertIn(b"Exact companion report text", generate.render(data))

        self.report.update(verdict="INCONCLUSIVE", first_difference=None, protocol_assertions=[])
        data = self.project(self.pin(self.report))
        self.assertEqual(data["verdict"], "INCONCLUSIVE")
        self.assertEqual(data["firstDifference"], [])

    def test_protocol_locations_reject_invalid_originals(self):
        symlink = self.archive / "raw/alias.json"
        symlink.symlink_to(Path(self.payload["absolute_original_path"]))
        for replacement, diagnostic in (
            ({"absolute_original_path": str(self.entry)}, "escapes the archive"),
            ({"absolute_original_path": str(symlink)}, "crosses a symlink"),
            ({"sha256": "0" * 64}, "SHA-256 mismatch"),
            ({"byte_length": self.payload["byte_length"] + 1}, "byte range"),
            ({"byte_offset": False}, "byte range"),
            ({"trace_seq": 1}, "event raw_ref"),
            ({"trace_seq": 3}, "unknown trace sequence"),
        ):
            with self.subTest(replacement=replacement):
                report = deepcopy(self.report)
                report["first_difference"]["original"].update(replacement)
                with self.assertRaisesRegex(ValueError, diagnostic):
                    self.project(self.pin(report))

        report = deepcopy(self.report)
        report["runtime"]["trace"]["trace_seq"] = 2
        with self.assertRaisesRegex(ValueError, "differs from its trace row"):
            self.project(self.pin(report))

        report = deepcopy(self.report)
        report["first_difference"]["original"] = {**self.frame, "trace_seq": 2, "payload_sha256": self.frame["sha256"]}
        with self.assertRaisesRegex(ValueError, "event raw_ref"):
            self.project(self.pin(report))

    def test_empty_ranges_at_eof(self):
        originals = actual.Originals(self.archive, None)
        empty = self.write("empty.txt", b"")
        payload_size = self.payload["byte_length"]
        for loc, offset in ((empty, 0), ({**self.payload, "byte_offset": payload_size, "byte_length": 0}, payload_size)):
            with self.subTest(offset=offset):
                _, ref = originals.location(loc)
                self.assertEqual(ref["locator"], f"bytes:{offset}:{offset}")
                with self.assertRaisesRegex(ValueError, "byte range"):
                    originals.location({**loc, "byte_offset": offset + 1})

    def test_internal_fixture_label_and_cli_admission(self):
        report = {**self.report, "fixture_only": True}
        pin = self.pin(report)
        data = actual.view(self.bundle_path, self.bundle_path.read_bytes(), report, self.report_path.read_bytes(),
                           False, generate.pretty, generate.compact)
        self.assertTrue(data["sample"]["sample"])
        self.assertTrue(data["sample"]["synthetic"])
        with self.assertRaisesRegex(ValueError, "fixture flag"):
            self.project(pin)

    def test_exact_report_binding_pins_and_strict_recomputation(self):
        pin = self.pin(self.report)
        alternate_bundle = self.archive / "other-bundle.json"
        alternate_bundle.write_bytes(self.bundle_path.read_bytes())
        with self.assertRaisesRegex(ValueError, "original bundle path"):
            self.project(pin, bundle=alternate_bundle)
        alternate_report = self.root / "other-report.json"
        alternate_report.write_bytes(self.report_path.read_bytes())
        with self.assertRaisesRegex(ValueError, "detached report path"):
            self.project(pin, report=alternate_report)
        with self.assertRaisesRegex(ValueError, "detached report SHA-256"):
            self.project(replace(pin, report_sha256="0" * 64))
        with self.assertRaisesRegex(ValueError, "original bundle SHA-256"):
            self.project(replace(pin, bundle_sha256="0" * 64))

        report = deepcopy(self.report)
        report["binding"]["attempt_id"] = "same-run-different-attempt"
        with self.assertRaisesRegex(ValueError, "identity mismatch"):
            self.project(self.pin(report))
        report = deepcopy(self.report)
        report["runtime"]["exit_code"] = False  # False == 0 in Python\'s ordinary equality.
        with self.assertRaisesRegex(ValueError, "differs from the pinned checker result"):
            self.project(self.pin(report, checked=self.report))

    def test_checker_revision_file_dirty_and_missing_output(self):
        for key, value in (("revision", "c" * 40), ("dirty", True)):
            report = deepcopy(self.report)
            report["checker"][key] = value
            with self.assertRaisesRegex(ValueError, "report checker identity"):
                self.project(self.pin(report))
        pin = self.pin(self.report)
        with self.assertRaisesRegex(ValueError, "FS04 checker revision"):
            self.project(replace(pin, checker_revision="c" * 40))
        git_results = [str(self.checkout), self.checker_revision, "", str(self.checkout), self.checker_revision, " M altered"]
        with patch.object(self, "fake_git", side_effect=git_results):
            with self.assertRaisesRegex(ValueError, "checker checkout is dirty"):
                self.project(pin)

        self.entry.write_text("raise SystemExit(1)\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "checker content differs"):
            self.project(pin)
        self.code = generate.digest(self.entry.read_bytes())
        self.report["checker"]["code"]["intake.py"] = self.code
        with self.assertRaisesRegex(ValueError, "did not return the declared report outcome: exit 1"):
            self.project(self.pin(self.report))

    def test_real_cli_rejects_unpinned_and_unknown_and_preserves_output(self):
        self.pin(self.report)
        command = [sys.executable, "-B", generate.__file__, "--bundle", str(self.bundle_path),
                   "--report", str(self.report_path), "--fs04-root", str(self.checkout), "--sample"]
        for version, diagnostic in ((actual.VERSION, "original bundle path differs from its final pin"),
                                    ("unknown-version", "unsupported FS04 report_version")):
            self.report["report_version"] = version
            self.pin(self.report)
            output = self.root / "rejected"
            result = run([*command, "--output", str(output)], capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 1)
            self.assertIn(diagnostic, result.stderr)
            self.assertFalse(output.exists())
        result = run([*command, "--output", str(self.output)], capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 1)
        self.assertIn("output directory already exists", result.stderr)
        self.assertEqual((self.output / "index.html").read_bytes(), b"earlier view")


if __name__ == "__main__":
    unittest.main(verbosity=2)
