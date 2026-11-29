"""Intake and viewer projection for the FS04 actual-G1 companion only."""

from dataclasses import dataclass
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory


VERSION = "fs04-actual-g1-prefix-v1"
CHECKER_DIR = Path("poc/verification/force-suite/actual_g1")
CHECKER_EXIT = {"FAIL": 1, "INCONCLUSIVE": 2}
PREVIEW_BYTES = 256
DEADLINE_ASSERTION = "C2_WAIT_FIRST_G_PUBLIC_DEADLINE"


@dataclass(frozen=True)
class ActualPin:
    checker_revision: str
    checker_files: dict[str, str]
    bundle_path: Path
    bundle_sha256: str
    report_path: Path
    report_sha256: str
    checkout_root: Path | None = None
    checkout_revision: str | None = None
    checkpoint: tuple[Path, str] | None = None
    source_ledger_sha256: str | None = None
    outer_sha256: str | None = None
    producer_candidate: str | None = None
    final_build: tuple[Path, str] | None = None
    final_executable: tuple[Path, str] | None = None


# Independently verified handoff:
# /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-630/tester-8b308e6/fs06-pins.json
# SHA-256 52ff3647c2e659e7a9338bcd9ab9443b0c5b47dc71f77399b3d0ba5dfa560904
ACTUAL_PIN = ActualPin(
    checker_revision="8b308e6361f0d3f007b9995757e44ed4280d9730",
    checker_files={
        "poc/verification/force-suite/actual_g1/controls.py": "f224a180d2326d245e2bf7a919e816392ecd35bdf941c1b2d58e671c3bd698d2",
        "poc/verification/force-suite/actual_g1/intake.py": "91156f1b22f211d070fd5775a43e7d2767dfb1e51a1e3e83dda3481cdb7b0186",
        "poc/verification/force-suite/actual_g1/native.py": "6c59cac2ed2f0e08ee31494042bd798c0e699079538f43ed8490fdfcf6fb60ee",
        "poc/verification/force-suite/actual_g1/probes.py": "d16fef7eceb012d8c530c362968e3fc0797168f571c7909fd542811352cac309",
        "poc/verification/force-suite/actual_g1/test_intake.py": "2baf2da1be8a27f66a1cf52c64d609907745d493bc8c89900de28de068792066",
        "poc/verification/force-suite/independent/actual-g1-496/input-bindings.json":
            "3300929c70524725c1cff48fdf75c1ffdd6250cbf7d1ba78703a2ec33a3a638c",
        "poc/verification/force-suite/independent/actual-g1-630/input-bindings.json":
            "0e61446e69b4b68d9a21eb1ed7b6b26fc2d04cd9439d234a8c17b51e387c337b",
    },
    bundle_path=Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128"
                     "/fs01/g1/k4-control-630b5ef-1/evidence-bundle.json"),
    bundle_sha256="b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14",
    report_path=Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128"
                     "/fs04/actual-g1-630/tester-8b308e6/630-report.json"),
    report_sha256="67c1cc8e4af6aabc05d1c8970f4f8562344ba2bb2f8cc0f04a686aeb4f42d831",
)

SUITE = CHECKER_DIR.parent
K3_CHECKOUT = Path("/home/jy/.codex/worktrees/fce4/megaroation_poc")
K3_DATA = Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128")
K3_CHECKPOINT_DIR = SUITE / "independent/k3-001"
K3_REVISION_DIFF = {str(K3_CHECKPOINT_DIR / name) for name in (
    "README.md", "SHA256SUMS", "checkpoint.json", "source-checkpoint.json",
)}
FINAL_SOURCES = SUITE / "independent/actual-g1-009/final-crypto-sources.json"
K3_CHECKER_CODE = (
    "intake.py", "native.py", "probes.py", "controls.py", "delivery.py", "final_evidence.py", "prefix.py", "frozen_delivery.py",
    "final_crypto/Cargo.toml", "final_crypto/Cargo.lock", "final_crypto/src/main.rs", "final_crypto/src/tests.rs",
)
K3_SHARED_PRIMITIVES = (str(SUITE / "evidence.py"), str(SUITE / "raw_evidence/common.py"),
                        "poc/verification/m2-healthy-force/wire.py")

