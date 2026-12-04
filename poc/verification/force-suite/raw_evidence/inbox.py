"""Original FS03 Anvil/Inbox/DA decodes and recorded D row comparisons."""

from importlib.metadata import version
import struct

from common import Rejected, hex_bytes, json_array, need, shared_module

KINDS = (("FORCE", 3, 0), ("RESUME", 3, 0), ("EXPIRE", 1, 1), ("SESSION_END", 2, 2), ("ESPRESSO", 1, 3))


def gpos(value, loc=None):
    raw = hex_bytes(value)
    need(len(raw) >= 11 and raw[:2] == b"\0\1" and raw[10] < len(KINDS), "gpos version/tag", loc)
    kind, width, _ = KINDS[raw[10]]
    need(len(raw) == 11 + 8 * width, "gpos kind-dependent length/trailing bytes", loc)
    indexes = list(struct.unpack(f">{width}Q", raw[11:]))
    return {"key_us": int.from_bytes(raw[2:10], "big"), "kind": kind, "indexes": indexes}


def _position_key(value):
    cls = next(item[2] for item in KINDS if item[0] == value["kind"])
    return value["key_us"], cls, *value["indexes"]


def _rpc_int(value):
    if type(value) is not str or not value.startswith("0x"):
        raise Rejected("expected RPC hexadecimal quantity")
    result = int(value, 16)
    need(f"0x{result:x}" == value, "noncanonical RPC quantity")
    return result


def _pos(value):
    pos = tuple(value[k] for k in ("block", "tx", "log"))
    need(all(type(n) is int and 0 <= n < 1 << 64 for n in pos), "receipt position integer bounds")
    return pos


