#!/usr/bin/env python3
"""Read a pinned actual G1 attempt and emit an independent FS04 companion report."""

import argparse
from collections import Counter
from contextlib import ExitStack
from hashlib import file_digest, sha256
from importlib.util import module_from_spec, spec_from_file_location
import json
from pathlib import Path
import struct
import subprocess
import sys

HERE = Path(__file__).resolve().parent
SUITE = HERE.parent
REPO = SUITE.parents[2]
PINS_PATH = SUITE / "independent/actual-g1-496/input-bindings.json"
PINS_SHA = "3300929c70524725c1cff48fdf75c1ffdd6250cbf7d1ba78703a2ec33a3a638c"
CONTROL_PINS = SUITE / "independent/actual-g1-630/input-bindings.json"
DELIVERY_PINS = SUITE / "independent/actual-g1-009/input-bindings.json"
DELIVERY_SOURCE_PINS = SUITE / "independent/actual-g1-009/source-pins.json"
FROZEN_PINS = SUITE / "independent/k3-001/input-bindings.json"
FROZEN_SOURCE_PINS = SUITE / "independent/k3-001/source-pins.json"
G4_K3_PINS = Path("/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/g4-k3-001/input-bindings.json")
G5_K3_PINS = G4_K3_PINS.parents[1] / "g5-21cee98/k3-input-bindings.json"
APPROVED = {
    "e284c1cc1f3556e17ff2c734de45fad0bd45a1b7f9aa1516303fa6a38aa44ea6": (PINS_PATH, PINS_SHA),
    "b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14": (
        CONTROL_PINS, "0e61446e69b4b68d9a21eb1ed7b6b26fc2d04cd9439d234a8c17b51e387c337b"),
    "996602404c7f16ec7ff9ab3ce36ce4f3ddfe463358126f275c4b10c87c4519ce": (
        DELIVERY_PINS, "60a83c906741cc348f89e7d8de5bdbcdafc8f0bf898c36e67e1110b5e3c52425"),
    "8585802f2e424a43d0be0ce0071b5856d205fdb2fd037267e208d0da72addc15": (
        FROZEN_PINS, "4609d04528cff8df20bdd8e5296fbb2a9bb70590d6d3a95d6473c9b0df06d260"),
    "128cdf18d2570565eae915a97f5d09832fdb86a1ceed363a101f54189efcbac9": (
        G4_K3_PINS, "f6d8552f15f9e58b24439ca0836f40fee929b491ead5d478853b60fc932dc129"),
    "651b2685b5698bc75dcfbf9d996021edba4ceb4a49b8949cc4d5ef99ed2c136f": (
        G5_K3_PINS, "128e629f47f6267b6af72f3d76121699c328c23abff69230a79570be6eba8f1f"),
}
FROZEN_LEDGERS = {
    "b431a1e815967582a464a2898a055995e93c708a": (
        FROZEN_SOURCE_PINS, "e3f59a93634d6fcd840dcfb4cd26798e660d270e7d829371954bb8e268d162fb"),
    "50a72e8b28fbb0d860163eec4f3ea43aa2b85f7b": (
        G4_K3_PINS.with_name("source-pins.json"), "cb701d6595a8a6cdda7db875ccfd0cbcca755cf7df7b055931f667ec387baab3"),
    "21cee98d5342a8888ed59498fe4351a751186c92": (
        G5_K3_PINS.with_name("k3-source-pins.json"), "9038084281d68aa94e05fbdede911bd0c332e6d4d2c4e627a86af6671297c2c6"),
}
SHARED = {
    SUITE / "evidence.py": "29bb6223138485df32f5cfaa534a5f3a0a54fcadf48e6d517e070d0cecb0d637",
    SUITE / "raw_evidence/common.py": "5320e12595c37e461846fa289bb35cfe8192bc0c2ba68ef2e7009e8b2c0a558f",
    SUITE.parent / "m2-healthy-force/wire.py": "7128474f8382a8164b16f31a52d84c9467694a6c0ecf173cb9ad9381b4f0c8c1",
}
for path, checksum in SHARED.items():
    if sha256(path.read_bytes()).hexdigest() != checksum:
        raise SystemExit(f"FS04 G1 shared helper pin mismatch: {path}")
sys.path.extend((str(SUITE), str(SUITE / "raw_evidence"), str(SUITE.parent / "m2-healthy-force")))

from common import Artifact, Missing, Rejected, digest, hex_bytes, json_array, json_value, need, read
from evidence import HASH, INPUT_SCHEMA_PIN, OUTCOMES, PATH, PINS, R2, TRACE_KEYS, schema_check, uint
import wire

for module, path in zip(("evidence", "common", "wire"), SHARED):
    if Path(sys.modules[module].__file__).resolve() != path:
        raise SystemExit(f"FS04 G1 imported a different shared helper: {module}")


def _local_decoder(name):
    spec = spec_from_file_location(f"_fs04_actual_g1_{name}", HERE / f"{name}.py")
    decoder = module_from_spec(spec)
    sys.modules[spec.name] = decoder
    spec.loader.exec_module(decoder)
    return decoder


check_native = _local_decoder("native").check_native
check_probes = _local_decoder("probes").check_probes

