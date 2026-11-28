"""Bind the optional audited native Final tool and interpret its narrow child report."""

import subprocess
from pathlib import Path

from common import Missing, digest, json_value, need, read
from evidence import HASH

HERE = Path(__file__).resolve().parent
INPUTS = HERE.parent / "independent/actual-g1-009/final-crypto-inputs.json"
INPUTS_SHA = "9469baaa8078ab43152293e01f1bb6ac5b7e0b9238684ac86d8372a6c807df25"
SOURCES = HERE.parent / "independent/actual-g1-009/final-crypto-sources.json"
SOURCES_SHA = "0eb2b6388963e1da9cdef8f5429762a3638d924cdb9ea02756bd0854177a72b8"
BUILD_FILES = ("final_crypto/Cargo.toml", "final_crypto/Cargo.lock", "final_crypto/src/main.rs", "final_crypto/src/tests.rs")


def _pinned(path, expected):
    blob = read(path)
    need(blob.sha256 == expected, f"Final pin mismatch: {path.name}", blob)
    return blob


def _trusted_build(path, checksum):
    need(isinstance(checksum, str) and HASH.fullmatch(checksum) and checksum != "0" * 64,
         "Final build record requires an externally supplied SHA-256")
    manifest = _pinned(path.resolve(), checksum)
    record = manifest.json()
    need(record["version"] == "fs04-final-artifact-v1" and set(record["build_files"]) == set(BUILD_FILES)
         and record["source_ledger_sha256"] == SOURCES_SHA and record["positive_and_stage_negatives"] == 8,
         "unrecognized Final build record", manifest)
    for name, expected in record["build_files"].items():
        _pinned(HERE / name, expected)
    for producer in ("cargo", "rustc"):
        tool = record["toolchain"][producer]
        need(Path(tool["path"]).is_absolute() and tool["version"].startswith(f"{producer} 1.95.0 "),
             "Final build toolchain identity", manifest)
        tool_file = _pinned(Path(tool["path"]).resolve(), tool["sha256"])
        need(len(tool_file.raw) == tool["bytes"], "Final build toolchain length", tool_file)
    ledger = _pinned(SOURCES, SOURCES_SHA).json()["sources"]
    for item in ledger:
        name = item["path"]
        if "revision" in item and name.startswith(("poc/crates/types/", "poc/vendor/commonware-consensus/")):
            _pinned(HERE.parents[3] / name, item["sha256"])
    dependency_checks = record["pinned_dependency_files"]
    expected_dependencies = {item["path"]: item["sha256"] for item in ledger if "package_version" in item}
    need(set(dependency_checks) == set(expected_dependencies), "Final build dependency source inventory", manifest)
    for name, expected in expected_dependencies.items():
        candidate = dependency_checks[name]
        need(Path(candidate["path"]).is_absolute() and candidate["sha256"] == expected,
             "Final build dependency SHA relative to frozen source ledger", manifest)
        _pinned(Path(candidate["path"]).resolve(), expected)
    executable = record["executable"]
    executable_path = Path(executable["path"])
    need(executable_path.is_absolute(), "Final helper path must be absolute", manifest)
    binary = _pinned(executable_path.resolve(), executable["sha256"])
    need(len(binary.raw) == executable["bytes"], "Final helper length mismatch", binary)
    stages = record["stage_tests"]
    staged = _pinned(Path(stages["path"]).resolve(), stages["sha256"])
    cases = [json_value(line) for line in staged.raw.splitlines() if line.startswith(b"{")]
    need(len(cases) == len({case["case"] for case in cases}) == 8
         and [case["case"] for case in cases if case["crypto_valid"] is True] == ["sealed_009"],
         "Final stage-test record does not enumerate the original and seven controls", staged)
    return manifest, record, binary


def _inputs(archive, files, publication, binding):
    policy = _pinned(INPUTS, INPUTS_SHA)
    spec = policy.json()
    need(spec["producer_candidate"] == binding["producer_candidate"]
         and spec["existing_binding_sha256"] == binding["pins"]["sha256"], "Final input policy does not bind this attempt", policy)
    registry, config = [archive.file(item["path"], item["sha256"]) for item in spec["additional_supplemental_originals"]]
    need(all(len(blob.raw) == item["bytes"] for blob, item in zip((registry, config), spec["additional_supplemental_originals"], strict=True))
         and registry.loc() == publication["final"]["registry"], "Final input policy does not bind indexed registry", policy)
    recorded = publication["result"]
    relative = Path(recorded["absolute_original_path"]).relative_to(archive.root).as_posix()
    result = archive.file(relative, recorded["sha256"])
    return policy, {
        "registry": registry, "config": config, "result": result,
        "package_registry": archive.ref(files["registry"]), "package_config": archive.ref(files["public_config"]),
    }


def invoke_final(binary, inputs, publication):
    """Run the reviewed executable only after the caller binds every input FileRef."""
    proof = publication["final"]["original"]
    roles = ("registry", "config", "result", "package_registry", "package_config")
    command = [str(binary.path), *(str(inputs[role].path) for role in roles)]
    try:
        process = subprocess.run(command, capture_output=True, timeout=30, check=False)
        outcome = json_value(process.stdout)
        _pinned(binary.path, binary.sha256)
        need(outcome["version"] == "fs04-final-crypto-v1" and type(outcome["crypto_valid"]) is bool
             and outcome["input_sha256"] == {key: blob.sha256 for key, blob in inputs.items()}
             and process.returncode == int(not outcome["crypto_valid"]), "Final child output/original input binding")
        if outcome["crypto_valid"]:
            context = outcome["context"]
            lo, width = proof["byte_offset"], proof["byte_length"]
            need((context["proof_sha256"], context["computed_subject"], context["cid"]) == (
                digest(inputs["result"].raw[lo:lo + width]), publication["computed_subject"], publication["cid"])
                 and outcome["reason"] == "FINAL_VERIFIED", "Final child context differs from archived h1 binding")
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
        raise Missing(f"Final helper could not supply a bound result: {error}") from error
    return {"originals": {name: blob.loc() for name, blob in inputs.items()}, "binary": binary.loc(), "command": command,
            "child_output_sha256": digest(process.stdout), "child": outcome}


def check_final(archive, files, publication, binding, build):
    proof = publication["final"]["original"]
    assertion = {"id": "009_H1_FINAL_CRYPTO", "verdict": "INCONCLUSIVE", "original": proof,
                 "scope": "native Final certificate and original h1 subject"}
    if build is None or archive.overlay is not None:
        return {**assertion, "detail": "no trusted Final tool supplied for this original invocation"}
    try:
        manifest, record, binary = _trusted_build(*build)
    except (Missing, ValueError, TypeError, KeyError, OSError) as error:
        return {**assertion, "detail": f"Final helper unavailable or untrusted: {error}"}
    policy, inputs = _inputs(archive, files, publication, binding)
    try:
        artifacts = invoke_final(binary, inputs, publication)
    except Missing as error:
        return {**assertion, "detail": str(error), "build_record": manifest.loc()}
    outcome = artifacts["child"]
    artifacts.update(source_pins=policy.loc(), build_record=manifest.loc(), build=record)
    if not outcome["crypto_valid"]:
        return {**assertion, "verdict": "FAIL", "detail": outcome["reason"], **artifacts}
    return {**assertion, "verdict": "PASS", "detail": "original h1 Final and its internally computed subject verified", **artifacts}
