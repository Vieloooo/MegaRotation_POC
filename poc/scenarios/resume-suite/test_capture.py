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

    def test_resume_backlog_input_is_pinned_only_for_batcher_first(self):
        expected = {"E2-B-first": 152_000, "E2-E-first": None}
        for case, delay in expected.items():
            root = self.root / case
            root.mkdir()
            archive = force.Archive(root)
            scenario_ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
            entry = bundle.bind_corpus(archive, scenario, run.HERE)
            manifest = {"case_id": case, "run_id": scenario["run_id"], "scenario": scenario_ref, "attempt_id": case,
                        "wall_pause": None, "materials": profile["materials"], "limits": profile["limits"],
                        "binary_sha256": {}}
            run.bind_sources(archive)
            wire = run.write_native_invocation(SimpleNamespace(candidate="b" * 40, omit_projection=False),
                                               archive, manifest, {})
            invocation = run.load_json(bundle.checked_ref(root, wire))
            self.assertEqual(invocation["scenario"], scenario_ref)
            self.assertEqual(invocation.get("resume_backlog_delay_us"), delay)
            self.assertEqual(manifest.get("resume_backlog_delay_us"), delay)
            self.assertEqual(run.B_FIRST_BACKLOG_ADAPTER in entry["required_adapters"], delay is not None)
            self.assertNotIn("boundary_plan_ref", invocation)
            if delay is not None:
                plan = run.bound_port_plan(archive)
                plan["resume_backlog_delay_us"][case] = 150_000
                with self.assertRaisesRegex(run.InputError, "frozen 152000"):
                    run.bind_resume_backlog_delay(archive, manifest, plan)


    def test_positioned_followup_cases_preserve_original_inputs(self):
        matrix = run.load_json(run.HERE / "boundary-matrix-serial.json")
        plan = run.load_json(run.HERE / "port-plan.json")
        directed = matrix["directed_state_machine"]
        self.assertEqual(tuple(directed), run.STATE_MACHINE_CASES)
        self.assertFalse(set(matrix["cases"]) & set(directed))
        for case in matrix["after_hub_wiring_and_rs05_registration"] + directed:
            original = plan["cases"][case]["compare_to"]
            baseline = run.load_json(run.HERE / f"cases/{original}.json")
            candidate = run.load_json(run.HERE / f"cases/{case}.json")
            for key in ("profile", "seeds", "fault_batches"):
                self.assertEqual(candidate[key], baseline[key], (case, key))
            expected_end = dict(baseline["end"])
            if case in directed:
                expected_end["stop"] = "at_hard_end"
            self.assertEqual(candidate["end"], expected_end, (case, "end"))
            self.assertNotEqual(candidate["run_id"], baseline["run_id"])

    def test_verified_named_directed_input_binds_original_digests(self):
        for case in run.STATE_MACHINE_CASES:
            root = self.root / case
            root.mkdir()
            archive = force.Archive(root)
            ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
            entry = bundle.bind_corpus(archive, scenario, run.HERE)
            self.assertEqual((entry["layer"], entry["verification_scope"]), ("component", "state_machine"))
            manifest = {"case_id": case, "run_id": scenario["run_id"], "scenario": ref, "pending": [],
                        "attempt_id": case, "wall_pause": None, "materials": profile["materials"],
                        "limits": profile["limits"], "binary_sha256": {}, "verification_scope": "state_machine"}
            source = self.root / f"{case}-source"
            source.mkdir()
            (source / "raw.bin").write_bytes(b"raw transaction test fixture")
            (source / "request.json").write_bytes(b"{}")
            supplied = source / "input.json"
            named = {"schema_version": 1, "case_id": case, "run_id": manifest["run_id"],
                     "scenario_sha256": ref["sha256"], "raw_tx_ref": bundle.file_ref(source, "raw.bin"),
                     "request_ref": bundle.file_ref(source, "request.json")}
            supplied.write_bytes(force.json_bytes(named))
            run.bind_directed_input(supplied, archive, manifest)
            invocation = run.write_native_invocation(SimpleNamespace(candidate="b"*40), archive, manifest, {})
            bound = bundle.decode(bundle.checked_ref(root, invocation).read_bytes())
            plan = bundle.decode(bundle.checked_ref(root, bound["boundary_plan_ref"]).read_bytes())
            self.assertTrue(plan["rule"]["directed_only"])
            self.assertEqual(plan["rule"]["directed_authorization"], {
                "raw_tx_sha256": named["raw_tx_ref"]["sha256"], "request_sha256": named["request_ref"]["sha256"],
            })
            self.assertEqual(bound["verification_scope"], "state_machine")
            self.assertEqual(manifest["directed_authorization"], {
                **plan["rule"]["directed_authorization"], "request_ref": bound["directed_resume"]["request_ref"],
            })

            self.assertEqual(bundle.checked_ref(root, bound["directed_resume"]["request_ref"]).read_bytes(), b"{}")
            (root / bound["directed_resume"]["raw_tx_ref"]["path"]).write_bytes(b"substitution")
            with self.assertRaisesRegex(ValueError, "stale evidence digest"):
                run.check_directed_originals(root, manifest)

    def test_direct_named_slot_completes_at_state_machine_endpoint(self):
        archive = force.Archive(self.root)
        case = "E2-t11-expire-equality"
        scenario_ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
        bundle.bind_corpus(archive, scenario, run.HERE)
        manifest = {"case_id": case, "run_id": scenario["run_id"], "scenario": scenario_ref,
                    "verification_scope": "state_machine", "layer": "component", "pending": [],
                    "attempt_id": case, "materials": profile["materials"], "limits": profile["limits"],
                    "end": scenario["end"], "fault_batch_count": 2, "wall_pause": None,
                    "binary_sha256": {}, "termination": None,
                    "runtime": {"exit_code": 0, "wall_limited": False, "disk_limited": False}}
        source = self.root / "originals"
        source.mkdir()
        (source / "raw.bin").write_bytes(b"transaction fixture")
        (source / "request.json").write_bytes(b"{}")
        named = source / "input.json"
        named.write_bytes(force.json_bytes({
            "schema_version": 1, "case_id": case, "run_id": scenario["run_id"],
            "scenario_sha256": scenario_ref["sha256"], "raw_tx_ref": bundle.file_ref(source, "raw.bin"),
            "request_ref": bundle.file_ref(source, "request.json"),
        }))
        run.bind_directed_input(named, archive, manifest)
        run.write_native_invocation(SimpleNamespace(candidate="b"*40), archive, manifest, {})
        plan, bound = manifest["boundary_plan"], manifest["directed_resume"]
        receipt = {"schema_version": 1, "case_id": case, "run_id": scenario["run_id"], "plan": plan,
                   "status": "hit", "tick_us": 79_999_000, "reason": "directed_resume_at_named_slot",
                   "object": {"actual_next_block": 40, "lane": "governance", "raw_tx_ref": bound["raw_tx_ref"],
                              "request_or_job_ref": bound["request_ref"],
                              "class": {"kind": "verified_resume", "range": {"target_height": 67}}}}
        archive.put("boundary_journal", bundle.BOUNDARY_RECEIPTS, force.json_bytes(receipt))
        end_tick = 90_001_000
        event = dict.fromkeys(bundle.EVENT_FIELDS)
        event.update(schema_version=1, run_id=scenario["run_id"], seq=1, outcome="COMMITTED",
                     recipient="gfr_a", delivery={"delivered_tick_us": end_tick})
        events = archive.put("events", bundle.FALLBACK_EVENTS, force.json_bytes(event))
        archive.put("capture", bundle.RUNTIME_INDEX, force.json_bytes({
            "schema_version": 1, "run_id": scenario["run_id"], "termination": "complete",
            "last_tick_us": end_tick, "stop_reason": "state_machine_terminal",
            "last_public_positions": {"gfr_a": {"key_us": 90_000_000}}, "events": events,
        }))
        bundle.collect_capture(self.root, manifest)
        self.assertTrue(manifest["boundary_receipts_complete"])
        self.assertEqual(manifest["termination"], "complete")
        self.assertEqual(manifest["last_tick_us"], end_tick)

    def test_pair_exports_only_committed_objects_and_original_frame_tape(self):
        archive = force.Archive(self.root)
        def put(name, value):
            return archive.put(name, name, value)
        tape = put("runtime/frames.bin", b"recorded force-format tape fixture")
        data = put("runtime/raw.json", b"{}\n")
        tx = put("runtime/tx.json", b'{"lane":"batch"}\n')
        rows = []
        for kind, recipient, outcome, raw in (
            ("native_grant", "worker-0", "COMMITTED", data),
            ("native_ack", "hub", "COMMITTED", data),
            ("control_release", "anvil", "COMMITTED", data),
            ("l1_transaction", "driver", "COMMITTED", tx),
            ("g_append", "gfr_a", "COMMITTED", data),
            ("d_snapshot", "d_a", "COMMITTED", data),
            ("d_snapshot", "d_b", "COMMITTED", data),
            ("d_snapshot", "d_a", "WAIT", data),
        ):
            rows.append({"kind": kind, "recipient": recipient, "outcome": outcome,
                         "raw_ref": raw, "committed_ack_ref": None, "outcome_ref": None,
                         "seq": len(rows) + 1})
        stream = put("runtime/events.jsonl", b"".join(force.json_bytes(row) for row in rows))
        fault = put("runtime/fault-receipts.jsonl", force.json_bytes({
            "operations_ref": data, "hit_ref": None, "before_after_ref": None,
        }))
        manifest = {"events": stream, "fault_receipts": fault, "pending": []}
        bundle.export_pair_streams(self.root, manifest)
        sources = manifest["pair_streams"]
        self.assertEqual(set(sources), set(bundle.PAIR_STREAMS))
        self.assertEqual(sources["frames"], tape)
        ds = [row for _, _, row in bundle.event_rows(bundle.checked_ref(self.root, sources["d_rows"]))]
        self.assertEqual([row["recipient"] for row in ds], ["d_a", "d_b"])
        self.assertEqual(ds[0]["raw_ref"], data["sha256"])
        self.assertFalse(manifest["pending"])

    def test_reconcile_summary_requires_causal_stop_and_same_original(self):
        def c(tick, wave=1):
            return {"delivered_tick_us": tick, "causal_wave": wave}
        policy = {"not_before_us": 68_750_000, "restore_us": 82_000_000}
        release = c(68_531_000)
        original = {"cause": release, "stop_tick_us": policy["not_before_us"], "original": {"nonce": 4}}
        records = {"reconcile_original_resume_released": (release, original),
                   "reconcile_ordering_stopped": (c(68_750_000), original),
                   "reconcile_ordering_restored": (c(82_000_000), original),
                   "reconcile_same_original_tx": (c(69_000_000), original)}
        self.assertTrue(bundle.reconcile_complete(records, policy))
        records["reconcile_same_original_tx"] = (c(69_000_000), {**original, "original": {"nonce": 5}})
        self.assertFalse(bundle.reconcile_complete(records, policy))
        records["reconcile_same_original_tx"] = (release, original)
        self.assertFalse(bundle.reconcile_complete(records, policy))

    def test_old_batch_drain_binds_original_restore_without_replacing_selector(self):
        port_plan = run.load_json(run.HERE / "port-plan.json")
        drains = port_plan["old_batch_drain"]
        self.assertEqual(len(drains), 17)
        for case, spec in drains.items():
            scenario = run.load_json(run.HERE / f"cases/{case}.json")
            profile = run.load_json(run.HERE / scenario["profile"]["path"])
            self.assertEqual(run.old_batch_drain_input(spec, scenario, profile, "case"),
                             {"kind": "first_committed_fifo_range", **spec})
        for case in ("B1", "B1-certifier-b32", "lost-batch-reply", "B1-x02-included-before-reconcile"):
            root = self.root / case
            root.mkdir()
            archive = force.Archive(root)
            ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
            entry = bundle.bind_corpus(archive, scenario, run.HERE)
            self.assertIn(run.OLD_BATCH_DRAIN_ADAPTER, entry["required_adapters"])
            manifest = {"case_id": case, "scenario": ref, "run_id": scenario["run_id"],
                        "attempt_id": case, "materials": profile["materials"], "limits": profile["limits"],
                        "binary_sha256": {}, "wall_pause": None, "verification_scope": "case"}
            invocation = run.write_native_invocation(SimpleNamespace(candidate="b"*40), archive, manifest, {})
            native = bundle.decode(bundle.checked_ref(root, invocation).read_bytes())
            authorization = bundle.decode(bundle.checked_ref(root, native["boundary_plan_ref"]).read_bytes())
            self.assertEqual(native["scenario"], ref)
            self.assertEqual(native["boundary_plan_ref"], manifest["boundary_plan"])
            self.assertEqual(authorization["scenario_sha256"], ref["sha256"])
            self.assertEqual(authorization["old_batch_drain"], {"kind": "first_committed_fifo_range", **drains[case]})
            self.assertEqual(authorization["rule"], port_plan["routing"].get(case, {"kind": "old_batch_drain_only"}))
        self.assertEqual(drains["lost-batch-reply"]["reopen_batch_id"], 3)
        self.assertEqual(drains["B1-certifier-b32"]["service"], "certifier")
        self.assertFalse(set(drains) & {"E2", "E2-E-first", "E2-B-first", "P1", "B1-batcher-b30",
                                         "B1-batcher-b31", "B1-certifier-b30", "B1-certifier-b31",
                                         "E2-t11-expire-equality", "resume-long-v2"})

    def test_old_batch_drain_rejects_stop_wrong_role_and_anticipated_target(self):
        scenario = run.load_json(run.HERE / "cases/lost-batch-reply.json")
        profile = run.load_json(run.HERE / scenario["profile"]["path"])
        for malformed in ({"reopen_batch_id": 1, "service": "batcher"},
                          {"reopen_batch_id": 2, "service": "batcher"},
                          {"reopen_batch_id": 3, "service": "certifier"},
                          {"reopen_batch_id": 3, "service": "batcher", "target_height": 70}):
            with self.assertRaisesRegex(run.InputError, "old-batch drain"):
                run.old_batch_drain_input(malformed, scenario, profile, "case")

    def test_old_batch_drain_index_requires_same_job_and_named_capability(self):
        archive = force.Archive(self.root)
        def fact(name, value):
            return archive.put(name, name, force.json_bytes(value))
        authorization = {"kind": "first_committed_fifo_range", "reopen_batch_id": 2, "service": "batcher"}
        plan = fact("inputs/boundary-plan.json", {"rule": {"kind": "old_batch_drain_only"},
                                                 "old_batch_drain": authorization})
        arm_at = {"event_id": 1, "delivered_tick_us": 10}
        reader_at = {"event_id": 3, "delivered_tick_us": 30}
        arm = fact("arm.json", {"authorization_ref": plan, "authorization": authorization, "delivery": arm_at})
        armed = fact("armed.json", {"authorization_ref": plan, "reopen_fault_batch": 2, "service": "batcher",
                                    "delivery": arm_at, "arm_receipt": arm})
        tx = fact("raw.json", {})
        job = fact("job.json", {"case": "fixture"})
        release = fact("release.json", {"lane": "batch", "tx_hash": "tx", "nonce": 2,
                                        "raw_tx_ref": tx, "request_or_job_ref": job})
        selection = fact("selection.json", {"arm_ref": arm, "tx_hash": "tx", "nonce": 2,
                                             "raw_tx_ref": tx, "job_ref": job})
        closure = fact("closure.json", {"arm_ref": arm, "release_ref": release, "selection_ref": selection,
                                        "terminal_ref": fact("terminal.json", {"kind": "accepted"})})
        proof = fact("rs03/old-batch-drain-reader/fixture.json", {
            "reader": "signer1", "scope_ref": closure, "pending_bound_ref": fact("pending.json", {}),
            "l1_source_ref": fact("l1.json", {}), "da_body_ref": fact("da.json", {}),
        })
        sample = fact("sample.json", {})
        delivery = {"reader": "signer1", "sample_ref": sample, "delivery": reader_at,
                    "evidence": {"pending_jobs_ref": proof, "pending_advance_bound": 3}}
        delivered = fact("rs03/live-capability-delivery/fixture.json", delivery)
        def event(seq, kind, at, ref, recipient="batcher"):
            return force.json_bytes({"seq": seq, "kind": kind, "delivery": at, "raw_ref": ref,
                                     "recipient": recipient, "outcome": "COMMITTED"})
        events = archive.put("events", "runtime/events.jsonl", b"".join((
            event(1, "old_batch_drain_armed", arm_at, armed),
            event(2, "old_batch_drain_released", {"event_id": 2, "delivered_tick_us": 20}, release),
            event(3, "service_capability", reader_at, sample, "signer1"),
        )))
        faults = fact("runtime/fault-receipts.jsonl", {"batch_id": 2, "status": "committed", "resolved_tick_us": 10})
        trace = self.root / "runtime/trace.jsonl"
        def write_trace(source):
            trace.write_bytes(force.json_bytes({"kind": "ResumeBatchEvidence", "detail": {"raw_ref": source}}))
        manifest = {"boundary_plan": plan, "events": events, "fault_receipts": faults, "pending": []}
        bundle.bind_boundary_receipts(self.root, manifest)
        self.assertFalse(manifest["boundary_receipts_complete"])
        self.assertIn("named closure and capability delivery", manifest["pending"][0])
        write_trace(delivered)
        manifest["pending"] = []
        bundle.bind_boundary_receipts(self.root, manifest)
        self.assertTrue(manifest["boundary_receipts_complete"])
        self.assertEqual(manifest["old_batch_drain_evidence"]["named_deliveries"]["signer1"]["closure_ref"], closure)
        forged = fact("rs03/live-capability-delivery/changed.json", {**delivery, "reader": "signer0"})
        write_trace(forged)
        with self.assertRaisesRegex(run.InputError, "actual named delivery"):
            bundle.bind_boundary_receipts(self.root, manifest)

    def test_x02_boundary_receipt_alone_does_not_close_original_batch_drain(self):
        archive = force.Archive(self.root)
        auth = {"kind": "first_committed_fifo_range", "reopen_batch_id": 2, "service": "batcher"}
        rule = {"kind": "batcher_restart_boundary", "phase": "included_before_reconcile", "first_height": 2}
        name = "B1-x02-included-before-reconcile"
        plan = archive.put("plan", "inputs/boundary-plan.json",
                           force.json_bytes({"old_batch_drain": auth, "rule": rule}))
        hit = archive.put("hit", "hit.json", b"test hit")
        continuation = archive.put("continued", "continuation.json", b"test continuation")
        archive.put("boundary", bundle.BOUNDARY_RECEIPTS, force.json_bytes({
            "schema_version": 1, "run_id": "fixture", "case_id": name, "plan": plan, "tick_us": 20,
            "status": "hit", "reason": "x02_restart_continued", "object": {
                "phase": rule["phase"], "first_height": 2, "armed_tick_us": 10,
                "hit_ref": hit, "continuation_ref": continuation,
            },
        }))
        manifest = {"boundary_plan": plan, "run_id": "fixture", "case_id": name, "pending": [],
                    "end": {"hard_end_us": 100}}
        bundle.bind_boundary_receipts(self.root, manifest)
        self.assertFalse(manifest["boundary_receipts_complete"])
        self.assertEqual(manifest["boundary_receipt_count"], 1)
        self.assertTrue(any("native old-batch drain missing" in note for note in manifest["pending"]))

    def test_typed_boundary_digest_and_e2_stop_only_change(self):
        for case, expected in (("E2", None), ("B1-recovery-b61", 61)):
            root = self.root / case
            root.mkdir()
            archive = force.Archive(root)
            ref, scenario, profile = bundle.copy_inputs(archive, run.HERE, run.HERE / f"cases/{case}.json")
            bundle.bind_corpus(archive, scenario, run.HERE)
            manifest = {"binary_sha256": {}, "attempt_id": "test", "case_id": case,
                        "run_id": scenario["run_id"], "wall_pause": None, "scenario": ref,
                        "materials": profile["materials"], "limits": profile["limits"], "end": scenario["end"],
                        "pending": []}
            args = SimpleNamespace(candidate="b" * 40)
            invocation = run.write_native_invocation(args, archive, manifest, {})
            wire = bundle.decode(bundle.checked_ref(root, invocation).read_bytes())
            self.assertEqual(wire["scenario"], ref)
            if expected is None:
                self.assertNotIn("boundary_plan_ref", wire)
                current = bundle.checked_ref(root, ref).read_bytes()
                stop = b'"stop": "both_d_verify_next_regular"'
                self.assertEqual(current.count(stop), 1)
                original = current.replace(stop, b'"stop": "at_hard_end"')
                self.assertEqual(force.digest(original),
                                 "fa8585ce1289f7548c93c70c0135bd6b54069e586e9dcb29e1f5d20fe6d9ab9b")
                self.assertEqual(ref["sha256"], "e523532e95b93854e7d284958b32d8e73ac269a067ef91417ecbf55152e2716e")
                self.assertEqual(scenario["end"], {
                    "freeze": {"kind": "none"},
                    "stop": "both_d_verify_next_regular",
                    "hard_end_us": 160_000_000,
                })
                continue
            plan = wire["boundary_plan_ref"]
            self.assertEqual(plan, manifest["boundary_plan"])
            rule = bundle.decode(bundle.checked_ref(root, plan).read_bytes())["rule"]
            self.assertEqual(rule, {"kind": "hold_recovery_batch", "release_block": expected})
            receipt = {"schema_version": 1, "run_id": scenario["run_id"], "case_id": case,
                       "plan": plan, "status": "miss", "tick_us": 122_000_000}
            journal = root / bundle.BOUNDARY_RECEIPTS
            journal.parent.mkdir(exist_ok=True)
            original = force.json_bytes(receipt)
            journal.write_bytes(original + b'{"partial":')
            bundle.bind_boundary_receipts(root, manifest)
            self.assertEqual(bundle.checked_ref(root, manifest["boundary_receipts"]).read_bytes(), original)
            self.assertEqual(bundle.checked_ref(root, manifest["boundary_receipts_original"]), journal)
            self.assertFalse(manifest["boundary_receipts_complete"])
            object_ref = {"origin": {"event_id": 10}, "raw_tx_ref": ref}
            hit = {**receipt, "status": "hit", "reason": "original_tx_held",
                   "object": {**object_ref, "actual_next_block": 45, "actual_resume_anchor": {"branch": 2}}}
            release = {**receipt, "status": "release", "reason": "same_object_reoffered",
                       "object": {**object_ref, "actual_next_block": 61}}
            journal.write_bytes(force.json_bytes(hit) + force.json_bytes(release))
            bundle.bind_boundary_receipts(root, manifest)
            self.assertTrue(manifest["boundary_selector_complete"])
            self.assertFalse(manifest["old_batch_drain_complete"])
            self.assertFalse(manifest["boundary_receipts_complete"])
            receipt["plan"] = {**plan, "sha256": "c" * 64}
            journal.write_bytes(force.json_bytes(receipt))
            with self.assertRaisesRegex(ValueError, "receipt binding"):
                bundle.bind_boundary_receipts(root, manifest)

    def test_runtime_budget_counts_attempt_root_service_evidence(self):
        archive = force.Archive(self.root)
        archive.put("bound_input", "inputs/example", b"input")
        names = ("runtime/trace.jsonl", "rs04-governance/state.json", "live-governance/view.json",
                 "rs03/prefix.json", "delivery/receipt.json", "gfr-evidence/cut.bin",
                 "raw/espresso.bin", "evidence/pair/controls.jsonl")
        for name in names:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"original")
        archive.limit = 50
        manifest = {"pending": [], "termination": "complete"}
        bundle.index_runtime(archive, manifest)
        index = bundle.checked_ref(self.root, manifest["runtime_files"])
        self.assertEqual({row["path"] for _, _, row in bundle.event_rows(index)}, set(names))
        self.assertEqual(manifest["indexed_payload_bytes"], len(b"input") + len(names) * len(b"original"))
        self.assertEqual(manifest["termination"], "truncated")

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
