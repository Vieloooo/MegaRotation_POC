#!/usr/bin/env python3
"""Independent v11 rules examples. Run with Python 3.10+ and no dependencies.

This is a specification oracle for finite synthetic traces. It does not run
Simplex, execute EVM bytecode, or import an implementation from the repository.
Schedule and event keys are integer microseconds. The resource, eligibility,
cryptographic, complete-read and service premises marked by each fixture are
assumed rather than exercised by the oracle.
"""

from dataclasses import dataclass, replace
from fractions import Fraction
from hashlib import sha256
from itertools import permutations, product
from json import dumps
from math import ceil


MS = 1_000
SECOND = 1_000 * MS
STEP = 10 * MS
SLOTS = SECOND // STEP
DELTA = 50 * MS
SPREAD = 2 * DELTA
BUILD_TO_RECEIPT = 20 * MS
LAG = 150 * MS
AHEAD = 120 * MS
PHYSICAL_LAG = 120 * MS
PHYSICAL_AHEAD = 100 * MS
RECEIPT_TO_FINAL = 30 * MS


def dep(height):
    """Stand-in for the deterministic forced input at one native height."""
    attributes = (f"attributes:{height}",)
    if origin(height) == origin(height - 1):
        return attributes
    return attributes + (f"deposits:{origin(height)}",)


def origin(height):
    """Fixture origin advances by one every other native height."""
    return 3_000 + (height + 1) // 2


@dataclass(frozen=True)
class PhysicalMini:
    """Regional mini input. DEP is not a field of the physical object."""

    position: int
    kind: str
    declared_origin: int
    ordinary: tuple[str, ...] = ()

    @property
    def height(self):
        return self.position // SLOTS


