"""Targeted FS06 checks against a copy of the supplied FS04 component fixture."""

import argparse
from copy import deepcopy
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import generate


DATA_START = '<script type="application/json" id="replay-data">'
OPTIONS = None


def data_from(page):
    return json.loads(page.split(DATA_START, 1)[1].split("</script>", 1)[0])


class ReplayTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(dir=OPTIONS.scratch, prefix="fs06-unit-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.archive = self.root / "archive"
        shutil.copytree(OPTIONS.fixture.parent, self.archive)
        self.bundle_path = self.archive / OPTIONS.fixture.name
        self.bundle = json.loads(self.bundle_path.read_bytes())
        self.report = self.root / "report.json"
        shutil.copyfile(OPTIONS.report, self.report)
        self.checker = OPTIONS.fs04_root

    def generate(self, output="export", *extra, sample=True):
        command = [
            sys.executable, "-B", str(Path(generate.__file__)),
            "--bundle", str(self.bundle_path), "--report", str(self.report),
            "--fs04-root", str(self.checker), "--output", str(self.root / output),
            *extra,
        ]
        if sample:
            command.append("--sample")
        return subprocess.run(command, text=True, capture_output=True, check=False)

    def export(self, output="export"):
        result = self.generate(output)
        self.assertEqual(result.returncode, 0, result.stderr)
        return (self.root / output / "index.html").read_text(encoding="utf-8")

    def reject(self, diagnostic, *, sample=True):
        result = self.generate("rejected", sample=sample)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(diagnostic, result.stderr)
        self.assertFalse((self.root / "rejected").exists())

    def write_artifact(self, path, raw):
        (self.archive / path).write_bytes(raw)
        return {"path": path, "sha256": generate.digest(raw)}

    def write_json(self, path, value):
        return self.write_artifact(path, generate.compact(value).encode())

    def save_bundle(self):
        self.write_json(self.bundle_path.name, self.bundle)

    def build_fixture_report(self):
        self.save_bundle()
        evidence, report = generate.load_checker(self.checker)
        intake = evidence.Intake(self.bundle_path)
        value = report.build_report(intake)
        report.validate_report(value, intake)
        self.report.write_text(generate.pretty(value), encoding="utf-8")
        return value

    def test_supplied_fixture_and_repeatability(self):
        self.reject("--sample", sample=False)
        page = self.export()
        self.assertEqual(page, self.export("repeat"))
        data = data_from(page)
        self.assertEqual(data["report"], OPTIONS.report.read_text(encoding="utf-8"))
        self.assertEqual(data["verdict"], "INCONCLUSIVE")
        self.assertEqual(list(data["axes"].values()), ["INCONCLUSIVE"] * 4)
        self.assertEqual(data["sutCount"], "0")
        self.assertEqual(data["sample"]["notice"].strip(), "TEST ONLY. No runtime or production evidence.")
        self.assertEqual(data["provenance"], "recorded")
        self.assertEqual(data["scope"]["archive_provenance"], "RECORDED_LABEL_ONLY")
        self.assertEqual([row["outcome"] for row in data["rows"]], ["COMMITTED", "WAIT", "REJECT", "REPLAY"])
        self.assertEqual([row["file"]["locator"] for row in data["rows"]], ["line:1", "line:2", "line:3", "line:4"])
        self.assertEqual([row["event_id"] for row in data["rows"]], ["41", "43", "42", "43"])
        self.assertEqual({stream["name"]: stream["availability"] for stream in data["streams"]}["g_rows"],
                         "Missing · declared null")

    def test_report_changes_rejected_and_prior_export_preserved(self):
        page = self.export()
        original = json.loads(self.report.read_bytes())
        for key, value in (
            ("candidate_sha", "a" * 40), ("checker_sha", "b" * 40),
            ("run_id", "2" * 64), ("attempt_id", "other-attempt"),
            ("manifest_sha256", "3" * 64), ("dirty", True),
        ):
            with self.subTest(key=key):
                report = deepcopy(original)
                report["binding"][key] = value
                self.report.write_text(json.dumps(report), encoding="utf-8")
                self.reject("binding." + key)
        for field, value in (("observed", False), ("input_position", {
            **original["assertions"][0]["input_position"], "locator": "line:999",
        })):
            with self.subTest(field=field):
                report = deepcopy(original)
                report["assertions"][0][field] = value
                self.report.write_text(json.dumps(report), encoding="utf-8")
                self.reject("evidence locator" if field == "input_position" else "assertions.bundle-inputs.observed")
        self.assertNotEqual(self.generate().returncode, 0)
        self.assertEqual((self.root / "export" / "index.html").read_text(encoding="utf-8"), page)

    def test_child_byte_change_and_absence(self):
        child = self.archive / "inputs/binaries-member.bin"
        child.write_bytes(b"changed original bytes")
        self.reject("inputs.binaries[0].sha256")
        child.unlink()
        self.reject("inputs/binaries-member.bin")

    def test_checker_revision_and_final_index_rejected(self):
        checker = self.checker
        self.checker = Path(generate.__file__).resolve().parents[4]
        self.reject("FS04 checker revision")
        self.checker = checker
        self.bundle["check_report"] = {"input_bundle": self.bundle["streams"]["trace"],
                                       "report": self.bundle["streams"]["frames"]}
        self.save_bundle()
        self.reject("supply the hash-linked original pre-report bundle")

    def test_same_tick_chunk_order_exact_integers_and_literal_html(self):
        path = self.bundle["streams"]["trace"]["path"]
        rows = [json.loads(line) for line in (self.archive / path).read_bytes().splitlines()]
        payload = "</script><img src=x onerror=alert(1)> Ω 🧪"
        bits = (1 << 64) - 1
        for row in rows:
            row["kind"] = payload
            row["source_seq"] = bits - 4 + row["source_seq"]
            row["delivered_us"] = bits
        lines = [(generate.compact(row) + "\n").encode() for row in rows]
        first = self.write_artifact("streams/z.jsonl", b"".join(lines[:2]))
        second = self.write_artifact("streams/a.jsonl", b"".join(lines[2:]))
        index = "streams/trace-index.json"
        self.bundle["streams"]["trace"] = self.write_json(index, [first, second])
        scenario = self.bundle["manifest"]["inputs"]["scenario"]["path"]
        value = json.loads((self.archive / scenario).read_bytes())
        value["case_id"] = "arbitrary-second-case"
        value["end"]["hard_end_us"] = bits
        self.bundle["manifest"]["inputs"]["scenario"] = self.write_json(scenario, value)
        for name, line in (("start", lines[0]), ("last", lines[-1])):
            self.bundle["manifest"][name].update(tick_us=bits, event_sha256=generate.digest(line))
        self.bundle["snapshot"]["through"] = self.bundle["manifest"]["start"]
        self.write_artifact("fixture-notice.txt", b"TEST ONLY. Synthetic input.")
        self.build_fixture_report()

        page = self.export()
        data = data_from(page)
        self.assertNotIn(payload, page)
        self.assertEqual(data["case"], "arbitrary-second-case")
        self.assertTrue(data["sample"]["synthetic"])
        self.assertEqual([row["kind"] for row in data["rows"]], [payload] * 4)
        self.assertEqual([row["delivered_us"] for row in data["rows"]], [str(bits)] * 4)
        self.assertEqual([row["source_seq"] for row in data["rows"]],
                         [str(bits - 3), str(bits - 1), str(bits - 2), str(bits - 1)])
        self.assertEqual([row["file"]["artifact"] for row in data["rows"]], [first["path"]] * 2 + [second["path"]] * 2)
        self.assertEqual([row["file"]["locator"] for row in data["rows"]], ["line:1", "line:2", "line:1", "line:2"])
        self.bundle["streams"]["trace"] = self.write_json(index, [second, first])
        self.save_bundle()
        self.reject(".seq")

    def test_bound_checker_cut_conflict_remains_fail_with_limit(self):
        self.bundle["manifest"]["stop_reason"] = "RESOURCE_LIMIT"
        self.bundle["manifest"]["last"]["event_sha256"] = "e" * 64
        report = self.build_fixture_report()
        data = data_from(self.export())
        self.assertEqual(data["verdict"], "FAIL")
        self.assertEqual(json.loads(data["summary"]), report["summary"])
        self.assertIn("manifest.last.event_sha256", data["cutConflict"])
        self.assertEqual(data["firstDifference"][0]["locator"], "json:/manifest/last")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", required=True, type=Path)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--fs04-root", required=True, type=Path)
    parser.add_argument("--scratch", required=True, type=Path)
    OPTIONS = parser.parse_args()
    unittest.main(argv=[sys.argv[0], "-v"])
