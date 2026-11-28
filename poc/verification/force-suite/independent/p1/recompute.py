#!/usr/bin/env python3
"""P1 source arithmetic only; no SUT import, event driving or conformance result.

Frozen rules: source-expectations.md, first committed as 32c8ef5231d38d9e4295f13c69d94314130130b3.
The identity digest stream is canonical compact JSON + newline, role u ascending,
for each physical region-label permutation. Row fields are documented below.
This is an oracle-input fingerprint, never a production wire format.
"""

import argparse
from collections import Counter
import hashlib
from itertools import permutations
import json
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[5]
HERE = Path(__file__).resolve().parent


def digest(data):
    return hashlib.sha256(data).hexdigest()


def canonical(value):
    return (json.dumps(value, sort_keys=True, separators=(",", ":")) + "\n").encode()


def recompute():
    manifest = json.loads((HERE / "source-manifest.json").read_text())
    for source in manifest["files"]:
        data = (ROOT / source["path"]).read_bytes()
        assert len(data) == source["bytes"] and digest(data) == source["sha256"], source["path"]

    labels = []
    for label_map in permutations(range(3)):
        rows = Counter()
        masks_selected = Counter()
        stream = hashlib.sha256()
        for u in range(1 << 15):
            masks = [(u >> (5 * role)) & 31 for role in range(3)]
            counts = [mask.bit_count() for mask in masks]
            up = [count >= 4 for count in counts]
            candidate_mask = sum(1 << label_map[role] for role in (1, 2) if up[role])
            selected_role = None if up[0] else next((role for role in (1, 2) if up[role]), None)
            outcome = "PROGRESSING" if up[0] else "NO_TARGET" if selected_role is None else "B" if selected_role == 1 else "C"
            selected = None if selected_role is None else label_map[selected_role]
            physical_masks = [0, 0, 0]
            for role, label in enumerate(label_map):
                physical_masks[label] = masks[role]
            # All state arrays are role ordered; masks/selected/candidates are physical labeled.
            row = [u, physical_masks, counts,
                   ["ONLINE" if live else "SUSPECT" for live in up],
                   ["ONLINE" if live else "UNREACHABLE" for live in up],
                   [0 if live else 2 for live in up], candidate_mask, selected, outcome]
            stream.update(canonical(row))
            rows[outcome] += 1
            if selected is not None:
                masks_selected[str(candidate_mask)] += 1
        assert dict(rows) == {"NO_TARGET": 17576, "C": 4056, "B": 4992, "PROGRESSING": 6144}
        labels.append({"role_to_physical_region": list(label_map), "rows": sum(rows.values()),
                       "classification": dict(sorted(rows.items())),
                       "selected_candidate_masks": dict(sorted(masks_selected.items())),
                       "expected_rows_sha256": stream.hexdigest()})

    pairs = Counter()
    ordered = Counter()
    steps = 0
    pre_release_atomic = pre_release_ordered = 0
    for source in range(8):
        for target in range(8):
            changed = [region for region in range(3) if (source ^ target) & (1 << region)]
            pairs[len(changed)] += 1
            paths = list(permutations(changed))
            ordered[len(changed)] += len(paths)
            if source & 6:
                pre_release_atomic += 1
                pre_release_ordered += len(paths)
            for path in paths:
                state = source
                for region in path:
                    state ^= 1 << region
                    steps += 1
                assert state == target
    assert sum(pairs.values()) == 64 and sum(ordered.values()) == 128 and steps == 264
    assert (pre_release_atomic, pre_release_ordered) == (48, 96)

    schedule_path = ROOT / "poc/scenarios/force-long-run/seed-20261128.jsonl"
    frozen = schedule_path.read_bytes()
    generated = subprocess.check_output([sys.executable, "-B", str(ROOT / "poc/scenarios/force-long-run/make_schedule.py"), "--seed", "20261128"], cwd=ROOT)
    assert generated == frozen
    schedule = [json.loads(line) for line in frozen.splitlines()]
    events = schedule[1:]
    assert len(schedule) == 61 and len(events) == 60
    assert events == sorted(events, key=lambda event: (event["tick_us"], event["region"]))
    assert Counter(event["type"] for event in events) == {"fault": 30, "recover": 30}
    assert len({event["episode"] for event in events}) == 24
    assert all(0 <= event["online_mask"] <= 31 for event in events)

    return {
        "version": "fs04-source-recomputation-v1", "status": "SOURCE_ARITHMETIC_ONLY",
        "first_source_commit": "32c8ef5231d38d9e4295f13c69d94314130130b3",
        "source_manifest_sha256": digest((HERE / "source-manifest.json").read_bytes()),
        "calculator_sha256": digest(Path(__file__).read_bytes()), "production_imports": [],
        "sut_cases_executed": 0, "identity_row_fields": ["role_u", "physical_masks", "role_counts", "role_round1_states", "role_round2_states", "role_round2_failure_counts", "physical_diagnostic_candidate_mask", "physical_selected_or_null", "role_outcome"],
        "identity_labels": labels, "base_region_round_observations": 32768 * 3 * 2,
        "base_successful_identity_replies": 15 * (1 << 14) * 2,
        "transitions": {"pairs_by_distance": dict(sorted(pairs.items())), "ordered_by_distance": dict(sorted(ordered.items())),
                        "atomic_paths": 64, "ordered_paths": 128, "ordered_changed_steps": steps,
                        "full_contexts": 7, "pre_release_contexts": 2, "pre_release_atomic": 48,
                        "pre_release_ordered": 96, "context_path_labels": 7 * 192 + 2 * (48 + 96), "pending_targeted_vectors": 20},
        "schedule": {"sha256": digest(frozen), "generator_matches": True, "records": len(schedule), "events": len(events),
                     "faults": 30, "recoveries": 30, "episodes": 24, "first_event": events[0], "last_recovery_us": max(event["tick_us"] for event in events if event["type"] == "recover")},
        "limits": ["No authenticated probe, production step, Authority, signatures, receipt or runtime execution.",
                   "Expected-row hashes are fingerprints of source arithmetic, not checker or protocol outputs.",
                   "Schedule re-generation verifies fixed input bytes, not injected fault receipts."]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    data = json.dumps(recompute(), indent=2, sort_keys=True) + "\n"
    if args.output:
        args.output.write_text(data)
    else:
        sys.stdout.write(data)


if __name__ == "__main__":
    main()
