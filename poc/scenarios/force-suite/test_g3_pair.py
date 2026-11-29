"""Archive and launch-gate fixtures. No fixture starts the Force runtime."""

import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import run


class ExecutedPairGate(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.candidate = "1" * 40
        self.check = {"head": self.candidate, "dirty": False}
        self.anvil = self.root / "anvil"
        self.anvil.write_bytes(b"fixture anvil dependency")
        self.python = self.root / "python"
        self.python.write_bytes(b"fixture python dependency")
        self.contracts = self.root / "contracts"
        contract = self.contracts / "CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
        contract.parent.mkdir(parents=True)
        contract.write_bytes(b"fixture contract dependency")
        self.stop = "END_CONDITION"
        self.launches = []
        for mock in (
            patch.object(run, "DATA_ROOT", self.root),
            patch.object(run, "candidate_state", return_value=self.check),
            patch.object(run.subprocess, "check_output", return_value=b"[]"),
            patch.object(run.subprocess, "Popen", side_effect=self.fake_launch),
            patch.dict(os.environ, FORCE_SUITE_ANVIL=str(self.anvil), FORCE_SUITE_PYTHON=str(self.python),
                       FORCE_SUITE_L1_PORT=str(run.HERE / "l1.py"), FORCE_SUITE_CONTRACTS=str(self.contracts)),
        ):
            mock.start()
            self.addCleanup(mock.stop)

    def fake_launch(self, argv, *, cwd, **kwargs):
        self.launches.append(cwd)
        invocation = json.loads((cwd / "inputs/runtime-invocation.json").read_bytes())
        scenario = json.loads((cwd / "inputs/scenario.json").read_bytes())
        profile = invocation["inputs"]["profile"]
        point = {"seq": 1, "tick_us": scenario["end"]["hard_end_us"], "event_sha256": "a" * 64}
        binaries = run.json_bytes([ref for key, ref in sorted(invocation["inputs"].items())
                                   if key == "binary" or key.startswith("binary_")])
        (cwd / "binary-index.json").write_bytes(binaries)
        (cwd / "evidence-bundle.json").write_bytes(run.json_bytes({
            "version": "fs01-i-v1", "provenance": "recorded", "snapshot": None, "frozen_prefix": None,
            "streams": {}, "manifest": {
                "candidate": invocation["candidate"], "attempt_id": invocation["attempt_id"],
                "dirty": False, "run_id": scenario["run_id"], "seeds": scenario["seeds"],
                "backend_kind": scenario["profile"]["backend_kind"], "config_hash": profile["sha256"],
                "command": invocation["command"], "wall_pause": invocation["wall_pause"],
                "inputs": {"profile": profile, "scenario": invocation["inputs"]["scenario"],
                           "binaries": {"path": "binary-index.json", "sha256": run.digest(binaries)}},
                "start": point, "last": point, "stop_reason": self.stop,
            },
        }))

        class FixtureProcess:
            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def wait(self):
                return 0

        return FixtureProcess()

    def attempt(self, name, pair=None, changed_seed=False):
        root = self.root / name
        root.mkdir()
        archive = run.Archive(root)
        profile = json.loads((run.HERE / "profiles/force-f1-n64-v1.json").read_bytes())
        case = json.loads((run.HERE / "cases/K2.json").read_bytes())
        if changed_seed:
            case["seeds"]["scheduler"] += 1
        references = {}
        for role in run.ROLE_NAMES:
            path = f"roles/{role}.json"
            ref = archive.put(role, f"inputs/package/{path}", role.encode())
            profile[role] = {"path": path, "sha256": ref["sha256"]}
            references[role] = {"declared": profile[role], "archived": ref}
        schema = json.loads(run.SCHEMA.read_bytes())
        scenario = run.assemble(schema, profile, case)
        profile_ref = archive.put("profile", "inputs/profile.json", run.json_bytes(profile))
        archive.put("case", "inputs/case.json", run.json_bytes(case))
        archive.put("scenario", "inputs/scenario.json", run.json_bytes(scenario))
        binary = archive.put("binary", "inputs/binaries/m1-smoke", b"fixture m1-smoke")
        manifest = {"requested_candidate": self.candidate, "checkout_before": self.check, "checkout_after": self.check,
                    "version": run.VERSION, "prepare_status": "PREPARED", "attempt_id": name,
                    "config_hash": profile_ref["sha256"], "run_id": scenario["run_id"], "seeds": scenario["seeds"],
                    "backend_kind": profile["backend_kind"], "references": references,
                    "binary": {"name": run.BINARY_NAME, "expected_sha256": binary["sha256"], "actual_sha256": binary["sha256"]},
                    "wall_pause": {"grant_boundary": run.PAUSE_GRANT, "duration_us": 650000} if pair else None,
                    "planned_argv": [run.BINARY_NAME, "--force-suite", "--scenario", "inputs/scenario.json",
                                     "--input-root", "inputs/package", "--output", "runtime"]}
        args = SimpleNamespace(candidate=self.candidate, paired_manifest=pair, binary_sha256=binary["sha256"],
                               development_dirty=False, execute=True)
        return args, archive, manifest

    def baseline(self):
        args, archive, manifest = self.attempt("fixture-baseline")
        self.assertEqual(run.execute(args, archive, manifest), 0)
        self.assertIn("binary_anvil", manifest["binding"]["inputs"])
        manifest["files"] = archive.files
        archive.finish(manifest)
        return archive.root / "manifest.json"

    def mutate(self, path, function):
        manifest = json.loads(path.read_bytes())
        function(manifest)
        raw = run.json_bytes(manifest)
        path.write_bytes(raw)
        (path.parent / "manifest.sha256").write_text(f"{run.digest(raw)}  manifest.json\n")

    def reject(self, baseline, message, changed_seed=False):
        count = len(self.launches)
        with self.assertRaisesRegex(run.InputError, message):
            run.execute(*self.attempt("fixture-pair", baseline, changed_seed))
        self.assertEqual(len(self.launches), count)

    def test_g3_pair_executed_dependencies_match_at_launch(self):
        self.stop = "WAIT_AT_END"
        prior = self.baseline()
        args, archive, result = self.attempt("fixture-pair", prior)
        self.assertEqual(run.execute(args, archive, result), 0)
        self.assertEqual(result["execution"], "WAIT_AT_END")
        self.assertEqual(len(self.launches), 2)
        self.assertEqual(result["binding"], json.loads(prior.read_bytes())["binding"])

    def test_g3_pair_rejects_changed_dependency_bytes(self):
        prior = self.baseline()
        (prior.parent / "inputs/binaries/anvil").write_bytes(b"different archived dependency")
        self.reject(prior, "archive SHA-256 mismatch for binary_anvil")

    def test_g3_pair_rejects_different_bound_dependency(self):
        prior = self.baseline()
        self.anvil.write_bytes(b"different incoming dependency")
        self.reject(prior, "bound inputs: binary_anvil")

    def test_g3_pair_rejects_changed_cache(self):
        prior = self.baseline()
        self.mutate(prior, lambda manifest: manifest["binding"]["inputs"].update(binary_anvil="2" * 64))
        self.reject(prior, "cached binding disagrees")

    def test_g3_pair_rejects_changed_seed(self):
        self.reject(self.baseline(), "protocol_projection_sha256", changed_seed=True)

    def test_g3_pair_rejects_missing_dependency(self):
        prior = self.baseline()
        self.mutate(prior, lambda manifest: manifest["files"].pop("binary_anvil"))
        self.reject(prior, "omits archived inputs: binary_anvil")

    def test_g3_pair_rejects_preparation_only(self):
        prior = self.baseline()
        self.mutate(prior, lambda manifest: manifest.update(execution_started=False, execution="NOT_RUN"))
        self.reject(prior, "completed runtime execution")

    def test_g3_pair_rejects_changed_original_bundle(self):
        prior = self.baseline()
        path = prior.parent / "evidence-bundle.json"
        path.write_bytes(path.read_bytes() + b"\n")
        self.reject(prior, "recorded bundle SHA-256 mismatch")

    def test_g3_pair_rejects_missing_runtime_invocation(self):
        prior = self.baseline()
        (prior.parent / "inputs/runtime-invocation.json").unlink()
        self.mutate(prior, lambda manifest: manifest["files"].pop("runtime_invocation"))
        self.reject(prior, "omits archived runtime invocation")

    def test_g3_pair_rejects_rehashed_wrong_bundle_binary_index(self):
        prior = self.baseline()
        path = prior.parent / "binary-index.json"
        raw_index = run.json_bytes(json.loads(path.read_bytes())[1:])
        path.write_bytes(raw_index)
        bundle_path = prior.parent / "evidence-bundle.json"
        bundle = json.loads(bundle_path.read_bytes())
        bundle["manifest"]["inputs"]["binaries"]["sha256"] = run.digest(raw_index)
        bundle_raw = run.json_bytes(bundle)
        bundle_path.write_bytes(bundle_raw)
        self.mutate(prior, lambda manifest: manifest["bundle"].update(sha256=run.digest(bundle_raw)))
        self.reject(prior, "binary index disagrees with runtime invocation")
