"""Read the G1 frame tape and its indexed worker root bodies without locating unindexed ledgers."""

import re
import struct

from common import Rejected, digest, hex_bytes, json_value, need
from evidence import uint

FRAME_LIMIT = 1_048_576
ROOT_LIMIT = 16 * 1024 * 1024
ROOT_CODEC = "I1b/root-step-record/v1"


def frames(tape):
    records = {}
    at = 0
    while at < len(tape.raw):
        header = tape.loc(at, min(9, len(tape.raw) - at))
        need(len(tape.raw) - at >= 9, "truncated native frame header", header)
        direction, pid, length = struct.unpack_from(">BII", tape.raw, at)
        offset, end = at + 9, at + 9 + length
        need(direction in (0, 1) and pid < 15 and 0 < length <= FRAME_LIMIT and end <= len(tape.raw),
             "native frame header role/pid/length", header)
        records[offset] = (direction, pid, tape.raw[offset:end])
        at = end
    return records


def _frame_event(event, tape, tape_path, slots, proto, wire, run):
    row, data, raw = event["row"], event["data"], event["raw"]
    loc = raw.loc(trace_seq=row["seq"])
    direction = 0 if row["kind"] == "Grant" else 1
    kind = ("Grant", "Ack")[direction]
    detail, pid = data["detail"], data["pid"]
    pointer = detail["native_frame"]
    offset, length = pointer["offset"], pointer["length"]
    need(uint(offset) and uint(length) and uint(pid) and uint(data["causal_event_id"])
         and pointer["path"] == tape_path and pointer["version"] == 1 and type(pointer["version"]) is int
         and pointer["codec"] == "rotation.native.v1/" + kind and row["recipient"] == f"worker-{pid}",
         "native frame pointer role/recipient", loc)
    slot = slots.pop(offset, None)
    need(slot is not None and (slot[0], slot[1], len(slot[2])) == (direction, pid, length),
         "native frame pointer must match a unique payload boundary/role/pid/length", loc)
    payload = slot[2]
    frame_loc = tape.loc(offset, length, trace_seq=row["seq"], payload_sha256=digest(payload))
    try:
        obj = proto.decode(kind, payload)
    except (AssertionError, IndexError, TypeError, ValueError, KeyError) as error:
        raise Rejected(f"native {kind} protobuf: {error}", frame_loc) from error
    binding = obj["binding"]
    native_event, step = obj["event_id"], obj["logical_step_id"]
    need(binding is not None and binding["schema_version"] == 1 and binding["worker_id"] == pid
         and binding["member_id"] == pid % 5 and binding["incarnation"] > 0 and hex_bytes(binding["run_id"], 32).hex() == run
         and uint(detail["logical_step_id"]) and uint(pointer["event_id"])
         and native_event == pointer["event_id"] > 0 and step == detail["logical_step_id"] > 0,
         "decoded native binding/event/logical step", loc)
    cid = hex_bytes(pointer["cid"], 32)
    grant_hash = hex_bytes(obj["grant_hash"], 32)
    if direction == 0:
        inp = obj["input"]["kind"]
        fields, = inp.values()
        need("cid" not in fields or hex_bytes(fields["cid"], 32) == cid,
             "Grant input cid differs from trace native frame cid", loc)
        need(inp == detail["input"] and obj["tick_us"] == row["delivered_us"]
             and hex_bytes(binding["config_hash"], 32).hex() == pointer["native_config_hash"]
             and grant_hash == hex_bytes(detail["grant_hash"], 32) == wire.h("I1b/fresh-grant/v1", wire.only_variants(payload, {8})),
             "Grant trace input/time/config/hash binding", loc)
    else:
        need(obj["status"] in (1, 2) and obj["recovery_receipt"] is None
             and hex_bytes(obj["logical_ack_hash"], 32) == wire.h("I1b/fresh-ack/v1", wire.only_variants(payload, {11, 12})),
             "Ack status or logical Ack hash", frame_loc)
    key = pid, native_event, step, cid, grant_hash
    info = {"pid": pid, "native_event_id": native_event, "logical_step": step, "cid": cid.hex(),
            "outer_event_id": row["event_id"], "causal_event_id": data["causal_event_id"], "trace_seq": row["seq"],
            "trace": event["loc"], "detail": loc, "wire_payload": frame_loc}
    return key, (obj, detail, payload, info)


def _ledger_records(blob, wire, role="root-step", *, record_limit=ROOT_LIMIT):
    seq_key = "root_seq" if role == "root-step" else "witness_seq"
    at, seq, previous = 0, 0, bytes(32)
    while at < len(blob.raw):
        seq += 1
        header = blob.loc(at, min(16, len(blob.raw) - at), **{seq_key: seq})
        need(len(blob.raw) - at >= 16, f"truncated {role} record header", header)
        length, complement = struct.unpack_from(">QQ", blob.raw, at)
        end = at + 16 + length
        need(0 < length <= record_limit and complement == (1 << 64) - 1 - length and end + 32 <= len(blob.raw),
             f"{role} record framed length/complement", header)
        payload, checksum = blob.raw[at + 16:end], blob.raw[end:end + 32]
        loc = blob.loc(at, length + 48, **{seq_key: seq})
        need(checksum == wire.h(f"I1b/{role}-record/v1", payload), f"{role} record framed SHA-256", loc)
        row = json_value(payload, loc)
        need(type(row["schema"]) is int and row["schema"] == 1 and type(row["sequence"]) is int and row["sequence"] == seq
             and hex_bytes(row["previous_record_hash"], 32) == previous, f"{role} record sequence/previous digest", loc)
        yield seq, row, checksum, loc
        at, previous = end + 32, checksum


