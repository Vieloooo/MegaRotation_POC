"""Source arithmetic for the frozen P2 fixture (F1 §§2–3, C2 §§4–8)."""

U64_MAX = (1 << 64) - 1
SECOND_US = 1_000_000


def _u64(value):
    if type(value) is not int or not 0 <= value <= U64_MAX:
        raise ValueError("expected a u64 integer")
    return value


def _role_masks(u, order):
    if _u64(u) >= 1 << 15:
        raise ValueError("expected a 15-bit identity mask")
    if len(order) != 3 or any(type(region) is not int for region in order) or set(order) != {0, 1, 2}:
        raise ValueError("expected a permutation of physical regions 0–2")
    return tuple((u >> (5 * role)) & 31 for role in range(3))


def mask_expectation(u, order=(0, 1, 2)):
    """Classify two complete rounds of the base fixture, in A/B/C role order."""
    counts = tuple(mask.bit_count() for mask in _role_masks(u, order))
    online = tuple(count >= 4 for count in counts)
    candidates = tuple(order[role] for role in (1, 2) if online[role])
    # The fixture independently supplies qualified public production iff A has four replies.
    selected = candidates[0] if candidates and not online[0] else None
    reason = "PROGRESSING" if online[0] else "NO_TARGET" if selected is None else "STALL_ELIGIBLE"
    return {
        "counts": counts,
        "states_after_round1": tuple("ONLINE" if up else "SUSPECT" for up in online),
        "states_after_round2": tuple("ONLINE" if up else "UNREACHABLE" for up in online),
        "candidate_mask": sum(1 << region for region in candidates),
        "selected_region": selected,
        "reason": reason,
        "proposal_count": int(selected is not None),
    }


def _activation_us(inclusion_s):
    return _u64((_u64(inclusion_s) + 10) * SECOND_US)


def _before_cutoff(completion_us, cutoff_us):
    return _u64(completion_us) < _u64(cutoff_us)


def force_budget(latest_inclusion_s, next_missing_h):
    """F1 §3 budget using L1 integer-second inclusion and the first missing L2 height."""
    completion = _u64(_activation_us(latest_inclusion_s) + 6_750_000)
    cutoff = _u64((40 + _u64(next_missing_h)) * SECOND_US)
    return {"cutoff_us": cutoff, "completion_us": completion, "allowed": _before_cutoff(completion, cutoff)}


def submission_budget_valid(budget, now_us):
    """Check delivered commitment timing; its original bytes need separate verification."""
    try:
        now = _u64(now_us)
        as_of = _u64(budget["as_of_tick_us"])
        until = _u64(budget["valid_until_us"])
        broadcast_by = _u64(budget["broadcast_by_us"])
        minimum = _u64(budget["inclusion_min_s"])
        maximum = _u64(budget["inclusion_max_s"])
        _activation_us(maximum)
    except (KeyError, TypeError, ValueError):
        return False
    return as_of <= now < until and now <= broadcast_by and minimum <= maximum


def proposal_recheck(age_us, old_payload, rechecked_payload, broadcast_status):
    """KEEP or ABANDON an unbroadcast reservation, or RECONCILE the original bytes.

    ABANDON requires new IDs for any later proposal. All outcomes retain the old audit record.
    """
    age = _u64(age_us)
    if type(old_payload) is not bytes or type(rechecked_payload) is not bytes:
        raise ValueError("expected canonical payload bytes")
    if broadcast_status in ("UNKNOWN", "BROADCAST"):
        return "RECONCILE"
    if broadcast_status != "UNBROADCAST":
        raise ValueError("unknown broadcast status")
    if age >= SECOND_US or old_payload != rechecked_payload:
        return "ABANDON"
    return "KEEP"