K3_PIN = ActualPin(
    checker_revision="b353fe7faba2648e075abb076892b12bf4d530b6",
    # These live checker inputs supplement the externally pinned tester ledger.
    checker_files={
        str(SUITE / "evidence.py"): "29bb6223138485df32f5cfaa534a5f3a0a54fcadf48e6d517e070d0cecb0d637",
        str(SUITE / "raw_evidence/common.py"): "5320e12595c37e461846fa289bb35cfe8192bc0c2ba68ef2e7009e8b2c0a558f",
        "poc/verification/m2-healthy-force/wire.py": "7128474f8382a8164b16f31a52d84c9467694a6c0ecf173cb9ad9381b4f0c8c1",
        str(SUITE / "oracle/rules.py"): "76f03c1ec768983c70af125581fbef8f87408556021b62affb21b2713c6d3b3f",
        str(FINAL_SOURCES): "0eb2b6388963e1da9cdef8f5429762a3638d924cdb9ea02756bd0854177a72b8",
        str(SUITE / "independent/fs01/a0ce12ba328a6a83c39b447d8e84b627b5088609/contract.md"):
            "8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b",
        str(SUITE / "independent/fs01/a0ce12ba328a6a83c39b447d8e84b627b5088609/evidence-schema.json"):
            "7bbd5e52152143fc6573a373f41926954ac3cadaa99b779f2ed1dd1128feeb01",
        str(SUITE / "independent/fs01/a0ce12ba328a6a83c39b447d8e84b627b5088609/scenario-schema.json"):
            "c59e833e36b8e2e9bd60e552f7a485569eab71ef9c5b005b09ef82ae78f566c9",
    },
    bundle_path=K3_DATA / "fs05/live-b431a1e/k3-001/evidence-bundle.json",
    bundle_sha256="8585802f2e424a43d0be0ce0071b5856d205fdb2fd037267e208d0da72addc15",
    report_path=K3_DATA / "fs04/k3-001/tester-b353fe7/official/k3-report.json",
    report_sha256="4ab1e95ab4e21db57253e512316caba971674792bdda9ff13b7a973911b6a79b",
    checkout_root=K3_CHECKOUT,
    checkout_revision="da9767a6bce1342e59119f86776e6dad535b882a",
    checkpoint=(K3_CHECKOUT / K3_CHECKPOINT_DIR / "checkpoint.json",
                "e6f38ec3b9ad2a1570abb555b27df95b2ce32810da4afb3f6d841f27f476e744"),
    source_ledger_sha256="9336a129fa5ca0fe9985edb5549f249774e58201a5db8d00e01bcfda42ec6696",
    outer_sha256="28fa6e090e99fa4c2cbf0b7b9d087f90a549047a83f7661b5d8344fe9b7e2d4c",
    producer_candidate="b431a1e815967582a464a2898a055995e93c708a",
    final_build=(K3_DATA / "fs04/actual-g1-009/final-builder-01/build-record.json",
                 "1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c"),
    final_executable=(K3_DATA / "fs04/actual-g1-009/final-builder-01/target/debug/fs04-actual-g1-final",
                      "aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06"),
)


def need(condition, message):
    if not condition:
        raise ValueError(message)


def strict_json(raw):
    def unique(pairs):
        obj = {}
        for key, value in pairs:
            need(key not in obj, f"duplicate JSON key: {key}")
            obj[key] = value
        return obj

    def finite(value):
        number = float(value)
        need(math.isfinite(number), f"invalid JSON number: {value}")
        return number

    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique, parse_constant=finite, parse_float=finite)


def same_json(left, right):
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(same_json(value, right[key]) for key, value in left.items())
    if isinstance(left, list):
        return len(left) == len(right) and all(same_json(a, b) for a, b in zip(left, right))
    return left == right


def pinned_path(path, expected, role):
    absolute = path.absolute()
    need(absolute == expected and absolute.resolve() == absolute and absolute.is_file(),
         f"actual-G1 {role} path differs from its final pin")
    return absolute


def recompute(entry, archive, verdict):
    return strict_json(recompute_raw(entry, archive, verdict))


def recompute_raw(entry, archive, verdict, final_build=None):
    # Separate module namespace for FS04's bare imports. A fresh bytecode prefix
    # and -B ensure only source files are used for the pinned Python modules.
    command = """
import json
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import runpy
import sys

entry, root, *final_build = sys.argv[1:]
if final_build:
    # The frozen delivery adapter imports helpers from intake by name.
    spec = spec_from_file_location("intake", entry)
    intake = module_from_spec(spec)
    sys.modules[spec.name] = intake
    spec.loader.exec_module(intake)
    record, checksum = final_build
    report = intake.check_prefix(Path(root), final_build=(Path(record), checksum))
else:
    check_prefix = runpy.run_path(entry)["check_prefix"]
    report = check_prefix(Path(root))
json.dump(report, sys.stdout, allow_nan=False)
sys.exit({"FAIL": 1, "INCONCLUSIVE": 2}[report["verdict"]])
"""
    arguments = [str(entry), str(archive)]
    if final_build is not None:
        arguments.extend(map(str, final_build))
    with TemporaryDirectory(prefix="fs06-checker-") as cache:
        result = subprocess.run(
            [sys.executable, "-I", "-B", "-X", f"pycache_prefix={cache}", "-c", command, *arguments],
            cwd=cache, env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"}, capture_output=True, check=False,
        )
    need(result.returncode == CHECKER_EXIT[verdict] and result.stdout,
         "actual-G1 checker did not return the declared report outcome: "
         f"exit {result.returncode}; {result.stderr[:1024].decode('utf-8', errors='replace').strip()}")
    return result.stdout


def verify_checker(checker_root, pin, git):
    need(Path(git(checker_root, "rev-parse", "--show-toplevel")) == checker_root,
         "--fs04-root must be the checker checkout root")
    need(git(checker_root, "rev-parse", "--verify", "HEAD") == pin.checker_revision,
         f"actual-G1 FS04 checker revision must be {pin.checker_revision}")
    state = git(checker_root, "status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none")
    need(not state, f"actual-G1 FS04 checker checkout is dirty\n{state}")
    for name, checksum in pin.checker_files.items():
        path = checker_root / name
        need(path.is_relative_to(checker_root) and path.resolve() == path and path.is_file(),
             f"actual-G1 checker content is not a regular in-checkout file for {name}")
        need(sha256(path.read_bytes()).hexdigest() == checksum, f"actual-G1 checker content differs from its pin for {name}")


