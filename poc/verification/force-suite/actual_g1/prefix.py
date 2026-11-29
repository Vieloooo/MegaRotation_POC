"""Shared position, authoritative freeze and native-row checks for the G3 slice."""

from bisect import bisect_right
from dataclasses import dataclass
from importlib.util import module_from_spec, spec_from_file_location
import json
from pathlib import Path
import struct

from common import Missing, Rejected, digest, hex_bytes, json_value, need

VERIFY = Path(__file__).resolve().parents[2]
U64_MAX = (1 << 64) - 1
SOURCES = {
    "wire": ("m1-gfr-replay/wire.py", "fce7673b3171ef6462f0c4b044dd5cdc1804d4e4f237ca97afbda0c61beb6607"),
    "execution": ("derivation/independent_reference.py", "c2d6dbfb9932e516b26680f16e7af7fd5329d5800b31a0f93fe41f13c3f8441d"),
}


def _source(name):
    relative, expected = SOURCES[name]
    path = VERIFY / relative
    need(digest(path.read_bytes()) == expected, f"G3 independent {name} source SHA-256 mismatch")
    spec = spec_from_file_location(f"_fs04_g3_prefix_{name}", path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


WIRE = _source("wire")
EXECUTION = _source("execution")
# Wire tags are distinct, even when both controls occupy public order class zero.
POSITION = {
    "Force": (0, 0, "L1", ("block", "tx", "log")),
    "Resume": (1, 0, "L1", ("block", "tx", "log")),
    "Expire": (2, 1, "Height", ()),
    "SessionEnd": (3, 2, "Session", ("beta", "r")),
    "Espresso": (4, 3, "Espresso", ()),
}


def _u64(value, loc=None):
    need(type(value) is int and 0 <= value <= U64_MAX, "expected unsigned 64-bit integer", loc)
    return value


def _position_fields(position, loc=None):
    need(isinstance(position, dict) and set(position) == {"key_us", "kind", "index"}
         and isinstance(position["kind"], str) and position["kind"] in POSITION, "invalid public position shape or kind", loc)
    tag, group, variant, fields = POSITION[position["kind"]]
    index = position["index"]
    need(isinstance(index, dict) and set(index) == {variant}, "public position uses the wrong index variant", loc)
    value = index[variant]
    if fields:
        need(isinstance(value, dict) and set(value) == set(fields), "incomplete typed public index", loc)
        items = tuple(_u64(value[field], loc) for field in fields)
    else:
        items = (_u64(value, loc),)
    return _u64(position["key_us"], loc), tag, group, items


def encode_position(position, loc=None):
    key, tag, _, items = _position_fields(position, loc)
    return struct.pack(f">HQB{len(items)}Q", 1, key, tag, *items)


def decode_position(value, loc=None):
    """Decode the canonical GFR-POS-1 bytes (or their archived hexadecimal form)."""
    try:
        source = WIRE.canonical(hex_bytes(value), "GFR-POS-1")
        key, tag = source.uint(8), source.uint(1)
        need(tag < len(POSITION), "unknown public position wire tag", loc)
        kind = tuple(POSITION)[tag]
        _, _, variant, fields = POSITION[kind]
        index = {field: source.uint(8) for field in fields} if fields else source.uint(8)
        return source.finish({"kind": kind, "key_us": key, "index": {variant: index}})
    except WIRE.EvidenceError as error:
        raise Rejected(str(error), loc) from error


def position_key(position, loc=None):
    """Sort key only. Use compare_positions for typed equality and L1 conflicts."""
    key, _, group, items = _position_fields(position, loc)
    return key, group, *items


def compare_positions(left, right, loc=None):
    l_key, l_tag, l_group, l_index = _position_fields(left, loc)
    r_key, r_tag, r_group, r_index = _position_fields(right, loc)
    need(not (l_group == r_group == 0 and l_index == r_index and l_tag != r_tag),
         "conflicting Force/Resume kinds at one receipt-local L1 position", loc)
    a, b = (l_key, l_group, *l_index), (r_key, r_group, *r_index)
    return (a > b) - (a < b)


@dataclass(frozen=True)
class Append:
    first: int
    last: int
    cid: str
    target: str
    position: bytes


@dataclass(frozen=True)
class FrozenCut:
    target: int
    previous_height: int
    height: int
    source_seq: int
    record_id: str
    position: bytes
    causal_event_id: int
    tick_us: int
    trace_seq: int
    loc: dict
    appends: tuple
    next_record_trace_seq: int | None = None
    trigger: str = "first_g_covering"
    record_tick_us: int | None = None


def first_covering(events, target, *, genesis_height=0, first_source_seq):
    """Scan through the first covering record; use the next record only to bound the marker.

    This matches archived record IDs. The summary lacks inputs to recompute H3's
    full record digest or to authorize the public transition itself.
    """
    return _replay_cut(events, target, genesis_height, first_source_seq, at_tick=False)


def last_replay_at_tick(events, tick_us, *, genesis_height=0, first_source_seq):
    """Take the last authoritative record of the complete append-only tick prefix."""
    return _replay_cut(events, tick_us, genesis_height, first_source_seq, at_tick=True)


def _replay_cut(events, target, genesis_height, first_source_seq, *, at_tick):
    previous = _u64(genesis_height)
    next_seq = _u64(first_source_seq)
    need(at_tick or _u64(target) > previous, "freeze target must follow genesis")
    _u64(target)
    entries, record_ids, l1_kinds = [], set(), {}
    last_position, last_trace, cut = None, 0, None
    trigger = "at_tick" if at_tick else "first_g_covering"
    next_trace = None
    for event in events:
        row = event["row"]
        if row["kind"] != "GfrReplayRecord":
            continue
        loc = event["loc"]
        trace = _u64(row["seq"], loc)
        if (at_tick and _u64(row["delivered_us"], loc) > target) or (not at_tick and cut is not None):
            need(trace > last_trace, "next replay record does not follow the selected cut", loc)
            next_trace = trace
            break
        data = event["data"]
        detail = data["detail"]
        rec_id = hex_bytes(detail["id"], 32).hex()
        position = detail["position"]
        need(row["outcome"] == "COMMITTED" and trace > last_trace
             and _u64(detail["source_seq"], loc) == next_seq and rec_id not in record_ids,
             "authoritative replay sequence, trace order or record id", loc)
        if detail.get("resume") is not None:
            raise Missing("RESUME reset is outside the append-only frozen-prefix slice")
        _, tag, group, index = _position_fields(position, loc)
        if group == 0:
            need(l1_kinds.setdefault(index, tag) == tag, "conflicting Force/Resume receipt slot across replay records", loc)
        need(last_position is None or compare_positions(last_position, position, loc) < 0,
             "authoritative public positions do not strictly advance", loc)
        encoded = encode_position(position, loc)
        before = previous
        need(isinstance(detail["append"], list), "authoritative Append projection is not an array", loc)
        for item in detail["append"]:
            first, last = _u64(item["first"], loc), _u64(item["last"], loc)
            need(first == previous + 1 and last >= first, "authoritative Append intervals are not continuous", loc)
            entries.append(Append(first, last, hex_bytes(item["cid"], 32).hex(), hex_bytes(item["physical_id"], 32).hex(), encoded))
            previous = last
        if at_tick or before < target <= previous:
            cut = (target, before, previous, next_seq, rec_id, encoded, _u64(data["causal_event_id"], loc),
                   target if at_tick else _u64(row["delivered_us"], loc), trace, loc)
            record_tick = _u64(row["delivered_us"], loc) if at_tick else None
        record_ids.add(rec_id)
        next_seq += 1
        last_position, last_trace = position, trace
    if cut is None:
        detail = f"by tick {target}" if at_tick else f"covers height {target}"
        raise Missing(f"no authoritative recording {detail} in supplied prefix")
    return FrozenCut(*cut, tuple(entries), next_trace, trigger, record_tick)


def verify_frozen_index(archive, cut, marker, marker_line, frozen, genesis_ref):
    """Match the sealed row index and marker to the entire first-covering record."""
    loc, row = marker["loc"], marker["row"]
    need(marker_line.endswith(b"\n") and marker_line.count(b"\n") == 1 and json_value(marker_line, loc) == row,
         "FrozenPrefix locator does not select its one original LF-terminated row", loc)
    need(row["kind"] == "FrozenPrefix" and row["outcome"] == "COMMITTED"
         and _u64(row["seq"], loc) > cut.trace_seq and _u64(row["delivered_us"], loc) == cut.tick_us
         and (cut.next_record_trace_seq is None or row["seq"] < cut.next_record_trace_seq),
         "FrozenPrefix is outside its first-covering public record boundary", loc)
    event_point = {"seq": row["seq"], "tick_us": row["delivered_us"], "event_sha256": digest(marker_line)}
    need(_same_json(event_point, frozen["through"]),
         "FrozenPrefix EventPoint differs from original marker bytes", loc)
    material = archive.ref(row["raw_ref"])
    contents = material.json()
    boundary = contents["boundary"]
    if cut.trigger == "at_tick":
        wave = _u64(boundary["last_processed_wave"], loc)
        processed = _u64(boundary["last_processed_tick_us"], loc)
        expected_boundary = {"trigger": "at_tick", "target_tick_us": cut.target, "last_processed_tick_us": processed,
                             "last_processed_wave": wave, "causal_event_id": _u64(boundary["causal_event_id"], loc)}
        need(cut.record_tick_us <= processed <= cut.tick_us, "FrozenPrefix marker precedes a committed replay record or crosses the requested tick", material)
    else:
        wave = _u64(boundary["wave"], loc)
        expected_boundary = {"trigger": "first_g_covering", "target": cut.target, "previous_height": cut.previous_height,
                             "replay_record_sequence": cut.source_seq, "record_id": list(bytes.fromhex(cut.record_id)),
                             "causal_event_id": cut.causal_event_id, "wave": wave}
    need(_same_json(expected_boundary, boundary),
         "FrozenPrefix marker differs from authoritative whole-Append boundary", material)
    need(contents["rows"] == frozen["rows"] and contents["gpos"] == frozen["gpos"] == cut.position.hex()
         and _u64(contents["height"], loc) == _u64(frozen["height"], loc) == cut.height,
         "FrozenPrefix gpos, rows reference or whole-Append H*", material)
    annex = archive.ref(frozen["rows"])
    refs = annex.json()
    if cut.height and (not cut.appends or cut.appends[0].first != 1):
        raise Missing("authoritative frozen Append prefix from h1 is not supplied")
    need(isinstance(refs, list) and len(refs) == cut.height + 1 and refs[0] == genesis_ref,
         "frozen row index must bind original genesis and exactly the complete H*", annex)
    items = list(archive.index(annex).values())
    verify_append_rows(dict(enumerate(items)), cut)
    return {"height": cut.height, "gpos": cut.position.hex(), "index": annex.loc(), "marker": material.loc(),
            "original_rows": [blob.loc() for blob in items], "declared_wave": wave, "wave_verified": False,
            "unverified": ["no independently bound executor wave for the selected replay record"]}


def verify_append_rows(items, cut):
    """Bind each indexed non-genesis G row to the complete authoritative Append."""
    for append in cut.appends:
        for height in range(append.first, append.last + 1):
            if height not in items:
                raise Missing(f"missing original G row {height} in the authoritative prefix")
            blob = items[height]
            value = blob.json()
            src = value["source"]
            need(_u64(value["height"], blob) == height and value["entry_gpos"] == append.position.hex()
                 and encode_position(value["position"], blob) == append.position
                 and hex_bytes(src["cid"], 32).hex() == append.cid and hex_bytes(src["block_hash"], 32).hex() == append.target,
                 "frozen row does not bind its exact height/public position/Append source", blob)


def padding_metadata(anchor, height, headers, *, l2_slot_us, t_dep_us, t_drift_us, loc=None):
    """Fixed origin from a source-session anchor and a contiguous finalized L1 schedule.

    Headers use the existing L1 reader fields block and timestamp_seconds; their
    provenance/finality and cutoff must be established by the caller.
    """
    timestamps = l1_schedule(headers, loc)
    return padding_at(anchor, height, timestamps, len(timestamps), l2_slot_us=l2_slot_us,
                      t_dep_us=t_dep_us, t_drift_us=t_drift_us, loc=loc)


def l1_schedule(headers, loc=None):
    timestamps = []
    for number, header in enumerate(headers):
        observed = _u64(header["block"], loc)
        if observed > number:
            raise Missing(f"missing contiguous finalized L1 coverage at height {number}")
        stamp = _u64(_u64(header["timestamp_seconds"], loc) * 1_000_000, loc)
        need(observed == number and (not timestamps or stamp > timestamps[-1]),
             "finalized L1 schedule has a duplicate height or nonincreasing timestamp", loc)
        timestamps.append(stamp)
    return tuple(timestamps)


def padding_at(anchor, height, timestamps, visible, *, l2_slot_us, t_dep_us, t_drift_us, loc=None):
    ah = _u64(anchor["block"]["height"], loc)
    ao = _u64(anchor["block"]["origin"], loc)
    at, h = _u64(anchor["timestamp_us"], loc), _u64(height, loc)
    slot, lag, drift = (_u64(x, loc) for x in (l2_slot_us, t_dep_us, t_drift_us))
    need(h > ah and slot > 0, "padding metadata requires a future anchor-relative slot", loc)
    ts = _u64(at + (h - ah) * slot, loc)
    if ao >= visible or timestamps[visible - 1] < ts - lag:
        raise Missing(f"finalized L1 schedule does not cover height {h} or anchor origin {ao}")
    need(timestamps[ao] <= at <= timestamps[ao] + drift, "source anchor violates L1 timestamp/drift bounds", loc)

    def scheduled(time):
        number = bisect_right(timestamps, time - lag, hi=visible) - 1
        if number < 0:
            raise Missing(f"no canonical finalized L1 origin eligible at {time}")
        return number

    sch = scheduled(ts)
    origin = min(ao + h - ah, max(ao, sch))
    prior = ao if h == ah + 1 else min(ao + h - ah - 1, max(ao, scheduled(ts - slot)))
    need(origin - prior in (0, 1) and timestamps[origin] <= ts <= timestamps[origin] + drift,
         "derived padding origin violates continuity/timestamp/drift bounds", loc)
    return {"height": h, "timestamp_us": ts, "origin": origin, "scheduled_origin": sch}


def _same_json(expected, observed):
    return json.dumps(expected, sort_keys=True, separators=(",", ":")) == json.dumps(observed, sort_keys=True, separators=(",", ":"))


def check_native_row(row, metadata, parent, credits, *, physical_body, physical_parent=None, loc=None):
    """Check one G row; None denotes omission in a caller-verified complete physical chain.

    parent is the independently checked previous native state, not the sparse
    physical parent. This function is not an Inbox/DA or D admission verifier.
    """
    if credits is None:
        raise Missing(f"missing original DEP for height {metadata['height']}")
    fields = ("height", "timestamp_us", "origin")
    at = {key: _u64(metadata[key], loc) for key in fields}
    previous = tuple(_u64(parent["state"]["metadata"][key], loc) for key in fields)
    need(previous[0] + 1 == at["height"], "independent native parent does not precede row height", loc)
    root = hex_bytes(parent["native_hash"], 32)
    transfers, transactions, body = [], [], None
    if physical_body is None:
        need(row["physical_digest"] is None, "padding row falsely claims a physical digest", loc)
    else:
        if physical_parent is None:
            raise Missing(f"missing previous sparse physical digest at height {at['height']}")
        try:
            body = WIRE.decode_physical(physical_body, "original sparse physical body")
        except WIRE.EvidenceError as error:
            raise Rejected(str(error), loc) from error
        need({key: body[key] for key in fields} == at and body["parent"] == hex_bytes(physical_parent, 32).hex()
             and row["physical_digest"] is not None and body["physical"] == hex_bytes(row["physical_digest"], 32).hex(),
             "G physical-row digest, sparse physical parent or metadata mismatch", loc)
        transfers = [tuple(tx[key] for key in ("from", "to", "nonce", "amount")) for tx in body["transactions"]]
        transactions = [list(struct.pack(">BBBQQ", 1, *tx)) for tx in transfers]
    result = EXECUTION.execute(previous, parent["state"]["accounts"], root.hex(), tuple(at.values()), credits, transfers)
    pre = result["pre_state_root"]
    need(body is None or body["pre_state_root"] == pre, "original physical pre-root disagrees with independent execution", loc)
    dep = [list(bytes.fromhex(item)) for item in result["dep"]]
    kept = [list(bytes.fromhex(item)) for item in result["kept"]]
    expected = {
        "virtual_block": {"metadata": at, "pre_state_root": list(bytes.fromhex(pre)), "dep": dep, "transactions": transactions},
        "native_block": {"metadata": at, "parent": list(root), "dep": dep, "kept": kept,
                         "post_state_root": list(bytes.fromhex(result["post_state_root"]))},
        "native_hash": list(bytes.fromhex(result["native_hash"])), "state": {"metadata": at, "accounts": result["accounts"]},
    }
    need(_u64(row["height"], loc) == at["height"], "G row height differs from independent execution", loc)
    for key, value in expected.items():
        need(_same_json(value, row[key]), f"G row {key} differs from independent execution", loc)
    return {**expected, "kind": "PHYSICAL" if body is not None else "PADDING", "kept_indices": result["kept_indices"]}
