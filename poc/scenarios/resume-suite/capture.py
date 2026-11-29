"""Index original RESUME probe and delivery-component files without replaying protocol events."""

import argparse
from contextlib import nullcontext
from pathlib import Path
import re
import shutil
from struct import Struct
import sys

from bundle import (
    CHECKER, archive_path, attempt_path, check_bundle, checked_ref, decode,
    event_rows, file_ref, valid_sha,
)
from force_tools import runner as force
from inputs import InputError, validate

FRAME_HEADER = Struct(">BII")
NATIVE_OBJECTS = ("config.bin", "genesis.bin", "registry.bin", "dep.bin", "l1.bin", "frames.bin")
POSITION_KINDS = {
    "ResumePublicHalt", "GfrReplayRecord", "GAccepted", "L1ReaderVisible", "L1ReaderAvailable",
    "ResumeFaultCommitted", "ResumeActivated", "DerivationAvailable", "GReset",
}
AUTHORITY = "CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
LEGACY_AUTHORITY = "ControlAuthority.sol/ControlAuthority.json"


def copy_original(source, target):
    with source.open("rb") as src, target.open("xb") as dst:
        shutil.copyfileobj(src, dst, length=1 << 20)


def archive_tree(source, root, files):
    with (root / "original-files.jsonl").open("xb") as index:
        for path in sorted(source.rglob("*")):
            if path.is_symlink():
                raise InputError(f"symlink in source archive: {path}")
            if path.is_dir():
                continue
            leaf = path.relative_to(source).as_posix()
            target = archive_path(root, leaf)
            force.regular_file(path)
            target.parent.mkdir(parents=True, exist_ok=True)
            copy_original(path, target)
            ref = file_ref(root, leaf)
            if ref["sha256"] != force.hash_file(path):
                raise InputError(f"source changed during copy: {leaf}")
            files[leaf] = ref
            index.write(force.json_bytes({**ref, "size_bytes": target.stat().st_size}))
    return file_ref(root, "original-files.jsonl")


def native_frame(path, pointer, direction, pid):
    offset, length = pointer["offset"], pointer["length"]
    if (pointer["path"] != "runtime/frames.bin" or pointer["version"] != 1
            or type(offset) is not int or type(length) is not int
            or offset < FRAME_HEADER.size or not 0 < length <= 1_048_576
            or pointer["codec"] != "rotation.native.v1/" + ("Grant", "Ack")[direction]):
        raise InputError("unsupported native frame pointer")
    path.seek(offset - FRAME_HEADER.size)
    header, payload = path.read(FRAME_HEADER.size), path.read(length)
    if len(header) != FRAME_HEADER.size or FRAME_HEADER.unpack(header) != (direction, pid, length) or len(payload) != length:
        raise InputError(f"frame pointer does not match archived tape at {offset}")
    return {"offset": offset, "length": length, "payload_sha256": force.digest(payload)}


def record_trace(root, files):
    tape = files.get("runtime/frames.bin")
    trace = files["runtime/trace.jsonl"]
    tape_stream = checked_ref(root, tape).open("rb") if tape else nullcontext()
    names = ("native-frames.jsonl", "recorded-positions.jsonl")
    count = 0
    with (root / names[0]).open("xb") as frames, (root / names[1]).open("xb") as positions, (
            tape_stream) as raw:
        for lineno, _, row in event_rows(checked_ref(root, trace), allow_open_tail=True):
            if row["kind"] in POSITION_KINDS:
                # All positions, reader names and ticks come from the producer's own row.
                positions.write(force.json_bytes({"trace": trace, "line": lineno, "record": row}))
            pointer = row["detail"].get("native_frame")
            if raw is None or row["kind"] not in ("Grant", "AckCommitted") or pointer is None:
                continue
            span = native_frame(raw, pointer, int(row["kind"] == "AckCommitted"), row["pid"])
            info = {"tape": tape, "trace": trace, "line": lineno, "kind": row["kind"], "pid": row["pid"],
                    "trace_seq": row["seq"], "tick_us": row["tick_us"], "codec": pointer["codec"],
                    "event_id": pointer["event_id"], "logical_step_id": row["detail"]["logical_step_id"], **span}
            frames.write(force.json_bytes(info))
            count += 1
    return {"native_frames": file_ref(root, names[0]), "recorded_positions": file_ref(root, names[1]),
            "native_frame_count": count}