def admit(bundle_path, report_path, report, report_raw, checker_root, git):
    pin = ACTUAL_PIN
    bundle_path = pinned_path(bundle_path, pin.bundle_path, "original bundle")
    report_path = pinned_path(report_path, pin.report_path, "detached report")
    need(sha256(report_raw).hexdigest() == pin.report_sha256, "actual-G1 detached report SHA-256 differs from its final pin")
    bundle_raw = bundle_path.read_bytes()
    need(sha256(bundle_raw).hexdigest() == pin.bundle_sha256, "actual-G1 original bundle SHA-256 differs from its final pin")
    verify_checker(checker_root, pin, git)
    entry = CHECKER_DIR / "intake.py"
    need(str(entry) in pin.checker_files, "actual-G1 intake.py content pin is missing")
    checker = report.get("checker", {})
    need(isinstance(checker, dict) and checker.get("revision") == pin.checker_revision and checker.get("dirty") is False,
         "actual-G1 report checker identity differs from its final pin")
    code = checker.get("code", {})
    need(isinstance(code, dict) and code.get("intake.py") == pin.checker_files[str(entry)]
         and all(pin.checker_files.get(str(CHECKER_DIR / name)) == checksum for name, checksum in code.items()),
         "actual-G1 report checker content differs from its final pin")
    status = report.get("verdict")
    need(isinstance(status, str) and status in CHECKER_EXIT and report.get("fixture_only") is False,
         "invalid actual-G1 scoped verdict or fixture flag")
    checked = recompute(checker_root / entry, bundle_path.parent, status)
    need(same_json(report, checked), "actual-G1 report differs from the pinned checker result")
    verify_checker(checker_root, pin, git)
    need(bundle_path.read_bytes() == bundle_raw and report_path.read_bytes() == report_raw,
         "actual-G1 pinned bundle or companion changed during checking")
    return bundle_path, bundle_raw


def select_pin(bundle_path, report_path):
    given = bundle_path.absolute(), report_path.absolute()
    return K3_PIN if given == (K3_PIN.bundle_path, K3_PIN.report_path) else ACTUAL_PIN


def verify_k3_checkout(root, pin, git):
    need(root == pin.checkout_root and root.resolve() == root
         and Path(git(root, "rev-parse", "--show-toplevel")) == root,
         "actual-G1 Final requires its pinned FS04 checkout root")
    need(git(root, "rev-parse", "--verify", "HEAD") == pin.checkout_revision
         and git(root, "rev-parse", "--verify", f"{pin.checker_revision}^{{commit}}") == pin.checker_revision,
         "actual-G1 Final checker revision pair differs from its pin")
    state = git(root, "status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none")
    need(not state, f"actual-G1 FS04 checker checkout is dirty\n{state}")
    changed = git(root, "diff", "--no-ext-diff", "--no-renames", "--name-only",
                  pin.checker_revision, pin.checkout_revision, "--").splitlines()
    need(set(changed) == K3_REVISION_DIFF, "actual-G1 Final checker revision pair has a different path diff")


def pinned_document(path, checksum, role):
    raw = pinned_path(path, path, role).read_bytes()
    need(sha256(raw).hexdigest() == checksum, f"actual-G1 {role} SHA-256 differs from its pin")
    return strict_json(raw)


def git_blob(root, spec):
    return subprocess.run(["git", "--no-optional-locks", "-C", root, "cat-file", "blob", spec],
                          capture_output=True, check=True).stdout


def verify_k3_inputs(root, pin, git):
    verify_k3_checkout(root, pin, git)
    checkpoint_path, checkpoint_sha = pin.checkpoint
    checkpoint = pinned_document(checkpoint_path, checkpoint_sha, "checkpoint")
    report_pin = checkpoint["report"]
    source_pin = checkpoint["tester_source_tool_input_ledger"]
    record_pin = checkpoint["final_build_record"]
    binary_pin = checkpoint["final_executable"]
    archive = pin.bundle_path.parent
    need(checkpoint["checker_revision"] == pin.checker_revision
         and checkpoint["producer_candidate"] == pin.producer_candidate
         and (Path(report_pin["path"]), report_pin["sha256"]) == (pin.report_path, pin.report_sha256)
         and source_pin["sha256"] == pin.source_ledger_sha256
         and (Path(record_pin["path"]), record_pin["sha256"]) == pin.final_build
         and (Path(binary_pin["path"]), binary_pin["sha256"]) == pin.final_executable
         and checkpoint["input"]["root"] == str(archive)
         and checkpoint["input"]["bundle_sha256"] == pin.bundle_sha256
         and checkpoint["input"]["outer_sha256"] == pin.outer_sha256,
         "actual-G1 Final checkpoint disagrees with the fixed pins")
    source = pinned_document(Path(source_pin["path"]), pin.source_ledger_sha256, "source ledger")
    record = pinned_document(*pin.final_build, "Final build record")
    need(same_json(record["executable"], binary_pin), "actual-G1 Final build record has a different executable binding")

    files = {}

    def verify(path, checksum, role, size=None):
        key = str(path)
        if key not in files:
            hasher = sha256()
            with pinned_path(path, path, role).open("rb") as stream:
                for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                    hasher.update(chunk)
                actual_size = stream.tell()
            files[key] = {"sha256": hasher.hexdigest(), "bytes": actual_size}
        actual = files[key]
        need(actual["sha256"] == checksum and (size is None or actual["bytes"] == size),
             f"actual-G1 {role} content differs from its pin: {path}")

    def verify_entry(item, role):
        verify(Path(item["path"]), item["sha256"], role, item.get("bytes"))

    verify(checkpoint_path, checkpoint_sha, "checkpoint")
    verify_entry(source_pin, "source ledger")
    verify_entry(report_pin, "companion report")
    verify_entry(record_pin, "Final build record")
    verify_entry(binary_pin, "Final executable")
    verify(pin.bundle_path, pin.bundle_sha256, "original bundle")
    verify(archive / "manifest.json", pin.outer_sha256, "outer manifest")
    for name, checksum in pin.checker_files.items():
        verify(root / name, checksum, "checker dependency")
    for name, item in source["files"].items():
        path = Path(name)
        if path.is_relative_to(root):
            verify(path, item["sha256"], "checker source", item["bytes"])
        elif path.is_relative_to(archive):
            verify(path, item["sha256"], "sealed input", item["bytes"])

    final_sources = pinned_document(root / FINAL_SOURCES, pin.checker_files[str(FINAL_SOURCES)], "Final source ledger")
    for item in final_sources["sources"]:
        name = item["path"]
        if name.startswith(("poc/crates/types/", "poc/vendor/commonware-consensus/")):
            verify(root / name, item["sha256"], "Final local dependency")
    for item in (*record["toolchain"].values(), *record["pinned_dependency_files"].values(), record["stage_tests"]):
        verify_entry(item, "Final build dependency")

    producer_sources = source["frozen_producer_git_sources"]
    verify(root / "poc/proto/native.proto", producer_sources[f"{pin.producer_candidate}:poc/proto/native.proto"],
           "native protocol source")
    for spec, checksum in producer_sources.items():
        need(spec.startswith(f"{pin.producer_candidate}:") and sha256(git_blob(root, spec)).hexdigest() == checksum,
             f"actual-G1 producer source differs from its pin: {spec}")
    return files, producer_sources


