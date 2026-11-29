"""Small independent rules applied to the evidence of one reader at a time."""

from collections import defaultdict
from dataclasses import dataclass, field
from typing import NamedTuple

from archive import decode, l1_position, order, uint

SECOND = 1_000_000
CONTROL_DELAY = 10 * SECOND
SIGNERS = {"signer0", "signer1", "signer2"}
G_READERS = {"gfr_a", "gfr_b"}
D_READERS = {"d_a", "d_b"}
DRIVER_READER = {"gfr_a": "public-a", "gfr_b": "public-b", "d_a": "d-a", "d_b": "d-b",
                 "signer0": "signer-0", "signer1": "signer-1", "signer2": "signer-2"}


def issue(check_id, stream, rule, expected, actual, evidence, at=None):
    return dict(check_id=check_id, stream=stream, rule=rule, expected=expected,
                actual=actual, at=at or {"event_id": "intake"}, evidence=evidence)


class GState(NamedTuple):
    seq: int
    tick_us: int
    hashes: list
    halted_height: int | None
    row: dict | None
    position: tuple
    branch: int
    source: dict


@dataclass
class Results:
    differences: list = field(default_factory=list)
    gaps: list = field(default_factory=list)
    passed: set = field(default_factory=set)
    prefix: dict = field(default_factory=dict)
    blocked: dict = field(default_factory=dict)
    derived_anchors: dict = field(default_factory=dict)
    d_frontiers: dict = field(default_factory=dict)
    d_history: dict = field(default_factory=lambda: defaultdict(list))
    d_cuts: dict = field(default_factory=dict)
    d_cut_sources: dict = field(default_factory=dict)
    g_witnesses: list = field(default_factory=list)
    native_enter: dict = field(default_factory=lambda: defaultdict(dict))
    native_prepared: dict = field(default_factory=dict)
    native_finals: dict = field(default_factory=dict)
    recovery_enter: dict | None = None
    publisher_evidence: dict | None = None
    regular_stop_evidence: dict | None = None
    g_verified: dict = field(default_factory=dict)
    g_history: dict = field(default_factory=lambda: defaultdict(list))
    releases: dict = field(default_factory=dict)
    control_releases: dict = field(default_factory=dict)
    release_details: dict = field(default_factory=dict)
    batch_releases: dict = field(default_factory=lambda: defaultdict(list))
    batch_evidence: dict = field(default_factory=dict)
    l1_batch_context: tuple | None = None
    release_frontier: int | None = None
    control_signatures: dict = field(default_factory=dict)
    signing_frontier: int | None = None
    l1_send_ticks: dict = field(default_factory=dict)
    l1_raw_tx: dict = field(default_factory=dict)
    l1_control_sends: dict = field(default_factory=dict)
    l1_finalized: dict = field(default_factory=dict)
    l1_mined: dict = field(default_factory=dict)
    l1_read: dict = field(default_factory=dict)
    long_rounds: list = field(default_factory=list)

    def add(self, event, status, check_id, stream, rule, expected, actual, original=None):
        evidence = [event.location]
        if original is not None:
            evidence.append(original.loc())
        value = issue(check_id, stream, rule, expected, actual, evidence, event.at())
        (self.differences if status == "FAIL" else self.gaps).append(value)
        key = stream, event.reader
        tick = min(self.blocked.get(key, event.tick), event.tick)
        self.blocked[key] = tick
        if key in self.prefix and self.prefix[key]["through"]["hub_tick_us"] >= tick:
            del self.prefix[key]

    def ok(self, event, check_id, stream):
        self.passed.add(check_id)
        key = stream, event.reader
        if key in self.blocked and event.tick >= self.blocked[key]:
            return
        if key in self.prefix and self.prefix[key]["through"]["hub_tick_us"] > event.tick:
            return
        self.prefix[key] = {
            "stream": stream, "through": event.at(), "evidence": [event.location],
        }


def ordered_public(events, results):
    """Check completed positions independently of Hub order and reader delays."""
    last = {}
    for event in events:
        if event.reader not in G_READERS or event.position is None:
            continue
        if event.row["kind"] not in {"gfr_resume", "g_replace", "gfr_expire", "g_expire", "g_append", "g_commit"}:
            continue
        status = event.row["outcome"]
        if status not in {"COMMITTED", "WAIT"}:
            continue
        pc = last.get(event.reader)
        if pc is not None and order(event.position) <= order(pc):
            results.add(event, "FAIL", "G/public-order", "g", "v10 GFR §3.3",
                        {"strictly_after": pc}, event.position)
        if status == "COMMITTED":
            last[event.reader] = event.position
            results.ok(event, "G/public-order", "g")


