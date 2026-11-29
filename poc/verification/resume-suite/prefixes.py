"""Verify the original RS03 reader-local chains and optional RS04 projections."""

from archive import decode
from rules import DRIVER_READER


def hex_value(value):
    if isinstance(value, str):
        return bytes.fromhex(value.removeprefix("0x")).hex()
    return bytes(value).hex()


def chain(archive, reference, reader, shape):
    seen, chunks = set(), []
    while reference is not None:
        blob = archive.ref(reference)
        if blob.sha256 in seen:
            raise ValueError(f"cycle in {shape} prefix at {blob.relative}")
        seen.add(blob.sha256)
        value = decode(blob.raw)
        if shape == "D" and not {"reader", "previous", "genesis", "rows"} <= value.keys():
            raise ValueError(f"D prefix substituted with a projection or G object: {blob.relative}")
        if value.get("reader") != reader:
            raise ValueError(f"{shape} prefix belongs to {value.get('reader')!r}, expected {reader!r}: {blob.relative}")
        chunks.append((value, blob))
        reference = value["previous"]
    return reversed(chunks)


def d_rows(archive, reference, reader, genesis=None):
    chunks = list(chain(archive, reference, reader, "D"))
    if not chunks:
        raise FileNotFoundError(f"reader {reader} original D chain")
    starting = chunks[0][0]["genesis"]
    if starting is None:
        raise FileNotFoundError(f"reader {reader} original D genesis")
    if genesis is not None and starting != genesis:
        raise ValueError("D chain starts from a different original genesis")
    height = starting["anchor"]["block"]["height"]
    parent = hex_value(starting["native_hash"])
    output = []
    for chunk, blob in chunks:
        if chunk["genesis"] is not None and chunk["genesis"] != starting:
            raise ValueError(f"D prefix changes genesis at {blob.relative}")
        for row in chunk["rows"]:
            item = row["native_block"]
            height += 1
            if item["metadata"]["height"] != height or hex_value(item["parent"]) != parent:
                raise ValueError(f"D prefix discontinuity at h{height} in {blob.relative}")
            parent = hex_value(row["native_hash"])
            output.append(row)
    return starting, output


def projection(archive, original_ref, projection_ref, reader, genesis=None):
    """The consumer may project a D chain only by preserving its own raw source."""
    start, rows = d_rows(archive, original_ref, reader, genesis)
    if projection_ref is not None and projection_ref != original_ref:
        blob = archive.ref(projection_ref)
        value = decode(blob.raw)
        hashes = [start["native_hash"]] + [row["native_hash"] for row in rows]
        if (value.get("source_ref") != original_ref
                or value.get("genesis_height") != start["anchor"]["block"]["height"]
                or [hex_value(item) for item in value.get("hashes", [])] != [hex_value(item) for item in hashes]):
            raise ValueError(f"reader-local RS04 hash projection differs from original D chain: {blob.relative}")
    return rows


def l1_records(archive, reference, reader, delivered):
    """Recover RPC originals from this reader's delivered links, ignoring event projections."""
    blocks, receipts = [], []
    for value, blob in chain(archive, reference, reader, "L1"):
        source = archive.ref(value["input_ref"])
        if source.sha256 not in delivered:
            raise FileNotFoundError(f"{reader} original delivery for {source.relative}")
        original = decode(source.raw)
        if "verified_block" in original:
            if original["gateway_reader"] != DRIVER_READER.get(reader):
                raise ValueError(f"verified L1 block belongs to a different named gateway: {source.relative}")
            if original["height"] != value["block"]["height"]:
                raise ValueError(f"named L1 delivery height differs at {source.relative}")
            original = original["verified_block"]
        block = original["header_and_transactions"]
        number = int(block["number"], 16)
        hash_ = hex_value(block["hash"])
        if (number != len(blocks) or value["block"]["height"] != number
                or hex_value(value["block"]["hash"]) != hash_
                or blocks and hex_value(block["parentHash"]) != hex_value(blocks[-1]["hash"])):
            raise ValueError(f"raw L1 prefix discontinuity at {blob.relative}")
        receipt_rows = original["receipts"]
        if len(receipt_rows) != len(block["transactions"]):
            raise ValueError(f"incomplete L1 receipt block {number}")
        if any(hex_value(receipt["blockHash"]) != hash_ or hex_value(receipt["transactionHash"])
               != hex_value(transaction["hash"]) for receipt, transaction in
               zip(receipt_rows, block["transactions"], strict=True)):
            raise ValueError(f"forged or mismatched receipt at L1 block {number}")
        blocks.append(block)
        receipts.extend(receipt_rows)
    if not blocks:
        raise FileNotFoundError(f"{reader} authenticated finalized blocks")
    return blocks, receipts