def verify_k3_report(report, pin, files, producer_sources, manifest):
    root = pin.checkout_root
    archive = pin.bundle_path.parent
    checker = report["checker"]
    checker_code = {name: files[str(root / CHECKER_DIR / name)]["sha256"] for name in K3_CHECKER_CODE}
    need(checker.get("revision") == pin.checker_revision and checker.get("dirty") is False
         and same_json(checker.get("code"), checker_code),
         "actual-G1 Final report checker identity or code differs from its pin")
    shared_primitives = [{"source": str(root / name), "sha256": files[str(root / name)]["sha256"]}
                         for name in K3_SHARED_PRIMITIVES]
    need(same_json(checker["shared_primitives"], shared_primitives),
         "actual-G1 Final report shared checker primitives differ from their pins")

    def location(path):
        item = files[str(path)]
        return {"absolute_original_path": str(path), "sha256": item["sha256"],
                "byte_offset": 0, "byte_length": item["bytes"]}

    binding = report["binding"]
    need(binding["producer_candidate"] == pin.producer_candidate
         and binding["attempt_id"] == manifest["attempt_id"] == archive.name
         and binding["run_id"] == manifest["run_id"]
         and same_json(binding["official_bundle"], location(pin.bundle_path))
         and same_json(binding["bundle"], location(pin.bundle_path))
         and same_json(binding["outer_manifest"], location(archive / "manifest.json"))
         and same_json(report["runtime"]["outer_manifest"], binding["outer_manifest"]),
         "actual-G1 Final report and original archive binding mismatch")
    reported_sources = {f"{item['revision']}:{item['path']}": item["sha256"] for item in binding["producer_codec_sources"]}
    need(same_json(reported_sources, producer_sources) and len(reported_sources) == len(binding["producer_codec_sources"]),
         "actual-G1 Final report producer sources differ from their pins")

    return {
        ("binding", "pins"): [location(root / K3_CHECKPOINT_DIR / "input-bindings.json")],
        ("binding", "native_proto"): [location(root / "poc/proto/native.proto")],
        ("binding", "delivery_source_pins"): [location(root / K3_CHECKPOINT_DIR / "source-pins.json")],
        ("checked_prefix", "controls", "shared"): [
            location(root / name) for name in (
                "poc/verification/anvil-l1/independent_codec.py", "poc/verification/anvil-l1/golden_vectors.py",
                "poc/verification/anvil-l1/receipt_checker.py", "poc/verification/m3-auto-force/authority.py",
                str(SUITE / "oracle/rules.py"),
            )
        ],
        ("checked_prefix", "frozen", "physical_results", "crypto", "build_record"): [location(pin.final_build[0])],
        ("checked_prefix", "frozen", "physical_results", "crypto", "binary"): [location(pin.final_executable[0])],
    }


def compare_projected_report(report, raw_report, pin):
    checked = strict_json(raw_report)
    need(isinstance(checked, dict) and isinstance(checked.get("checker"), dict)
         and checked["checker"].get("revision") == pin.checkout_revision
         and report["checker"].get("revision") == pin.checker_revision,
         "actual-G1 Final reports do not carry the approved checker revision pair")
    comparison = {**checked, "checker": {**checked["checker"], "revision": pin.checker_revision}}
    need(same_json(report, comparison), "actual-G1 report differs from the pinned checker result after revision projection")


