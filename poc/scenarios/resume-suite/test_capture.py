"""Checks for lossless indexing and the native invocation envelope."""

from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest

import bundle
import capture
from force_tools import runner as force
import run


class CaptureTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_frame_span_retains_original_payload_and_rejects_wrong_pointer(self):
        payload = b"\x08\x01\x10\x04"
        frame = BytesIO(capture.FRAME_HEADER.pack(1, 3, len(payload)) + payload)
        pointer = {"path": "runtime/frames.bin", "version": 1, "offset": 9,
                   "length": len(payload), "codec": "rotation.native.v1/Ack"}
        self.assertEqual(capture.native_frame(frame, pointer, 1, 3)["payload_sha256"], force.digest(payload))
        with self.assertRaisesRegex(ValueError, "pointer does not match"):
            capture.native_frame(frame, pointer, 1, 2)

    def test_missing_probe_objects_remain_missing(self):
        manifest = {"pending": []}
        capture.native_resume(self.root, {}, manifest)
        self.assertNotIn("observed_stop", manifest)
        self.assertNotIn("native_roots", manifest)
        self.assertIn("missing original runtime/frames.bin", manifest["pending"])

    def test_native_tools_and_optional_projection(self):
        archive_root = self.root / "attempt"
        archive_root.mkdir()
        archive = force.Archive(archive_root)
        pins = {}
        for name in run.NATIVE_TOOLS:
            source = self.root / (capture.AUTHORITY if name == run.AUTHORITY_TOOL else name)
            source.parent.mkdir(exist_ok=True)
            source.write_bytes(name.encode())
            pins[name] = {"path": str(source), "sha256": force.hash_file(source)}
        manifest = {"binary_sha256": {}, "attempt_id": "test", "run_id": "a" * 64, "case_id": "E2",
                    "wall_pause": None, "materials": {}, "limits": {}}
        tools = run.bind_runtime_tools(archive, manifest, pins)
        genesis = archive.put("genesis", "genesis.bin", b"original")
        archive.put("public_config_projection", "projection.json", b"{}")
        args = SimpleNamespace(candidate="b" * 40, omit_projection=True)
        ref = run.write_native_invocation(args, archive, manifest, tools)
        value = bundle.decode(bundle.checked_ref(archive.root, ref).read_bytes())
        self.assertEqual(value["genesis"], genesis)
        self.assertNotIn("public_config_projection", value)
        self.assertEqual(value["runtime_tools"], tools)
        self.assertEqual(value["runtime_tool_sha256"], {name: item["sha256"] for name, item in pins.items()})
        self.assertTrue(Path(tools[run.AUTHORITY_TOOL]).is_relative_to(archive_root))
        run.verify_runtime_tools(manifest)
        Path(tools[run.AUTHORITY_TOOL]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "runtime dependency changed"):
            run.verify_runtime_tools(manifest)


    def test_bad_optional_sidecar_keeps_committed_events_for_rs05(self):
        archive = force.Archive(self.root)
        ref, scenario, profile, original = bundle.make_interface(archive)
        rows = bundle.checked_ref(self.root, original).read_bytes()
        self.root.joinpath("runtime").mkdir()
        self.root.joinpath(bundle.FALLBACK_EVENTS).write_bytes(rows)
        self.root.joinpath(bundle.NATIVE_FINAL_INPUTS).write_bytes(b"{}")
        manifest = {"scenario": ref, "run_id": scenario["run_id"], "pending": [], "termination": None,
                    "limits": profile["limits"], "end": scenario["end"],
                    "runtime": {"wall_limited": True, "disk_limited": False, "exit_code": -15}}
        with self.assertRaisesRegex(ValueError, "must bind both package roles"):
            bundle.collect_capture(self.root, manifest)
        self.assertEqual(bundle.checked_ref(self.root, manifest["events"]).read_bytes(), rows)
        self.assertIsNotNone(manifest["last_tick_us"])
        self.assertNotIn("runtime_capture", manifest)

    def test_interrupted_capture_binds_native_sidecar_and_keeps_fault_tail(self):
        self.root.joinpath("runtime").mkdir()
        archive = force.Archive(self.root)
        scenario_ref, scenario, _ = bundle.copy_inputs(archive, run.HERE, run.HERE / "cases/E2.json")
        package = {role: archive.put(role, f"runtime/{role}.json", b"{}\n")
                   for role in ("package_registry", "package_config")}
        archive.put("sidecar", bundle.NATIVE_FINAL_INPUTS, force.json_bytes(package))
        fault = scenario["fault_batches"][0]
        operations = archive.put("ops", "runtime/operations.json", force.json_bytes(fault["operations"]))
        receipt = {"run_id": scenario["run_id"], "batch_id": fault["id"], "trigger": fault["trigger"],
                   "resolved_tick_us": fault["trigger"]["tick_us"], "status": "committed",
                   "operations_ref": operations, "hit_ref": None, "before_after_ref": None}
        sealed = force.json_bytes(receipt)
        tail = sealed + b'{"open":'
        self.root.joinpath(bundle.FALLBACK_FAULTS).write_bytes(tail)
        manifest = {"scenario": scenario_ref, "run_id": scenario["run_id"], "pending": []}
        bundle.bind_partial_inputs(self.root, manifest, {})
        self.assertEqual(manifest["final_inputs"], package)
        self.assertEqual(bundle.checked_ref(self.root, manifest["fault_receipts"]).read_bytes(), sealed)
        self.assertEqual(bundle.checked_ref(self.root, manifest["original_fault_receipts"]).read_bytes(), tail)
        timings = bundle.decode(bundle.checked_ref(self.root, manifest["fault_timing"]).read_bytes())
        self.assertEqual([item["native_status"] for item in timings], ["committed", "receipt_missing"])
        with self.assertRaisesRegex(ValueError, "sidecar differs"):
            bundle.bind_partial_inputs(self.root, manifest, {"final_inputs": {}})


if __name__ == "__main__":
    unittest.main()
