#!/usr/bin/env python3
"""Archive a Force suite attempt and optionally launch the bound runtime."""

import argparse
from hashlib import file_digest
from importlib.metadata import version
import json
from pathlib import Path
import os
import re
import shlex
import signal
import subprocess
import sys

from validate_inputs import (
    GENERATOR, HERE, REPO, ROLE_NAMES, SCHEMA, InputError, add_input_arguments, assemble,
    digest, fault_plan, input_references, json_bytes, load_references, parse_json,
    reference_path, regular_file, rooted_path,
)


DATA_ROOT = Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05")
SUITE = REPO / "poc/verification/force-suite"
DOCUMENTS = {
    "fs05_contract": SUITE / "tester/task-contract-d.md",
    "fs05_expectations": SUITE / "tester/independent/source-expectations.md",
    "fs01_contract": REPO / "poc/docs/contracts/force-suite-v1.md",
    "fs04_expectations": SUITE / "source-expectations.md",
    "input_schema": SCHEMA,
    "evidence_schema": HERE / "evidence-schema.json",
    "lockfile": REPO / "poc/prototypes/i1b-runtime/Cargo.lock",
}
LABEL = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,95}")
DIGEST = re.compile(r"[0-9a-f]{64}")
BINARY_NAME = "m1-smoke"
PAUSE_GRANT = "before-first-controlled-grant"
VERSION = "fs05-preparation-v1"
FS01_TYPES_REVISION = "899e7698e3a99a86063fc08b51c139c2ffdf6946"
STREAMS = (
    "trace", "frames", "fault_receipts", "identity_journals", "probe_rounds",
    "signer_decisions", "public_bytes", "l1_transactions_receipts", "da_frames",
    "g_rows", "inbox_rows", "d_rows",
)


class ArchiveLimit(ValueError):
    pass


class Archive:
    def __init__(self, root):
        self.root = root
        self.files = {}
        self.sources = {}
        self.limit = 8 * 1024 * 1024
        self.used = 0
        self.incomplete = None

    def check_size(self, key, size):
        if size > self.limit - self.used:
            self.incomplete = key
            raise ArchiveLimit(f"{key} needs {size} bytes with {self.limit - self.used} remaining")

    def put(self, key, rel, data, source=None):
        self.check_size(key, len(data))
        target = self.root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        self.incomplete = key
        with target.open("xb") as stream:
            stream.write(data)
        reference = {"path": rel, "sha256": digest(data)}
        self.used += len(data)
        self.files[key] = reference
        self.incomplete = None
        if source is not None:
            self.sources[key] = str(source.absolute())
        return reference

    def copy(self, key, rel, source):
        source = regular_file(source)
        self.check_size(key, source.stat().st_size)
        data = source.read_bytes()
        return self.put(key, rel, data, source)

    def verify(self):
        for key, source in self.sources.items():
            if hash_file(Path(source)) != self.files[key]["sha256"]:
                raise InputError(f"source changed during preparation: {key}")
        for key, ref in self.files.items():
            if hash_file(self.root / ref["path"]) != ref["sha256"]:
                raise InputError(f"archive changed during preparation: {key}")

    def finish(self, manifest):
        # The payload budget excludes this diagnostic control record and its checksum.
        data = json_bytes(manifest)
        with (self.root / "manifest.json").open("xb") as stream:
            stream.write(data)
        with (self.root / "manifest.sha256").open("x", encoding="ascii") as stream:
            stream.write(f"{digest(data)}  manifest.json\n")


def hash_file(path):
    with regular_file(path).open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def git(*args):
    return subprocess.check_output(["git", "-C", str(REPO), *args])


def candidate_state():
    top = Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve()
    if top != REPO:
        raise InputError(f"Git checkout is {top}, expected {REPO}")
    return {
        "head": git("rev-parse", "HEAD").decode().strip(),
        "dirty": bool(git("status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=none")),
    }