def physical(position, kind, ordinary=()):
    return PhysicalMini(position, kind, origin(position // SLOTS), ordinary)


@dataclass(frozen=True)
class VirtualMini:
    """Projected virtual step, with DEP supplied by the execution context."""

    position: int
    kind: str
    forced: tuple[str, ...]
    ordinary: tuple[str, ...] = ()

    @property
    def height(self):
        return self.position // SLOTS


@dataclass(frozen=True)
class EvmBlock:
    height: int
    minis: tuple[VirtualMini, ...]

    @property
    def slots(self):
        actual = {mini.position: mini for mini in self.minis}
        begin = self.height * SLOTS
        return tuple(actual.get(position) for position in range(begin, begin + SLOTS))

    @property
    def transactions(self):
        return tuple(tx for mini in self.minis for tx in mini.forced + mini.ordinary)


def project(anchor_height, decided_minis):
    """Project only through the last closed segment of a decided mini prefix."""
    blocks = []
    open_segment = []
    last_seal_height = anchor_height
    previous_position = (anchor_height + 1) * SLOTS - 1

    for mini in decided_minis:
        if mini.position <= previous_position or mini.kind not in {"Plain", "Sealed"}:
            raise ValueError("invalid actual mini ordering or kind")
        if mini.kind == "Plain" and mini.position % SLOTS == SLOTS - 1:
            raise ValueError("Plain uses the reserved last position")
        previous_position = mini.position
        if mini.height <= last_seal_height:
            raise ValueError("extension of an already closed EVM height")
        if open_segment and mini.height != open_segment[0].height:
            raise ValueError("extension across an open EVM height")
        if mini.declared_origin != origin(mini.height):
            raise ValueError("declared origin differs from this context")
        forced = () if open_segment else dep(mini.height)
        open_segment.append(VirtualMini(mini.position, mini.kind, forced, mini.ordinary))

        if mini.kind == "Sealed":
            for missing in range(last_seal_height + 1, mini.height):
                # These fixtures use the first coordinate as a synthetic
                # representative. It has no regional vote or proof.
                representative = VirtualMini(missing * SLOTS, "Padding", dep(missing))
                blocks.append(EvmBlock(missing, (representative,)))
            blocks.append(EvmBlock(mini.height, tuple(open_segment)))
            last_seal_height = mini.height
            open_segment.clear()

    return tuple(blocks)


def expect_invalid_prefix(minis):
    try:
        project(0, minis)
    except ValueError:
        return
    raise AssertionError("invalid prefix projected successfully")


def check_dep_and_projection():
    first = physical(123, "Plain", ("a",))
    last = physical(199, "Sealed", ("b",))
    later = physical(550, "Sealed", ("c",))

    assert project(0, [first]) == ()
    sealed_prefix = project(0, [first, last])
    assert len(sealed_prefix) == 1
    segment = sealed_prefix[0]
    assert segment.slots[:23] == (None,) * 23
    assert segment.slots[23] == VirtualMini(123, "Plain", dep(1), ("a",))
    assert segment.slots[99] == VirtualMini(199, "Sealed", (), ("b",))
    assert segment.slots[24:99] == (None,) * 75
    assert segment.transactions == dep(1) + ("a", "b")
    assert project(0, [first, last, physical(350, "Plain")]) == sealed_prefix

    trace = [first, last, later]
    projected = project(0, trace)
    for length in range(len(trace) + 1):
        prefix = project(0, trace[:length])
        assert projected[:len(prefix)] == prefix
    assert [block.height for block in projected] == [1, 2, 3, 4, 5]
    for padding in projected[1:-1]:
        expected = VirtualMini(padding.height * SLOTS, "Padding", dep(padding.height))
        assert padding.minis == (expected,)
        assert padding.slots[1:] == (None,) * 99
        assert padding.transactions == dep(padding.height)
    assert projected[-1].minis == (VirtualMini(550, "Sealed", dep(5), ("c",)),)
    assert projected[-1].transactions == dep(5) + ("c",)
    assert [tx for block in projected for tx in block.transactions if tx.startswith("deposits:")] == [
        "deposits:3001", "deposits:3002", "deposits:3003"
    ]

    expect_invalid_prefix([first, physical(199, "Plain")])
    expect_invalid_prefix([first, physical(350, "Sealed")])
    expect_invalid_prefix([first, last, physical(198, "Plain")])
    expect_invalid_prefix([first, physical(195, "Sealed"), physical(198, "Plain")])
    print("PASS DEP once at first actual mini, empty slots, single Sealed, whole-height padding, prefix projection")


def demo_hash(*fields):
    return sha256(dumps(fields, separators=(",", ":")).encode()).hexdigest()


def demo_seal_value(mini, evm_hash):
    return demo_hash("SEAL11", "cid-fixture", mini.position, mini.declared_origin, mini.ordinary, evm_hash)


def check_wrong_origin():
    good = physical(150, "Sealed", ("a",))
    bad = replace(good, declared_origin=origin(good.height) + 1)
    projected = project(0, [good])[0]
    evm_hash = demo_hash(good.height, origin(good.height), projected.transactions)
    good_z, bad_z = demo_seal_value(good, evm_hash), demo_seal_value(bad, evm_hash)
    assert good_z != bad_z
    # A proposer can make z self-consistent with the wrong claimed os and the
    # correct native hash. Checking z and the reexecuted hash alone misses it.
    assert demo_seal_value(bad, evm_hash) == bad_z
    expect_invalid_prefix([bad])
    print("PASS Sealed rejects incorrect declared origin despite a self-consistent commitment")


def bounds(producer_read):
    return (
        producer_read - LAG + SPREAD + BUILD_TO_RECEIPT,
        producer_read + AHEAD - SPREAD,
    )


def within_outer(value, receipt, lag, ahead):
    return receipt - lag <= value <= receipt + ahead


def select_grid(producer_read, parent_position):
    lower, upper = bounds(producer_read)
    first_grid_at_or_above_lower = -((-lower) // STEP)
    position = max(parent_position + 1, first_grid_at_or_above_lower)
    return position * STEP if position * STEP <= upper else None


def approve_seal(receipt, now, slot, gate, stop, ready):
    if receipt >= stop or not within_outer(slot, receipt, LAG, AHEAD):
        return "REJECT"
    if now >= stop:
        return "STOP"
    if not ready or now < gate:
        return "WAIT"
    return "APPROVE"


def check_time():
    for phase, leader_offset, voter_offset, propagation in product(
        range(STEP), (-DELTA, DELTA), (-DELTA, DELTA), (0, BUILD_TO_RECEIPT)
    ):
        build_at = SECOND + phase
        producer = build_at + leader_offset
        receipt = build_at + propagation + voter_offset
        lo, hi = bounds(producer)
        for endpoint in (lo, hi):
            assert within_outer(endpoint, receipt, LAG, AHEAD)

    assert bounds(430 * MS) == (400 * MS, 450 * MS)
    assert select_grid(430 * MS, 40) == 410 * MS
    assert select_grid(467 * MS, 40) == 440 * MS
    assert select_grid(380 * MS, 40) is None

    r, receipt, f = 440 * MS, 390 * MS, 465 * MS
    checks = (
        (410 * MS, LAG, AHEAD, (-200, 170), (-230, 170), (-30, -55)),
        (432 * MS, PHYSICAL_LAG, PHYSICAL_AHEAD, (-170, 150), (-200, 150), (-8, -33)),
    )
    assert abs(receipt - r) == DELTA and 0 <= f - r <= RECEIPT_TO_FINAL
    for value, lag, ahead, at_receipt, at_final, observed in checks:
        assert within_outer(value, receipt, lag, ahead)
        assert within_outer(receipt - lag, receipt, lag, ahead)
        assert within_outer(receipt + ahead, receipt, lag, ahead)
        assert not within_outer(receipt - lag - 1, receipt, lag, ahead)
        assert not within_outer(receipt + ahead + 1, receipt, lag, ahead)
        assert (-(lag + DELTA), ahead + DELTA) == tuple(ms * MS for ms in at_receipt)
        assert (-(lag + DELTA + RECEIPT_TO_FINAL), ahead + DELTA) == tuple(
            ms * MS for ms in at_final
        )
        assert (value - r, value - f) == tuple(ms * MS for ms in observed)
        for skew, position, duration in product(
            (-DELTA, DELTA), (-lag, ahead), (0, RECEIPT_TO_FINAL)
        ):
            field_minus_final = skew + position - duration
            assert at_final[0] * MS <= field_minus_final <= at_final[1] * MS

    old_slot = 10_990 * MS
    seal_gate = 10_960 * MS
    assert bounds(seal_gate)[1] < old_slot
    assert bounds(10_970 * MS)[1] == old_slot
    assert bounds(11_020 * MS)[0] == old_slot
    assert bounds(11_021 * MS)[0] > old_slot
    first_receipt, stop = 10_945 * MS, 12_000 * MS
    assert approve_seal(first_receipt, seal_gate - 1, old_slot, seal_gate, stop, True) == "WAIT"
    assert approve_seal(first_receipt, seal_gate, old_slot, seal_gate, stop, True) == "APPROVE"
    assert approve_seal(first_receipt, 11_100 * MS, old_slot, seal_gate, stop, False) == "WAIT"
    assert approve_seal(first_receipt, 11_100 * MS, old_slot, seal_gate, stop, True) == "APPROVE"
    assert approve_seal(first_receipt, stop, old_slot, seal_gate, stop, True) == "STOP"
    too_early = old_slot - AHEAD - 1
    assert approve_seal(too_early, seal_gate, old_slot, seal_gate, stop, True) == "REJECT"
    print("PASS 50/100 ms clocks, inner/outer endpoints, proposal grid, same-witness final bounds, reserved Seal slot")


def complete_key(proof_key, body_keys):
    if proof_key is None or any(key is None for key in body_keys):
        return None
    return max((proof_key, *body_keys))


def selected_anchor(session_stop, grace, proof_key, body_keys, watermark):
    """Assume eligible context, state inputs, and unexpired required heights."""
    cutoff = session_stop + grace
    key = complete_key(proof_key, body_keys)
    if key is not None and key < cutoff and key <= watermark:
        return 32_410
    if watermark >= cutoff:
        return 32_409
    return None


def minimum_grace(margins, target):
    # Keep offered but incomplete publications in the denominator.
    required = ceil(target * len(margins))
    complete = sorted(margin for margin in margins if margin is not None)
    if len(complete) < required:
        return None
    # Grace is positive, and equality in the cutoff test fails.
    return max(1, complete[required - 1] + 1)


def check_handoff():
    session_stop = (9 * 3_600 + 11) * SECOND
    public = session_stop + 79 * SECOND
    watermark = session_stop + 120 * SECOND
    for grace_s, expected in ((48, 32_409), (78, 32_409), (79, 32_409), (80, 32_410), (120, 32_410)):
        assert selected_anchor(
            session_stop, grace_s * SECOND, public - 1, [public - 5, public], watermark
        ) == expected
    assert selected_anchor(session_stop, 120 * SECOND, public, [None], public) is None
    assert selected_anchor(session_stop, 120 * SECOND, public, [None], watermark) == 32_409
    assert selected_anchor(
        session_stop, 79 * SECOND, public - 1, [public - 2, public - 1], public
    ) == 32_410

    # Public category priorities from v10 09. A required body arriving at the
    # cutoff cannot make its earlier certificate a timely complete result.
    at_cutoff = [
        (public - 1, 3, "proof"),
        (public, 3, "last body"),
        (public, 2, "SessionEnd"),
        (public, 0, "Force"),
    ]
    for arrival in permutations(at_cutoff):
        assert [event[2] for event in sorted(arrival)] == [
            "proof", "Force", "SessionEnd", "last body"
        ]

    # A correct successor later seals 32491. In this fixture, the preceding
    # eighty native heights are covered by empty-ordinary-tx EVM padding.
    old_global = (32_409,)
    excluded_work = tuple(range(32_411, 32_491))
    new_block = physical(32_491 * SLOTS + 20, "Sealed", ("selected-cid",))
    replacement = project(32_410, [new_block])
    assert tuple(block.height for block in replacement[:-1]) == excluded_work
    assert len(excluded_work) == 80
    assert all(block.transactions == dep(block.height) for block in replacement[:-1])
    assert (old_global + (32_410,))[:len(old_global)] == old_global

    margins = [delay * SECOND for delay in range(1, 10)] + [None]
    p90 = minimum_grace(margins, Fraction(9, 10))
    assert p90 == 9 * SECOND + 1
    assert sum(key is not None and key < p90 for key in margins) == 9
    assert sum(key is not None and key < p90 - 1 for key in margins) == 8
    assert minimum_grace(margins, Fraction(1, 1)) is None

    t_pub, t_e, delta_ts = 2 * SECOND, 30 * SECOND, 15 * SECOND
    strict_bound = t_pub + t_e + delta_ts + DELTA
    assert strict_bound == 47 * SECOND + 50 * MS
    latest_timely_public_key = session_stop + strict_bound
    assert not latest_timely_public_key < session_stop + strict_bound
    assert latest_timely_public_key < session_stop + strict_bound + 1
    assert public - (t_pub + t_e + delta_ts) == session_stop + 32 * SECOND
    print("PASS 1b short/equal/long grace, first complete publication, same-key order, P90 miss, 2 s PUB boundary")


def candidate_acceptance(publication, selection, espresso_events):
    """Assume no expiry or missing inputs and aligned event keys/real times."""
    return next((event for event in espresso_events if event >= max(publication, selection)), None)


def check_candidate_delay():
    finalized, pack, pub, espresso, replay = (1, 1, 2, 1, 1)
    publication = finalized + pack + pub + espresso
    selected_context_bound = publication + replay
    # The candidate is complete and read at 5. The prior duty still holds until
    # SessionEnd at 120, and the next eligible Espresso event is at 121.
    events = (publication, 121)
    assert candidate_acceptance(publication, 120, events) == 121
    assert 121 > selected_context_bound
    assert candidate_acceptance(publication, 0, events) == publication
    assert publication <= selected_context_bound
    print("PASS a cached candidate waiting for parent selection exceeds the selected-context fast-path bound")


if __name__ == "__main__":
    check_dep_and_projection()
    check_wrong_origin()
    check_time()
    check_handoff()
    check_candidate_delay()
    print("All synthetic rule checks passed. This is not implementation verification.")
