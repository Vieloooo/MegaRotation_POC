"""Bind the six wall-pair projections and pause witness to original source bytes."""

from itertools import zip_longest

from archive import HASH, decode, digest, uint
from replay import NATIVE, PROTO

STREAMS = ("frames", "controls", "batches", "g_rows", "d_rows", "fault_receipts")
EVENT_REFS = ("raw_ref", "committed_ack_ref", "outcome_ref")
FAULT_REFS = ("operations_ref", "hit_ref", "before_after_ref")


def rows(blob):
    for index, line in enumerate(blob.raw.splitlines(), 1):
        yield index, decode(line)


def verify_pause(archive, paused, receipt, events, case):
    witness = decode(receipt.raw)
    scheduled = paused["wall_pause"]
    first = next(((i,r) for i,r in rows(events) if r["kind"] == "native_grant"
                  and r["outcome"] == "COMMITTED"), None)
    if first is None:
        case.check(None, "pair/pause-wire", "pair", "original first Grant", "committed native_grant", None,
                   events.loc())
        return
    index, early = first
    witness_ref = witness.get("grant_ref")
    if witness_ref is None:
        case.check(None, "pair/pause-wire", "pair", "original first Grant", early["raw_ref"], None, receipt.loc())
        return
    raw = archive.ref(witness_ref)
    grant = PROTO.decode("Grant", raw.raw)
    claimed = witness.get("grant_hash")
    expected = NATIVE.h("I1b/fresh-grant/v1", NATIVE.only_variants(raw.raw, {8})).hex()
    pid, step, event_id, tick = (grant["binding"]["worker_id"],grant["logical_step_id"],
                                 grant["event_id"],grant["tick_us"])
    valid = (type(witness.get("schema_version")) is int and witness["schema_version"] == 1
             and scheduled == {"duration_us":650_000,"grant_boundary":"before-first-controlled-grant"}
             and all(witness.get(key) == value for key,value in scheduled.items())
             and uint(witness.get("elapsed_us")) and witness["elapsed_us"] >= 650_000
             and witness["run_id"] == paused["run_id"] == early["run_id"] == bytes(grant["binding"]["run_id"]).hex()
             and early["raw_ref"] == witness_ref and early["recipient"] == f"worker-{pid}"
             and early["delivery"]["event_id"] == witness["event_id"] == event_id
             and early["delivery"]["produced_tick_us"] == witness["tick_us"] == tick
             and 0 <= pid < 15 and witness["pid"] == pid and witness["logical_step_id"] == step == 1
             and isinstance(claimed,str) and HASH.fullmatch(claimed) and claimed == expected == bytes(grant["grant_hash"]).hex())
    case.check(valid, "pair/pause-wire", "pair", "actual 650 ms pause before original first Grant",
               {"event_id":event_id,"pid":pid,"step":step,"tick_us":tick,"hash":expected},
               witness, events.loc(f"line {index}"), tick)
    ack_source = next(((i,r) for i,r in rows(events) if i > index and r["kind"] == "native_ack"
                       and r["outcome"] == "COMMITTED" and r["delivery"]["event_id"] == event_id), None)
    if ack_source is None:
        case.check(None, "pair/pause-ack", "pair", "committed Ack following the paused Grant",
                   expected, None, events.loc(f"line {index}"), tick)
        return
    line, original = ack_source
    ack_blob = archive.ref(original["raw_ref"])
    ack = PROTO.decode("Ack", ack_blob.raw)
    bound = (ack["binding"] == grant["binding"] and ack["logical_step_id"] == step and ack["event_id"] == event_id
             and ack["grant_hash"] == grant["grant_hash"] and original["producer"] == f"worker-{pid}"
             and bytes(ack["logical_ack_hash"]) == NATIVE.h(
                 "I1b/fresh-ack/v1",NATIVE.only_variants(ack_blob.raw,{11,12})))
    case.check(bound, "pair/pause-ack", "pair", "original Ack of the same actual Grant",
               raw.loc(), ack_blob.loc(), events.loc(f"line {line}"), tick)