def require_candidate(expected, actual, development=False):
    if re.fullmatch(r"[0-9a-f]{40}", expected) is None or expected != actual["head"]:
        raise InputError(f"candidate must equal full checkout HEAD {actual['head']}")
    if actual["dirty"] and not development:
        raise InputError("candidate checkout has staged, unstaged or untracked changes")


def create_attempt(output):
    root = DATA_ROOT.resolve(strict=True)
    g1 = (root.parent / "fs01/g1").resolve()
    if not LABEL.fullmatch(output.name):
        raise InputError("output directory name must be a valid attempt ID")
    parent = output.parent.resolve(strict=True)
    if not parent.is_relative_to(root) and not parent.is_relative_to(g1):
        raise InputError(f"output must be under {root} or {g1}")
    attempt = parent / output.name
    attempt.mkdir(exist_ok=False)
    return attempt


def protocol_binding(candidate, scenario, file_hashes):
    projection = {key: value for key, value in scenario.items() if key != "case_id"}
    return {
        "candidate": candidate,
        "run_id": scenario["run_id"],
        "backend_kind": scenario["profile"]["backend_kind"],
        "protocol_projection_sha256": digest(json_bytes(projection)),
        "inputs": {
            key: sha for key, sha in file_hashes.items()
            if key not in ("case", "scenario", "paired_manifest", "runtime_invocation")
        },
    }


def ensure_pair(path, binding, schema, archive, executed=False):
    root = DATA_ROOT.resolve(strict=True)
    g1 = (root.parent / "fs01/g1").resolve()
    path = path.resolve(strict=True)
    if path.name != "manifest.json" or not (path.is_relative_to(root) or path.is_relative_to(g1)):
        raise InputError("paired manifest must be a previous FS05 attempt under the data root")
    prior = archive.copy("paired_manifest", "inputs/paired-manifest.json", path)
    raw = (archive.root / prior["path"]).read_bytes()
    checksum = rooted_path(path.parent, "manifest.sha256")
    if regular_file(checksum).read_bytes() != f"{digest(raw)}  manifest.json\n".encode("ascii"):
        raise InputError("paired manifest checksum mismatch")
    manifest = parse_json(raw, str(path))
    if not isinstance(manifest, dict) or manifest.get("version") != VERSION or manifest.get("prepare_status") != "PREPARED":
        raise InputError("paired manifest must describe a completed preparation")
    if executed and (manifest.get("execution_started") is not True or manifest.get("runtime_ready") is not True
                     or type(manifest.get("runtime_exit_code")) is not int or manifest["runtime_exit_code"] != 0):
        raise InputError("paired manifest must describe a completed runtime execution")
    previous_files = manifest.get("files")
    if not isinstance(previous_files, dict):
        raise InputError("paired manifest omits archived inputs")
    missing = set(archive.files) - {"paired_manifest"} - previous_files.keys()
    if missing:
        raise InputError(f"paired manifest omits archived inputs: {', '.join(sorted(missing))}")

    hashes = {}
    inputs = {}
    for key, reference in previous_files.items():
        archived_path = reference_path(schema, path.parent, reference)
        if key in ("profile", "case", "scenario"):
            data = regular_file(archived_path).read_bytes()
            hashes[key] = digest(data)
        else:
            hashes[key] = hash_file(archived_path)
        if hashes[key] != reference["sha256"]:
            raise InputError(f"paired archive SHA-256 mismatch for {key}")
        if key in ("profile", "case", "scenario"):
            inputs[key] = parse_json(data, str(archived_path))

    scenario = assemble(schema, inputs["profile"], inputs["case"])
    if json_bytes(scenario) != json_bytes(inputs["scenario"]):
        raise InputError("paired archived scenario differs from its assembled profile and case")
    candidate = manifest.get("requested_candidate")
    metadata = {
        "run_id": scenario["run_id"],
        "seeds": scenario["seeds"],
        "backend_kind": scenario["profile"]["backend_kind"],
        "config_hash": hashes["profile"],
        "checkout_before": {"head": candidate, "dirty": False},
        "checkout_after": {"head": candidate, "dirty": False},
    }
    for key, value in metadata.items():
        if json_bytes(manifest.get(key)) != json_bytes(value):
            raise InputError(f"paired manifest {key} disagrees with its archived inputs")
    binary = manifest.get("binary")
    if not isinstance(binary, dict) or (
        binary.get("name"), binary.get("expected_sha256"), binary.get("actual_sha256")
    ) != (BINARY_NAME, hashes["binary"], hashes["binary"]):
        raise InputError("paired manifest binary disagrees with its archived bytes")

    if executed:
        verify_executed_baseline(path.parent, manifest, metadata, previous_files, schema)

    computed = protocol_binding(candidate, scenario, hashes)
    if computed != manifest.get("binding"):
        raise InputError("paired manifest cached binding disagrees with its archived inputs")
    if computed != binding:
        left, right = computed["inputs"], binding["inputs"]
        differences = sorted(key for key in left.keys() | right.keys() if left.get(key) != right.get(key))
        differences.extend(key for key in sorted(computed.keys() - {"inputs"}) if computed[key] != binding[key])
        raise InputError(f"paired manifest has different run_id or bound inputs: {', '.join(differences)}")