def admit_k3(pin, report, report_raw, checker_root, final_build, git):
    need(final_build == pin.final_build,
         "actual-G1 Final requires the pinned --final-build-record and --final-build-record-sha256 pair")
    bundle_path = pinned_path(pin.bundle_path, pin.bundle_path, "original bundle")
    pinned_path(pin.report_path, pin.report_path, "detached report")
    need(sha256(report_raw).hexdigest() == pin.report_sha256,
         "actual-G1 detached report SHA-256 differs from its final pin")
    bundle_raw = bundle_path.read_bytes()
    need(sha256(bundle_raw).hexdigest() == pin.bundle_sha256,
         "actual-G1 original bundle SHA-256 differs from its final pin")
    files, producer_sources = verify_k3_inputs(checker_root, pin, git)
    attribution = verify_k3_report(report, pin, files, producer_sources, strict_json(bundle_raw)["manifest"])
    status = report.get("verdict")
    need(isinstance(status, str) and status in CHECKER_EXIT and report.get("fixture_only") is False,
         "invalid actual-G1 scoped verdict or fixture flag")
    raw_report = recompute_raw(checker_root / CHECKER_DIR / "intake.py", bundle_path.parent, status, final_build)
    need(verify_k3_inputs(checker_root, pin, git) == (files, producer_sources),
         "actual-G1 Final inputs changed while recomputing")
    compare_projected_report(report, raw_report, pin)
    audit = {
        "checker_checkout": str(checker_root),
        "raw_checker_revision": pin.checkout_revision,
        "accepted_checker_revision": pin.checker_revision,
        "verified_revision_diff_paths": sorted(K3_REVISION_DIFF),
        "comparison_projection": {"field": "checker.revision", "from": pin.checkout_revision, "to": pin.checker_revision},
        "comparison": "Full typed JSON equality after the single-field provenance projection",
        "official_report": {"path": "official-report.json", "sha256": pin.report_sha256, "bytes": len(report_raw)},
        "raw_recomputed_report": {"path": "raw-recomputed-report.json", "sha256": sha256(raw_report).hexdigest(),
                                  "bytes": len(raw_report)},
        "checked_files_before_and_after": files,
        "producer_git_sources_before_and_after": producer_sources,
    }
    return bundle_raw, raw_report, audit, attribution


@dataclass(frozen=True)
class Original:
    path: Path
    relative: str
    sha256: str
    size: int
    prefix: bytes

    def ref(self):
        return {"path": self.relative, "sha256": self.sha256}

    def preview(self):
        binary = self.path.suffix not in (".json", ".jsonl", ".md", ".txt", ".lock")
        return {"sha256": self.sha256, "size": str(self.size), "format": "hex" if binary else "UTF-8",
                "preview": self.prefix.hex(" ") if binary else self.prefix.decode("utf-8", errors="replace"),
                "truncated": self.size > len(self.prefix)}


class Originals:
    def __init__(self, root, frame_ref):
        self.root = root
        self.frame_ref = frame_ref
        self.files = {}
        self.trace = None
        self.rows = {}

    def file(self, path, checksum):
        need(isinstance(path, str) and Path(path).is_absolute(), "actual-G1 original path must be absolute")
        if path not in self.files:
            absolute = Path(path)
            need(absolute.is_relative_to(self.root) and str(absolute) == path and absolute.resolve() == absolute,
                 f"actual-G1 original path escapes the archive or crosses a symlink: {path}")
            need(absolute.is_file(), f"actual-G1 original is not a regular file: {path}")
            hasher = sha256()
            size = 0
            with absolute.open("rb") as stream:
                prefix = stream.read(PREVIEW_BYTES)
                hasher.update(prefix)
                for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                    hasher.update(chunk)
                    size += len(chunk)
            self.files[path] = Original(absolute, absolute.relative_to(self.root).as_posix(),
                                        hasher.hexdigest(), size + len(prefix), prefix)
        original = self.files[path]
        need(original.sha256 == checksum, f"actual-G1 original SHA-256 mismatch: {original.relative}")
        return original

    def file_ref(self, ref):
        need(isinstance(ref, dict) and ref.keys() == {"path", "sha256"} and isinstance(ref["path"], str),
             "invalid actual-G1 FileRef")
        path = Path(ref["path"])
        need(not path.is_absolute() and str(path) == ref["path"], "invalid actual-G1 relative FileRef path")
        return self.file(str(self.root / path), ref["sha256"])

    def location(self, loc, *, require_payload=False):
        need(isinstance(loc, dict) and {"absolute_original_path", "sha256", "byte_offset", "byte_length"} <= loc.keys(),
             "invalid actual-G1 original locator")
        original = self.file(loc["absolute_original_path"], loc["sha256"])
        start, length = loc["byte_offset"], loc["byte_length"]
        need(type(start) is int and type(length) is int and 0 <= start <= start + length <= original.size,
             f"actual-G1 byte range outside original: {original.relative}")
        stop = start + length
        ref = {"artifact": original.relative, "sha256": original.sha256, "locator": f"bytes:{start}:{stop}"}
        need(not require_payload or "trace_seq" in loc, "actual-G1 deadline requires a trace payload locator")
        if "trace_seq" in loc:
            seq = loc["trace_seq"]
            need(type(seq) is int and seq in self.rows, "actual-G1 original locator has an unknown trace sequence")
            file, raw_ref = self.rows[seq]
            if original == self.trace:
                need(not require_payload and file == ref, "actual-G1 original locator differs from its trace row")
            elif raw_ref != original.ref():
                # The exactly matched FS04 result supplies these associations.
                ancillary = (
                    ("payload_sha256" in loc and original.ref() == self.frame_ref)
                    or ("root_seq" in loc and "logical_step" in loc
                        and re.fullmatch(r"runtime/worker-[0-9]+/root-step", original.relative))
                    or re.fullmatch(r"runtime/governance/[0-9]{8}-(?:ack|decision)\.json", original.relative)
                )
                need(not require_payload and ancillary, "actual-G1 original locator differs from its event raw_ref")
                ref["traceAssociation"] = "Reported by the pinned FS04 checker"
            ref["trace_seq"] = str(seq)
        return original, ref

    def trace_rows(self, file_ref, run, compact):
        self.trace = trace = self.file_ref(file_ref)
        offset = 0
        with trace.path.open("rb") as stream:
            for seq, line in enumerate(stream, 1):
                need(line.endswith(b"\n"), "actual-G1 trace has a row without LF")
                row = strict_json(line)
                need(type(row["seq"]) is int and row["seq"] == seq and row["run_id"] == run,
                     "actual-G1 trace row sequence or run ID mismatch")
                stop = offset + len(line)
                file = {"artifact": trace.relative, "sha256": trace.sha256, "locator": f"bytes:{offset}:{stop}"}
                raw_ref = self.file_ref(row["raw_ref"]).ref()
                self.rows[seq] = file, raw_ref
                yield {
                    **{key: str(row[key]) for key in ("seq", "event_id", "source", "source_seq", "produced_us",
                                                    "delivered_us", "recipient", "kind", "outcome")},
                    "filterIds": {key: compact(row[key]) for key in ("event_id", "source", "recipient")},
                    "file": file, "lineSha256": sha256(line).hexdigest(), "rawRef": raw_ref,
                    "raw": line[:-1].decode("utf-8"), "fixtureIds": {},
                }
                offset = stop


