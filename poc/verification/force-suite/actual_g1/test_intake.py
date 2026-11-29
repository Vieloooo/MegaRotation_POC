"""Bounded original-prefix and privately resealed archive overlays."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from intake import Archive, CONTROL_PINS, DELIVERY_PINS, PINS_PATH, Rejected, _local_decoder, check_prefix, digest


def compact(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()


class Overlay:
    def __init__(self, original, directory):
        self.original, self.directory = original, directory
        self.changed = {}
        self.outer = json.loads((original / "manifest.json").read_bytes())
        self.bundle = json.loads((original / "evidence-bundle.json").read_bytes())

    def write(self, name, raw):
        target = self.directory / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(raw)
        self.changed[name] = digest(raw)
        return self.changed[name]

    def trace(self, *, seq=None, detail=None, kind=None, truncate=False):
        ref = self.bundle["streams"]["trace"]
        rows = (self.original / ref["path"]).read_bytes().splitlines(keepends=True)
        if truncate:
            rows.pop()
        else:
            row = json.loads(rows[seq-1])
            if detail is not None:
                path = row["raw_ref"]["path"]
                before = json.loads((self.original / path).read_bytes())
                detail(before)
                row["raw_ref"]["sha256"] = self.write(path, compact(before))
            if kind is not None:
                row["kind"] = kind
            rows[seq-1] = compact(row) + b"\n"
        ref["sha256"] = self.write(ref["path"], b"".join(rows))

    def seal(self):
        self.outer["bundle"]["sha256"] = self.write("evidence-bundle.json", compact(self.bundle))
        outer = self.write("manifest.json", compact(self.outer))
        self.write("manifest.sha256", f"{outer}  manifest.json\n".encode())
        return self.directory, self.changed


class DecoderImports(unittest.TestCase):
    def test_cached_p3_native_cannot_shadow_g1_decoder(self):
        directory = Path(__file__).resolve().parent
        subprocess.run([sys.executable, "-B", "-c", """
from pathlib import Path
import runpy
import sys

here = Path(sys.argv[1])
sys.path.insert(0, str(here.parent / 'raw_evidence'))
import native as p3
assert Path(p3.__file__).resolve() == here.parent / 'raw_evidence/native.py'
loaded = runpy.run_path(str(here / 'intake.py'))
assert sys.modules['native'] is p3
assert loaded['check_native'] is not p3.check_native
for name in ('native', 'probes'):
    checker = loaded['check_' + name]
    assert Path(checker.__code__.co_filename).resolve() == here / (name + '.py')