def _join_root(disk, checksum, loc, grant, ack, cid, wire):
    g, _, grant_raw, grant_info = grant
    a, detail, _, ack_info = ack
    pointer = detail["root_step"]
    seq = loc["root_seq"]
    loc = {**loc, "logical_step": a["logical_step_id"], "trace_seq": ack_info["trace_seq"]}
    need(seq == a["durable_step_sequence"] == detail["durable_step_sequence"] == pointer["record"]
         and checksum == hex_bytes(a["durable_step_hash"], 32) == hex_bytes(detail["root_hash"], 32) == hex_bytes(pointer["head"], 32)
         and len(a["effects"]) == detail["effects"], "Ack trace root checksum/record/effect count", ack_info["detail"])
    old_ack = {"recovery_receipt": None, **disk["ack"]}
    need(disk["grant"] == g and old_ack["durable_step_hash"] == [] and {**old_ack, "durable_step_hash": list(checksum)} == a,
         "root Grant/Ack bytes versus decoded frames", loc)
    witness = a["witness_receipt"]
    need(isinstance(witness, dict) and witness == pointer["witness"] and uint(witness["sequence"]) and witness["sequence"] > 0
         and len(hex_bytes(witness["hash"])) == 32, "carried witness receipt/reference mismatch", ack_info["detail"])
    dispatch = disk["m1_dispatch"]
    private = hex_bytes(dispatch["frame"])
    need(hex_bytes(dispatch["cid"], 32) == cid and len(private) >= 37 and private[0] in (0, 1) and private[1:33] == cid,
         "private root dispatch cid/kind", loc)
    end = 37 + int.from_bytes(private[33:37], "big")
    need(end <= len(private) and private[37:end] == grant_raw and bool(private[end:]) == bool(private[0]),
         "private root dispatch embedded Grant/install extent", loc)
    if private[0] == 1:
        need(wire.h("PoC/Force/M1-install/v1", private[end:]) == hex_bytes(dispatch["install_hash"], 32),
             "private root dispatch embedded install digest", loc)
    return {"grant": grant_info, "ack": ack_info, "root_record": loc, "root_record_sha256": checksum.hex(),
            "carried_witness_receipt": {"sequence": witness["sequence"], "hash": bytes(witness["hash"]).hex()}}


def _head(blob, head, identity, role, count, last, wire):
    magic = b"I1SHEAD1" if role == "root-step" else b"I1WHEAD1"
    prefix = magic + struct.pack(">QQ", len(blob.raw), count) + last
    run, cfg, pid = identity
    need(head.raw == prefix + wire.h(f"I1b/{role}-head/v1", run, cfg, pid.to_bytes(4, "big"), prefix),
         f"indexed {role} head extent/sequence/identity", head)
    return head.loc()


def _witness(blob, head, identity, wire):
    count, checksum, cid = 0, bytes(32), None
    receipts = {}
    for count, row, checksum, loc in _ledger_records(blob, wire, "witness"):
        owner = row["identity"]
        need((hex_bytes(owner["run_id"], 32), hex_bytes(owner["config_hash"], 32), owner["worker"]) == identity,
             "indexed witness owner identity", loc)
        if count == 1:
            policy = row["entries"][0]
            scope = policy["value"]["config"]
            need(policy["entry"] == "policy" and (hex_bytes(scope["run_id"], 32), hex_bytes(scope["config_hash"], 32), scope["worker"]) == identity,
                 "indexed witness policy identity", loc)
            cid = hex_bytes(scope["cid"], 32).hex()
        receipts[count] = checksum.hex(), loc
    head_loc = _head(blob, head, identity, "witness", count, checksum, wire) if head is not None else None
    return cid, receipts, {"body": blob.loc(), "head": head_loc, "records": count}