def native_resume(root, files, manifest):
    summary = files.get("runtime/summary.json")
    if summary:
        observed = decode(checked_ref(root, summary).read_bytes())
        manifest["observed_stop"] = {
            "summary": summary, "virtual_cutoff_us": observed["virtual_cutoff_us"],
            "source_height": observed["height"], "source_position": observed.get("pc", observed.get("position")),
            "source_status": observed.get("status"), "source_scope": observed.get("scope"),
        }
    else:
        manifest["pending"].append("original probe summary")
    for item in ("runtime/frames.bin", "runtime/trace.jsonl"):
        if item not in files:
            manifest["pending"].append(f"missing original {item}")
    roots = {}
    for pid in range(15):
        prefix = f"runtime/worker-{pid}/root-step"
        if prefix in files and prefix + ".head" in files:
            roots[str(pid)] = {"body": files[prefix], "head": files[prefix + ".head"]}
        elif prefix in files or prefix + ".head" in files:
            manifest["pending"].append(f"PID {pid} root-step/body-head pair incomplete")
    if roots:
        manifest["native_roots"] = roots
    manifest["native_objects"] = {name: files["runtime/" + name] for name in NATIVE_OBJECTS
                                  if "runtime/" + name in files}
    if "runtime/trace.jsonl" in files:
        manifest.update(record_trace(root, files))
    cuts = {leaf: ref for leaf, ref in files.items() if leaf.startswith("runtime/derivation/cut-")}
    if cuts:
        manifest["historical_cut_objects"] = cuts


def bind_authority(args, root, files, manifest):
    if args.authority is None:
        manifest["pending"].append("pinned ABI for this source attempt")
        return
    authority = force.regular_file(args.authority.resolve(strict=True))
    if force.hash_file(authority) != args.authority_sha256:
        raise InputError("Authority artifact digest differs from source pin")
    expected = LEGACY_AUTHORITY if args.kind == "delivery" else AUTHORITY
    if not str(authority).endswith("/" + expected):
        raise InputError("Authority artifact path is incompatible with the source scope")
    destination = "evidence-tools/" + expected
    path = archive_path(root, destination)
    path.parent.mkdir(parents=True)
    copy_original(authority, path)
    ref = file_ref(root, destination)
    if ref["sha256"] != args.authority_sha256:
        raise InputError("Authority artifact changed during copy")
    if args.kind == "delivery":
        manifest["legacy_authority_artifact"] = ref
        return
    manifest["committee_artifact"] = ref
    genesis = files.get("runtime/genesis.bin")
    if genesis is not None:
        manifest["derivation_inputs"] = {"committee_artifact": ref, "genesis": genesis}
    else:
        manifest["pending"].append("matching native ExecutionAnchor bytes for derivation_inputs")


def index_l1_reads(root, ref):
    rows = decode(checked_ref(root, ref).read_bytes())
    name = "recorded-l1-reads.jsonl"
    with archive_path(root, name).open("xb") as target:
        for position, row in enumerate(rows):
            command = row.get("command", {})
            reply = row.get("reply", {})
            query = command.get("query", {})
            if command.get("op") == "read" and query.get("kind") == "block" and "block" in reply.get("result", {}):
                if reply["id"] != command["id"] or reply["result"]["block"]["number"] != query["height"]:
                    raise InputError(f"RS03 read reply ID or block mismatch at /{position}")
                target.write(force.json_bytes({
                    "source": ref, "reply_pointer": f"/{position}/reply",
                    "command_id": command["id"], "reader": command["reader"], "block": query["height"],
                    "driver_reference_us": reply["reference_us"],
                }))
    return file_ref(root, name)


