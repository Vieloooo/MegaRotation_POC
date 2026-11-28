"""Temporary recorded-shaped test doubles only. No Node, RegionPort or EVM runs."""

from collections import Counter
from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SUITE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SUITE))

from evidence import E9, R2, Intake, Invalid, digest
from oracle.rules import _before_cutoff, force_budget, mask_expectation, proposal_recheck, submission_budget_valid
from quick_driver import reachability_paths, run_masks
from report import build_report, validate_report


def encode(value):
    return (json.dumps(value, separators=(",", ":")) + "\n").encode()


class RecordedShapeDouble:
    def __init__(self, root, revision=R2, backend="region-model"):
        self.root = root
        root.mkdir()
        self.path = root / "bundle.json"
        self.pins = SUITE / "independent" / "fs01" / revision
        self.run_id = "1" * 64
        self.seeds = {"fault": 2, "scheduler": 4, "workload": 8}
        self.limits = {"max_events": 100, "max_evidence_bytes": 10240, "dep_through_height": 32,
                       "l1_through_block": 32, "payer_initial_balance": 10000}
        self.profile = {
            "id": "force-f1-n64-v1", "backend_kind": backend, "limits": self.limits,
            "sequence_window_blocks": 64, "window_heights": 10, "clock_error_us": 1000,
            "rpc_one_way_us": 250, "l1_slot_us": 2000000, "l2_slot_us": 1000000,
            **{name: self.put(f"input/{name}.bin", f"test double {name}".encode()) for name in (
                "registry", "public_config", "policy_history", "dep", "workload", "clock_and_links",
            )},
        }
        self.scenario = {"version": "fs01-i-v1", "provenance": "scenario", "case_id": "recorded-shape-test-double",
                         "run_id": self.run_id, "profile": self.profile, "seeds": self.seeds,
                         "grace_us": 8000000, "fault_batches": [], "schedule": None,
                         "end": {"freeze": {"kind": "none"}, "stop": "at_hard_end", "hard_end_us": 25}}
        self.inputs = {
            "profile": self.put("input/profile.json", self.profile),
            "scenario": self.put("input/scenario.json", self.scenario),
            "independent_expectations": self.put("input/sources.md", (SUITE / "source-expectations.md").read_bytes()),
            "binaries": self.put("input/binaries.json", [self.put("input/binary.bin", b"opaque binary double")]),
            "toolchain": self.put("input/toolchain.json", [self.put("input/tool.bin", b"opaque tool double")]),
            "lockfile": self.put("input/Cargo.lock", b"fixture lock"),
            **{role: self.put(f"input/{file}", (self.pins / file).read_bytes()) for role, file in (
                ("contract", "contract.md"), ("input_schema", "scenario-schema.json"), ("evidence_schema", "evidence-schema.json"),
            )},
        }
        self.manifest = {
            "candidate": "e" * 40, "dirty": False, "backend_kind": backend, "run_id": self.run_id,
            "attempt_id": "fixture-only", "config_hash": self.inputs["profile"]["sha256"],
            "inputs": self.inputs, "seeds": self.seeds, "limits": self.limits, "command": ["test-double"],
            "wall_pause": None, "start": None, "last": None, "stop_reason": "END_CONDITION",
        }
        self.streams = {key: None for key in json.loads((self.pins / "evidence-schema.json").read_bytes())
                        ["$defs"]["EvidenceBundle"]["properties"]["streams"]["required"]}
        self.streams["frames"] = self.put("out/frames.json", [self.put("out/frame.bin", b"\xfffixture")])
        self.streams["fault_receipts"] = self.put("out/empty.jsonl", b"")
        self.bundle = {"version": "fs01-i-v1", "provenance": "recorded", "manifest": self.manifest,
                       "streams": self.streams, "snapshot": None, "frozen_prefix": None, "check_report": None}
        self.rows = []
        for seq, source_seq, outcome in ((1, 2, "COMMITTED"), (2, 1, "WAIT"), (3, 3, "REJECT"), (4, 1, "REPLAY")):
            self.rows.append({"seq": seq, "event_id": f"evt-{source_seq}", "run_id": self.run_id, "source": "hub",
                              "source_seq": source_seq, "produced_us": source_seq, "delivered_us": 10 + seq,
                              "recipient": 0, "kind": "test-port", "outcome": outcome,
                              "raw_ref": self.put(f"out/raw-{source_seq}.bin", f"fixture {source_seq}".encode())})
        self.trace()

    def put(self, path, value):
        raw = value if isinstance(value, bytes) else encode(value)
        target = self.root / path
        target.parent.mkdir(exist_ok=True, parents=True)
        target.write_bytes(raw)
        return {"path": path, "sha256": digest(raw)}

    def point(self, row):
        return {"seq": row["seq"], "tick_us": row["delivered_us"], "event_sha256": digest(encode(row))}

    def trace(self, *, index=False, endpoints=True):
        lines = list(map(encode, self.rows))
        self.streams["trace"] = (self.put("out/chunks.json", [self.put("out/a.jsonl", b"".join(lines[:2])),
                                                           self.put("out/b.jsonl", b"".join(lines[2:]))]) if index
                                 else self.put("out/trace.jsonl", b"".join(lines)))
        if endpoints:
            self.manifest["start"] = self.point(self.rows[0]) if self.rows else None
            self.manifest["last"] = self.point(self.rows[-1]) if self.rows else None

    def save(self):
        self.path.write_bytes(encode(self.bundle))
        return self.path


class IntakeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="fs04-fixture-only-")
        self.addCleanup(temporary.cleanup)
        self.temp = Path(temporary.name)
        self.fixture = RecordedShapeDouble(self.temp / "archive")

    def assessed(self, fixture=None):
        intake = Intake((fixture or self.fixture).save())
        result = build_report(intake)
        if result["report_version"] == "fs04-report-v1":
            validate_report(result, intake)
        return intake, result

    def test_ordered_trace_and_revision_pairs(self):
        cases = ((self.fixture, R2, "region-model"), (RecordedShapeDouble(self.temp / "old", E9, "native-15"), E9, "native"))
        for fixture, revision, backend in cases:
            with self.subTest(revision=revision):
                fixture.trace(index=True)
                intake, report = self.assessed(fixture)
                self.assertEqual(report["summary"]["verdict"], "INCONCLUSIVE")
                self.assertEqual(report["binding"]["fs01_contract_sha"], revision)
                self.assertEqual(report["binding"]["backend"], backend)
                self.assertEqual(report["binding"]["manifest_sha256"], digest(fixture.path.read_bytes()))
                self.assertEqual([row[0]["source_seq"] for row in intake.rows.values()], [2, 1, 3, 1])
                self.assertEqual(report["coverage"]["actual_counts"]["trace_outcomes"], dict.fromkeys(("COMMITTED", "WAIT", "REJECT", "REPLAY"), 1))
                self.assertIn("fault_receipts", intake.known_empty)
                self.assertIn("MISSING_STREAM:identity_journals", report["summary"]["reason_codes"])
                self.assertIn("OPAQUE_STREAM:frames", report["summary"]["reason_codes"])
                self.assertEqual(report["coverage"]["actual_counts"]["sut_cases_executed"], 0)

    def test_snapshot_and_freeze_require_committed_cut(self):
        fixture = self.fixture
        snapshot = {"version": 1, "scope": "governance-replay", "run_id": fixture.run_id,
                    "config_hash": fixture.manifest["config_hash"], "through": fixture.point(fixture.rows[0]),
                    "components": {name: fixture.put(f"out/{name}.bin", b"fixture-only")
                                   for name in ("governance", "region_journals", "public_readers")}}
        fixture.bundle["snapshot"] = snapshot
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "INCONCLUSIVE")
        snapshot["through"] = fixture.point(fixture.rows[1])
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")
        fixture.bundle["snapshot"] = None
        fixture.bundle["frozen_prefix"] = {"through": fixture.point(fixture.rows[1]), "gpos": "ab" * 19,
                                           "height": 0, "rows": fixture.put("out/frozen.bin", b"fixture-only")}
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")

    def test_mutations(self):
        def wrong_row(fixture, key, value, row=1):
            fixture.rows[row][key] = value
            fixture.trace()

        def without_row(fixture, index, endpoints):
            fixture.rows.pop(index)
            fixture.trace(endpoints=endpoints)

        def replace_input(fixture, role, raw):
            fixture.inputs[role] = fixture.put(f"input/forged-{role}", raw)

        cases = {
            "gap": lambda f: without_row(f, 1, True), "truncated": lambda f: without_row(f, -1, False),
            "start": lambda f: f.manifest["start"].update(tick_us=0),
            "last": lambda f: f.manifest["last"].update(event_sha256="e" * 64),
            "bool time": lambda f: wrong_row(f, "produced_us", True),
            "float time": lambda f: wrong_row(f, "produced_us", 1.0),
            "overflow time": lambda f: wrong_row(f, "produced_us", 1 << 64),
            "time regression": lambda f: wrong_row(f, "delivered_us", 2),
            "changed replay": lambda f: wrong_row(f, "raw_ref", f.rows[0]["raw_ref"], 3),
            "bad outcome": lambda f: wrong_row(f, "outcome", "SUCCESS"),
            "zero hash": lambda f: f.streams["trace"].update(sha256="0" * 64),
            "bad archive hash": lambda f: (f.root / "out/frame.bin").write_bytes(b"changed"),
            "bad binary index hash": lambda f: (f.root / "input/binary.bin").write_bytes(b"changed"),
            "escape": lambda f: wrong_row(f, "raw_ref", {**f.rows[0]["raw_ref"], "path": "../raw"}),
            "absolute": lambda f: wrong_row(f, "raw_ref", {**f.rows[0]["raw_ref"], "path": "/tmp/raw"}),
            "contract substitute": lambda f: replace_input(f, "contract", b"self-pinned fake"),
            "schema substitute": lambda f: replace_input(f, "evidence_schema", b"{}"),
            "mixed e9 and r2": lambda f: replace_input(f, "evidence_schema", (f.pins.parent / E9 / "evidence-schema.json").read_bytes()),
            "unknown expectations": lambda f: replace_input(f, "independent_expectations", b"fake expectations"),
            "run conflict": lambda f: f.manifest.update(run_id="2" * 64),
            "seed conflict": lambda f: f.manifest.update(seeds={**f.seeds, "fault": 9}),
            "backend conflict": lambda f: f.manifest.update(backend_kind="native-15"),
            "config conflict": lambda f: f.manifest.update(config_hash="2" * 64),
            "limits conflict": lambda f: f.manifest.update(limits={**f.limits, "max_events": 101}),
        }
        for index, (name, mutate) in enumerate(cases.items()):
            with self.subTest(name=name):
                fixture = RecordedShapeDouble(self.temp / f"mutation-{index}")
                mutate(fixture)
                intake, report = self.assessed(fixture)
                self.assertIsNotNone(intake.problem)
                self.assertEqual(report["summary"]["verdict"], "FAIL")

    def test_unavailable_opaque_symlink_and_source_deletion(self):
        fixture = self.fixture
        (fixture.root / "out/frame.bin").unlink()
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "INCONCLUSIVE")
        outside = self.temp / "same-bytes"
        outside.write_bytes(b"\xfffixture")
        (fixture.root / "out/frame.bin").symlink_to(outside)
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")
        (fixture.root / "out/frame.bin").unlink()
        fixture.streams["trace"] = fixture.put("out/opaque.bin", b"\x00\xff")
        self.assertIn("OPAQUE_STREAM:trace", self.assessed()[1]["summary"]["reason_codes"])
        fixture.rows.pop()
        fixture.trace()
        report = self.assessed()[1]
        self.assertEqual(report["summary"]["verdict"], "INCONCLUSIVE")
        self.assertIn("CONTROLLED_JOINS_AND_COMPLETENESS_UNVERIFIED", report["summary"]["reason_codes"])

    def test_stream_discriminator_preserves_opaque_prefixes(self):
        fixture = self.fixture
        fixture.streams["frames"] = fixture.put("out/opaque.bin", b"[")
        fixture.streams["trace"] = fixture.put("out/opaque-trace.bin", b"{")
        report = self.assessed()[1]
        self.assertEqual(report["summary"]["verdict"], "INCONCLUSIVE")
        self.assertIn("OPAQUE_STREAM:frames", report["summary"]["reason_codes"])
        self.assertIn("OPAQUE_STREAM:trace", report["summary"]["reason_codes"])
        for broken in (b"[", b"{}", b"[{}]"):
            fixture.streams["frames"] = fixture.put("out/index.json", broken)
            self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")

    def test_missing_trace_cannot_hide_conflicting_cuts(self):
        fixture = self.fixture
        fixture.streams["trace"] = None
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "INCONCLUSIVE")
        first, last = fixture.manifest["start"], fixture.manifest["last"]
        for start, end in (({**first, "tick_us": last["tick_us"] + 1}, last),
                           ({**first, "seq": 2}, first), (first, {**first, "event_sha256": last["event_sha256"]})):
            fixture.manifest.update(start=start, last=end)
            self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")

    def test_trace_fanout_preserves_source_event_bytes(self):
        fixture = self.fixture
        fixture.rows[-1]["recipient"] = 1
        fixture.trace()
        intake, report = self.assessed()
        self.assertEqual(report["summary"]["verdict"], "INCONCLUSIVE")
        self.assertEqual([row[0]["recipient"] for row in intake.rows.values()], [0, 0, 0, 1])
        fixture.rows[-1]["raw_ref"] = fixture.rows[0]["raw_ref"]
        fixture.trace()
        self.assertEqual(self.assessed()[1]["summary"]["verdict"], "FAIL")

    def test_cli_raw_preservation_and_rejections(self):
        fixture = self.fixture
        bundle = fixture.save()
        original = bundle.read_bytes()
        run = lambda path, out, *args: subprocess.run(
            [sys.executable, "-B", str(SUITE / "check.py"), str(path), "--report", str(out), *args], capture_output=True,
        )
        output = self.temp / "report.json"
        self.assertEqual(run(bundle, output).returncode, 2)
        previous = output.read_bytes()
        self.assertEqual(run(bundle, output).returncode, 1)
        self.assertEqual(output.read_bytes(), previous)
        self.assertEqual(run(bundle, fixture.root / "in-bundle.json").returncode, 1)
        self.assertEqual(run(bundle, self.temp / "candidate.json", "--candidate", "a" * 40).returncode, 1)
        self.assertEqual(bundle.read_bytes(), original)
        synthetic = subprocess.check_output(["git", "show", f"{E9}:poc/scenarios/force-suite/examples/bundle.synthetic.json"], cwd=SUITE)
        for index, raw in enumerate((synthetic, b'{"x":0,"x":1}', b'{"x":NaN}', b'{"x":1e999}')):
            fixture.path.write_bytes(raw)
            report_path = self.temp / f"reject-{index}.json"
            self.assertEqual(run(bundle, report_path).returncode, 1)
            self.assertEqual(json.loads(report_path.read_bytes())["summary"]["verdict"], "FAIL")
            self.assertEqual(bundle.read_bytes(), raw)

    def test_report_semantics(self):
        self.fixture.manifest["stop_reason"] = "RESOURCE_LIMIT"
        self.fixture.manifest["last"]["event_sha256"] = "e" * 64
        intake, report = self.assessed()
        self.assertEqual(report["summary"]["verdict"], "FAIL")
        self.assertIsNotNone(report["summary"]["resource_boundary"])
        for change in (
            lambda r: r["summary"].update(verdict="PASS"), lambda r: r["summary"].update(verdict="INCONCLUSIVE"),
            lambda r: r["axes"].update(evidence="INCONCLUSIVE"), lambda r: r["coverage"].update(executed_count=99),
            lambda r: r["coverage"]["missing_ids"].pop(), lambda r: r["assertions"].append(r["assertions"][0]),
            lambda r: r["assertions"].pop(1),
            lambda r: r["assertions"][0].update(observed=False),
            lambda r: r["assertions"][0].update(source_ref=["invented source"]),
            lambda r: r["assertions"][0].update(evidence_refs=[]),
            lambda r: r["assertions"][0]["input_position"].update(locator="json:/manifest/unknown"),
            lambda r: r["assertions"][-1]["first_difference"].pop("expected"),
            lambda r: r["binding"].update(checker_sha="f" * 40),
            lambda r: r["binding"]["checker_code_sha256"].update({"report.py": "f" * 64}),
            lambda r: r["normalization_whitelist"].append({"field_path": "protocol.run_id", "reason": "erase identity"}),
        ):
            altered = deepcopy(report)
            change(altered)
            with self.assertRaises(Invalid):
                validate_report(altered, intake)


