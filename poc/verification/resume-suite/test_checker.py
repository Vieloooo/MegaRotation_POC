"""Focused contract and omission vectors for the independent checker."""

from copy import deepcopy
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest

from jsonschema import Draft202012Validator

from archive import Archive, HERE, REPO, decode, digest
from authorization import request_slot
from check import check
from d_inputs import advance
from prefixes import projection
from replay import pelg
from rules import Results, motion, recovery_reason, target_height
from suite import Case, long_schedule, terminal

SAMPLES = REPO / "poc/docs/resume-suite/rs01/interface-samples"


class CheckerTest(unittest.TestCase):
    def setUp(self):
        working = tempfile.TemporaryDirectory()
        self.addCleanup(working.cleanup)
        self.root = Path(working.name)
        shutil.copytree(SAMPLES, self.root, dirs_exist_ok=True)
        ref = self.ref("scenario.synthetic.json")
        self.run_id = decode((self.root / ref["path"]).read_bytes())["run_id"]
        self.rows = decode((self.root / "resume-order.synthetic.json").read_bytes())["events"]
        for row in self.rows:
            row["run_id"] = self.run_id
        self.manifest = {"schema_version": 1, "scenario": ref, "candidate_commit": None,
                         "binary_sha256": {}, "capture_argv": [], "layer": "independent_replay",
                         "termination": "complete"}

    def put(self, name, data):
        (self.root / name).write_bytes(data if isinstance(data, bytes) else json.dumps(data).encode())
        return self.ref(name)

    def ref(self, name):
        return {"path": name, "sha256": digest((self.root / name).read_bytes())}

    def add(self, kind, recipient, ref):
        row = deepcopy(self.rows[-1])
        seq = row["seq"] + 1
        row.update(seq=seq, kind=kind, recipient=recipient, raw_ref=ref, outcome="COMMITTED",
                   replay_position=None, l1_position=None, public_key_us=None,
                   outcome_ref=None, committed_ack_ref=None)
        row["delivery"].update(event_id=10_000 + seq, producer_seq=10_000 + seq)
        self.rows.append(row)
        return row

    def seal(self):
        events = b"".join(json.dumps(row).encode() + b"\n" for row in self.rows)
        self.manifest["events"] = self.put("events.jsonl", events)
        self.put("manifest.json", self.manifest)

    def report(self, scope):
        self.seal()
        report = check(self.root, scope, ["rs05-test"])
        Draft202012Validator(decode((HERE / "report.schema.json").read_bytes())).validate(report)
        return report

    def test_interface_and_cli(self):
        self.assertEqual(self.report("interface")["status"], "PASS")
        out = self.root / "report.json"
        process = subprocess.run([sys.executable, "-B", str(HERE / "check.py"), "--bundle",
                                  str(self.root), "--report", str(out), "--scope", "interface"],
                                 capture_output=True, text=True, check=False)
        self.assertEqual(process.returncode, 0, process.stderr)
        self.assertEqual(decode(out.read_bytes())["status"], "PASS")

    def test_same_block_cut_mismatch_is_first_difference(self):
        self.rows[0]["outcome_ref"] = self.ref("materials/order-cut-two.json")
        self.manifest["termination"] = "truncated"
        report = self.report("case")
        self.assertEqual(report["status"], "FAIL")
        self.assertEqual(report["first_difference"]["check_id"], "T10/G-cut")
        self.assertEqual(report["first_difference"]["at"]["position"]["index"], [33, 1, 1])

    def test_missing_ack_and_does_not_credit_truncated_case(self):
        self.add("regional_result", "publisher", self.put("region.bin", b"H3RS"))
        self.rows = self.rows[-1:]
        self.manifest.update(termination="truncated", last_tick_us=100_000_000)
        report = self.report("case")
        self.assertEqual(report["status"], "INCONCLUSIVE")
        self.assertEqual(report["reason"], "truncated")
        self.assertEqual(report["first_gap"]["check_id"], "Final/ack")

    def test_publisher_path_is_reader_local(self):
        approvals = [{"reader": r, "digest": "same", "sample_seq": 1, "local_us": 76_001_000}
                     for r in ("signer0", "signer1")]
        self.add("publisher_path", "signer0", self.put("publisher.json", {
            "reader": "signer0", "region": 2, "ready": True,
        }))
        self.add("governance_release", "hub", self.put("release.json", {
            "region": 2, "digest": "same", "approvals": approvals,
        }))
        report = self.report("case")
        self.assertEqual(report["status"], "INCONCLUSIVE")
        self.assertTrue(any(row == {"check_id": "P1/publisher-path", "status": "INCONCLUSIVE"}
                            for row in report["coverage"]))
        self.rows[-2]["recipient"] = "signer1"
        report = self.report("case")
        self.assertEqual(report["first_difference"]["check_id"], "P1/reader")

    def test_reject_g_source_as_d_and_prefix_only_case(self):
        self.assertEqual(self.report("case")["status"], "INCONCLUSIVE")
        ref = self.put("regional.json", {"cid": "fixture", "height": 69})
        self.add("g_commit", "gfr_a", ref)
        self.add("d_l1_prefix", "d_b", ref)
        report = self.report("case")
        self.assertEqual(report["first_difference"]["check_id"], "D/source")

    def test_motion_and_reason_boundaries(self):
        observations = [(q * 100_000, q, q * 100_000, q * 100_000, 0) for q in range(3)]
        self.assertTrue(motion(observations, 1_200_000, 0))
        self.assertFalse(motion(observations, 1_200_001, 0))
        self.assertFalse(motion([*observations[:2], observations[1]], 200_000, 0))
        self.assertFalse(motion([*observations, (300_000, 3, 200_000, 300_000, 0)], 300_000, 0))
        self.assertIsNone(recovery_reason(["h0"], ["h0", "h1"], None))
        self.assertEqual(recovery_reason(["h0"], ["h0", "h1"], 0), ("HALTED_D_ADVANCED", 0))
        self.assertEqual(recovery_reason(["h0", "a"], ["h0", "b"], 0), ("HASH_DIVERGENCE", 1))
        self.assertEqual(target_height(64_000_000, 66_000_000, 5, 500_000), 68)
        self.assertIsNone(target_height(64_000_000, 66_000_000, 68, 500_000))

    def test_pelg_finalized_heartbeat(self):
        def little(n, size=8):
            return n.to_bytes(size, "little")
        raw = b"PELG\x01\x00" + little(1, 4) + b"E" + little(1) + little(24_000_000)
        raw += little(24_000_000) + b"\x01" + little(24_001_000) + little(0, 4)
        self.assertEqual(pelg(raw, "heartbeat")["key_us"], 24_000_000)
        with self.assertRaises(ValueError):
            pelg(raw + b"\0", "trailing byte")

    def test_case_gates_can_pass_and_require_dual_execution(self):
        results = Results()
        results.l1_finalized = {7: 15_500_000}
        results.release_frontier = 16_000_000
        row = {"native_hash": "abc", "post_state_root": "def", "metadata": [2, 12_000_000, 4],
               "kept": ["transfer"], "tick_us": 13_021_000}
        for reader in ("d_a", "d_b"):
            results.d_frontiers[reader] = SimpleNamespace(
                block=7, by_height={2: row}, resumes=[], controls=[], source={"artifact": "D", "record": "h2"})
        for reader in ("gfr_a", "gfr_b"):
            results.g_verified[reader, 2] = row
        scenario = {"case_id": "E1", "end": {"hard_end_us": 16_000_000}}
        case = Case(results, {"termination": "complete", "last_tick_us": 16_000_000})
        terminal(case, scenario)
        self.assertFalse(results.gaps or results.differences)
        self.assertIn("case/independent-window", results.passed)
        del results.d_frontiers["d_b"]
        terminal(case, scenario)
        self.assertEqual(results.gaps[-1]["check_id"], "D/d_b/frontier")

    def test_unopened_in_block_da_preserves_earlier_cut(self):
        cut1, cut2 = SimpleNamespace(target=3, position=(9, 0, 1)), SimpleNamespace(target=5, position=(9, 2, 1))
        cuts, falls = [], []
        model = SimpleNamespace(complete=-1, meta=[0], at_end={},
                                override=lambda r: cuts.append(r.position), fallback=lambda: falls.append(model.complete))
        _, resumes, pending = advance(model, 9, [
            ((9, 0, 0), cut1), ((9, 1, 0), "0xunopened"), ((9, 2, 0), cut2)])
        self.assertEqual(resumes, [cut1])
        self.assertEqual(pending, ((9, 1, 0), "0xunopened"))
        self.assertEqual(cuts, [(9, 0, 1)])
        self.assertEqual(falls[-1], 8)

    def test_reader_prefix_projection_is_exact_and_local(self):
        root = self.put("root.json", dict(reader="signer0", previous=None,
                        genesis={"anchor": {"block": {"height": 0}}, "native_hash": [1]*32}, rows=[]))
        item = {"native_block": {"parent": [1]*32, "metadata": {"height": 1}}, "native_hash": [2]*32}
        tip = self.put("tip.json", dict(reader="signer0", previous=root, genesis=None, rows=[item]))
        projected = self.put("projection.json", dict(source_ref=tip, genesis_height=0, hashes=[[1]*32, [2]*32]))
        archive = Archive(self.root)
        self.assertEqual(projection(archive, tip, projected, "signer0"), [item])
        with self.assertRaises(ValueError):
            projection(archive, tip, projected, "signer1")
        with self.assertRaises(ValueError):
            projection(archive, projected, None, "signer0")
        (self.root / "root.json").unlink()
        with self.assertRaises(FileNotFoundError):
            projection(archive, tip, None, "signer0")

    def test_original_n64_schedule(self):
        scenario = decode((REPO / "poc/scenarios/resume-suite/cases/resume-long-v2.json").read_bytes())
        results = Results()
        long_schedule(scenario, Case(results, {}))
        self.assertEqual(results.passed, {"long/schedule"})
        self.assertFalse(results.differences)

    def test_force_and_resume_share_one_persisted_slot(self):
        run, cfg = "01" * 32, "02" * 32
        force = {"payload": {"request_id": 1, "control_seq": 1, "target_beta": 0},
                 "stage": "PROPOSED", "released": False}
        resume = {"payload": {"request_id": 2, "control_seq": 2, "target_height": 68},
                  "stage": "PROPOSED", "released": False}
        state = {"last_tick": 8, "requests": {"active": 1, "history": {"1": force}}, "outbox": None}
        checkpoint = {"binding": {"run_id": run, "config_hash": cfg}, "state": state}
        history, releases = request_slot(checkpoint, run, cfg, 8)
        self.assertEqual(releases, {})
        changed = deepcopy(checkpoint)
        changed["state"]["requests"]["history"]["2"] = resume
        with self.assertRaises(ValueError):
            request_slot(changed, run, cfg, 8, history)
        changed["state"]["requests"]["history"]["1"]["stage"] = {"ABANDONED": "EXPIRED"}
        changed["state"]["requests"]["active"] = 2
        request_slot(changed, run, cfg, 8, history)


if __name__ == "__main__":
    unittest.main()