def _qty_bytes(q):
    n = _rpc_int(q)
    return n.to_bytes((n.bit_length() + 7) // 8, "big")


def _rlp_prefix(size, base):
    wide = size.to_bytes((size.bit_length() + 7) // 8, "big")
    return bytes([base + size]) if size < 56 else bytes([base + 55 + len(wide)]) + wide


def _legacy_tx(tx):
    # The archived Inbox calls are canonical legacy EIP-155 transactions, with nine scalar fields.
    pieces = [_qty_bytes(tx[field]) for field in ("nonce", "gasPrice", "gas")]
    pieces.extend((hex_bytes(tx["to"], 20), _qty_bytes(tx["value"]), hex_bytes(tx["input"])))
    pieces.extend(_qty_bytes(tx[field]) for field in ("v", "r", "s"))
    data = b"".join(x if len(x) == 1 and x[0] < 128 else _rlp_prefix(len(x), 128) + x for x in pieces)
    return _rlp_prefix(len(data), 192) + data


def _cursor(value):
    return dict(zip(("height", "origin", "frames_digest", "source_kind", "source"), value))


def _event_rows(archive):
    stage_index = archive.file("run/stages.json")
    for expected_id, (stage, index_loc) in enumerate(json_array(stage_index), 1):
        blob = archive.ref(stage["raw_ref"], "run/")
        raw = blob.json()
        inside = raw["_delivery_event"]
        need(type(stage["event_id"]) is int and stage["event_id"] == expected_id
             and inside == {**stage, "raw_ref": {"path": stage["raw_ref"]["path"], "sha256": ""}},
             "stage FileRef points at a different event/reader/range", index_loc)
        yield stage, raw, blob, index_loc


def _rpc_rows(archive):
    data = archive.file("run/rpc-transcript.json")
    receipt, blocks, sends = {}, {}, {}
    for row, locator in json_array(data):
        request, response = row["request"], row["response"]
        result = row["result"].get("Ok")
        if result is None:
            continue
        need(request["id"] == response["id"] and response.get("result") == result, "RPC result mismatch", locator)
        method = request["method"]
        if method == "eth_getTransactionReceipt":
            key = result["transactionHash"]
            need(request["params"] == [key], "RPC receipt request mismatch", locator)
            lookup = receipt
        elif method == "eth_getBlockByNumber" and request["params"][1] is True:
            key = _rpc_int(result["number"])
            lookup = blocks
        elif method == "eth_sendRawTransaction":
            key = result
            lookup, result = sends, hex_bytes(request["params"][0])
        else:
            continue
        old, _ = lookup.setdefault(key, (result, locator))
        need(old == result, "contradictory archived RPC observations", locator)
    return receipt, blocks, sends


MAX_BATCH_RECORDS = 256


def frame(raw, commitment, codec, loc=None):
    need(len(raw) >= 31 and raw[:4] == b"P0B1" and raw[22:24] == b"\0\0", "closed frame header", loc)
    version = int.from_bytes(raw[4:6], "big")
    need(version in (1, 2), "closed frame version", loc)
    max_payload = 47_175 if version == 1 else 1_048_576
    need(len(raw) <= max_payload, "closed frame payload bound", loc)
    need(codec.keccak256(raw) == commitment, "DA bytes fail accepted commitment opening", loc)
    data_size = int.from_bytes(raw[24:28], "big")
    data = raw[28:-1]
    need(len(data) == data_size and raw[-1] == 1 and codec.keccak256(data)[:16] == raw[6:22],
         "closed frame extent/trailer/channel commitment", loc)
    count = int.from_bytes(data[:2], "big")
    need(count in (1, 2) if version == 1 else 3 <= count <= MAX_BATCH_RECORDS,
         "closed frame range length", loc)
    at, rows, spans = 2, [], []
    for _ in range(count):
        start = at
        need(at + 20 <= len(data), "truncated P0B1 record", loc)
        height, origin, n = struct.unpack_from(">QQI", data, at)
        at += 20
        need(n <= 1024 and at + n * 23 <= len(data), "truncated P0B1 transactions", loc)
        txs = []
        for _ in range(n):
            transaction = data[at+4:at+23]
            need(data[at:at+4] == b"\0\0\0\x13" and transaction[:1] == b"\x01",
                 "P0B1 ordinary transfer tag/width", loc)
            txs.append(list(transaction))
            at += 23
        need(not rows or rows[-1]["block_number"] + 1 == height, "noncontiguous P0B1 heights", loc)
        rows.append({"block_number": height, "epoch_num": origin, "transactions": txs})
        spans.append((start + 28, at - start))
    need(at == len(data), "trailing P0B1 record bytes", loc)
    return {"channel_id": list(raw[6:22]), "records": rows}, spans


def _genesis(receipts, inbox, abi, golden, codec):
    topic = codec.hx(codec.keccak256(golden.EVENTS["CursorInitialized"].encode()))
    found = [(log, {**loc, "receipt_position": [_rpc_int(receipt["blockNumber"]), _rpc_int(receipt["transactionIndex"]), index]})
             for receipt, loc in receipts.values() if _rpc_int(receipt["status"]) == 1
             for index, log in enumerate(receipt["logs"]) if log["address"] == inbox and log["topics"][:1] == [topic]]
    need(len(found) == 1, "missing or ambiguous configured Inbox cursor initialization")
    log, loc = found[0]
    kind, event = abi.decode_event(log)
    initial, = event
    need(kind == "CursorInitialized" and initial[0] == 0 and initial[2:] == [bytes(32), 0, b""],
         "configured Inbox genesis cursor", loc)
    return initial, loc


def _acceptance(stage, row, blob, index_loc, archive, rpc, prior, cfg, codecs):
    codec, golden, abi = codecs
    receipts, blocks, sends = rpc
    position = _pos(row["position"])
    block_no, tx_no, log_no = position
    at = {"receipt_position": list(position)}
    locator = blob.loc(**at)
    tx, receipt, tx_hash = row["transaction"], row["receipt"], row["tx_hash"]
    expected_inbox = codec.hx(hex_bytes(cfg["inbox"]["inbox"], 20))
    submitter = codec.hx(hex_bytes(cfg["submitter"], 20))
    chain_id = cfg["inbox"]["chain_id"]
    need(tx_hash in receipts and block_no in blocks and tx_hash in sends, "missing original RPC tx/receipt/header", locator)
    original_receipt, receipt_loc = receipts[tx_hash]
    block, block_loc = blocks[block_no]
    sent, send_loc = sends[tx_hash]
    need(tx_no < len(block["transactions"]) and block["transactions"][tx_no] == tx and original_receipt == receipt,
         "actual RPC transaction/receipt position mismatch", locator)
    need(_rpc_int(receipt["status"]) == 1 and receipt["to"] == tx["to"] == expected_inbox
         and receipt["from"] == tx["from"] == submitter and _rpc_int(tx["chainId"]) == chain_id
         and _rpc_int(tx["type"]) == 0 and _rpc_int(tx["v"]) in (2 * chain_id + 35, 2 * chain_id + 36),
         "success/configured Inbox/chain/submitter mismatch", locator)
    need(row["position"]["tx_hash"] == receipt["transactionHash"] == tx["hash"] == tx_hash
         and receipt["blockHash"] == tx["blockHash"] == row["block_hash"] == block["hash"]
         and _rpc_int(receipt["blockNumber"]) == _rpc_int(tx["blockNumber"]) == row["l1_height"] == block_no
         and _rpc_int(receipt["transactionIndex"]) == _rpc_int(tx["transactionIndex"]) == tx_no
         and _rpc_int(block["timestamp"]) == row["timestamp"] and row["inclusion_us"] == stage["tick_us"],
         "actual transaction inclusion/hash/position/time mismatch", locator)
    need(log_no < len(receipt["logs"]), "receipt transaction-local Inbox log index", locator)
    log = receipt["logs"][log_no]
    decoded_event = abi.decode_event(log)
    rpc_index = _rpc_int(log["logIndex"])
    need(decoded_event[0] == "CursorAdvanced" and log["address"] == expected_inbox and log["removed"] is False
         and log["transactionHash"] == tx_hash and log["blockHash"] == block["hash"]
         and _rpc_int(log["blockNumber"]) == block_no and _rpc_int(log["transactionIndex"]) == tx_no
         and rpc_index == row["position"]["rpc_log_index"], "configured Inbox CursorAdvanced log identity/position", locator)
    call = abi.decode_call(tx)
    need(call is not None and call[0] == "submitBatch", "wrong Inbox calldata selector", locator)
    request, values = call[1]
    prev, nxt, commitment, da_sig, first, last, snapshot, cert_sig = values
    caller, req_log, prev_log, next_log, commitment_log = decoded_event[1]
    need((caller, req_log, prev_log, next_log, commitment_log) == (hex_bytes(submitter, 20), request, prev, nxt, commitment),
         "Inbox calldata/log disagreement", locator)
    need((stage["first"], stage["last"]) == (first, last) and 0 <= last - first < MAX_BATCH_RECORDS
         and first == prior[0] + 1 and prev == prior and nxt[0] == last and nxt[2:] == [bytes(32), 1, snapshot],
         "accepted Inbox range or cursor continuity", locator)
    snapshot_gpos = gpos(snapshot, locator)
    if prev[3] == 1:
        need(_position_key(gpos(prev[4], locator)) <= _position_key(snapshot_gpos), "signed Inbox snapshot gpos regresses", locator)
    expected_batch = abi.jsonable({"request_id": request, "prev": _cursor(prev), "next": _cursor(nxt), "commitment": commitment,
                                   "da_certificate": da_sig, "first_height": first, "last_height": last,
                                   "gpos": snapshot, "certifier_signature": cert_sig})
    need(expected_batch == row["batch"], "archived batch fields disagree with signed calldata", locator)
    raw_tx = archive.file(f"run/delivery/jobs/{request.hex()}/raw.bin")
    need(raw_tx.raw == sent == _legacy_tx(tx) and codec.keccak256(raw_tx.raw) == hex_bytes(tx_hash, 32),
         "archived original tx/calldata/Keccak mismatch", raw_tx)
    domain = golden.domain({"inbox": expected_inbox, "chainId": chain_id, "configRef": hex_bytes(cfg["inbox"]["config_ref"], 32)}, "inbox")[1]
    da_digest = codec.typed_digest(domain, golden.struct("DAReceipt", ["bytes32"], [commitment])[1])
    cert_body = golden.struct("BatchAttestation", ["bytes32"] * 4 + ["uint64", "uint64", "bytes32"],
                              [golden.cursor_hash(prev)[1], golden.cursor_hash(nxt)[1], commitment, codec.keccak256(da_sig),
                               first, last, codec.keccak256(snapshot)])[1]
    cert_digest = codec.typed_digest(domain, cert_body)
    need(codec.recover_address(da_sig, da_digest) == hex_bytes(cfg["signers"]["da"], 20)
         and codec.recover_address(cert_sig, cert_digest) == hex_bytes(cfg["signers"]["certifier"], 20),
         "DA or certifier signature/domain mismatch", locator)
    data_path = f"run/delivery/da/{codec.hx(commitment)}"
    da_file, da_receipt = archive.file(data_path + ".bin"), archive.file(data_path + ".receipt")
    need(da_receipt.raw == da_sig, "original DA receipt bytes differ from accepted certificate", da_receipt)
    decoded, spans = frame(da_file.raw, commitment, codec, da_file)
    heights = [r["block_number"] for r in decoded["records"]]
    need(heights == list(range(first, last + 1)), "DA frame range differs from accepted Inbox range", da_file)
    originals = {"stage": index_loc, "included": locator, "rpc_receipt": {**receipt_loc, **at}, "rpc_header": block_loc,
                 "rpc_raw_send": send_loc, "raw_transaction": raw_tx.loc(**at), "da_frame": da_file.loc(**at),
                 "da_receipt": da_receipt.loc(**at),
                 "frame_rows": [{"height": h, **da_file.loc(*span, **at)} for h, span in zip(heights, spans)]}
    report = {"position": list(position), "rpc_log_index": rpc_index, "block_hash": block["hash"], "tx_hash": tx_hash,
              "l1_timestamp_seconds": row["timestamp"], "included_us": stage["tick_us"], "first": first, "last": last,
              "snapshot_gpos": snapshot_gpos, "snapshot_gpos_hex": snapshot.hex(), "commitment": commitment.hex(),
              "cursor": abi.jsonable(_cursor(nxt)), "da_digest": da_digest.hex(), "certifier_digest": cert_digest.hex(), "originals": originals}
    return report, nxt, decoded, expected_batch, row, da_file


def _fixture_g(archive, stages, fixture_file):
    fixture = fixture_file.json()
    need(fixture["backend"] == "chain-view-fixture", "unexpected G source kind", fixture_file)
    rows = {}
    for stage, row, blob, index in stages:
        if stage["stage"] != "G_COMMITTED":
            continue
        height = row["height"]
        need(type(height) is int and height == len(rows) + 1 == stage["first"] == stage["last"]
             and stage["reader"] is None and stage["tick_us"] == row["accepted_us"], "fixture G stage height/tick", blob)
        original = archive.ref(row["source_ref"], "run/")
        ancestry = archive.ref(row["physical_ancestry_ref"], "run/")
        need(original.path == ancestry.path == fixture_file.path and height <= len(fixture["rows"])
             and row["virtual_block"] == fixture["rows"][height-1], "fixture G original source row locator", blob)
        entry, snapshot = gpos(row["entry_gpos"], blob), gpos(row["gpos"], blob)
        need(entry["key_us"] == row["key_us"] and _position_key(entry) <= _position_key(snapshot),
             "fixture G entry gpos key/order", blob)
        rows[height] = (row, {"height": height, "entry_gpos": entry, "snapshot_gpos": snapshot,
                              "originals": {"stage": index, "fixture_g_row": blob.loc(height=height), "fixture_source": fixture_file.loc()}})
    need(len(rows) == len(fixture["rows"]), "fixture G row coverage", fixture_file)
    return rows, fixture


def _delivery(stages, archive, cfg, accepted):
    finalized, visible, reads = {}, {}, {}
    for stage, row, blob, index in stages:
        role = stage["stage"]
        if role not in ("FINALIZED", "READER_VISIBLE", "DA_READ"):
            continue
        position = _pos(row["position"])
        reader, tick = stage["reader"], stage["tick_us"]
        need(position in accepted, "delivery stage references unknown accepted receipt position", blob)
        report, decoded, batch, inclusion, da_file = accepted[position]
        need((stage["first"], stage["last"]) == (report["first"], report["last"]), "delivery stage range differs from receipt", blob)
        original = blob.loc(receipt_position=list(position))
        detail = {"position": list(position), "reader": reader, "tick_us": tick, "originals": {"stage": index, "row": original}}
        key = reader, position
        if role == "FINALIZED":
            orig = archive.ref(row["inclusion"], "run/")
            reply = row["finalize_reply"]
            need(reader is None and position not in finalized and orig.loc(receipt_position=list(position)) == report["originals"]["included"]
                 and row["tx_hash"] == report["tx_hash"] and row["block_hash"] == report["block_hash"]
                 and row["timestamp"] == report["l1_timestamp_seconds"] and row["position"] == inclusion["position"]
                 and reply["finalized_height"] >= position[0] and tick == reply["reference_us"] >= report["included_us"],
                 "finalized stage does not bind original inclusion", blob)
            finalized[position] = detail
        elif role == "READER_VISIBLE":
            accept = row["acceptance"]
            evidence, identity = accept["evidence"], accept["identity"]
            need(reader in ("A", "B") and key not in visible and position in finalized and tick >= finalized[position]["tick_us"],
                 "reader visibility precedes finalization or repeats", blob)
            need(_pos(accept["position"]) == position and identity["local_log"] == position[2]
                 and identity["chain_id"] == cfg["inbox"]["chain_id"] and identity["inbox"] == cfg["inbox"]["inbox"]
                 and identity["block_hash"] == list(hex_bytes(report["block_hash"], 32))
                 and identity["transaction_hash"] == list(hex_bytes(report["tx_hash"], 32))
                 and accept["config_ref"] == cfg["inbox"]["config_ref"] and accept["submission"] == batch
                 and evidence["reader"] == reader and evidence["receipt"] == inclusion["receipt"]
                 and evidence["transaction"] == inclusion["transaction"] and tick == row["visible_us"] == evidence["reference_us"]
                 and row["timestamp"] == accept["inclusion_timestamp_seconds"] == report["l1_timestamp_seconds"]
                 and row["rpc_log_index"] == accept["rpc_log_index"] == report["rpc_log_index"],
                 "reader-visible receipt/original position binding", blob)
            visible[key] = detail
        else:
            need(key in visible and key not in reads and tick >= visible[key]["tick_us"], "DA read before visibility or duplicate", blob)
            need(row["attestation"] == batch and hex_bytes(row["commitment"], 32).hex() == report["commitment"]
                 and hex_bytes(row["frame_bytes"]) == da_file.raw and row["frame"] == decoded,
                 "reader DA bytes/frame differ from accepted opening", blob)
            reads[key] = detail
    expected_reader_positions = {(reader, pos) for reader in ("A", "B") for pos in accepted}
    need(finalized.keys() == accepted.keys() and visible.keys() == reads.keys() == expected_reader_positions,
         "missing original component finalization/visibility/DA stages")
    return finalized, visible, reads


def _d_rows(stages, genesis, fixture_g, accepted, reads):
    rows = {"A": {}, "B": {}}
    for stage, row, blob, index in stages:
        if stage["stage"] != "D_EXECUTED":
            continue
        reader, height = stage["reader"], row["height"]
        need(reader in rows and type(height) is int and height == len(rows[reader]) + 1 == stage["first"] == stage["last"],
             "D row stage/reader/height locator", blob)
        derived, parent = row["derived"], row["parent"]
        deps, native, cause = derived["virtual_block"], derived["native_block"], derived["cause"]
        if height == 1:
            prior = genesis
        else:
            prior = rows[reader][height-1][0]["derived"]
        need(parent["native_hash"] == prior["native_hash"] == native["parent"] and parent["state"] == prior["state"]
             and native["metadata"]["height"] == height and native["metadata"] == derived["state"]["metadata"]
             and native["dep"] == deps["dep"] and native["post_state_root"] == row["post_root"]
             and hex_bytes(derived["native_hash"], 32) == hex_bytes(row["native_hash"], 32),
             "D parent hash/state or native DEP/Kept/root/hash row disagreement", blob)
        need(row["parent_origin"] == parent["state"]["metadata"]["origin"] and row["parent_deadline"] == row["parent_origin"] + 64,
             "archived D parent origin/window", blob)
        position = None
        if cause["kind"] == "accepted_batch":
            position = _pos(cause["position"])
            need((reader, position) in reads and position in accepted and reads[reader, position]["tick_us"] <= stage["tick_us"],
                 "D row lacks original reader DA coverage", blob)
            report, decoded, _, _, _ = accepted[position]
            inclusion = row["inclusion"]
            n = cause["record_index"]
            need(type(n) is int and 0 <= n < len(decoded["records"]), "D DA frame record index", blob)
            frame_row = decoded["records"][n]
            need(height == frame_row["block_number"] and frame_row["transactions"] == deps["transactions"]
                 and not cause["substituted"] and hex_bytes(cause["commitment"], 32).hex() == report["commitment"]
                 and _pos(inclusion["position"]) == position and inclusion["record_index"] == n
                 and inclusion["block_hash"] == report["block_hash"] and inclusion["inclusion_block"] == position[0]
                 and inclusion["timestamp"] == report["l1_timestamp_seconds"]
                 and inclusion["record_origin"] == frame_row["epoch_num"] and inclusion["record_deadline"] == frame_row["epoch_num"] + 64
                 and position[0] <= min(row["parent_deadline"], inclusion["record_deadline"]),
                 "D accepted batch origin/deadline/transaction or receipt row binding", blob)
        else:
            need(cause["kind"] == "fallback" and row["inclusion"] is None and cause["window_end"] == row["parent_deadline"],
                 "unexpected recorded D cause", blob)
        g = fixture_g.get(height)
        matches = bool(g and all(row[key] == g[0][key] for key in ("native_hash", "post_root"))
                       and native == g[0]["native_block"] and derived["state"] == g[0]["state"])
        serialized = {"height": height, "reader": reader, "tick_us": stage["tick_us"], "cause": cause["kind"],
                      "native_hash": hex_bytes(row["native_hash"], 32).hex(), "post_root": hex_bytes(row["post_root"], 32).hex(),
                      "matches_fixture_g": matches, "receipt_position": list(position) if position else None,
                      "originals": {"stage": index, "d_row": blob.loc(reader=reader, height=height),
                                    "fixture_g": g[1]["originals"]["fixture_g_row"] if g else None},
                      "row_fields": {"parent": "/parent", "dep": "/derived/native_block/dep", "kept": "/derived/native_block/kept",
                                     "root": "/post_root", "native_hash": "/native_hash"}}
        rows[reader][height] = row, serialized
    need(rows["A"].keys() == rows["B"].keys() and bool(rows["A"]), "D readers have different recorded heights")
    for height, (left, loc) in rows["A"].items():
        right, _ = rows["B"][height]
        diff_fields = {k for k in left if k != "_delivery_event" and left[k] != right.get(k)}
        need(not diff_fields, f"D readers disagree at height {height} on {sorted(diff_fields)}", loc["originals"]["d_row"])
    return {reader: [v[1] for v in heights.values()] for reader, heights in rows.items()}


def check_inbox(archive):
    pins = archive.pins
    shared = {}
    modules = []
    for name, functions in (("independent_codec", "Keccak/ABI/recover_address/typed_digest"),
                            ("golden_vectors", "Inbox ABI/domain/struct/cursor_hash"),
                            ("receipt_checker", "decode_call/decode_event/abi_decode")):
        module, shared[functions] = shared_module(pins, f"verification/anvil-l1/{name}.py", name)
        modules.append(module)
    codec, golden, abi = modules
    for relative in archive.entries:
        archive.file(relative)
    stages = list(_event_rows(archive))
    identity = archive.file("run/delivery/batcher/identity.json")
    cfg = identity.json()["config"]
    for role in ("certifier", "da"):
        other = archive.file(f"run/delivery/{role}/identity.json")
        need(other.json()["config"] == cfg, "delivery actor configured Inbox/signers disagree", other)
    fixture_file = archive.file("run/fixture-source.json")
    fixture_g, fixture = _fixture_g(archive, stages, fixture_file)
    rpc = _rpc_rows(archive)
    prior, initial_loc = _genesis(rpc[0], codec.hx(hex_bytes(cfg["inbox"]["inbox"], 20)), abi, golden, codec)
    accepted = {}
    for stage, row, blob, index in stages:
        if stage["stage"] != "INCLUDED":
            continue
        report, prior, decoded, batch, raw_row, da = _acceptance(stage, row, blob, index, archive, rpc, prior, cfg, modules)
        pos = tuple(report["position"])
        need(not accepted or pos > next(reversed(accepted)), "Inbox acceptance positions not strictly ordered", blob)
        need(prior[1] == decoded["records"][-1]["epoch_num"], "Inbox cursor origin disagrees with accepted frame", blob)
        for item in decoded["records"]:
            height = item["block_number"]
            need(height in fixture_g, "signed DA frame has no bound fixture G source row", blob)
            known, fixture_row = fixture_g[height]
            need(known["gpos"] == report["snapshot_gpos_hex"] and item["transactions"] == known["native_block"]["kept"]
                 and item["epoch_num"] == known["origin"], "signed batch snapshot gpos or fixture G/DA row mismatch",
                 fixture_row["originals"]["fixture_g_row"])
        accepted[pos] = report, decoded, batch, raw_row, da
    need(bool(accepted), "missing accepted Inbox transactions")
    finalized, visible, da_reads = _delivery(stages, archive, cfg, accepted)
    d = _d_rows(stages, fixture["genesis"], fixture_g, accepted, da_reads)
    waits = archive.file("run/waits.json")
    first_position = next(iter(accepted))
    block, tx, log = first_position
    wait_position = f"Log(L1Position {{ block: {block}, tx: {tx}, log: {log} }})"
    wait_rows = json_array(waits)
    need(all(row["reader"] == "B" and row["position"] == wait_position for row, _ in wait_rows), "recorded first pending DA locator", waits)
    stress = max(report["included_us"] - fixture_g[height][0]["accepted_us"]
                 for report, *_ in accepted.values() for height in range(report["first"], report["last"] + 1))
    return {"fixture_g": [v[1] for v in fixture_g.values()], "inbox_acceptances": [v[0] for v in accepted.values()],
            "finalized": list(finalized.values()), "reader_visible": list(visible.values()), "da_reads": list(da_reads.values()),
            "d_rows": d, "d_readers_compared_through": max(row["height"] for row in d["A"]),
            "fixture_g_to_inclusion_max_us": stress,
            "recorded_reader_b_waits": {"count": len(wait_rows), "position": list(first_position), "original": waits.loc()},
            "originals": {"inbox_genesis_cursor": initial_loc, "configured_signers_and_inbox": identity.loc(),
                          "fixture_source": fixture_file.loc(), "stage_inventory": archive.file("run/stages.json").loc()},
            "shared": shared, "coincurve_version": version("coincurve"), "inventory_files_checked": len(archive.entries)}
