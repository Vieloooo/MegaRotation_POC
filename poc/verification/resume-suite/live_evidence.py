"""Decode original Hub and signer evidence from a live RESUME archive."""

from dataclasses import dataclass

from archive import decode
from rules import DRIVER_READER

L1_KINDS = {"d_l1_block", "l1_finalized_delivery", "L1FinalizedDelivery"}


def l1_delivery(archive, event):
    """Ground the named wrapper in the actual driver command/reply pair."""
    original = decode(event.raw.raw)
    if "verified_block" in original:
        reader = original["gateway_reader"]
        ids = original["deliver_command"], original["read_command"]
        block, height = original["verified_block"], original["height"]
    else:
        reader, ids, block = original["reader"], original["commands"], original["block"]
        height = int(block["header_and_transactions"]["number"], 16)
    expected = DRIVER_READER.get(event.reader, event.reader)
    if reader != expected:
        raise ValueError(f"v1 reader {event.reader} differs from original gateway {reader}")
    delivered, read = [decode(archive.read(f"runtime/l1/{i:08}-command.json").raw) for i in ids]
    a, b = delivered["command"], read["command"]
    ra, rb = delivered["reply"], read["reply"]
    if (a.get("op") != "deliver" or b.get("op") != "read" or a.get("reader") != reader
            or b.get("reader") != reader or a.get("through_height") != height
            or b.get("query") != {"kind": "block", "height": height}
            or [a["id"], b["id"]] != list(ids) or [ra["id"], rb["id"]] != list(ids)
            or ra["status"] != "ready" or rb["status"] != "ready"
            or ra["finalized_height"] < height or rb["visible_heights"][reader] < height
            or rb["result"]["block"] != block
            or not ra["reference_us"] <= rb["reference_us"] <= event.tick):
        raise ValueError(f"named L1 read does not bind original command pairs {ids}")
    return reader, height, ids, rb["reference_us"]


@dataclass(frozen=True)
class Receipt:
    """A nested original named receipt. seq locates its enclosing committed v1 record."""
    tick: int
    row: dict
    raw: object


def original_observation(archive, observation, event):
    """Return member-local receives backed by the producer's immutable observation."""
    original = observation["delivered_event"]
    if original.get("source") != "live-signer":
        return None, ()
    reader = f"signer{observation['signer_id']}"
    ref = archive.ref(original["raw_ref"])
    wrapper = decode(ref.raw)
    if (wrapper.get("kind") != "live_signer_observation"
            or wrapper["reader"] != reader
            or original["run_id"] != event.row["run_id"]
            or original["recipient"] != DRIVER_READER[reader]
            or original["produced_us"] > original["delivered_us"]
            or original["delivered_us"] > event.tick):
        raise ValueError("original nested signer observation has wrong reader/run/clock")
    delta = []
    for packet in wrapper["input_receipts"]:
        record = decode(archive.ref(packet).raw)
        tick = record["delivery"]["delivered_tick_us"]
        if (record["reader"] != reader or record["kind"] != "received"
                or record["delivery"]["produced_tick_us"] > tick or tick > original["delivered_us"]):
            raise ValueError("nested raw receipt crosses a signer or observation boundary")
        input_ = record["input"]
        if isinstance(input_, list):
            label, *fields = input_
            refs = [(label, value) for value in fields if isinstance(value, dict)
                    and set(value) == {"path", "sha256"}]
        else:
            refs = []
            if input_.get("d"):
                refs.append(("D", input_["d"][4]))
            for key, value in input_.items():
                if isinstance(value, dict) and set(value) == {"path", "sha256"}:
                    refs.append((key, value))
        for label, item in refs:
            blob = archive.ref(item)
            if label == "clock":
                clock = decode(blob.raw)
                sample = clock["sample"]
                if (bytes(sample["run_id"]).hex() != event.row["run_id"]
                        or sample["node"] != 100 + observation["signer_id"]
                        or clock["received_us"] != tick or sample["as_of_tick_us"] > tick
                        or sample["lease_end_tick_us"] <= tick):
                    raise ValueError("actual clock sample belongs to different reader/run or invalid receipt")
            delta.append((label, Receipt(tick, event.row, blob)))
    return (reader, wrapper), delta