GOVERNANCE_EVENTS = {"SignerObservation", "Poll", "ProbeRoundDelivered", "SignDue", "Prepared", "ForceIncluded", "ForceFinalized", "ForceResolution"}
EVENTS = {"Grant", "AckCommitted", "ProbeChallenge", "ProbeRoundClosed", "RunFailed", "FaultBatchCommitted",
          "ProofObserved", "RegionalDelivered", "GAccepted", "Handoff", "ForceRuntimeStopped", "GfrReplayRecord",
          "Create", "Prepare", "Ready", "Enter", "L1Included", "L1Finalized", "AuthorityDeployed",
          "GovernanceActionReleased", "PublicHalt", "BatchPreparedAck", "BatchActionReleased", "DeliveryEvent",
          "DeliveryL1Visible", "DGenesisObserved", "FrozenPrefix", "GPadding", "SlowGfrL1Withheld",
          "SlowGfrL1Delivered", "SlowGfrWait", "SlowGfrOrderingDelivered", "IndependentGfrCommitted", "SamePositionGfrComparison"} | GOVERNANCE_EVENTS
OBSERVATIONS = ("ProofObserved", "RegionalDelivered", "GAccepted", "Handoff")
PELG_SOURCE = {"path": "poc/crates/sim-espresso/src/wire.rs",
               "sha256": "a6c82e2004810bec14bc728043221aa4750382a283725b62f2d930536e80d2fe"}
CONTROL_CODECS = {
    "poc/proto/native.proto": "981ed3b55639aa7ead414bf7bb5059804323eecfd8f8f9541f2d7caf891d0cd2",
    "poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/evidence.rs": "79b7bf28f1c063d1f517e6f6a1d3467b15ccb55aaa0be24893dc281f0cb4901d",
    "poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/probe.rs": "7643ca5912032b28d19f4bca525a46d527607bc7903471dda9ab4f28b6f6f0fa",
    "poc/prototypes/i1b-runtime/src/m1_smoke/hub.rs": "d0a3724fd3275c6e484b35c00f032cd66f51ac51679d4e2ca027995360cafe88",
}


class Archive:
    """Original root, or private fixture overlay with an explicit hash map for overrides."""

    def __init__(self, root, fixture_overrides=None):
        self.root = root.resolve()
        self.overlay = fixture_overrides
        self.checked = {}

    def file(self, relative, expected=None, *, contents=True, original=False):
        need(isinstance(relative, str) and PATH.fullmatch(relative), "invalid rooted archive path")
        base = self.root
        override_sha = None
        if self.overlay is not None and not original:
            directory, overrides = self.overlay
            if relative in overrides:
                base, override_sha = directory.resolve(), overrides[relative]
        path = base / relative
        need(path.resolve() == path, f"archive locator crosses a symlink: {relative}")
        if expected is not None:
            need(isinstance(expected, str) and HASH.fullmatch(expected) and expected != "0" * 64,
                 f"noncanonical or placeholder FileRef digest: {relative}")
        try:
            size = path.stat().st_size
            need(path.is_file(), f"archive artifact is not a regular file: {relative}")
            if contents:
                artifact = read(path)
                actual = artifact.sha256
            elif path in self.checked:
                actual = self.checked[path]
            else:
                with path.open("rb") as stream:
                    actual = file_digest(stream, "sha256").hexdigest()
        except (FileNotFoundError, PermissionError) as error:
            raise Missing(str(path)) from error
        loc = {"absolute_original_path": str(path), "sha256": actual, "byte_offset": 0, "byte_length": size}
        need((expected is None or actual == expected) and (override_sha is None or actual == override_sha),
             f"archive SHA-256 mismatch: {relative}", loc)
        self.checked[path] = actual
        return artifact if contents else loc

    def ref(self, entry, *, contents=True):
        need(isinstance(entry, dict) and set(entry) == {"path", "sha256"}, "invalid archive FileRef")
        return self.file(entry["path"], entry["sha256"], contents=contents)

    def index(self, blob, *, contents=True):
        value = blob.json()
        need(isinstance(value, list), "ordered archive FileRef array", blob)
        records = {}
        for ref in value:
            material = self.ref(ref, contents=contents)
            need(ref["path"] not in records, "duplicate archive index locator", blob)
            records[ref["path"]] = material
        return records


def _git(*args):
    return subprocess.check_output(["git", "-C", str(REPO), *args])


def _frozen_source_ledger(candidate, pins):
    if pins.get("final_suite") is True:
        policy = _local_decoder("final_binding")
        need(candidate == pins["producer_candidate"] and len(candidate) == 40 and all(c in "0123456789abcdef" for c in candidate),
             "final suite source candidate mismatch")
        return policy.checked(pins["source_ledger"], policy.POLICIES / f"{candidate}-sources.json")
    need(candidate in FROZEN_LEDGERS and candidate == pins.get("producer_candidate"), "unapproved frozen-prefix source producer")
    path, checksum = FROZEN_LEDGERS[candidate]
    ledger = read(path)
    need(ledger.sha256 == checksum, "unapproved frozen-prefix source ledger", ledger)
    if path != FROZEN_SOURCE_PINS:
        need(pins.get("source_ledger") == {"path": str(path), "sha256": checksum, "bytes": len(ledger.raw)},
             "frozen-prefix source ledger differs from approved input binding", ledger)
    return ledger