def verify_executed_baseline(root, manifest, metadata, files, schema):
    invocation_ref = files.get("runtime_invocation")
    if invocation_ref is None:
        raise InputError("paired manifest omits archived runtime invocation")
    invocation_path = reference_path(schema, root, invocation_ref)
    invocation_raw = regular_file(invocation_path).read_bytes()
    if digest(invocation_raw) != invocation_ref["sha256"]:
        raise InputError("paired archived runtime invocation SHA-256 mismatch")
    invocation = parse_json(invocation_raw, str(invocation_path))
    invocation_identity = {"candidate": manifest["requested_candidate"], "dirty": False,
                           "attempt_id": manifest.get("attempt_id"), "command": manifest.get("planned_argv"),
                           "wall_pause": manifest.get("wall_pause")}
    if not isinstance(invocation, dict) or any(invocation.get(key) != value for key, value in invocation_identity.items()):
        raise InputError("paired archived runtime invocation identity disagrees with manifest")
    if invocation.get("inputs") != {key: ref for key, ref in files.items() if key != "runtime_invocation"}:
        raise InputError("paired archived runtime invocation dependencies disagree with manifest")

    reference = manifest.get("bundle")
    path = reference_path(schema, root, reference)
    raw = regular_file(path).read_bytes()
    if digest(raw) != reference["sha256"]:
        raise InputError("paired recorded bundle SHA-256 mismatch")
    bundle = parse_json(raw, str(path))
    if not isinstance(bundle, dict) or bundle.get("version") != "fs01-i-v1" or bundle.get("provenance") != "recorded":
        raise InputError("paired bundle must be recorded execution evidence")
    ending = bundle.get("manifest")
    identity = {key: metadata[key] for key in ("run_id", "seeds", "backend_kind", "config_hash")}
    identity.update(candidate=manifest["requested_candidate"], dirty=False, attempt_id=manifest.get("attempt_id"))
    if not isinstance(ending, dict) or any(ending.get(key) != value for key, value in identity.items()):
        raise InputError("paired recorded bundle identity disagrees with archived inputs")
    bound_inputs = ending.get("inputs")
    if not isinstance(bound_inputs, dict) or any(bound_inputs.get(key) != files[key] for key in ("profile", "scenario")):
        raise InputError("paired recorded bundle references different profile or scenario bytes")
    if ending.get("command") != invocation["command"] or ending.get("wall_pause") != invocation["wall_pause"]:
        raise InputError("paired recorded bundle command disagrees with runtime invocation")
    binaries_ref = bound_inputs.get("binaries")
    binaries_path = reference_path(schema, root, binaries_ref)
    binaries_raw = regular_file(binaries_path).read_bytes()
    if digest(binaries_raw) != binaries_ref["sha256"]:
        raise InputError("paired recorded bundle binary index SHA-256 mismatch")
    expected_binaries = [ref for key, ref in sorted(invocation["inputs"].items())
                         if key == "binary" or key.startswith("binary_")]
    if parse_json(binaries_raw, str(binaries_path)) != expected_binaries:
        raise InputError("paired recorded bundle binary index disagrees with runtime invocation")
    stop = ending.get("stop_reason")
    states = {"END_CONDITION": "COMPLETED", "WAIT_AT_END": "WAIT_AT_END"}
    if not isinstance(stop, str) or stop not in states or manifest.get("execution") != states[stop] or manifest.get("stop_reason") != stop:
        raise InputError("paired recorded bundle has an inconsistent terminal stop")
    last = ending.get("last")
    if not isinstance(last, dict) or manifest.get("last") != last or manifest.get("stop_tick_us") != last.get("tick_us"):
        raise InputError("paired recorded bundle has an inconsistent last event")