def event_lane(archive, row):
    kind = row["kind"]
    if kind in {"native_grant","native_ack"}:
        return "frames"
    if kind.startswith("control_") or kind in {"governance_release","l1_reconcile"}:
        return "controls"
    if kind.startswith(("batch_","inbox_")):
        return "batches"
    if kind == "l1_transaction":
        scope = decode(archive.ref(row["raw_ref"]).raw)["lane"]
        return {"governance":"controls","batch":"batches"}[scope]
    if kind in {"g_append","g_replace","gfr_resume","g_commit"}:
        return "g_rows"
    if kind == "d_snapshot":
        return "d_rows"
    return None


def project(archive, row, fields, seen):
    normalized = row.copy()
    for field in fields:
        locator = row[field]
        if locator is None:
            continue
        key = locator["path"],locator["sha256"]
        if key not in seen:
            seen.add((archive.ref(locator).relative,locator["sha256"]))
        normalized[field] = locator["sha256"]
    return normalized


def verify_streams(archive, manifest, case, label, *, required=True):
    event_blob = archive.ref(manifest["events"])
    sources = manifest.get("pair_streams", {})
    content = {name:archive.ref(sources[name]) for name in STREAMS if sources.get(name)}
    observers = {name:rows(source) for name,source in content.items() if name != "frames"}
    frame_wire = NATIVE.frames(content["frames"].path) if "frames" in content else None
    seen, opened, stopped, d_readers = set(), set(), set(), set()
    for index, event in rows(event_blob):
        if event["outcome"] != "COMMITTED":
            continue
        lane = event_lane(archive,event)
        if lane is None or lane not in content or lane in stopped:
            continue
        opened.add(lane)
        if lane == "d_rows":
            d_readers.add(event["recipient"])
        if lane == "frames":
            direction = int(event["kind"] == "native_ack")
            endpoint = event["producer"] if direction else event["recipient"]
            expected = direction,int(endpoint.removeprefix("worker-")),event["raw_ref"]["sha256"]
            frame = next(frame_wire,None)
            actual = (frame[0],frame[1],digest(frame[2])) if frame else None
        else:
            expected = project(archive,event,EVENT_REFS,seen)
            line = next(observers[lane],None)
            actual = line[1] if line else None
        if expected != actual:
            case.check(False, f"pair/{label}/{lane}-original", "pair", "projection of the original committed record",
                       expected, actual, event_blob.loc(f"line {index}"))
            stopped.add(lane)
    if "fault_receipts" in content and manifest.get("fault_receipts"):
        fault = archive.ref(manifest["fault_receipts"])
        for left,right in zip_longest(rows(fault),observers["fault_receipts"]):
            expected = None if left is None else project(archive,left[1],FAULT_REFS,seen)
            actual = None if right is None else right[1]
            if expected != actual:
                case.check(False, f"pair/{label}/fault_receipts-original", "pair", "projection of original fault receipt",
                           expected, actual, fault.loc(f"line {(left or right)[0]}"))
                stopped.add("fault_receipts")
                break
            opened.add("fault_receipts")
    for lane in STREAMS:
        if not required and lane not in content:
            continue
        if lane in stopped:
            continue
        source = content.get(lane)
        if lane not in opened or (lane == "d_rows" and not {"d_a","d_b"} <= d_readers):
            case.check(None, f"pair/{label}/{lane}-original", "pair", "nonempty source-bound stream",
                       lane, None, source.loc() if source else event_blob.loc())
        else:
            more = next(frame_wire,None) if lane == "frames" else next(observers[lane],None)
            case.check(more is None, f"pair/{label}/{lane}-original", "pair", "entire original projection",
                       "no extra rows", "trailing projected row" if more else None, source.loc())