def cut_position(value):
    """A claimed cut can only name its own precise L1 transaction and marker."""
    res = l1_position(value["position"])
    marker = l1_position(value["cursor_set"])
    if (res[:2] != marker[:2] or marker[2] >= res[2]
            or not uint(value["cursor_set_rpc_log_index"]) or not uint(value["resume_rpc_log_index"])
            or value["cursor_set_rpc_log_index"] >= value["resume_rpc_log_index"]):
        raise ValueError("CursorSet must precede its paired ResumeRecorded within the same transaction")
    return res


def motion(observations, local_us, uncertainty_us):
    """Use delivered observations, allowing duplicate polls without adding a point."""
    streak = []
    last = None
    for tick, q, theta, poll_us, uncertainty in observations:
        low, high = poll_us - uncertainty - theta, poll_us + uncertainty - theta
        if not 0 <= low <= high <= SECOND:
            streak.clear()
            last = None
            continue
        if last is not None:
            prior_q, prior_theta = last[1:3]
            if prior_q == q and prior_theta == theta:
                continue
            if q <= prior_q or theta <= prior_theta or poll_us + uncertainty - prior_theta > SECOND:
                streak.clear()
                # The frozen observation does not start a newly healthy sequence.
                if q > prior_q and theta <= prior_theta:
                    last = None
                    continue
        last = tick, q, theta
        streak.append(last)
    if len(streak) < 3:
        return False
    low, high = local_us - uncertainty_us - streak[-1][2], local_us + uncertainty_us - streak[-1][2]
    return 0 <= low <= high <= SECOND