def archive_capture(args, root, manifest):
    source = args.source.resolve(strict=True)
    if not source.is_dir() or root.is_relative_to(source):
        raise InputError("expected a separate original source directory")
    manifest["original_source"] = str(source)
    files = {}
    manifest["original_files"] = archive_tree(source, root, files)
    if args.kind == "upstream":
        invocation = decode(checked_ref(root, files["inputs/runtime-invocation.json"]).read_bytes())
        scenario, _, profile, _, _ = validate(root, archive_path(root, args.scenario))
        if invocation["run_id"] != scenario["run_id"] or invocation["inputs"] != profile["materials"]:
            raise InputError("original invocation does not bind the recorded scenario/materials")
        genesis = invocation["genesis"]
        checked_ref(root, genesis)
        if invocation.get("public_config_projection") is not None:
            checked_ref(root, invocation["public_config_projection"])
        if "runtime/genesis.bin" in files and genesis["sha256"] != files["runtime/genesis.bin"]["sha256"]:
            raise InputError("bound and emitted genesis bytes differ")
        for role, leaf in (("public_config", "config.bin"), ("registry", "registry.bin"),
                           ("dep", "dep.bin"), ("l1_headers", "l1.bin")):
            if "runtime/" + leaf in files and profile["materials"][role]["sha256"] != files["runtime/" + leaf]["sha256"]:
                raise InputError(f"bound and emitted {role} bytes differ")
        if args.authority is not None and args.authority.resolve() != Path(
                invocation["runtime_tools"]["RESUME_SUITE_AUTHORITY_ARTIFACT"]).resolve():
            raise InputError("Authority artifact path differs from original invocation")
        manifest.update(scenario=files[args.scenario], run_id=scenario["run_id"], case_id=scenario["case_id"],
                        profile=scenario["profile"], seeds=scenario["seeds"], limits=profile["limits"],
                        end=scenario["end"], invocation=files["inputs/runtime-invocation.json"])
        native_resume(root, files, manifest)
        stop = manifest.get("observed_stop")
        if stop and (stop["source_scope"] != "upstream_native_probe"
                     or decode(checked_ref(root, stop["summary"]).read_bytes())["run_id"] != scenario["run_id"]):
            raise InputError("upstream summary scope or run ID differs from the bound case")
    elif args.kind == "native-probe":
        if decode(checked_ref(root, files["runtime/profile.json"]).read_bytes())["schema"] != "RS01-NATIVE-RESUME-PROBE-1":
            raise InputError("source is not an RS01 native RESUME probe")
        native_resume(root, files, manifest)
        manifest["pending"].append("N4 native probe uses its own profile; no same-run v1 Scenario")
    else:
        for leaf in ("result.json", "raw-rpc-bundle.json", "derivation-profile.json", "independent-check.json"):
            if leaf not in files:
                manifest["pending"].append(f"missing original {leaf}")
        manifest["delivery_component"] = {leaf: files[leaf] for leaf in (
            "raw-rpc-bundle.json", "driver-config.json", "driver-trace.json", "derivation-profile.json",
            "virtual-trace.json", "cut.json", "production-delivery-audit.json", "result.json", "independent-check.json",
        ) if leaf in files}
        if "driver-trace.json" in files:
            manifest["recorded_l1_reads"] = index_l1_reads(root, files["driver-trace.json"])
        manifest["pending"].append("RS03 component has its own input/profile and raw evidence, without a same-run v1 Scenario")
    bind_authority(args, root, files, manifest)
    manifest["pending"].extend(["v1 EventRecord stream with actual named deliveries and Hub causal coordinates",
                                 "RS05 Final package_registry/package_config role inputs"])
    # Keep all files discoverable, including original PELG, signed intents, RPC/DA and old/new evidence.
    manifest["source_file_count"] = len(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kind", choices=("upstream", "native-probe", "delivery"), required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("--binary-sha256")
    parser.add_argument("--scenario", help="original v1 Scenario path under the upstream source")
    parser.add_argument("--authority", type=Path)
    parser.add_argument("--authority-sha256")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.source_commit):
        parser.error("pass full source commit")
    if (args.kind == "upstream") != bool(args.scenario):
        parser.error("upstream requires its original --scenario")
    if args.binary_sha256 is not None and not valid_sha(args.binary_sha256):
        parser.error("invalid source binary SHA-256")
    if bool(args.authority) != bool(args.authority_sha256) or args.authority and not valid_sha(args.authority_sha256):
        parser.error("bind source Authority with file and SHA-256")
    try:
        root = attempt_path(args.output)
    except (ValueError, OSError) as exc:
        parser.exit(4, f"RS06 capture: {exc}\n")
    manifest = {"schema_version": 1, "mode": "capture-existing", "capture_scope": args.kind,
                "candidate_commit": args.source_commit, "binary_sha256": {"source": args.binary_sha256}
                if args.binary_sha256 else {}, "capture_argv": [], "archive_argv": [sys.executable, *sys.orig_argv[1:]],
                "layer": "component", "execution": "ARCHIVED_EXISTING", "synthetic": False,
                "scenario": None, "events": None, "last_tick_us": None, "termination": "truncated",
                "pending": ["formal endpoint not observed in source"]}
    try:
        archive_capture(args, root, manifest)
    except (ValueError, OSError, KeyError, TypeError) as exc:
        manifest.update(termination="infrastructure_error", error=str(exc))
        print(f"RS06 capture: {exc}", file=sys.stderr)
    force.Archive(root).finish(manifest)
    pin = file_ref(root, "manifest.json")["sha256"]
    print(f"{manifest['termination']} {root} {pin}", flush=True)
    if "error" in manifest:
        return 4
    if manifest["scenario"] is not None:
        result = check_bundle(root, pin, root / "rs05-report.json", "case", checker=CHECKER)
        return 0 if result == 2 else result
    return 0


if __name__ == "__main__":
    sys.exit(main())
