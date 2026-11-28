#!/usr/bin/env python3
"""Check a sealed pre-report Force EvidenceBundle with the limited FS04 P2 consumer."""

import argparse
import json
from pathlib import Path
from subprocess import CalledProcessError
import sys

from evidence import Intake, Invalid
from report import build_report, validate_report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--candidate", help="Require this exact recorded candidate SHA")
    args = parser.parse_args(argv)
    try:
        if args.report.resolve().is_relative_to(args.bundle.parent.resolve()):
            raise ValueError("report destination must be outside the evidence root")
        intake = Intake(args.bundle, args.candidate)
        result = build_report(intake)
        if result["report_version"] == "fs04-report-v1":
            validate_report(result, intake)
        text = json.dumps(result, allow_nan=False, indent=2) + "\n"
        with args.report.open("x", encoding="utf-8") as output:
            output.write(text)
    except (OSError, Invalid, ValueError, CalledProcessError) as error:
        print(f"fs04 check: {error}", file=sys.stderr)
        return 1
    return {"PASS": 0, "FAIL": 1, "INCONCLUSIVE": 2}[result["summary"]["verdict"]]


if __name__ == "__main__":
    sys.exit(main())