def target_height(lower_us, upper_us, guard, ready_us):
    if not all(uint(x) for x in (lower_us, upper_us, guard, ready_us)) or lower_us > upper_us:
        return None
    if ready_us + 1_000 + CONTROL_DELAY > 13 * SECOND:
        return None
    lo = max(0, guard + 1, -(-(upper_us + 2 * SECOND) // SECOND))
    hi = (lower_us + 4 * SECOND) // SECOND
    if upper_us > (1 << 64) - 1 - 12 * SECOND or lower_us > (1 << 64) - 1 - 14 * SECOND:
        return None
    return lo if lo <= hi else None


def recovery_reason(g_hashes, d_hashes, halt_height):
    for height, (g, d) in enumerate(zip(g_hashes, d_hashes)):
        if g != d:
            return "HASH_DIVERGENCE", height
    if halt_height is not None and len(d_hashes) - 1 > halt_height:
        return "HALTED_D_ADVANCED", halt_height
    return None


def publication_clock(events, results, public_blocks):
    """Build motion inputs from original PELG delivered to each individual signer."""
    samples = defaultdict(dict)
    sightings = defaultdict(list)
    for event in events:
        if event.reader not in SIGNERS or event.raw is None or event.row["outcome"] != "COMMITTED":
            continue
        clock = event.row["local_clock"]
        if event.row["kind"] == "clock_sample":
            try:
                sample = decode(event.raw.raw)
                if (sample["reader"] != event.reader or not uint(sample["sample_seq"])
                        or not uint(sample["uncertainty_us"]) or sample["uncertainty_us"] > 1_000
                        or not uint(sample["lease_end_tick_us"]) or sample["lease_end_tick_us"] < event.tick):
                    raise ValueError("invalid reader-bound clock sample")
                samples[event.reader][sample["sample_seq"]] = (event.row["seq"], sample)
            except (KeyError, TypeError, ValueError) as error:
                results.add(event, "FAIL", "T03/clock", "governance", "signer clock sample",
                            "reader-bound sample and valid lease", str(error), event.raw)
        elif event.raw.sha256 in public_blocks and clock is not None:
            available = samples[event.reader].get(clock["sample_seq"])
            if available is None:
                results.add(event, "INCONCLUSIVE", "T03/clock", "governance", "signer clock sample",
                            "original sample delivered to this signer", None, event.raw)
                continue
            _, sample = available
            if (clock["lease_end_tick_us"] != sample["lease_end_tick_us"]
                    or not event.tick < clock["lease_end_tick_us"]
                    or abs(event.tick - clock["local_us"]) > 1_000):
                results.add(event, "FAIL", "T03/clock", "governance", "signer clock and lease",
                            "live lease and verified clock within 1ms", clock, event.raw)
                continue
            block = public_blocks[event.raw.sha256]
            if not sightings[event.reader] and block["q"] not in (0, 1):
                results.add(event, "INCONCLUSIVE", "T03/espresso-prefix", "espresso", "signer raw PELG prefix",
                            "independently verified contiguous prefix", block["q"], event.raw)
                continue
            if sightings[event.reader] and block["q"] not in (
                    sightings[event.reader][-1][1], sightings[event.reader][-1][1] + 1):
                results.add(event, "INCONCLUSIVE", "T03/espresso-prefix", "espresso", "signer raw PELG prefix",
                            "independently verified contiguous prefix", block["q"], event.raw)
                continue
            sightings[event.reader].append((event.row["seq"], event.tick, block["q"], block["key_us"],
                                            clock["local_us"], sample["uncertainty_us"]))
    return samples, sightings


def governance_checks(events, results, public_blocks):
    samples, sightings = publication_clock(events, results, public_blocks)
    paths = defaultdict(dict)
    for event in events:
        if event.raw is None or event.row["outcome"] != "COMMITTED":
            continue
        if event.row["kind"] == "publisher_path" and event.reader in SIGNERS:
            value = decode(event.raw.raw)
            if value["reader"] != event.reader:
                results.add(event, "FAIL", "P1/reader", "governance", "Publisher path delivery",
                            event.reader, value["reader"], event.raw)
                continue
            paths[event.reader][value["region"]] = value
        if event.row["kind"] != "governance_release":
            continue
        release = decode(event.raw.raw)
        if "approvals" not in release:
            continue  # The RS04 release-intent adapter handles this original format.
        approvals = release["approvals"]
        identities = {row["reader"] for row in approvals}
        if len(approvals) != 2 or len(identities) != 2 or not identities <= SIGNERS or any(
                approval["digest"] != release["digest"] for approval in approvals):
            results.add(event, "FAIL", "T04/threshold", "governance", "committee §12 common request",
                        "two different registered signers of one digest", approvals, event.raw)
            continue
        for approval in approvals:
            reader, region = approval["reader"], release["region"]
            # Delivery events later than release are unavailable, regardless of sealed file presence.
            path = paths[reader].get(region)
            if path is None:
                results.add(event, "INCONCLUSIVE", "P1/publisher-path", "governance", "committee §12 publisher gate",
                            {"reader": reader, "region": region, "path": "delivered evidence"}, None, event.raw)
            elif path["ready"] is False:
                results.add(event, "FAIL", "P1/publisher-path", "governance", "committee §12 publisher gate",
                            {"reader": reader, "region": region, "ready": True}, path, event.raw)
            clock_record = samples[reader].get(approval["sample_seq"])
            history = [row[1:] for row in sightings[reader] if row[0] < event.row["seq"]]
            if clock_record is None or clock_record[0] >= event.row["seq"] or not history:
                results.add(event, "INCONCLUSIVE", "T03/release-clock", "governance", "committee §12 actual inputs",
                            f"{reader} clock and contiguous finalized PELG", None, event.raw)
                continue
            _, clock = clock_record
            if not motion(history, approval["local_us"], clock["uncertainty_us"]) or (
                    not event.tick < clock["lease_end_tick_us"] or abs(approval["local_us"] - event.tick) > 1_000):
                results.add(event, "FAIL", "T03/release-clock", "governance", "committee §12 stable fresh ordering",
                            f"{reader} fresh 3-point sequence at release", approval, event.raw)
            else:
                results.ok(event, "T03/release-clock", "governance")
            # A supported closed-queue witness carries the inputs to the frozen M5 envelope.
            # Claims with unbound pending work stay outside this subcheck.
            if "closed_queue_budget" in approval:
                budget = approval["closed_queue_budget"]
                fields = ("lower_us", "upper_us", "ready_us", "g_max", "inbox_max", "d_height", "d_origin", "window")
                if any(not uint(budget[key]) for key in fields) or budget["window"] == 0:
                    raise ValueError("invalid closed-queue advance budget")
                upper_block = budget["upper_us"] // (2 * SECOND)
                epoch = max(0, upper_block - budget["window"] + 1)
                d_max = (max(budget["d_height"], budget["inbox_max"], 2 * epoch - 10)
                         + max(0, epoch - budget["d_origin"]) + 1)
                guard = max(d_max, budget["g_max"], budget["inbox_max"])
                expected = target_height(budget["lower_us"], budget["upper_us"], guard, budget["ready_us"])
                if expected != release["target_height"]:
                    results.add(event, "FAIL", "T04/target-arithmetic", "governance",
                                "minimum height claimed by closed-queue budget",
                                {"height": expected, "h_guard": guard}, release["target_height"], event.raw)
                else:
                    results.ok(event, "T04/target-arithmetic", "governance")