def prepare(args, archive, manifest):
    manifest["stage"] = "read_inputs"
    profile_raw = regular_file(args.profile).read_bytes()
    try:
        profile = parse_json(profile_raw, str(args.profile))
    except InputError:
        archive.put("profile", "inputs/profile.json", profile_raw, args.profile)
        archive.copy("case", "inputs/case.json", args.case)
        raise
    if isinstance(profile, dict) and isinstance(profile.get("limits"), dict):
        limit = profile["limits"].get("max_evidence_bytes")
        if type(limit) is int and limit > 0:
            archive.limit = limit
    config_ref = archive.put("profile", "inputs/profile.json", profile_raw, args.profile)
    case_ref = archive.copy("case", "inputs/case.json", args.case)
    manifest["config_hash"] = config_ref["sha256"]

    manifest["stage"] = "check_candidate"
    manifest["checkout_before"] = candidate_state()
    require_candidate(args.candidate, manifest["checkout_before"], args.development_dirty)

    manifest["stage"] = "validate_inputs"
    schema = parse_json(SCHEMA.read_bytes(), str(SCHEMA))
    case = parse_json((archive.root / case_ref["path"]).read_bytes(), str(args.case))
    scenario = assemble(schema, profile, case)
    for key in ("run_id", "case_id", "seeds", "end", "provenance"):
        manifest[key] = scenario[key]
    manifest["limits"] = profile["limits"]
    manifest["backend_kind"] = profile["backend_kind"]
    root = args.input_root.resolve(strict=True)
    if not root.is_dir():
        raise InputError("--input-root must be a directory")
    scenario_ref = archive.put("scenario", "inputs/scenario.json", json_bytes(scenario))
    refs = input_references(scenario)
    manifest["references"] = {
        role: {"declared": ref, "archived": None, "status": "UNVERIFIED"} for role, ref in refs.items()
    }

    schedule_bytes = None

    def collect(role, reference, path, raw):
        nonlocal schedule_bytes
        record = manifest["references"][role]
        if raw is None:
            record["status"] = "PLACEHOLDER"
            return
        rel = f"inputs/package/{reference['path']}"
        existing = next((ref for ref in archive.files.values() if ref["path"] == rel), None)
        if existing is None:
            record["archived"] = archive.put(role, rel, raw, root / reference["path"])
        else:
            record["archived"] = existing
        record["status"] = "BYTE_VERIFIED"
        if role == "schedule":
            schedule_bytes = raw

    load_references(schema, scenario, root, args.structure_only, collect, archive.check_size)
    plan = fault_plan(scenario, schedule_bytes)
    archive.put("fault_plan", "inputs/fault-plan.json", json_bytes(plan))
    manifest["fault_batch_count"] = len(plan)

    manifest["stage"] = "bind_dependencies"
    for key, source in DOCUMENTS.items():
        archive.copy(key, f"inputs/bindings/{key}/{source.name}", source)
    if args.profile_template is not None:
        archive.copy("profile_template", "inputs/profile-template.json", args.profile_template)
    if schedule_bytes is not None:
        archive.copy("schedule_generator", f"inputs/bindings/{GENERATOR.name}", GENERATOR)
    toolchain = {
        "python": sys.version,
        "python_executable": sys.executable,
        "jsonschema": version("jsonschema"),
        "git": git("--version").decode().strip(),
        "runtime_toolchain": archive.copy("runtime_toolchain", "inputs/bindings/runtime-toolchain.txt", args.runtime_toolchain)
        if args.runtime_toolchain is not None else None,
    }
    archive.put("toolchain", "inputs/bindings/toolchain.json", json_bytes(toolchain))
    if args.binary.name != BINARY_NAME or not DIGEST.fullmatch(args.binary_sha256):
        raise InputError("supply a binary named m1-smoke and its lowercase SHA-256")
    actual_binary = hash_file(args.binary)
    manifest["binary"] = {
        "name": BINARY_NAME,
        "source": str(args.binary.absolute()),
        "expected_sha256": args.binary_sha256,
        "actual_sha256": actual_binary,
        "build_provenance": None,
    }
    if actual_binary != args.binary_sha256:
        raise InputError("m1-smoke SHA-256 mismatch")
    binary_ref = archive.copy("binary", f"inputs/binaries/{BINARY_NAME}", args.binary)
    if binary_ref["sha256"] != actual_binary:
        raise InputError("m1-smoke bytes changed during archiving")

    if args.pause_grant is not None:
        if args.pause_grant != PAUSE_GRANT:
            raise InputError(f"--pause-grant must be {PAUSE_GRANT}")
        manifest["wall_pause"] = {"grant_boundary": args.pause_grant, "duration_us": 650000}

    manifest["planned_argv"] = [
        BINARY_NAME, "--force-suite", "--scenario", scenario_ref["path"],
        "--input-root", "inputs/package", "--output", "runtime",
    ]
    if not args.execute:
        bind_attempt(args, archive, manifest, scenario, schema)

    manifest["stage"] = "recheck_bindings"
    archive.verify()
    manifest["checkout_after"] = candidate_state()
    require_candidate(args.candidate, manifest["checkout_after"], args.development_dirty)