CODE_ATTRIBUTION = {
    ("binding", "pins"), ("binding", "native_proto"), ("binding", "producer_codec_sources"),
    ("checker", "shared_primitives"), ("checked_prefix", "controls", "shared_primitives"),
}


def check_locations(report, originals, path=(), attribution=None):
    if attribution is None and path in CODE_ATTRIBUTION:
        return
    if attribution is not None and path in attribution:
        locations = report if isinstance(report, list) else [report]
        need(same_json(locations, attribution[path]), f"actual-G1 source/tool attribution mismatch: {'.'.join(path)}")
        return
    if isinstance(report, dict):
        if "absolute_original_path" in report:
            originals.location(report)
        else:
            for key, value in report.items():
                check_locations(value, originals, (*path, key), attribution)
    elif isinstance(report, list):
        for item in report:
            check_locations(item, originals, path, attribution)


def whole_original(originals, loc, path):
    original, ref = originals.location(loc)
    need(original.path == path and ref["locator"] == f"bytes:0:{original.size}" and "trace_seq" not in ref,
         f"actual-G1 report binding differs from original: {path.name}")
    return original


def bounded_facts(report, display_location):
    prefix = report["checked_prefix"]
    frozen = prefix["frozen"]
    groups = []

    def entry(label, facts, originals=None):
        return {"label": label, "facts": facts,
                "refs": {name: display_location(loc) for name, loc in (originals or {}).items()}}

    def h_range(heights):
        return f"h{min(heights)}…{max(heights)}"

    def seconds(micros):
        whole, fraction = divmod(micros, 1_000_000)
        return f"{whole}.{fraction:06d} s"

    def l1(position):
        return tuple(position[key] for key in ("block", "tx", "log"))

    difference = report["first_difference"]
    if difference and difference.get("id") == "F1_K3_STIMULUS_COVERAGE":
        expected, observed = difference["expected"], difference["observed"]
        source, target = (("A", "B", "C")[observed[key]] for key in ("source_region", "target"))
        height = expected["physical_height"]
        expect_session, observed_session = expected["session"], observed["session"]
        physical = observed["pre_force_physical_heights"]
        groups.append(entry("Required Force stimulus", {
            "Required": f"{source} physical h{height} → anchor h{expected['anchor_height']} "
                        f"· β{expect_session['beta']}/r{expect_session['r']}",
            "Observed": f"{source} → {target} · {len(physical)} predecessor physical blocks "
                        f"· anchor h{observed['anchor_height']} · β{observed_session['beta']}/r{observed_session['r']}",
            f"Frozen h{height}": f"Later {target} {observed['actual_h14'].lower()}",
            "Report source": f"first_difference and checked_prefix.frozen.g.{height}",
        }, {"Actual Force trace row": difference["original"], f"Frozen h{height}": frozen["g"][str(height)]["original"]}))

    end = frozen["height"]
    frozen_rows = frozen["original_rows"]
    q = frozen["g"][str(end)]["position"]["index"]["Espresso"]
    group = entry("Frozen G prefix", {
        "Frozen heights": h_range(range(len(frozen_rows))), "Original rows": str(len(frozen_rows)),
        "First authoritative Append crossing the target": f"Source {frozen['source_seq']} · q{q}",
        "Frozen marker trace sequence": str(frozen["marker_event"]["trace_seq"]),
        "Physical Finals": str(len(frozen["physical_results"])), "Report source": "checked_prefix.frozen",
    }, {"Append trace row": frozen["record_original"], "Frozen marker trace row": frozen["marker_event"]})
    group["detailsLabel"] = "Original frozen rows and physical Final proofs"
    group["details"] = [
        entry(f"Frozen h{height} · {frozen['g'][str(height)]['kind'] if height else 'Genesis'}", {}, {"Original row": loc})
        for height, loc in enumerate(frozen_rows)
    ]
    for final in frozen["physical_results"]:
        context = final["crypto"]["child"]["context"]
        group["details"].append(entry(f"Physical Final h{context['height']} · {final['crypto']['verdict']}", {
            "Final subject": final["target"], "Signer PIDs": ", ".join(map(str, context["signer_pids"])),
        }, {"Original result": final["result"], "Original proof": final["proof"]}))
    groups.append(group)

    inbox = prefix["inbox"]
    batches = {l1(row["position"]): row for row in inbox}
    certified = inbox[-1]["cursor"]["height"]
    readers = prefix["readers"]["original_independent_readers"]
    groups.append(entry("Independent D comparisons", {
        "Compared non-genesis D rows": str(sum(reader["matches_frozen_through"] for reader in readers)),
        "Executed non-genesis D rows": str(sum(len(reader["rows"]) for reader in readers)),
        "Report sources": "checked_prefix.readers.original_independent_readers and checked_prefix.inbox",
    }, {"Certified Inbox cursor receipt": inbox[-1]["receipt"]}))
    for reader in readers:
        rows = reader["rows"]
        cut = reader["matches_frozen_through"]
        group = entry(f"{reader['reader']} execution", {
            "Executed non-genesis heights": h_range([int(height) for height in rows]),
            "Executed non-genesis rows": str(len(rows)), "Certified cursor": f"h{certified}",
            "Compared with frozen G through": f"h{cut}", "Covered frozen G at virtual time": seconds(rows[str(cut)]["executed_us"]),
            "Read own L1 prefix through block": str(reader["own_l1_prefix_through"]),
        }, {"Genesis parent in own first execution": reader["genesis_parent_in_own_first_execution"]})
        group["detailsLabel"] = "Original execution, L1, Inbox and DA rows"
        group["details"] = []
        for height in sorted(rows, key=int):
            row = rows[height]
            position = l1(row["position"])
            batch = batches[position]
            group["details"].append(entry(f"Executed h{height}", {
                "Delivery execution sequence": str(row["execution_trace"]),
                "L1 position (block, tx, log)": str(position),
                "Execution virtual time": seconds(row["executed_us"]),
            }, {"Execution": row["original"], "L1 receipt": batch["receipt"],
                "Inbox acceptance for reader": row["accepted"], "DA read for reader": row["da"]}))
        groups.append(group)

    slow = prefix["slow_reader"]
    position = slow["position"]
    groups.append(entry("Slow reader recovery", {
        "WAIT": "Original L1 header b8 withheld", "Original restored at virtual time": seconds(slow["restore_tick_us"]),
        "First application at virtual time": seconds(slow["actual_application_us"]),
        "Same complete public position": f"{position['kind']} · key {seconds(position['key_us'])} · L1 {l1(position['index']['L1'])}",
        "Report source": "checked_prefix.slow_reader and SLOW_READER_ORIGINAL_RESTORE",
    }, {"WAIT trace row": slow["waits"][0], "Original restore trace row": slow["restore"],
        "Matched public position trace row": slow["comparison"], "Healthy position original": slow["healthy"],
        "Slow position original": slow["slow"]}))

    controls = prefix["controls"]
    group = entry("Authority controls", {
        "Authorized": str(controls["authorized_inclusions"]), "Finalized": str(controls["finalized_inclusions"]),
        "Applied": str(controls["applied"]), "Future at stop": str(controls["future_at_stop"]),
        "Report source": "checked_prefix.controls.authority",
    })
    group["detailsLabel"] = "Original Authority controls"
    group["details"] = []
    for row in controls["authority"]:
        activation = seconds(row["act_us"])
        status = "Applied" if row["application_records"] else "Future activation"
        group["facts"][f"{status} key"] = activation
        group["details"].append(entry(f"{status} · {activation}", {
            "L1 position (block, tx, log)": str(l1(row["position"])),
        }, {"Authority receipt": row["originals"]["receipt"], "RPC send": row["originals"]["rpc_send"]}))
    groups.append(group)
    return groups