def _sources(candidate, pins, source):
    declared = pins.get("producer_codec_sources") or [
        {"revision": candidate, "path": path, "sha256": checksum} for path, checksum in CONTROL_CODECS.items()
    ]
    if pins.get("prefix_adapter") or pins.get("final_suite"):
        ledger = _frozen_source_ledger(candidate, pins)
    elif "shared_delivery_helpers" in pins:
        ledger = read(DELIVERY_SOURCE_PINS)
        need(ledger.sha256 == "c115aa163ba8c30794ecdb3349f9cdf6aa901298dbc6a05fb117954c7b38e322", "unapproved 009 source ledger", ledger)
        groups = ledger.json()["sources"]
        override = {"poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/evidence.rs": "bbd382d1da349493c554fbf5952f4b6dd1956914ae2716c6d8bad92a538d9c7c",
                    "poc/prototypes/i1b-runtime/src/m1_smoke/hub.rs": "8e282ea1cd8fce1b03bb9595db77de15c0eb6683bfed64fd792f8cf573fdce89"}
        declared = [{**item, "sha256": override.get(item["path"], item["sha256"])} for item in declared]
        declared.extend({**item, "revision": revision} for revision, items in groups.items() for item in items)
    else:
        ledger = None
        declared.append({"revision": candidate, **PELG_SOURCE})
    for item in declared:
        path = Path(item["path"])
        need(not path.is_absolute() and ".." not in path.parts and str(path) == item["path"], "invalid producer source pin path", source)
        data = _git("show", f"{item['revision']}:{item['path']}")
        need(digest(data) == item["sha256"], "bound source git blob hash mismatch", source)
    return declared, ledger.loc() if ledger else None


def _binding(archive, result, registration_sha=None):
    original_bundle = archive.file("evidence-bundle.json", original=True)
    if registration_sha is None:
        need(original_bundle.sha256 in APPROVED, "unapproved original G1 bundle", original_bundle)
        source_path, source_hash = APPROVED[original_bundle.sha256]
        source = read(source_path)
        need(source.sha256 == source_hash, "unapproved actual G1 input pins", source)
    else:
        source = _local_decoder("final_binding").approved(archive, original_bundle, registration_sha)
    pins = source.json()
    official = {"evidence-bundle.json": original_bundle}
    for entry in pins["input_files"]:
        name = Path(entry["path"]).name
        if name not in official:
            official[name] = archive.file(name, entry["sha256"], original=True)
        need(official[name].sha256 == entry["sha256"] and len(official[name].raw) == entry["bytes"],
             "official original bound bytes/length", official[name])
    bundle_file = archive.file("evidence-bundle.json") if archive.overlay else official["evidence-bundle.json"]
    outer_file = archive.file("manifest.json") if archive.overlay else official["manifest.json"]
    sidecar = archive.file("manifest.sha256")
    need(sidecar.raw == f"{outer_file.sha256}  manifest.json\n".encode(), "outer manifest sidecar bytes", sidecar)
    bundle, outer = bundle_file.json(), outer_file.json()
    manifest = bundle["manifest"]
    files = outer["files"]
    candidate = pins["producer_candidate"]
    need(outer["bundle"] == {"path": "evidence-bundle.json", "sha256": bundle_file.sha256}
         and manifest["candidate"] == outer["requested_candidate"] == outer["binding"]["candidate"] == candidate
         and all(outer[k] == {"head": candidate, "dirty": False} for k in ("checkout_before", "checkout_after"))
         and manifest["dirty"] is False and bundle["provenance"] == "recorded" and outer["provenance"] == "scenario"
         and bundle["check_report"] is None and outer["check_report"] is None, "bundle/outer candidate, provenance or pre-report pin", outer_file)
    for name in ("attempt_id", "backend_kind", "run_id", "config_hash", "seeds", "limits", "wall_pause"):
        need(manifest[name] == outer[name], f"bundle and outer wrapper {name}", outer_file)
    need(all(outer["binding"][k] == manifest[k] for k in ("run_id", "backend_kind")) and outer["planned_argv"] == manifest["command"],
         "outer runtime invocation identity/command", outer_file)
    execution, exit_code = pins.get("runtime_execution", "FAILED"), pins.get("runtime_exit_code", 1)
    need(outer["execution_started"] is True and outer["execution"] == execution and type(outer["runtime_exit_code"]) is int
         and outer["runtime_exit_code"] == exit_code, "pinned outer runtime metadata", outer_file)
    result["runtime"] = {"status": outer["execution"], "exit_code": outer["runtime_exit_code"], "execution_started": True,
                         "backend": manifest["backend_kind"], "outer_manifest": outer_file.loc()}
    result["runtime_attempts_observed"] = 1
    codecs, ledger = _sources(candidate, pins, source)
    native_proto = read(REPO / "poc/proto/native.proto")
    need(native_proto.sha256 == codecs[0]["sha256"], "local native.proto differs from pinned producer", native_proto)
    result["binding"] = {"pins": source.loc(), "producer_candidate": candidate, "official_bundle": official["evidence-bundle.json"].loc(),
                         "bundle": bundle_file.loc(), "outer_manifest": outer_file.loc(), "manifest_sidecar": sidecar.loc(),
                         "archive_profile_hash": manifest["config_hash"], "run_id": manifest["run_id"], "attempt_id": manifest["attempt_id"],
                         "producer_codec_sources": codecs, "native_proto": native_proto.loc(), "delivery_source_pins": ledger}
    archived = {role: archive.ref(ref, contents=False) for role, ref in files.items()}
    for role, checksum in outer["binding"]["inputs"].items():
        need(role in archived and archived[role]["sha256"] == checksum, f"outer input binding digest for {role}", outer_file)
    inputs = manifest["inputs"]
    for name, role in (("contract", "fs01_contract"), ("independent_expectations", "fs04_expectations"),
                       ("profile", "profile"), ("scenario", "scenario"), ("input_schema", "input_schema"),
                       ("evidence_schema", "evidence_schema"), ("lockfile", "lockfile")):
        need(inputs[name] == files[role], f"runtime input FileRef role {name}", bundle_file)
    approved = {**PINS[R2], "input_schema": INPUT_SCHEMA_PIN}
    validated = {}
    for name, (local, checksum) in approved.items():
        ref = archive.ref(inputs[name])
        pin = read(SUITE / "independent/fs01" / R2 / local)
        need(ref.sha256 == pin.sha256 == checksum and ref.raw == pin.raw, f"unapproved r2 {name} bytes", ref)
        validated[name] = ref
    schema_check(bundle, validated["evidence_schema"].json(), "actual G1 bundle")
    profile_file, scenario_file = archive.ref(inputs["profile"]), archive.ref(inputs["scenario"])
    profile, scenario = profile_file.json(), scenario_file.json()
    schema_check(profile, validated["input_schema"].json(), "actual G1 profile", "SuiteProfile")
    schema_check(scenario, validated["input_schema"].json(), "actual G1 scenario", "ScenarioInput")
    batches = scenario["fault_batches"]
    if pins.get("final_suite"):
        policy = _local_decoder("final_binding")
        policy.validate_original(archive, pins, manifest, outer, files, scenario)
        batches = policy.expected_faults(archive, bundle, scenario, files, outer)
    need(profile_file.sha256 == manifest["config_hash"] and profile == scenario["profile"]
         and scenario["provenance"] == "scenario" and scenario["case_id"] == outer["case_id"] == pins.get("case_id", "K4")
         and scenario["seeds"] == manifest["seeds"] and scenario["run_id"] == manifest["run_id"]
         and profile["limits"] == manifest["limits"] and profile["backend_kind"] == manifest["backend_kind"]
         and scenario["end"] == outer["end"] and len(batches) == outer["fault_batch_count"],
         "scenario/profile/outer identity and limits", scenario_file)
    referenced = {}
    for role in ("registry", "public_config", "policy_history", "dep", "workload", "clock_and_links"):
        mapping = outer["references"][role]
        need(mapping["declared"] == profile[role] and mapping["archived"] == files[role]
             and mapping["archived"]["sha256"] == mapping["declared"]["sha256"], f"input package mapping for {role}", outer_file)
        referenced[role] = {"declared": mapping["declared"], "original": archived[role]}
    input_indexes = {}
    for field, roles in (("binaries", [key for key in files if key == "binary" or key.startswith("binary_")]),
                         ("toolchain", ["toolchain", "runtime_toolchain"])):
        blob = archive.ref(inputs[field])
        children = archive.index(blob, contents=False)
        need({path: item["sha256"] for path, item in children.items()} == {files[k]["path"]: files[k]["sha256"] for k in roles},
             f"actual {field} index role binding", blob)
        input_indexes[field] = {"index": blob.loc(), "files": list(children.values())}
    result["binding"].update(input_files=archived, input_package_references=referenced, input_indexes=input_indexes,
                             case_id=scenario["case_id"])
    return bundle, {**scenario, "fault_batches": batches}, files, native_proto, pins


