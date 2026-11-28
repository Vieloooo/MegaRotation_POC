"""Fixture inputs for a callback that will drive the real RegionPort/step adapter."""

from itertools import permutations

from oracle.rules import _role_masks, mask_expectation


def _fixture_inputs(u, order):
    masks = _role_masks(u, order)
    replies = tuple(
        (region, tuple(5 * region + member for member in range(5) if mask & (1 << member)))
        for region, mask in zip(order, masks)
    )
    return {
        "role_order": order,
        "incumbent_region": order[0],
        "administrative_mask": 7,
        "installed_mask": 7,
        "probe_rounds": tuple(
            {"round": round_id, "start_us": start, "close_us": start + 300_000, "responding_pids": replies}
            for round_id, start in ((1, 14_000_000), (2, 15_000_000))
        ),
        "public_observation_ticks_us": (14_310_000, 15_310_000, 15_410_000),
        "incumbent_physical_commit_us": 15_200_000 if len(replies[0][1]) >= 4 else 11_000_000,
    }


def run_masks(deliver_case, *, masks=range(1 << 15), order=(0, 1, 2)):
    """Compare callback observations. The frozen callback must supply the actual port evidence."""
    order = tuple(order)
    delivered = matched = 0
    first_difference = None
    for u in masks:
        expected = mask_expectation(u, order)
        observed = deliver_case(_fixture_inputs(u, order))
        delivered += 1
        difference = None
        for field, value in expected.items():
            actual = observed.get(field) if isinstance(observed, dict) else None
            if isinstance(value, tuple) and isinstance(actual, list):
                actual = tuple(actual)
            same = type(actual) is type(value) and actual == value
            if same and isinstance(value, tuple):
                same = all(type(actual_part) is type(expected_part) for actual_part, expected_part in zip(actual, value))
            if not isinstance(observed, dict) or field not in observed or not same:
                difference = {"u": u, "order": order, "field": field, "expected": value, "observed": actual}
                break
        if difference is None:
            matched += 1
        elif first_difference is None:
            first_difference = difference
    return {"callback_cases": delivered, "matched_cases": matched, "first_difference": first_difference}


def reachability_paths():
    """Source-only ledger labels. An empty change list still requires fresh rounds."""
    for source in range(8):
        for target in range(8):
            changes = tuple(region for region in range(3) if (source ^ target) & (1 << region))
            yield source, target, "atomic", changes
            for order in permutations(changes):
                yield source, target, "ordered", order