""", str(directory)], check=True)


class CompletedControl(unittest.TestCase):
    def original(self):
        root = Path(json.loads(CONTROL_PINS.read_bytes())["input_files"][0]["path"]).parent
        if not root.is_dir():
            self.skipTest("sealed 630 archive unavailable")
        return root

    def test_pending_action_original_refs_and_actor_are_required(self):
        archive = Archive(self.original())
        check = _local_decoder("controls")._pending_action
        first = archive.file("runtime/governance/00000842-decision.json")
        second = archive.file("runtime/governance/00000848-decision.json")
        decision = first.json()
        expected, = decision["pending_actions"]
        kind, step = next(iter(decision["step"]["actions"][0].items()))
        other_proof = second.json()["pending_actions"][0]["proof_ref"]
        cases = (
            ({**expected, "proof_ref": None}, "lacks a proof_ref FileRef"),
            ({**expected, "proof_ref": other_proof}, "proof FileRef differs"),
            ({**expected, "payload_ref": expected["proof_ref"]}, "payload FileRef differs"),
            ({**expected, "signer_or_sender": "signer-1"}, "sequence/actor differs"),
        )
        for pending, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(Rejected, message):
                check(archive, pending, kind, step, bytes(step["proof"]["digest"]), "signer-0", None, first.loc())

    def test_pinned_completed_630_keeps_monitor_failure(self):
        root = self.original()
        result = check_prefix(root)
        self.assertEqual((result["verdict"], result["evidence_integrity"], result["f1_suite_verdict"]),
                         ("FAIL", "CHECKED_AVAILABLE_PREFIX", "INCONCLUSIVE"))
        runtime, facts = result["runtime"], result["checked_prefix"]
        self.assertEqual((runtime["status"], runtime["exit_code"], runtime["trace_endpoint"]["seq"], runtime["trace_endpoint"]["tick_us"]),
                         ("COMPLETED", 0, 31907, 46000000))
        self.assertEqual((facts["native"]["grants"], facts["native"]["ack_root_joins"], facts["native"]["unpaired_grants"]),
                         (7191, 7191, []))
        self.assertTrue(all(row["head"] and row["witness"]["head"] for row in facts["native"]["roots"]))
        self.assertEqual((len(facts["faults"]["receipts"]), facts["espresso"]["objects"],
                          facts["l1"]["command_files"] + facts["l1"]["rpc_arrays"]), (6, 145, 556))
        controls = facts["controls"]
        self.assertEqual(controls["bootstrap"]["position"], [3, 0, 0])
        self.assertEqual(controls["authority"]["position"], {"block": 8, "tx": 0, "log": 0})
        self.assertEqual(controls["authority"]["digest"], "a1e8568aaceaf21696aa501ed58d07bb4317482ee57d8436cc7e5274ecd3b6fd")
        self.assertEqual((controls["governance"]["pairs"], len(controls["governance"]["releases"])), (2765, 7))
        self.assertEqual(controls["governance"]["action_counts"], {"Propose": 1, "Sign": 2, "Submit": 1, "Reconcile": 6})
        joined = controls["governance"]["pending_action_joins"]
        self.assertEqual(len(joined), 10)
        self.assertEqual([row["actor"] for row in joined if row["kind"] == "Sign"], ["signer-0", "signer-1"])
        self.assertEqual([(row["tick_us"], row["completion_us"], row["cutoff_us"], row["allowed"]) for row in controls["later_window_budget"]],
                         [(33001000, 50750000, 42000000, False), (33011000, 50750000, 42000000, False), (33021000, 50750000, 42000000, False)])
        halt = controls["public"]["halt"]
        self.assertEqual((halt["trace_seq"], halt["no_action_governance_steps"], halt["l1_included"]["block"], halt["l1_finalized"]["block"]),
                         (27990, 250, 23, 22))
        monitor = result["first_difference"]
        self.assertEqual((monitor["expected"], monitor["observed"], monitor["original"]["trace_seq"]), (42000000, 32750000, 11869))
        self.assertEqual(result["independently_verified_controls"], 1)
        self.assertIsNone(result["effective_control_total"])


class Delivery009Helpers(unittest.TestCase):
    def test_009_release_state_uses_original_bytes(self):
        pins = json.loads(DELIVERY_PINS.read_bytes())
        root = Path(pins["input_files"][0]["path"]).parent
        if not root.is_dir():
            self.skipTest("sealed 009 archive unavailable")
        archive = Archive(root)
        bundle = archive.file("evidence-bundle.json").json()
        index = archive.index(archive.ref(bundle["streams"]["signer_decisions"]))
        journal = index["runtime/governance/00000840-decision.json"].json()
        state = archive.ref(journal["release_state"])
        arguments = (journal, journal["step"]["event"],
                     {"run_id": bundle["manifest"]["run_id"], "profile_hash": bundle["manifest"]["config_hash"]}, state.loc())
        checker = _local_decoder("controls")._state_head
        checker(journal["state_binding"], state.raw, *arguments)
        with self.assertRaisesRegex(Rejected, "original bytes differ"):
            checker(journal["state_binding"], state.raw + b" ", *arguments)


class ActualPrefix(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        first = json.loads(PINS_PATH.read_bytes())["input_files"][0]
        cls.original = Path(first["path"]).parent
        if not cls.original.is_dir():
            raise unittest.SkipTest("pinned original G1 archive unavailable")

    def new_overlay(self):
        temporary = tempfile.TemporaryDirectory(prefix="fs04-g1-test-overlay-")
        self.addCleanup(temporary.cleanup)
        return Overlay(self.original, Path(temporary.name))

    def test_pinned_failed_runtime_prefix(self):
        result = check_prefix(self.original)
        self.assertEqual((result["verdict"], result["evidence_integrity"]), ("INCONCLUSIVE", "CHECKED_AVAILABLE_PREFIX"))
        self.assertEqual((result["runtime"]["status"], result["runtime"]["exit_code"], result["runtime_attempts_observed"]), ("FAILED", 1, 1))
        self.assertEqual(result["uncovered_virtual_interval"], {"after_exclusive_us": 29002000, "through_inclusive_us": 46000000})
        self.assertEqual(result["completed_f1_cases"], 0)
        self.assertIsNone(result["effective_control_total"])
        self.assertIsNone(result["streams"]["g_rows"])
        self.assertEqual(result["producer_observations"]["counts"], {"ProofObserved": 5, "RegionalDelivered": 5, "GAccepted": 1, "Handoff": 1})
        checked = result["checked_prefix"]
        self.assertEqual(checked["trace"]["outcomes"], {"COMMITTED": 9935, "WAIT": 422, "REJECT": 1})
        self.assertEqual(checked["trace"]["last"]["seq"], 10358)
        native = checked["native"]
        self.assertEqual((native["frames"], native["grants"], native["ack_root_joins"]), (5031, 2516, 2515))
        self.assertEqual([(root["pid"], root["records"]) for root in native["roots"]], [(0, 502), (1, 504), (2, 503), (3, 503), (4, 503)])
        sample = native["joins"][0]
        g, a = sample["grant"], sample["ack"]
        self.assertEqual((g["outer_event_id"], g["causal_event_id"], g["native_event_id"], g["logical_step"], a["outer_event_id"]),
                         (407, 311, 312, 1, 408))
        self.assertEqual((g["wire_payload"]["byte_offset"], g["wire_payload"]["byte_length"], a["wire_payload"]["byte_offset"],
                          a["wire_payload"]["byte_length"]), (9, 162, 180, 694))
        self.assertEqual((g["wire_payload"]["payload_sha256"], a["wire_payload"]["payload_sha256"], sample["root_record_sha256"]),
                         ("9cdf797dc4f8abbcbdd3f6a94548eba447ce895db5fa4a4681c5a49a7ab18952",
                          "5e55097d0cf4d1587a50c975b6c004cd25017b24ad478c224b0dde73ab46a923",
                          "42635a3b9b27e84909f8f48c203a6eb766e6e8980a216d7d8fc94b451e7ef81e"))
        pending, = native["unpaired_grants"]
        self.assertEqual((pending["status"], pending["pid"], pending["native_event_id"], pending["logical_step"], pending["trace_seq"]),
                         ("SENT_NO_OBSERVED_ACK", 5, 9630, 2516, 10357))
        self.assertEqual((checked["probes"]["reports_checked"], checked["probes"]["issued_challenges_checked"],
                          checked["probes"]["authenticated_distinct_replies"]), (87, 435, 241))
        self.assertEqual((checked["espresso"]["objects"], checked["espresso"]["messages"]), (78, 2))
        l1 = checked["l1"]
        self.assertEqual((l1["command_files"], l1["rpc_arrays"], l1["rpc_calls"], l1["manual_mining_calls"]), (84, 84, 76, 14))
        receipt, = l1["receipts"]
        self.assertEqual((receipt["block_tx"], receipt["status"], receipt["logs"], receipt["to"], receipt["contract_address"]),
                         ([1, 0], 0, 0, None, None))
        self.assertEqual((receipt["receipt"]["byte_offset"], receipt["receipt"]["byte_length"]), (67174, 970))
        self.assertEqual(len(checked["faults"]["receipts"]), 5)

    def test_resealed_native_trace_roles_and_frame_header(self):
        for label in ("offset", "cid", "orphan_ack", "frame_length"):
            overlay = self.new_overlay()
            if label == "offset":
                overlay.trace(seq=407, detail=lambda data: data["detail"]["native_frame"].update(offset=10))
                message = "unique payload boundary"
            elif label == "cid":
                overlay.trace(seq=467, detail=lambda data: data["detail"]["native_frame"].update(cid="c0" * 32))
                message = "Grant input cid"
            elif label == "orphan_ack":
                overlay.trace(seq=408, kind="UnrelatedTraceRole")
                message = "lacks a controlled trace role"
            else:
                ref = overlay.bundle["streams"]["frames"]
                frames = bytearray((self.original / ref["path"]).read_bytes())
                frames[-162] += 1  # Final big-endian length exceeds the available payload.
                ref["sha256"] = overlay.write(ref["path"], frames)
                message = "native frame header role/pid/length"
            with self.subTest(label=label):
                result = check_prefix(self.original, fixture_overrides=overlay.seal())
                self.assertEqual(result["verdict"], "FAIL")
                self.assertIn(message, result["first_difference"]["detail"])
                self.assertEqual(result["runtime"]["status"], "FAILED")

    def test_resealed_truncated_trace_is_rejected(self):
        overlay = self.new_overlay()
        overlay.trace(truncate=True)
        result = check_prefix(self.original, fixture_overrides=overlay.seal())
        self.assertEqual(result["verdict"], "FAIL")
        self.assertIn("trace endpoints/count", result["first_difference"]["detail"])

    def test_bad_probe_signature_is_not_counted(self):
        overlay = self.new_overlay()
        ref = overlay.bundle["streams"]["probe_rounds"]
        index = json.loads((self.original / ref["path"]).read_bytes())
        report = json.loads((self.original / index[0]["path"]).read_bytes())
        report["replies"][0]["signature"][0] ^= 1
        index[0]["sha256"] = overlay.write(index[0]["path"], compact(report))
        ref["sha256"] = overlay.write(ref["path"], compact(index))
        result = check_prefix(self.original, fixture_overrides=overlay.seal())
        self.assertEqual(result["verdict"], "INCONCLUSIVE")
        probes = result["checked_prefix"]["probes"]
        self.assertEqual((probes["authenticated_distinct_replies"], probes["not_counted_replies"]), (240, 1))
        self.assertEqual(probes["rounds"][0]["replies"][0]["reason"], "BAD_SIGNATURE")
        self.assertFalse(probes["signer_decisions_verified"])


if __name__ == "__main__":
    unittest.main()
