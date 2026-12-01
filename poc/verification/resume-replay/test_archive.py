import hashlib
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from archive import check_order, checked_bytes, checked_lines
from export_replay import DEFAULT_SOURCE, HERE, bind_report, bind_supplement, export, pair_report, read_json


class ArchiveInputs(unittest.TestCase):
    def test_hash_size_and_utf8_line_offsets(self):
        lines = ['{"kind":"切面"}\n'.encode(), b'{"kind":"reset"}\n']
        content = b"".join(lines)
        with TemporaryDirectory() as temp:
            root = Path(temp)
            target = root / "trace.jsonl"
            target.write_bytes(content)
            pin = {"path": target.name, "sha256": hashlib.sha256(content).hexdigest(), "bytes": len(content)}
            records = list(checked_lines(root, pin))
            self.assertEqual(records[1][1:3], (len(lines[0]), len(content)))
            with self.assertRaisesRegex(ValueError, "size mismatch"):
                checked_bytes(root, {**pin, "bytes": len(content)+1})
            target.write_bytes(content.replace(b"reset", b"close"))
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                list(checked_lines(root, pin))

    def test_escape_rejected(self):
        with TemporaryDirectory() as temp:
            parent = Path(temp)
            root = parent / "archive"
            root.mkdir()
            target = parent / "report.json"
            target.write_bytes(b"{}")
            (root / "link.json").symlink_to(target)
            pin = {"sha256": hashlib.sha256(target.read_bytes()).hexdigest()}
            for name in ("../report.json", str(target), "link.json"):
                with self.subTest(name=name), self.assertRaisesRegex(ValueError, "outside archive"):
                    checked_bytes(root, {"path": name, **pin})

    def test_duplicate_sequence_and_virtual_time_inversion(self):
        self.assertEqual(check_order({"seq": 4}, 50, (2, 50)), (4, 50))
        for seq, tick in ((2, 50), (1, 50), (3, 49), (3, 50.5)):
            with self.subTest(seq=seq, tick=tick), self.assertRaisesRegex(ValueError, "out of order"):
                check_order({"seq": seq}, tick, (2, 50))

    def test_pair_reports_bound_by_manifest_even_when_run_id_is_equal(self):
        catalog = json.loads((HERE / "sources.json").read_bytes())
        pair = pair_report(DEFAULT_SOURCE, catalog)
        self.assertEqual(pair["status"], "MATCH")
        specs = {r["id"]: r for r in catalog["runs"]}
        normal, pin = read_json(DEFAULT_SOURCE, specs["E2"]["manifest"])
        paused, ppin = read_json(DEFAULT_SOURCE, specs["E2-pause"]["manifest"])
        a, _ = read_json(DEFAULT_SOURCE, specs["E2"]["reports"][0])
        b, _ = read_json(DEFAULT_SOURCE, specs["E2-pause"]["reports"][0])
        self.assertEqual((normal["run_id"], normal["case_id"]), (paused["run_id"], paused["case_id"]))
        bind_report(a, normal, pin)
        bind_report(b, paused, ppin)
        with self.assertRaisesRegex(ValueError, "manifest or candidate mismatch"):
            bind_report(a, paused, ppin)
        with self.assertRaisesRegex(ValueError, "manifest or candidate mismatch"):
            bind_report(b, normal, pin)

    def test_supplement_uses_selected_case_and_manifest(self):
        manifest = {"case_id": "current", "candidate_commit": "candidate-A"}
        pin = {"sha256": "a" * 64}
        report = {"candidate": "candidate-A", "attempts": {
            "old": {"manifest_sha256": "b" * 64}, "current": {"manifest_sha256": pin["sha256"]},
        }}
        bind_supplement(report, manifest, pin)
        with self.assertRaisesRegex(ValueError, "manifest mismatch"):
            bind_supplement(report, {**manifest, "case_id": "old"}, pin)
        with self.assertRaisesRegex(ValueError, "candidate mismatch"):
            bind_supplement(report, {**manifest, "candidate_commit": "candidate-B"}, pin)

    def test_export_rejects_sealed_source_destination(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            destination = root / "run" / "export"
            with self.assertRaisesRegex(ValueError, "outside the sealed source"):
                export(root, destination, None)
            self.assertFalse(destination.exists())


if __name__ == "__main__":
    unittest.main()