def bind_attempt(args, archive, manifest, scenario, schema):
    manifest["binding"] = protocol_binding(
        args.candidate, scenario, {key: ref["sha256"] for key, ref in archive.files.items()},
    )
    if args.paired_manifest is not None:
        manifest["stage"] = "verify_pair"
        ensure_pair(args.paired_manifest, manifest["binding"], schema, archive, executed=args.execute)


def execute(args, archive, manifest):
    manifest["stage"] = "launch_runtime"
    for role, record in manifest["references"].items():
        declared = record["declared"]
        target = rooted_path(archive.root, declared["path"])
        archived = archive.root / record["archived"]["path"]
        if target.exists():
            if hash_file(target) != declared["sha256"]:
                raise InputError(f"bundle path collision for {role}")
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            os.link(archived, target)
    env = {**os.environ, "M1_CANDIDATE": args.candidate}
    tools = []

    def bind_tool(key, relative, source, use_archive=False):
        source = source.resolve(strict=True)
        reference = archive.copy(f"binary_{key}", relative, source)
        path = archive.root / relative if use_archive else source
        tools.append({"path": str(path), "reference": reference})
        return path

    for key, variable, filename in (
        ("anvil", "FORCE_SUITE_ANVIL", "anvil"),
        ("python", "FORCE_SUITE_PYTHON", "python"),
        ("l1_port", "FORCE_SUITE_L1_PORT", "l1.py"),
    ):
        if variable not in env:
            raise InputError(f"missing runtime dependency {variable}")
        if key == "l1_port" and Path(env[variable]).resolve(strict=True) != (HERE / "l1.py").resolve(strict=True):
            raise InputError("Force L1 port must be the bound checkout's l1.py")
        path = bind_tool(key, f"inputs/binaries/{filename}", Path(env[variable]), key == "anvil")
        if key == "anvil":
            path.chmod(0o755)
        env[variable] = str(path)
    if "FORCE_SUITE_CONTRACTS" not in env:
        raise InputError("missing runtime dependency FORCE_SUITE_CONTRACTS")
    contract = Path(env["FORCE_SUITE_CONTRACTS"]) / "CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
    contract_archive = "inputs/binaries/contracts/CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
    env["FORCE_SUITE_CONTRACTS"] = str(bind_tool("committee_authority", contract_archive, contract, True).parents[1])
    for key, relative in (
        ("governance_port", "poc/scenarios/force-suite/governance_port.py"),
        ("m3_authority_codec", "poc/scenarios/m3-auto-force/l1.py"),
        ("m2_authority_codec", "poc/scenarios/m2-healthy-force/l1.py"),
        ("l1_codec", "poc/crates/l1-adapter/tests/run_anvil.py"),
        ("eip712_types", "poc/verification/anvil-l1/golden_vectors.py"),
        ("eip712_crypto", "poc/verification/anvil-l1/independent_codec.py"),
    ):
        bind_tool(key, f"inputs/binaries/source/{relative}", REPO / relative)
    crypto_files = subprocess.check_output([env["FORCE_SUITE_PYTHON"], "-B", "-c", (
        "import coincurve, coincurve._libsecp256k1, json, sys; "
        "print(json.dumps(sorted({m.__file__ for k,m in sys.modules.items() "
        "if k.startswith('coincurve') and getattr(m, '__file__', None)})))"
    )], env=env)
    for number, source in enumerate(json.loads(crypto_files)):
        path = Path(source)
        bind_tool(f"coincurve_{number}", f"inputs/binaries/python-dependencies/{number:02}-{path.name}", path)
    archive.verify()
    scenario_path = archive.root / archive.files["scenario"]["path"]
    schema = parse_json(SCHEMA.read_bytes(), str(SCHEMA))
    bind_attempt(args, archive, manifest, parse_json(scenario_path.read_bytes(), str(scenario_path)), schema)
    manifest["stage"] = "launch_runtime"
    binary = archive.root / archive.files["binary"]["path"]
    binary.chmod(0o755)
    if hash_file(binary) != args.binary_sha256:
        raise InputError("archived executable SHA-256 mismatch")
    argv = [str(binary), *manifest["planned_argv"][1:]]
    invocation = {"candidate": args.candidate, "dirty": manifest["checkout_after"]["dirty"],
                  "attempt_id": archive.root.name, "command": manifest["planned_argv"],
                  "wall_pause": manifest["wall_pause"], "inputs": dict(archive.files), "tools": tools}
    archive.put("runtime_invocation", "inputs/runtime-invocation.json", json_bytes(invocation))
    archive.verify()
    with (archive.root / "runtime.stdout").open("xb") as stdout, (archive.root / "runtime.stderr").open("xb") as stderr:
        with subprocess.Popen(argv, cwd=archive.root, env=env, stdout=stdout, stderr=stderr) as runtime:
            manifest["execution_started"] = True
            manifest["pending_real_cli"] = False
            try:
                code = runtime.wait()
            except KeyboardInterrupt:
                runtime.terminate()
                try:
                    runtime.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    runtime.kill()
                    runtime.wait()
                raise
    manifest["runtime_exit_code"] = code
    manifest["execution"] = "COMPLETED" if code == 0 else "FAILED"
    bundle = archive.root / "evidence-bundle.json"
    if bundle.is_file():
        raw = bundle.read_bytes()
        sealed = parse_json(raw, str(bundle))
        ending = sealed["manifest"]
        manifest["runtime_ready"] = True
        manifest["bundle"] = {"path": "evidence-bundle.json", "sha256": digest(raw)}
        for field in ("start", "last", "stop_reason"):
            manifest[field] = ending[field]
        for field in ("streams", "frozen_prefix", "snapshot"):
            manifest[field] = sealed[field]
        if ending["last"] is not None:
            manifest["stop_tick_us"] = ending["last"]["tick_us"]
        if code == 0 and ending["stop_reason"] == "WAIT_AT_END":
            manifest["execution"] = "WAIT_AT_END"
    manifest["stage"] = "recheck_runtime_bindings"
    archive.verify()
    observed = candidate_state()
    require_candidate(args.candidate, observed, args.development_dirty)
    if observed != manifest["checkout_after"]:
        raise InputError("checkout binding changed during runtime")
    return code