def _trace(tape, archive, manifest, hard_end):
    lines = tape.raw.split(b"\n")
    need(len(lines) > 1 and lines[-1] == b"", "trace truncated or not LF terminated", tape)
    at, previous = 0, -1
    events, outcomes, kinds, exceptions, points = [], Counter(), Counter(), [], {}
    origins, original_events = {}, {}
    for seq, line in enumerate(lines[:-1], 1):
        loc = tape.loc(at, len(line) + 1, trace_seq=seq)
        row = json_value(line, loc)
        need(isinstance(row, dict) and set(row) == TRACE_KEYS and uint(row["seq"]) and row["seq"] == seq
             and row["run_id"] == manifest["run_id"] and row["outcome"] in OUTCOMES
             and uint(row["source_seq"]) and uint(row["event_id"])
             and all(isinstance(row[f], str) and row[f] for f in ("source", "recipient", "kind"))
             and uint(row["produced_us"]) and uint(row["delivered_us"]), "invalid trace row identity/shape/sequence", loc)
        tick = row["delivered_us"]
        need(previous <= tick <= hard_end and row["produced_us"] <= tick, "invalid ordered trace virtual time", loc)
        blob = archive.ref(row["raw_ref"])
        value = blob.json()
        origin = row["source"], row["source_seq"]
        event = row["event_id"]
        identity = (*origin, row["kind"], row["produced_us"], blob.sha256)
        need(origins.setdefault(origin, event) == event and original_events.setdefault(event, identity) == identity,
             "trace source/event bytes conflict", loc)
        if row["kind"] in EVENTS:
            events.append({"row": row, "data": value, "raw": blob, "loc": loc})
        if row["outcome"] != "COMMITTED":
            exceptions.append({"seq": seq, "kind": row["kind"], "outcome": row["outcome"], "tick_us": tick,
                               "trace": loc, "detail": blob.loc()})
        if seq == 1 or seq == len(lines) - 1:
            points["start" if seq == 1 else "last"] = {"seq": seq, "tick_us": tick, "event_sha256": digest(line + b"\n")}
            if len(lines) == 2:
                points["last"] = points["start"]
        at, previous = at + len(line) + 1, tick
        kinds[row["kind"]] += 1
        outcomes[row["outcome"]] += 1
    need(points == {key: manifest[key] for key in ("start", "last")} and sum(outcomes.values()) <= manifest["limits"]["max_events"],
         "trace endpoints/count disagree with bundle EventPoints", tape)
    return events, {**points, "original": tape.loc(), "outcomes": dict(outcomes), "kinds": dict(kinds), "non_committed": exceptions}


