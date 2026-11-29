"""Generate and independently pin the published resume-long-v2 fault schedule."""

from hashlib import sha256
import json
import sys

SCHEDULE = "resume-long-v2"
SEEDS = {"scheduler": 42, "workload": 42, "fault": 20261130}
FREEZE_US = 1_800_000_000
END_US = 1_860_000_000
SECOND = 1_000_000


def espresso(mode):
    return {"op": "espresso", "mode": mode}


def service(role, running):
    return {"op": "service", "role": role, "running": running}


def tick(time, *operations):
    return {"trigger": {"kind": "tick", "tick_us": time}, "operations": list(operations)}


def numbered(batches):
    return [{"id": index, **batch} for index, batch in enumerate(batches, 1)]


def long_schedule():
    batches = []
    for index in range(6):
        prefix = f"{SCHEDULE}/{SEEDS['fault']}/{index}/"

        def hash_tag(tag):
            return sha256((prefix + tag).encode("ascii")).digest()

        start = (50 + 275 * index) * SECOND
        start += int.from_bytes(hash_tag("jitter")[:8], "big") % 4_000_001
        stop_e, start_e = espresso("stop_finalized"), espresso("running")
        stop_b, start_b = service("batcher", False), service("batcher", True)
        stop_c, start_c = service("certifier", False), service("certifier", True)
        if index == 3:
            batches.extend(tick(start + offset, operation) for offset, operation in (
                (0, stop_e), (SECOND, start_e), (1_500_000, stop_e), (2_500_000, start_e),
                (3_000_000, stop_e), (4_500_000, start_e),
            ))
        elif index == 5:
            batches.append(tick(start, stop_e, stop_b))
            recover = {"E": start_e, "B": start_b}
            for order, role in enumerate(sorted(recover, key=lambda key: (hash_tag(key), key))):
                batches.append(tick(start + 160 * SECOND + order * 500_000, recover[role]))
        else:
            duration, stop_role, start_role = {
                0: (160, stop_e, start_e), 1: (160, stop_b, start_b),
                2: (1, stop_e, start_e), 4: (1, stop_c, start_c),
            }[index]
            batches.extend((tick(start, stop_role), tick(start + duration * SECOND, start_role)))
    return numbered(batches)


def check_published_schedule(batches):
    # The §6 table is an independent literal checkpoint for all edges and roles.
    e0, e1 = espresso("stop_finalized"), espresso("running")
    b0, b1 = service("batcher", False), service("batcher", True)
    c0, c1 = service("certifier", False), service("certifier", True)
    expected = numbered([
        tick(50_104_748, e0), tick(210_104_748, e1),
        tick(328_302_096, b0), tick(488_302_096, b1),
        tick(603_925_417, e0), tick(604_925_417, e1),
        tick(876_233_865, e0), tick(877_233_865, e1),
        tick(877_733_865, e0), tick(878_733_865, e1),
        tick(879_233_865, e0), tick(880_733_865, e1),
        tick(1_153_293_846, c0), tick(1_154_293_846, c1),
        tick(1_425_122_318, e0, b0), tick(1_585_122_318, e1), tick(1_585_622_318, b1),
    ])
    if batches != expected:
        raise ValueError("resume-long-v2 differs from the §6 reference edges")


if __name__ == "__main__":
    rows = long_schedule()
    check_published_schedule(rows)
    json.dump(rows, sys.stdout, indent=2)
    print()
