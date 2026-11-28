#!/usr/bin/env python3
"""Verify finite original R2a and FS03 archives and write an FS04 P3 companion report."""

import argparse
import json
from pathlib import Path
import struct
import subprocess
import sys

from common import Archive, HERE, Missing, Pins, Rejected, SOURCE_PINS, read
from inbox import check_inbox
from native import check_native

BASE_GAPS = [
    "G1 unified K4 scenario/evidence and actual Force signatures/controls through 46s",
    "actual Regional Final, validated body/ancestry, real G and complete positive G/Inbox/DA/D prefix",
    "worker Ack validation and output-release joins at the Hub",
    "governance snapshot replay, independent D execution, and healthy F1 service commitments",
    "legacy M3 Final compatibility decoder and the actual FS02 batch matrix",
]


def _checker():
    cmd = ["git", "-C", str(HERE)]
    revision = subprocess.check_output(cmd + ["rev-parse", "--verify", "HEAD"], text=True).strip()
    observed = tuple(path.name for path in sorted(HERE.glob("*.py")) if path.name != "test_raw.py")
    dirty = bool(subprocess.check_output(cmd + ["status", "--porcelain", "--", *observed], text=True))
    return {"revision": revision, "dirty": dirty, "files": {name: read(HERE / name).sha256 for name in observed}}


def run(native_root=None, inbox_root=None, crypto_dir=None, source_pins=SOURCE_PINS):
    report = {"report_version": "fs04-raw-p3-v1", "verdict": "INCONCLUSIVE", "scope": "original archive component evidence",
              "f1_sut_cases_executed": 0, "valid_effective_f1_controls": 0, "actual_inbox_acceptances": 0,
              "binding": {"checker": _checker(), "archive_inventories": {}}, "checked_facts": {},
              "failures": [], "first_difference": None, "unresolved_facts": BASE_GAPS.copy()}
    try:
        pins = Pins(source_pins)
        report["binding"].update(pins=pins.source.loc(), **{key: pins.data[key] for key in (
            "accepted_p2", "fs01_code", "fs01_handoff", "fs03_code", "legacy_m3_code",
        )})
    except Missing as error:
        report["unresolved_facts"].append(f"source pins unavailable: {error}")
        return report
    except Rejected as error:
        report["failures"].append({"component": "sources", "detail": str(error), "original": error.locator})
        report["first_difference"] = report["failures"][0]
        report["verdict"] = "FAIL"
        return report
    for key, root, check, args in (("native", native_root, check_native, (crypto_dir,)), ("inbox", inbox_root, check_inbox, ())):
        if root is None:
            report["unresolved_facts"].append(f"{key} archive not supplied")
            continue
        try:
            archive = Archive(root, key, pins)
            report["binding"]["archive_inventories"][key] = archive.inventory.loc()
            report["checked_facts"][key] = check(archive, *args)
        except Missing as error:
            report["unresolved_facts"].append(f"{key} original bytes unavailable: {error}")
        except ModuleNotFoundError as error:
            if error.name != "coincurve":
                raise
            report["unresolved_facts"].append("Inbox EIP-712 recovery helper's existing coincurve dependency unavailable")
        except (ValueError, KeyError, TypeError, AssertionError, IndexError, OverflowError, struct.error) as error:
            report["failures"].append({"component": key, "detail": str(error), "original": getattr(error, "locator", None)})
    if "inbox" in report["checked_facts"]:
        report["actual_inbox_acceptances"] = len(report["checked_facts"]["inbox"]["inbox_acceptances"])
    native = report["checked_facts"].get("native", {})
    if not native.get("crypto"):
        report["unresolved_facts"].append("personal Notarize crypto compatibility execution")
        if native.get("crypto_gap"):
            report["unresolved_facts"].append(native["crypto_gap"])
    if report["failures"]:
        report["verdict"] = "FAIL"
        report["first_difference"] = report["failures"][0]
    return report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native-root", type=Path, help="Original FS01 R2a verification directory")
    parser.add_argument("--inbox-root", type=Path, help="Original FS03 tester archive containing SHA256SUMS and run/")
    parser.add_argument("--crypto-dir", type=Path, help="Optional original, pinned cached check_votes directory")
    parser.add_argument("--source-pins", type=Path, default=SOURCE_PINS)
    parser.add_argument("--output", required=True, type=Path, help="New report file outside the original archives")
    args = parser.parse_args(argv)
    if not (args.native_root or args.inbox_root) or args.crypto_dir and not args.native_root:
        parser.error("supply at least one original archive; crypto requires --native-root")
    try:
        output = args.output.resolve()
        originals = [path.resolve() for path in (args.native_root, args.inbox_root, args.crypto_dir) if path is not None]
        if any(output.is_relative_to(path) for path in originals):
            raise ValueError("output must be outside the original archives")
        report = run(args.native_root, args.inbox_root, args.crypto_dir, args.source_pins)
        with args.output.open("x", encoding="utf-8") as file:
            json.dump(report, file, allow_nan=False, indent=2)
            file.write("\n")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"fs04 p3: {error}", file=sys.stderr)
        return 1
    return 1 if report["verdict"] == "FAIL" else 2


if __name__ == "__main__":
    sys.exit(main())