def _espresso(files):
    entries = []
    source = b"M1/healthy/espresso/v1"
    # FileRef indexes use lexical ordering; q is an integer and can exceed four digits.
    for _, blob in sorted(files.items(), key=lambda pair: int(Path(pair[0]).stem)):
        raw = blob.raw
        need(10 <= len(raw) <= 1_048_576 and raw[:6] == b"PELG\x01\x00", "PELG header/version", blob)
        start = 10 + int.from_bytes(raw[6:10], "little")
        need(raw[10:start] == source and len(raw) >= start + 37, "PELG source/header extent", blob)
        q, theta, proposed, live, finalized, count = struct.unpack_from("<QQQBQI", raw, start)
        need(q == len(entries) and (not entries or theta >= entries[-1]["theta_us"])
             and proposed <= finalized and live in (0, 1) and count <= 1024, "PELG prefix or timing/boolean/count", blob)
        messages = []
        at = start + 37
        for index in range(count):
            need(at + 8 <= len(raw), "truncated PELG message header", blob)
            codec, length = struct.unpack_from("<II", raw, at)
            at += 8
            need(codec != 0 and length <= 65_536 and at + length <= len(raw), "PELG message codec/extent", blob)
            messages.append({"index": index, "codec": f"0x{codec:08x}", "length": length,
                             "payload_sha256": digest(raw[at:at + length]), "payload_offset": at,
                             "verification": "OPAQUE_PAYLOAD"})
            at += length
        need(at == len(raw), "PELG trailing bytes", blob)
        entries.append({"q": q, "theta_us": theta, "proposed_us": proposed, "finalized_us": finalized,
                        "live_at_proposal": bool(live), "messages": messages, "original": blob.loc()})
    return {"source": source.decode(), "objects": len(entries), "messages": sum(len(e["messages"]) for e in entries), "records": entries}


def _quantity(value):
    need(isinstance(value, str) and value.startswith("0x"), "noncanonical RPC quantity")
    n = int(value, 16)
    need(value == f"0x{n:x}", "noncanonical RPC quantity")
    return n