def check_native(tape, tape_path, indexed, events, failure, wire, proto, run):
    need(__debug__, "native protobuf assertions must be enabled")
    root_files = {name: value for name, value in indexed.items() if name.endswith("/root-step")}
    slots = frames(tape)
    frame_count = len(slots)
    grants, acks, roots = {}, {}, {}
    for event in events:
        if event["row"]["kind"] not in ("Grant", "AckCommitted"):
            continue
        key, item = _frame_event(event, tape, tape_path, slots, proto, wire, run)
        is_grant = event["row"]["kind"] == "Grant"
        table = grants if is_grant else acks
        need(key not in table and event["row"]["outcome"] == "COMMITTED", "duplicate or uncommitted native frame trace", item[3]["detail"])
        table[key] = item
        if not is_grant:
            pointer = item[1]["root_step"]
            seq = pointer["record"]
            need(pointer["codec"] == ROOT_CODEC and uint(seq) and seq > 0 and pointer["path"] in root_files
                 and pointer["path"] == f"runtime/worker-{key[0]}/root-step" and (pointer["path"], seq) not in roots,
                 "Ack root record role/path/sequence", item[3]["detail"])
            roots[pointer["path"], seq] = key
    if slots:
        offset = min(slots)
        raise Rejected("native frame lacks a controlled trace role", tape.loc(offset, len(slots[offset][2])))
    for key, item in acks.items():
        need(key in grants and grants[key][0]["binding"] == item[0]["binding"]
             and grants[key][3]["trace_seq"] < item[3]["trace_seq"], "Ack has no preceding matching native Grant", item[3]["detail"])
    unmatched = [value[3] for key, value in grants.items() if key not in acks]
    need(len(unmatched) == int(failure is not None), "native pairing disagrees with the recorded runtime endpoint", tape.loc())
    if failure is not None:
        pending, = unmatched
        need(pending["trace_seq"] == failure["row"]["seq"] - 1
             and pending["wire_payload"]["byte_offset"] + pending["wire_payload"]["byte_length"] == len(tape.raw)
             and failure["data"]["detail"]["reason"].startswith(f"worker {pending['pid']} failed to return Ack:"),
             "unpaired Grant is not the observed failed terminal wait", pending["detail"])
        unmatched = [{**pending, "status": "SENT_NO_OBSERVED_ACK", "durable_state": "UNVERIFIED"}]
    joins, unjoined, counts, checked_files = [], [], [], set()
    for name, body in root_files.items():
        match = re.fullmatch(r"runtime/worker-([0-9]+)/root-step", name)
        need(match is not None, "index row is not a worker root-step body", body)
        count, checksum, identity = 0, bytes(32), None
        records = []
        for seq, disk, checksum, loc in _ledger_records(body, wire):
            count = seq
            key = roots.pop((name, seq), None)
            if key is None:
                unjoined.append(loc)
            else:
                binding = grants[key][0]["binding"]
                owner = hex_bytes(binding["run_id"], 32), hex_bytes(binding["config_hash"], 32), key[0]
                need(identity in (None, owner), "indexed worker root binding changes within one body", loc)
                identity = owner
                records.append(_join_root(disk, checksum, loc, grants[key], acks[key], key[3], wire))
        checked_files.add(name)
        head_name = name + ".head"
        witness_name = name.removesuffix("root-step") + "witness"
        scope = {"pid": int(match[1]), "records": count, "body": body.loc(), "head": None, "witness": None}
        if identity is not None and head_name in indexed:
            scope["head"] = _head(body, indexed[head_name], identity, "root-step", count, checksum, wire)
            checked_files.add(head_name)
        witness_sets = {}
        if identity is not None:
            for source, witness_blob in indexed.items():
                if not re.fullmatch(re.escape(witness_name) + r"(?:-[0-9a-f]{64})?", source):
                    continue
                witness_head = indexed.get(source + ".head")
                cid, witness_records, info = _witness(witness_blob, witness_head, identity, wire)
                need(cid is not None and cid not in witness_sets and source in (witness_name, witness_name + "-" + cid),
                     "indexed witness ledger CID or role", witness_blob)
                witness_sets[cid] = witness_records, info
                checked_files.add(source)
                if witness_head is not None:
                    checked_files.add(source + ".head")
                if source == witness_name:
                    scope["witness"] = info
        if witness_sets:
            scope["witnesses_by_cid"] = {cid: info for cid, (_, info) in witness_sets.items()}
            for record in records:
                receipt = record["carried_witness_receipt"]
                witness_records, _ = witness_sets.get(record["ack"]["cid"], ({}, None))
                witness = witness_records.get(receipt["sequence"])
                need(witness is not None and receipt["hash"] == witness[0],
                     "Ack witness receipt differs from indexed witness ledger", record["ack"]["detail"])
                record["indexed_witness_record"] = witness[1]
        counts.append(scope)
        joins.extend(records)
    need(not roots, "Ack references a root record absent from the supplied body", acks[next(iter(roots.values()))][3]["detail"] if roots else None)
    return {"frames": frame_count, "grants": len(grants), "ack_committed": len(acks), "ack_root_joins": len(joins),
            "roots": counts, "joins": sorted(joins, key=lambda j: j["ack"]["trace_seq"]), "unjoined_indexed_roots": unjoined,
            "other_identity_material_hash_bound_only": [value.loc() for name, value in indexed.items() if name not in checked_files],
            "unpaired_grants": unmatched,
            "native_binding_config_hashes": sorted({hex_bytes(value[0]["binding"]["config_hash"], 32).hex() for value in grants.values()}),
            "final_heads_witness_files_and_hub_release_verified": False}