def view(bundle_path, bundle_raw, report, report_raw, sample, pretty, compact, *, audit=None, attribution=None):
    root = bundle_path.parent
    bundle = strict_json(bundle_raw)
    manifest = bundle["manifest"]
    originals = Originals(root, bundle["streams"].get("frames"))
    binding = report["binding"]
    official = whole_original(originals, binding["official_bundle"], bundle_path)
    whole_original(originals, binding["bundle"], bundle_path)
    outer = whole_original(originals, binding["outer_manifest"], root / "manifest.json")
    runtime = report["runtime"]
    whole_original(originals, runtime["outer_manifest"], outer.path)
    wrapper = strict_json(outer.path.read_bytes())
    need(wrapper["bundle"] == official.ref() and bundle["check_report"] is None and wrapper["check_report"] is None
         and binding["run_id"] == manifest["run_id"] == wrapper["run_id"]
         and binding["attempt_id"] == manifest["attempt_id"] == wrapper["attempt_id"]
         and binding["producer_candidate"] == manifest["candidate"] == wrapper["requested_candidate"],
         "actual-G1 report, bundle and outer manifest identity mismatch")

    rows = list(originals.trace_rows(bundle["streams"]["trace"], manifest["run_id"], compact))
    check_locations(report, originals, attribution=attribution)

    refs = {}

    def display_location(loc, *, require_payload=False):
        original, ref = originals.location(loc, require_payload=require_payload)
        key = ref["artifact"], ref["locator"]
        if key not in refs:
            start, length = loc["byte_offset"], loc["byte_length"]
            with original.path.open("rb") as stream:
                stream.seek(start)
                excerpt = stream.read(min(length, PREVIEW_BYTES))
            refs[key] = {**ref, "format": "hex", "preview": excerpt.hex(" "), "truncated": length > len(excerpt)}
        return ref

    assertions = [{"id": row["id"], "verdict": row["verdict"], "raw": pretty(row),
                   "refs": [display_location(row["original"], require_payload=row["id"] == DEADLINE_ASSERTION)]
                   if row.get("original") is not None else []}
                  for row in report["protocol_assertions"]]
    difference = report["first_difference"]
    first_difference = ([display_location(difference["original"], require_payload=difference.get("id") == DEADLINE_ASSERTION)]
                        if difference and difference.get("original") else [])
    streams = []
    for name, entry in report["streams"].items():
        ref = None if entry is None else originals.location(entry["file"])[0].ref()
        need(ref == bundle["streams"][name], f"actual-G1 stream report binding mismatch: {name}")
        availability = ("Missing · declared null" if entry is None else
                        "Verified empty stream" if entry.get("known_empty") else
                        f"{entry['index_entries']} indexed entries" if "index_entries" in entry else
                        "Original trace decoded" if name == "trace" else "Original bytes checked")
        streams.append({"name": name, "ref": ref, "members": [], "availability": availability})

    controls = report["checked_prefix"].get("controls", {})
    observations = report.get("producer_observations", {})
    synthetic = report.get("fixture_only") is True
    facts = bounded_facts(report, display_location) if "frozen" in report["checked_prefix"] else []
    preview_paths = {ref["artifact"] for ref in refs.values()}
    preview_paths.update(stream["ref"]["path"] for stream in streams if stream["ref"] is not None)
    deadline = None
    if difference and difference.get("id") == DEADLINE_ASSERTION:
        deadline = {"Expected deadline (virtual µs)": str(difference["expected"]),
                    "Observed deadline (virtual µs)": str(difference["observed"])}
    endpoint = runtime.get("trace_endpoint", {})
    data = {
        "actualCompanion": {
            "suiteVerdict": report["f1_suite_verdict"], "evidenceIntegrity": report["evidence_integrity"],
            "deadline": deadline, "boundedFacts": facts,
            "runtime": {"Runtime status": runtime["status"], "Runtime exit code": str(runtime["exit_code"]),
                        "Terminal virtual time (µs)": str(endpoint.get("tick_us", "Unknown")),
                        **({"Terminal trace sequence": str(endpoint["seq"])} if "seq" in endpoint else {})},
            "controls": {"Authorized authority records": str(controls["authorized_authority_records"]),
                         "Governance releases": str(len(controls["governance"]["releases"])),
                         "Producer Force resolutions": str(controls["producer_force_resolutions"]),
                         "Independent GFR effective controls verified": compact(controls["independent_gfr_effective_controls_verified"])}
                        if "authorized_authority_records" in controls else None,
            "producerObservations": {name: str(count) for name, count in observations.get("counts", {}).items()},
            "codeAttribution": pretty({"input_pins": binding.get("pins"), "native_proto": binding.get("native_proto"),
                                       "producer_codec_sources": binding.get("producer_codec_sources"),
                                       "checker_shared_primitives": report["checker"].get("shared_primitives"),
                                       "control_shared_primitives": controls.get("shared_primitives")}),
        },
        "case": wrapper["case_id"],
        "sample": {"sample": sample or synthetic, "synthetic": synthetic, "notice": None, "notice_sha256": None},
        "provenance": bundle["provenance"], "verdict": report["verdict"],
        "binding": {"Producer candidate SHA": binding["producer_candidate"], "Checker SHA": report["checker"]["revision"],
                    "Run ID": binding["run_id"], "Attempt ID": binding["attempt_id"],
                    "Archive backend": manifest["backend_kind"], "Original archive": str(root),
                    "Original bundle SHA-256": official.sha256, "Outer manifest SHA-256": outer.sha256,
                    "Companion report SHA-256": sha256(report_raw).hexdigest()},
        "reportBinding": pretty(binding), "archive": pretty(bundle),
        "summary": pretty({key: report[key] for key in ("verdict", "f1_suite_verdict", "evidence_integrity",
                                                       "runtime_attempts_observed", "completed_f1_cases", "passed_f1_cases",
                                                       "effective_control_total", "control_completeness") if key in report}),
        "limits": pretty(manifest["limits"]), "wallPause": pretty(manifest["wall_pause"]),
        "assertions": assertions, "refs": list(refs.values()), "missingIntervals": [],
        "firstDifference": first_difference, "firstDifferenceValue": pretty(difference), "cutConflict": None,
        "gaps": report["missing_facts"], "rows": rows, "streams": streams,
        "artifacts": {original.relative: original.preview() for original in originals.files.values()
                      if original.relative in preview_paths},
    }
    if audit is None:
        data["report"] = report_raw.decode("utf-8")
    else:
        projection = audit["comparison_projection"]
        data["binding"].update({
            "Accepted checker revision": audit["accepted_checker_revision"],
            "Raw checker checkout HEAD": audit["raw_checker_revision"],
            "Comparison projection": f"{projection['field']} · raw HEAD → accepted revision",
            "Raw recomputed report SHA-256": audit["raw_recomputed_report"]["sha256"],
        })
        data["actualCompanion"]["reportFiles"] = {
            "Official report JSON": audit["official_report"]["path"],
            "Raw recomputed report JSON": audit["raw_recomputed_report"]["path"],
            "Intake audit JSON": "intake-audit.json",
        }
        data["actualCompanion"]["codeAttribution"] = pretty({
            "input_pins": binding["pins"], "native_proto": binding["native_proto"],
            "producer_codec_sources": binding["producer_codec_sources"],
            "delivery_source_pins": binding["delivery_source_pins"],
            "checker_shared_primitives": report["checker"]["shared_primitives"],
            "control_shared_sources": controls["shared"],
            "Final_build_record": attribution[("checked_prefix", "frozen", "physical_results", "crypto", "build_record")][0],
            "Final_executable": attribution[("checked_prefix", "frozen", "physical_results", "crypto", "binary")][0],
        })
    return data