def _result_location(blob, envelope, response, value):
    """Locate the response result in this producer's compact original RPC JSON."""
    def js(item):
        return json.dumps(item, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()

    lo, width = envelope["byte_offset"], envelope["byte_length"]
    raw = blob.raw[lo:lo + width]
    response_header = b'"response":'
    encoded_response = js(response)
    need(raw.count(response_header + encoded_response) == 1, "ambiguous or noncanonical original RPC response span", envelope)
    start = raw.index(response_header + encoded_response) + len(response_header)
    result_header = b'"result":'
    encoded_result = js(value)
    need(encoded_response.count(result_header + encoded_result) == 1, "ambiguous original RPC result span", envelope)
    offset = start + encoded_response.index(result_header + encoded_result) + len(result_header)
    return blob.loc(lo + offset, len(encoded_result))


def _l1(files):
    methods, commands, rpc_files = Counter(), [], []
    headers, receipts, mines, sends = {}, [], [], {}
    seen_rpc = set()
    for name, blob in files.items():
        if name.endswith("-command.json"):
            command = blob.json()
            if name.endswith("/anvil-command.json"):
                need(isinstance(command, list) and bool(command) and all(isinstance(token, str) for token in command),
                     "invalid archived Anvil argv", blob)
                commands.append({"kind": "anvil_argv", "original": blob.loc()})
            else:
                need(isinstance(command, dict) and set(command) == {"command", "reply"}
                     and uint(command["command"]["id"]) and command["command"]["id"] == command["reply"]["id"],
                     "L1 command/reply original id or role", blob)
                request, reply = command["command"], command["reply"]
                commands.append({"id": request["id"], "operation": request["op"], "status": reply["status"],
                                 "original": blob.loc()})
            continue
        need(name.endswith("-rpc.json"), "unsupported L1 index file role", blob)
        entries = json_array(blob)
        rpc_files.append({"rows": len(entries), "original": blob.loc()})
        for row, envelope in entries:
            need(isinstance(row, dict) and set(row) == {"request", "response", "result"}, "RPC record shape", envelope)
            req, resp, result = row["request"], row["response"], row["result"]
            method, rpc_id = req["method"], req["id"]
            need(isinstance(method, str) and method and uint(rpc_id) and rpc_id not in seen_rpc
                 and resp["id"] == rpc_id and req["jsonrpc"] == resp["jsonrpc"] == "2.0", "RPC method/result identity", envelope)
            seen_rpc.add(rpc_id)
            methods[method] += 1
            if set(result) == {"Err"}:
                continue
            need(set(result) == {"Ok"} and result["Ok"] == resp["result"], "RPC response and recorded result differ", envelope)
            value = result["Ok"]
            if method == "eth_getBlockByNumber" and isinstance(value, dict):
                number = _quantity(value["number"])
                need(req["params"][0] in (value["number"], "latest"), "original header request block identity", envelope)
                hex_bytes(value["hash"], 32)
                old, _ = headers.setdefault(number, (value, envelope))
                need(old["hash"] == value["hash"] and old["timestamp"] == value["timestamp"], "conflicting observed L1 header", envelope)
                if any(isinstance(tx, str) for tx in old["transactions"]) and all(isinstance(tx, dict) for tx in value["transactions"]):
                    headers[number] = value, envelope
            elif method == "evm_mine":
                mines.append(envelope)
            elif method == "eth_sendRawTransaction":
                hex_bytes(value, 32)
                need(len(req["params"]) == 1, "malformed recorded raw L1 send", envelope)
                sent = hex_bytes(req["params"][0])
                first = sends.setdefault(value, (sent, envelope))
                need(first[0] == sent, "same transaction hash observed for different raw bytes", envelope)
            elif method == "eth_getTransactionReceipt" and isinstance(value, dict):
                need(req["params"] == [value["transactionHash"]], "receipt request hash identity", envelope)
                position = [_quantity(value["blockNumber"]), _quantity(value["transactionIndex"])]
                status = _quantity(value["status"])
                need(status in (0, 1) and isinstance(value["logs"], list), "receipt status/log shape", envelope)
                receipts.append((value, {"block_tx": position, "status": status, "to": value["to"],
                                         "contract_address": value["contractAddress"], "logs": len(value["logs"]),
                                         "tx_hash": value["transactionHash"], "block_hash": value["blockHash"],
                                         "rpc_record": envelope, "receipt": _result_location(blob, envelope, resp, value)}))
    for raw, receipt in receipts:
        block, tx_index = receipt["block_tx"]
        need(block in headers, "receipt lacks archived block header", receipt["receipt"])
        header, location = headers[block]
        need(header["hash"] == raw["blockHash"] and tx_index < len(header["transactions"]), "receipt block/transaction position", receipt["receipt"])
        tx = header["transactions"][tx_index]
        need((tx if isinstance(tx, str) else tx["hash"]) == raw["transactionHash"], "receipt transaction identity", receipt["receipt"])
        receipt["header"] = location
    return {"command_files": len(commands), "rpc_arrays": len(rpc_files), "rpc_calls": sum(methods.values()), "rpc_methods": dict(methods),
            "manual_mining_calls": len(mines), "mining_originals": mines, "commands": commands, "rpc_files": rpc_files,
            "headers": [{"block": block, "hash": header["hash"], "timestamp_seconds": _quantity(header["timestamp"]), "original": loc}
                        for block, (header, loc) in sorted(headers.items())],
            "receipts": [record for _, record in receipts], "observed_successful_receipts": sum(record["status"] == 1 for _, record in receipts),
            "observed_reverted_receipts": sum(record["status"] == 0 for _, record in receipts)}, (headers, receipts, sends)


def _faults(files, scenario, events, run):
    expected = {batch["batch_id"]: batch for batch in scenario["fault_batches"]}
    observed = {event["data"]["detail"]["receipt_seq"]: event for event in events if event["row"]["kind"] == "FaultBatchCommitted"}
    rows = []
    for seq, blob in enumerate(files.values(), 1):
        receipt = blob.json()
        batch = receipt["batch"]
        event = observed.pop(seq, None)
        need(receipt["run_id"] == run and receipt["seq"] == seq and batch == expected.get(batch["batch_id"])
             and event is not None and event["data"]["detail"]["batch_id"] == batch["batch_id"]
             and event["row"]["delivered_us"] == batch["tick_us"], "fault receipt/trace/scenario join", blob)
        rows.append({"batch_id": batch["batch_id"], "tick_us": batch["tick_us"], "receipt": blob.loc(), "trace": event["loc"]})
    need(not observed, "fault trace receipt missing from supplied index")
    return {"receipts": rows, "scheduled_batches": len(expected)}


def _observations(events):
    output = {name: [] for name in OBSERVATIONS}
    for event in events:
        row, raw = event["row"], event["data"]
        name = row["kind"]
        if name not in output:
            continue
        detail = raw["detail"]
        details = {key: detail[key] for key in ("cid", "height", "view", "logical_step_id", "position", "physical_id", "anchor") if key in detail}
        output[name].append({"trace_seq": row["seq"], "tick_us": row["delivered_us"], "pid": raw["pid"], "trace": event["loc"],
                             "original_detail": event["raw"].loc(), "details": details})
    return {"status": "PRODUCER_OBSERVATIONS", "counts": {k: len(v) for k, v in output.items()}, "events": output}


def _consume(archive, result, final_build=None, registration_sha=None):
    with ExitStack() as opened:
        _consume_open(archive, result, final_build, registration_sha, opened)


def _consume_open(archive, result, final_build, registration_sha, opened):
    bundle, scenario, input_refs, native_proto, pins = _binding(archive, result, registration_sha)
    manifest, streams = bundle["manifest"], bundle["streams"]
    hard_end = scenario["end"]["hard_end_us"]
    completed = result["runtime"]["status"] == "COMPLETED"
    need(hard_end == pins.get("hard_end_us", hard_end), "scenario differs from pinned virtual end")
    long_run = bool(pins.get("final_suite") and scenario["case_id"] == "long")
    stream = _local_decoder("long_archive") if long_run else None
    refs = {}
    for key, spec in streams.items():
        if spec is None:
            continue
        if long_run and key in ("trace", "frames"):
            loc = archive.ref(spec, contents=False)
            descriptor = stream.FileRef(Path(loc["absolute_original_path"]), loc["sha256"], loc["byte_length"])
            refs[key] = opened.enter_context(stream.mapped(descriptor))
        else:
            refs[key] = archive.ref(spec)
    indexes = {key: archive.index(ref, contents=not long_run) for key, ref in refs.items() if key not in ("trace", "frames")}
    if long_run:
        for index in indexes.values():
            for path, loc in index.items():
                index[path] = stream.FileRef(Path(loc["absolute_original_path"]), loc["sha256"], loc["byte_length"])
    result["streams"] = {key: None if ref is None else {"file": refs[key].loc(),
                        **({"index_entries": len(indexes[key]), "known_empty": not indexes[key]} if key in indexes else {})}
                         for key, ref in streams.items()}
    result["missing_facts"].extend(f"stream unavailable: {key}" for key, ref in streams.items() if ref is None)
    result["missing_facts"].extend(f"bundle field unavailable: {key}" for key in ("snapshot", "frozen_prefix", "check_report") if bundle[key] is None)
    events, trace = (stream.trace(refs["trace"], archive, manifest, hard_end, EVENTS)
                     if long_run else _trace(refs["trace"], archive, manifest, hard_end))
    terminal_events = events.select("RunFailed", "ForceRuntimeStopped") if long_run else events
    terminal = [e for e in terminal_events if e["row"]["kind"] in ("RunFailed", "ForceRuntimeStopped")]
    status = result["runtime"]["status"]
    if pins.get("final_suite") and not completed:
        if status == "WAIT_AT_END":
            need(len(terminal) == 1 and terminal[0]["row"]["kind"] == "ForceRuntimeStopped"
                 and manifest["stop_reason"] == "WAIT_AT_END" and trace["last"]["tick_us"] == hard_end,
                 "WAIT_AT_END differs from actual terminal record", refs["trace"].loc())
        if terminal:
            need(terminal[-1]["row"]["seq"] == trace["last"]["seq"], "failure endpoint differs from terminal trace",
                 terminal[-1]["loc"])
        result["runtime"].update(trace_endpoint=trace["last"], stop_reason=manifest["stop_reason"])
        result["checked_prefix"]["trace"] = trace
        result["case_acceptance"] = {"case_id":scenario["case_id"], "local_verdict":"INCONCLUSIVE",
                                     "longest_verified_prefix":None,"runtime_status":status}
        result["missing_facts"].append(f"runtime ended at {trace['last']} with {status}; full original prefix and case guards unresolved")
        return
    expected = ("ForceRuntimeStopped", "COMMITTED", "END_CONDITION") if completed else ("RunFailed", "REJECT", "REJECT")
    need(len(terminal) == 1 and (terminal[0]["row"]["kind"], terminal[0]["row"]["outcome"], manifest["stop_reason"]) == expected
         and terminal[0]["row"]["seq"] == trace["last"]["seq"] == pins.get("last_seq", trace["last"]["seq"])
         and (trace["last"]["tick_us"] == pins.get("stop_tick_us", hard_end) if completed else trace["last"]["tick_us"] < hard_end),
         "runtime outcome is not bound to the actual terminal trace row", refs["trace"])
    end, = terminal
    result["runtime"].update(trace_endpoint=trace["last"], trace=end["loc"], terminal_kind=end["row"]["kind"],
                             original_terminal_detail=end["raw"].loc())
    if not completed:
        result["runtime"].update(reason=end["data"]["detail"]["reason"], original_failure_detail=end["raw"].loc())
        result["uncovered_virtual_interval"] = {"after_exclusive_us": trace["last"]["tick_us"], "through_inclusive_us": hard_end}
        result["missing_facts"].append("signer observations/decisions, effective controls and recorded coverage through 46s")
    else:
        result["uncovered_virtual_interval"] = None
    facts = result["checked_prefix"]
    facts["trace"] = trace
    result["producer_observations"] = _observations(events.select(*OBSERVATIONS) if long_run else events)
    run = manifest["run_id"]
    if long_run and completed:
        facts["native"] = stream.native_joins(refs["frames"], streams["frames"]["path"], indexes["identity_journals"],
                                              events, wire, wire.NativeProto(native_proto.path), run, _local_decoder("native"))
    else:
        facts["native"] = check_native(refs["frames"], streams["frames"]["path"], indexes["identity_journals"], events,
                                       None if completed else end, wire, wire.NativeProto(native_proto.path), run)
    if any(root["head"] is None or root["witness"] is None or root["witness"]["head"] is None for root in facts["native"]["roots"]):
        result["missing_facts"].append("some final worker root heads or witness files are unindexed")
    if facts["native"]["other_identity_material_hash_bound_only"]:
        result["missing_facts"].append("semantic checks for other hash-bound identity material such as install, descriptor and probe Ack bytes")
    facts["probes"] = check_probes(indexes["probe_rounds"], archive.ref(input_refs["registry"]),
                                  events.select("ProbeChallenge", "ProbeRoundClosed") if long_run else events, run, manifest["config_hash"], wire)
    facts["espresso"] = _espresso(indexes["public_bytes"])
    facts["l1"], originals = _l1(indexes["l1_transactions_receipts"])
    facts["faults"] = _faults(indexes["fault_receipts"], scenario, events.select("FaultBatchCommitted") if long_run else events, run)
    if pins.get("final_suite") and completed:
        need(len(facts["faults"]["receipts"]) == len(scenario["fault_batches"]), "missing required fault injection receipt")
        result["final_suite_identity"] = {"case_id": pins["case_id"], "variant": pins["variant"],
                                          "capacity_handoff": pins["capacity_handoff"], "recipe": pins["recipe"]}
    if completed:
        if "signer_decisions" not in indexes:
            raise Missing("completed governance decision index")
        if pins.get("prefix_adapter") or pins.get("final_suite"):
            _local_decoder("frozen_delivery").check_case(archive, result, pins, input_refs, bundle, scenario,
                                                         indexes, events, refs["trace"], originals, end, final_build)
            if pins.get("final_suite") and scenario["case_id"] == "K3":
                _local_decoder("final_cases").finish(result, "K3", facts["frozen"]["height"])
            return
        delivery = _local_decoder("delivery") if "shared_delivery_helpers" in pins else None
        frontier = next((ref["sha256"] for ref in result["binding"]["producer_codec_sources"]
                         if ref["path"].endswith("viewer-gfr/src/frontier.rs")), None)
        spend = _local_decoder("controls").check_controls(archive, pins, input_refs, indexes["signer_decisions"], events,
                                                          originals, facts, scenario, GOVERNANCE_EVENTS, delivery, indexes, frontier)
        facts["controls"] = spend["facts"]
        result["protocol_assertions"] = spend["assertions"]
        if delivery:
            publication = spend["facts"]["delivery"]["h1_publication"]
            final = _local_decoder("final_evidence").check_final(archive, input_refs, publication, result["binding"], final_build)
            result["protocol_assertions"].append(final)
            if final["verdict"] == "PASS":
                publication["final"].update(status="FINAL_AND_SUBJECT_VERIFIED", reason=final["detail"])
                result["missing_facts"].append("h1 Final is verified; independent G admissibility remains unverified")
            elif final["verdict"] == "FAIL":
                publication["final"].update(status="TRUSTED_FINAL_VERIFICATION_FAILED", reason=final["detail"])
            else:
                result["missing_facts"].append("original Final and registry are present; independent native BLS verification and G admissibility remain unverified")
            result["missing_facts"].append("independent D execution is checked through h1; entire G/Inbox/DA/D prefix and F1 replay remain unverified")
        else:
            result["missing_facts"].append("independent Final/body/ancestry authentication and G/Inbox/DA/D prefix proof")
        result["independently_verified_controls"] = spend["facts"]["authorized_authority_records"]
        failures = [assertion for assertion in result["protocol_assertions"] if assertion["verdict"] == "FAIL"]
        if failures:
            result["verdict"] = "FAIL"
            result["first_difference"] = failures[0]


def _checker():
    names = ("intake.py", "final_binding.py", "final_cases.py", "long_archive.py", "native.py", "probes.py", "controls.py", "delivery.py", "final_evidence.py", "prefix.py", "frozen_delivery.py",
             "final_crypto/Cargo.toml", "final_crypto/Cargo.lock", "final_crypto/src/main.rs", "final_crypto/src/tests.rs")
    status = _git("status", "--porcelain", "--", *(str(HERE / name) for name in names))
    return {"revision": _git("rev-parse", "--verify", "HEAD").decode().strip(), "dirty": bool(status),
            "code": {name: digest((HERE / name).read_bytes()) for name in names if (HERE / name).is_file()},
            "shared_primitives": [{"source": str(path), "sha256": value} for path, value in SHARED.items()]}


def check_prefix(root, *, fixture_overrides=None, final_build=None, registration_sha=None):
    """Inspect the exact original, or an explicitly labeled private fixture overlay."""
    result = {"report_version": "fs04-actual-g1-prefix-v1", "verdict": "INCONCLUSIVE", "evidence_integrity": "UNVERIFIED",
              "f1_suite_verdict": "INCONCLUSIVE", "checker": _checker(), "fixture_only": fixture_overrides is not None,
              "checked_prefix": {}, "protocol_assertions": [],
              "runtime_attempts_observed": 0, "completed_f1_cases": 0, "passed_f1_cases": 0,
              "independently_verified_controls": 0, "effective_control_total": None, "control_completeness": False,
              "missing_facts": ["independent Hub released-output proof at native persistence boundaries",
                                "governance replay and whole F1 conformance"], "first_difference": None}
    try:
        _consume(Archive(root, fixture_overrides), result, final_build, registration_sha)
        result["evidence_integrity"] = "CHECKED_AVAILABLE_PREFIX"
    except Missing as error:
        result["missing_facts"].append(f"original unavailable: {error}")
    except (MemoryError, OSError) as error:
        result["missing_facts"].append(f"offline checker resource or I/O interruption: {type(error).__name__}: {error}")
    except (Rejected, ValueError, TypeError, KeyError, IndexError, AssertionError, struct.error, subprocess.CalledProcessError) as error:
        result["verdict"] = "FAIL"
        result["evidence_integrity"] = "CONTRADICTION"
        result["first_difference"] = {"detail": str(error), "original": getattr(error, "locator", None)}
    if registration_sha and result["evidence_integrity"] != "CHECKED_AVAILABLE_PREFIX":
        result.setdefault("case_acceptance", {})["local_verdict"] = "FAIL" if result["verdict"] == "FAIL" else "INCONCLUSIVE"
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True, help="Original pinned G1 attempt directory")
    parser.add_argument("--output", type=Path, required=True, help="New companion report outside the original")
    parser.add_argument("--final-build-record", type=Path, help="External provenance record for an audited Final helper")
    parser.add_argument("--final-build-record-sha256", help="Trusted SHA-256 of that external record")
    parser.add_argument("--final-input-sha256", help="Externally approved per-attempt final-suite FS04 policy SHA-256")
    args = parser.parse_args(argv)
    if bool(args.final_build_record) != bool(args.final_build_record_sha256):
        parser.error("Final build record and its externally supplied SHA-256 must be supplied together")
    final_build = (args.final_build_record, args.final_build_record_sha256) if args.final_build_record else None
    try:
        need(not args.output.resolve().is_relative_to(args.root.resolve()), "report output must be outside the original archive")
        report = check_prefix(args.root, final_build=final_build, registration_sha=args.final_input_sha256)
        with args.output.open("x", encoding="utf-8") as descriptor:
            json.dump(report, descriptor, allow_nan=False, indent=2)
            descriptor.write("\n")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"fs04 actual G1: {error}", file=sys.stderr)
        return 1
    return 1 if report["verdict"] == "FAIL" else 2


if __name__ == "__main__":
    sys.exit(main())