def interrupted(signum, frame):
    raise KeyboardInterrupt(signal.Signals(signum).name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_input_arguments(parser)
    parser.add_argument("--candidate", required=True)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--binary-sha256", required=True)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--pause-grant")
    parser.add_argument("--paired-manifest", type=Path)
    parser.add_argument("--execute", action="store_true")
    parser.add_argument("--development-dirty", action="store_true")
    parser.add_argument("--profile-template", type=Path)
    parser.add_argument("--runtime-toolchain", type=Path)
    args = parser.parse_args()
    if args.execute and args.structure_only:
        parser.error("--execute requires strict input verification")
    if args.development_dirty and (not args.execute or args.paired_manifest is not None):
        parser.error("--development-dirty requires an unpaired execution")
    try:
        output = create_attempt(args.output)
    except (InputError, OSError, RuntimeError) as exc:
        parser.exit(2, f"REJECT: {exc}\n")

    archive = Archive(output)
    manifest = {
        "version": VERSION,
        "fs01_r1_types_revision": FS01_TYPES_REVISION,
        "attempt_id": output.name,
        "requested_candidate": args.candidate,
        "checkout_before": None,
        "checkout_after": None,
        "actual_argv": [sys.executable, *sys.orig_argv[1:]],
        "planned_argv": None,
        "structure_only": args.structure_only,
        "execution_started": False,
        "execution": "NOT_RUN",
        "runtime_ready": False,
        "pending_real_cli": True,
        "suite_verdict": "INCONCLUSIVE",
        "wall_pause": None,
        "start": None,
        "last": None,
        "streams": dict.fromkeys(STREAMS),
        "snapshot": None,
        "frozen_prefix": None,
        "check_report": None,
        "pending": {
            "role_semantics": list(ROLE_NAMES),
            "runtime": ["FS01 CLI and binary build provenance", "reader/object routing", "Grant pause hook"],
            "delivery": ["FS03 native inputs and independent D readers", "long-run resource calibration"],
            "checker": ["FS04 same-candidate evidence and verdict"],
        },
        "error": None,
    }
    code = 0
    try:
        prepare(args, archive, manifest)
        manifest["prepare_status"] = "PREPARED"
        if args.execute:
            code = execute(args, archive, manifest)
    except (ArchiveLimit, KeyboardInterrupt, ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
        if isinstance(exc, ArchiveLimit):
            status, code = "RESOURCE_LIMIT", 3
        elif isinstance(exc, KeyboardInterrupt):
            status, code = "INTERRUPTED", 130
        else:
            status, code = "REJECT", 2
        manifest["prepare_status"] = status
        manifest["error"] = {"kind": status, "message": str(exc)[:4096]}
        print(f"{status}: {manifest['error']['message']}", file=sys.stderr)
    finally:
        manifest["files"] = archive.files
        manifest["archive_budget"] = {
            "payload_limit_bytes": archive.limit,
            "indexed_payload_bytes": archive.used,
            "incomplete": archive.incomplete,
        }
        archive.finish(manifest)
    print(shlex.quote(str(output / "manifest.json")))
    return code


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, interrupted)
    sys.exit(main())