class RuleTests(unittest.TestCase):
    def test_all_masks_and_path_arithmetic(self):
        classifications = Counter()
        for u in range(32768):
            result = mask_expectation(u)
            key = result["selected_region"] if result["reason"] == "STALL_ELIGIBLE" else result["reason"]
            classifications[key] += 1
        self.assertEqual(classifications, {"PROGRESSING": 6144, 1: 4992, 2: 4056, "NO_TARGET": 17576})
        paths = list(reachability_paths())
        self.assertEqual(Counter(path[2] for path in paths), {"atomic": 64, "ordered": 128})
        self.assertEqual(sum(len(path[3]) for path in paths if path[2] == "ordered"), 264)
        self.assertEqual(len(set(paths)), 192)

    def test_callback_double_receives_labeled_fixture_inputs_only(self):
        def double(case):
            self.assertFalse(set(case) & {"expected", "candidate_mask", "selected_region", "reason"})
            self.assertEqual(case["probe_rounds"][0]["responding_pids"], ((2, ()), (0, (0, 1, 2, 3, 4)), (1, ())))
            return {"counts": [0, 5, 0], "states_after_round1": ["SUSPECT", "ONLINE", "SUSPECT"],
                    "states_after_round2": ["UNREACHABLE", "ONLINE", "UNREACHABLE"], "candidate_mask": 1,
                    "selected_region": 0, "reason": "STALL_ELIGIBLE", "proposal_count": 1}
        result = run_masks(double, masks=(31 << 5,), order=(2, 0, 1))
        self.assertEqual(result, {"callback_cases": 1, "matched_cases": 1, "first_difference": None})
        self.assertEqual(run_masks(lambda case: {**double(case), "selected_region": 1}, masks=(31 << 5,),
                                   order=(2, 0, 1))["first_difference"]["field"], "selected_region")

    def test_force_proposal_and_submission_boundaries(self):
        self.assertEqual(force_budget(24, 2), {"cutoff_us": 42000000, "completion_us": 40750000, "allowed": True})
        self.assertEqual(force_budget(26, 2), {"cutoff_us": 42000000, "completion_us": 42750000, "allowed": False})
        self.assertEqual([_before_cutoff(x, 42000000) for x in (41999999, 42000000, 42000001)], [True, False, False])
        for value in (True, 24.0, -1, 1 << 64, (1 << 64) - 1):
            with self.assertRaises(ValueError):
                force_budget(value, 2)
        for age, expected in ((999999, "KEEP"), (1000000, "ABANDON"), (1000001, "ABANDON")):
            self.assertEqual(proposal_recheck(age, b"mask2", b"mask2", "UNBROADCAST"), expected)
        self.assertEqual(proposal_recheck(1, b"mask2", b"mask6", "UNBROADCAST"), "ABANDON")
        for state in ("UNKNOWN", "BROADCAST"):
            self.assertEqual(proposal_recheck(1000001, b"mask2", b"mask6", state), "RECONCILE")
        budget = {"as_of_tick_us": 10, "valid_until_us": 20, "broadcast_by_us": 19,
                  "inclusion_min_s": 23, "inclusion_max_s": 24}
        self.assertEqual([submission_budget_valid(budget, tick) for tick in (9, 10, 19, 20, True)], [False, True, True, False, False])
        self.assertFalse(submission_budget_valid({**budget, "inclusion_min_s": 25}, 19))
        self.assertFalse(submission_budget_valid({**budget, "inclusion_max_s": (1 << 64) - 1}, 19))
