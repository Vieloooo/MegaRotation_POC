"""Lightweight regression tests for RS06 archival and review gates."""

from copy import deepcopy
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

import bundle
from force_tools import runner as force
import run


class RunnerTest(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def put(self, root, name, data):
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data if isinstance(data, bytes) else force.json_bytes(data))
        return bundle.file_ref(root, name)

    def test_checker_cli_and_scope_cannot_authorize_long(self):
        archive = force.Archive(self.root)
        ref, scenario, _, events = bundle.make_interface(archive)
        manifest = run.manifest_base(self.root, "test")
        # Marking a synthetic packet as an execution must not turn interface PASS into case PASS.
        candidate = "1" * 40
        binaries = {"m1-smoke": "2" * 64}
        manifest.update(scenario=ref, events=events, execution="EXECUTED", termination="complete", synthetic=False,
                        layer="end_to_end", candidate_commit=candidate, binary_sha256=binaries,
                        case_id=scenario["case_id"], run_id=scenario["run_id"])
        archive.finish(manifest)
        pin = force.hash_file(self.root / "manifest.json")
        interface = self.root / "interface.json"
        self.assertEqual(bundle.check_bundle(self.root, pin, interface, "interface"), 0)
        self.assertEqual(bundle.check_bundle(self.root, pin, self.root / "case.json", "case"), 2)
        self.assertEqual(bundle.check_bundle(self.root, "a" * 64, self.root / "wrong.json", "interface"), 4)
        with self.assertRaisesRegex(run.Pending, "same-revision RS05 PASS"):
            run.checker_pass({"manifest": self.root / "manifest.json", "manifest_sha256": pin,
                              "report": interface, "report_sha256": force.hash_file(interface)},
                             manifest, scenario["case_id"])

    def test_timeout_retains_framed_rows_and_open_tail(self):
        archive = force.Archive(self.root)
        ref, scenario, profile, events = bundle.make_interface(archive)
        original = (self.root / events["path"]).read_bytes()
        body = self.root / "runtime/events.jsonl"
        manifest = run.manifest_base(self.root, "test")
        manifest.update(scenario=ref, run_id=scenario["run_id"], fault_batch_count=0,
                        end=scenario["end"], limits=profile["limits"])
        child = (
            "from pathlib import Path; import time; p=Path('runtime/events.jsonl'); "
            "p.parent.mkdir(); p.write_bytes(" + repr(original + b'{"open":') + "); time.sleep(20)"
        )
        run.launch([sys.executable, "-B", "-c", child], self.root, "runtime", os.environ, manifest, 1, 0, None)
        bundle.collect_capture(self.root, manifest)
        self.assertEqual(manifest["termination"], "truncated")
        self.assertEqual(manifest["stop_reason"], "wall_time_limit")
        self.assertEqual(bundle.checked_ref(self.root, manifest["events"]).read_bytes(), original)
        self.assertEqual(bundle.checked_ref(self.root, manifest["original_events"]), body)
        self.assertTrue(body.read_bytes().endswith(b'{"open":'))
        self.assertIsNotNone(manifest["last_tick_us"])

    def test_short_gate_uses_component_scope_for_named_t11_only(self):
        archive = force.Archive(self.root)
        case = "E2-t11-expire-equality"
        scenario_ref, scenario, _ = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
        raw = archive.put("raw", "inputs/raw.bin", b"fixture raw transaction")
        request = archive.put("request", "inputs/request.json", b"{}")
        identity = {"schema_version": 1, "case_id": case, "run_id": scenario["run_id"],
                    "scenario_sha256": scenario_ref["sha256"], "raw_tx_ref": raw, "request_ref": request}
        frame = archive.put("named", "inputs/directed-input.json", force.json_bytes(identity))
        producer, binaries = "1" * 40, {"local_state_machine": "a" * 64}
        state = {"case_id": case, "run_id": scenario["run_id"], "scenario": scenario_ref,
                 "candidate_commit": producer, "binary_sha256": binaries,
                 "execution": "ARCHIVED_EXISTING", "termination": "complete", "layer": "component",
                 "verification_scope": "state_machine", "synthetic": False,
                 "directed_resume": {"input": frame, "raw_tx_ref": raw, "request_ref": request}}
        archive.finish(state)
        path = self.root / "manifest.json"
        manifest_sha = force.hash_file(path)
        authority = {"candidate_commit": producer, "binary_sha256": binaries,
                     "evidence_manifest_sha256": manifest_sha, "checker_sha256": run.checker_fingerprint()}
        report = {"case_id": case, "run_id": scenario["run_id"], "status": "PASS",
                  "layer": "component", "provenance": authority}
        report_ref = self.put(self.root, "report.json", report)
        record = {"manifest": str(path), "manifest_sha256": manifest_sha,
                  "report": str(self.root / report_ref["path"]), "report_sha256": report_ref["sha256"]}
        long_run = {"candidate_commit": "2" * 40, "binary_sha256": {"m1-smoke": "b" * 64}}
        self.assertEqual(run.checker_pass(record, long_run, case)[1]["layer"], "component")
        with self.assertRaisesRegex(ValueError, "required layer"):
            run.checker_pass(record, long_run, "E2")
        (self.root / raw["path"]).write_bytes(b"substitution")
        with self.assertRaisesRegex(ValueError, "stale evidence digest"):
            run.checker_pass(record, long_run, case)

    def test_event_limit_retains_committed_prefix(self):
        archive = force.Archive(self.root)
        _, scenario, _, events = bundle.make_interface(archive)
        entire = (self.root / events["path"]).read_bytes()
        self.put(self.root, "runtime/events.jsonl", entire)
        prefix, count, last, original, over_limit = bundle.committed_prefix(
            self.root, "runtime/events.jsonl", scenario["run_id"], max_events=1, allow_open_tail=False)
        self.assertEqual(count, 1)
        self.assertEqual(last["seq"], 1)
        self.assertTrue(over_limit)
        self.assertEqual(bundle.checked_ref(self.root, prefix).read_bytes(), entire.splitlines(keepends=True)[0])
        self.assertEqual(bundle.checked_ref(self.root, original).read_bytes(), entire)

    def test_pair_rejects_missing_receipt_and_finds_first_difference(self):
        roots = [self.root / name for name in ("base", "pause")]
        manifests = []
        scenario_path = run.HERE / "cases/E2.json"
        scheduled = run.load_json(scenario_path)
        for root in roots:
            root.mkdir()
            archive = force.Archive(root)
            ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, scenario_path)
            bundle.bind_corpus(archive, scenario, run.HERE)
            manifest = run.manifest_base(root, "test")
            manifest.update(execution="EXECUTED", termination="complete", layer="end_to_end", synthetic=False,
                            checkout_before={"dirty": False}, scenario=ref, profile=scenario["profile"],
                            materials=profile["materials"], files=archive.files, end=scenario["end"],
                            run_id=scenario["run_id"], seeds=scenario["seeds"])
            manifests.append(manifest)
        baseline, paused = manifests
        paused["wall_pause"] = run.WALL_PAUSE
        self.assertEqual(run.pair_capture(roots[0], baseline, roots[1], paused)["status"], "INCONCLUSIVE")
        row = {"kind": "native_grant", "outcome": "COMMITTED", "run_id": scheduled["run_id"],
               "delivery": {"event_id": 3, "produced_tick_us": 1, "delivered_tick_us": 1},
               "raw_ref": None, "committed_ack_ref": None, "outcome_ref": None}
        for root, manifest in zip(roots, manifests, strict=True):
            row["raw_ref"] = self.put(root, "first-grant.bin", b"fixture-protobuf")
            manifest["events"] = self.put(root, "events.jsonl", row)
            manifest["pair_streams"] = {name: self.put(root, f"{name}.bin", b"same")
                                        for name in bundle.PAIR_STREAMS}
        witness = {**run.WALL_PAUSE, "schema_version": 1, "run_id": scheduled["run_id"],
                   "elapsed_us": 670_000, "event_id": 3, "tick_us": 1, "pid": 1,
                   "logical_step_id": 1, "grant_hash": "4" * 64, "grant_ref": row["raw_ref"]}
        paused["wall_pause_receipt"] = self.put(roots[1], "wrong-wall.json", {**witness, "event_id": 4})
        with self.assertRaisesRegex(ValueError, "first original committed Grant"):
            run.pair_capture(roots[0], baseline, roots[1], paused)
        paused["wall_pause_receipt"] = self.put(roots[1], "wall.json", witness)
        self.assertEqual(run.pair_capture(roots[0], baseline, roots[1], paused)["status"], "MATCH")
        changed = deepcopy(row)
        changed["delivery"]["delivered_tick_us"] = 2
        paused["events"] = self.put(roots[1], "events.jsonl", changed)
        result = run.pair_capture(roots[0], baseline, roots[1], paused)
        self.assertEqual((result["status"], result["stream"], result["first_difference"]["baseline"][0]),
                         ("DIFFERENT", "events", 1))
        (roots[1] / "events.jsonl").write_bytes(b"tampered\n")
        with self.assertRaisesRegex(ValueError, "stale evidence digest"):
            run.pair_capture(roots[0], baseline, roots[1], paused)


if __name__ == "__main__":
    unittest.main()
