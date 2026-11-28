"""Emit a reproducible, open-loop Force fault schedule as canonical JSONL."""

import argparse
from hashlib import sha256
import json
import sys


FORMAT = "force-long-v1"
FULL = 0b11111
SECOND = 1_000_000
DURATION_US = (
    (22 * SECOND, 27 * SECOND),  # full regional outage
    (22 * SECOND, 27 * SECOND),  # two regions below the heartbeat threshold
    (250_000, 600_000),          # short outage
    (4 * SECOND, 10 * SECOND),   # one missing node
)


def word(seed, domain, episode, index=0):
    key = f"{FORMAT}/{seed}/{domain}/{episode}/{index}".encode("ascii")
    return int.from_bytes(sha256(key).digest()[:8], "big")


def make_schedule(seed):
    header = {
        "type": "header",
        "format": FORMAT,
        "fault_seed": seed,
        "initial_masks": [FULL, FULL, FULL],
        "active_until_us": 1800 * SECOND,
        "drain_until_us": 1860 * SECOND,
    }
    events = []
    for episode in range(24):
        group, offset = divmod(episode, 3)
        order = sorted(range(3), key=lambda r: (word(seed, "region", group, r), r))
        if group == 0:
            order.remove(0)
            order.insert(0, 0)
        primary = order[offset]
        jitter_span = 400_000 if episode == 0 else 4 * SECOND
        jitter = word(seed, "jitter", episode) % (jitter_span + 1)
        start = 11_250_000 + 70 * SECOND * episode + jitter
        mode = episode % 4
        low, high = DURATION_US[mode]
        early_up = start + low + word(seed, "duration", episode) % (high - low + 1)
        if mode == 1:
            secondary = (primary + 1 + word(seed, "neighbor", episode) % 2) % 3
            primary_is_late = word(seed, "restore_order", episode) % 2
            secondary_count = word(seed, "count", episode, secondary) % 4
            affected = [(primary, 3, early_up + primary_is_late * 2 * SECOND),
                        (secondary, secondary_count, early_up + (1 - primary_is_late) * 2 * SECOND)]
        else:
            keep = {0: 0, 2: word(seed, "count", episode, primary) % 4, 3: 4}[mode]
            affected = [(primary, keep, early_up)]
        for region, keep, recovery in affected:
            nodes = sorted(range(5), key=lambda n: (word(seed, f"nodes-{region}", episode, n), n))
            mask = sum(1 << node for node in nodes[:keep])
            for tick, new_mask, phase in ((start, mask, "fault"), (recovery, FULL, "recover")):
                events.append({"type": phase, "episode": episode, "region": region,
                               "tick_us": tick, "online_mask": new_mask})
    events.sort(key=lambda event: (event["tick_us"], event["region"]))
    return [header, *events]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, required=True, help="unsigned 64-bit decimal fault seed")
    seed = parser.parse_args().seed
    if not 0 <= seed < 2**64:
        parser.error("--seed must be in [0, 2^64)")
    for record in make_schedule(seed):
        line = json.dumps(record, sort_keys=True, separators=(",", ":"))
        sys.stdout.buffer.write((line + "\n").encode("ascii"))


if __name__ == "__main__":
    main()
