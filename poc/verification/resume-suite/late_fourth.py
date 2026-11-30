"""Locate the original native proposal for the delayed quorum's first Final."""

from prefixes import hex_value
from replay import NATIVE, PROTO, WIRE, h3rs


def proposal_slot(events, final, height, first_enter):
    source = next((event for event in events if event.row["seq"]==final["seq"]),None)
    if source is None or source.raw is None:
        return None
    _,body,proof,_ = h3rs(source.raw.raw,source.raw.relative)
    physical = WIRE.decode_physical(body,source.raw.relative)
    if physical["height"]!=height:
        raise ValueError("first Final body has a different physical height")
    cursor = 0
    for _ in range(3):
        _,cursor = NATIVE.varint(proof,cursor)
    subject = proof[:cursor+32]
    grants, work = {}, {}
    workers = {f"worker-{pid}" for pid in range(10,15)}
    for event in events:
        seq = event.row["seq"]
        if seq<=first_enter["seq"]:
            continue
        if seq>=final["seq"]:
            break
        if event.raw is None or event.row["outcome"]!="COMMITTED":
            continue
        kind = event.row["kind"]
        if kind=="native_grant" and event.row["recipient"] in workers:
            grant = PROTO.decode("Grant",event.raw.raw)
            completion = grant["input"]["kind"].get("WorkCompleted")
            if completion and completion["kind"]==1:
                grants[(grant["binding"]["worker_id"],grant["event_id"])] = event,grant,completion
        if kind!="native_ack" or event.row["producer"] not in workers:
            continue
        ack = PROTO.decode("Ack",event.raw.raw)
        pid = ack["binding"]["worker_id"]
        for effect in ack["effects"]:
            offered = effect["kind"].get("Work")
            if offered and offered["kind"]==1:
                work[(pid,bytes(offered["operation_id"]))] = event,offered
            sign = effect["kind"].get("Sign")
            if (sign is None or sign["kind"]!=1 or sign["action"]!=1 or bytes(sign["subject_bytes"])!=subject
                    or (pid,ack["event_id"]) not in grants):
                continue
            grant_event,grant,completion = grants[(pid,ack["event_id"])]
            original = work.get((pid,bytes(completion["operation_id"])))
            if (original is None or original[1]!=completion or sign["cid"]!=completion["cid"]
                    or original[0].row["seq"]>=grant_event.row["seq"]
                    or ack["grant_hash"]!=grant["grant_hash"] or sign["grant_id"]!=grant["logical_step_id"]):
                raise ValueError("first physical proposal lacks its original Work and completed Grant")
            return {"pid":pid,"height":height,"physical_hash":physical["physical"],
                    "cid":hex_value(sign["cid"]),"tick_us":event.tick,"local_time_us":sign["local_time_us"],
                    "work":original[0].raw.loc(),"grant":grant_event.raw.loc(),"ack":event.raw.loc()}
    return None
