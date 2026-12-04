"""Original 009 h1 publication and Inbox/DA-backed independent reader execution."""

from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import struct

from common import hex_bytes, need, read

SUITE = Path(__file__).resolve().parent.parent


def _catchup_helper(package, name):
    path = SUITE.parent / package / f"{name}.py"
    spec = spec_from_file_location(f"_fs04_delivery_{name}", path)
    helper = module_from_spec(spec)
    spec.loader.exec_module(helper)
    return helper


def decode_frame(frame, raw):
    if raw[4:6] == b"\0\2":
        return _catchup_helper("batch-services", "catchup_frame").decode(raw)
    return frame.decode(raw)


def _helpers(pins):
    modules, sources = {}, []
    for item in pins["shared_delivery_helpers"]:
        supplied = Path(item["path"])
        path = SUITE.parent / supplied.parent.name / supplied.name
        blob = read(path)
        need(blob.sha256 == item["sha256"], "independent delivery helper hash", blob)
        spec = spec_from_file_location(f"_fs04_delivery_{supplied.parent.name.replace('-', '_')}_{path.stem}", path)
        helper = module_from_spec(spec)
        spec.loader.exec_module(helper)
        modules[path.stem] = helper
        sources.append(blob.loc())
    return modules["wire"], modules["frame_vectors"], modules["independent_reference"], sources


def _one(items, description, loc=None):
    rows = list(items)
    need(len(rows) == 1, f"missing or ambiguous {description}", loc)
    return rows[0]


def _event(events, kind):
    return _one((item for item in events if item["row"]["kind"] == kind), kind)


def _indexed(blobs, ref, loc):
    blob = blobs.get(ref["path"])
    need(blob is not None and blob.sha256 == ref["sha256"], "referenced delivery member is not in the original index", loc)
    return blob


def _supplemental(archive, pins):
    declared = pins["supplemental_originals"]
    blobs = {}
    for ref in declared["files"]:
        blob = archive.file(ref["path"], ref["sha256"])
        need(len(blob.raw) == ref["bytes"], "supplemental original length", blob)
        need(ref["path"] not in blobs, "duplicate supplemental locator", blob)
        blobs[ref["path"]] = blob
    return declared["provenance"], blobs


def _metadata(value):
    return [value[key] for key in ("height", "timestamp_us", "origin")]


def _genesis(blob, wire, genesis):
    r = wire.canonical(blob.raw, str(blob.path))
    anchor = wire.anchor(r)
    metadata = [r.uint(8) for _ in range(3)]
    accounts = {}
    for _ in range(r.count(256)):
        key = str(r.uint(1))
        need(key not in accounts, "duplicate supplied genesis account", blob)
        accounts[key] = {"nonce": r.uint(8), "balance": r.uint(8)}
    native = r.finish(r.digest())
    block = genesis["anchor"]["block"]
    need(anchor == {"physical": hex_bytes(block["block_id"], 32).hex(), "height": block["height"], "origin": block["origin"],
                    "timestamp_us": genesis["anchor"]["timestamp_us"]}
         and metadata == _metadata(genesis["state"]["metadata"]) and accounts == genesis["state"]["accounts"]
         and native == hex_bytes(genesis["native_hash"], 32).hex(), "bound package genesis and supplied original bytes differ", blob)
    return anchor, metadata, accounts, native


def _publication(archive, indexes, espresso, events, supplementary, wire, genesis):
    g_file = _one(indexes["g_rows"].values(), "indexed G height")
    g = g_file.json()
    event = _event(events, "GAccepted")
    accepted = event["data"]["detail"]
    result_file = archive.ref(g["physical_ancestry_ref"])
    parsed = wire.decode_result(result_file.raw, str(result_file.path))
    r = wire.Reader(result_file.raw, str(result_file.path))
    r.expect(b"H3RS\0\1")
    descriptor, body, proof = r.frame(16_384), r.frame(186), r.frame(32_768)
    proof_loc = result_file.loc(r.offset - len(proof), len(proof))
    ancestry = [r.frame(186) for _ in range(r.count(10))]
    source_type, source_bytes = r.uint(1), r.frame(66)
    anchor_objects = [r.frame(4096) for _ in range(r.count(16))]
    r.finish(None)
    gen, _, _, native = genesis
    descriptor_file = supplementary["runtime/genesis-descriptor.bin"]
    genesis_file = supplementary["runtime/genesis.bin"]
    decoded, plan = parsed["body"], parsed["descriptor"]
    need(descriptor_file.raw == descriptor and plan["anchor"] == gen and source_type == 0 and source_bytes == b"\0\1" + bytes.fromhex(plan["config_ref"])
         and anchor_objects == [genesis_file.raw] and ancestry == [body] and decoded["parent"] == gen["physical"]
         and decoded["height"] == gen["height"] + 1, "H3RS descriptor/physical ancestry/genesis anchor", result_file)
    need((proof[0:2], proof[3:35].hex(), len(proof)) == (b"\x01\x01", decoded["physical"], 92),
         "archived one-view Final subject does not match physical body", proof_loc)
    publication = _indexed(indexes["public_bytes"], g["publication_ref"], g_file)
    gpos = hex_bytes(g["entry_gpos"])
    need(len(gpos) == 19 and gpos[:2] == b"\0\1" and gpos[10] == 4, "indexed G Espresso position encoding", g_file)
    key, q = int.from_bytes(gpos[2:10], "big"), int.from_bytes(gpos[11:19], "big")
    need(q == g["q_avail"] and g["position"] == {"index": {"Espresso": q}, "key_us": key, "kind": "Espresso"}
         and 0 <= q < len(espresso["records"]) and espresso["records"][q]["original"] == publication.loc(),
         "G entry gpos/q does not bind original publication", g_file)
    # Inspect the complete archived publication prefix for the first matching body and proof.
    by_path = {str(item.path): item for item in indexes["public_bytes"].values()}
    found = {}
    for entry in espresso["records"][:q+1]:
        blob = by_path[entry["original"]["absolute_original_path"]]
        if not entry["messages"]:
            continue
        decoded_public = wire.decode_espresso(blob.raw, str(blob.path))
        for message, loc in zip(decoded_public["messages"], entry["messages"], strict=True):
            at, width = loc["payload_offset"], loc["length"]
            obj = wire.Reader(blob.raw[at:at+width], str(blob.path))
            obj.expect(b"GFRP\0\1")
            flag = obj.uint(1)
            if flag == 0 and message["body"]["physical"] == decoded["physical"]:
                original = obj.finish(obj.frame(65_536))
                need(original == body, "GFRP physical bytes differ from regional target", blob)
                found.setdefault("body", (entry["q"], blob.loc(at, width)))
            elif flag == 1 and message["target"] == decoded["physical"]:
                original, target, signature = obj.frame(16_384), obj.digest(), obj.frame(32_768)
                obj.finish(None)
                need(original == descriptor and target == decoded["physical"] and signature == proof,
                     "GFRP Final/descriptor bytes differ from H3RS", blob)
                found.setdefault("proof", (entry["q"], blob.loc(at + obj.offset - len(signature), len(signature))))
    need(set(found) == {"body", "proof"} and max(value[0] for value in found.values()) == q
         and espresso["records"][q]["theta_us"] == key and espresso["records"][q]["finalized_us"] == g["accepted_us"],
         "indexed G does not bind earliest complete archived publication and time", g_file)
    need((accepted["height"], accepted["position"], accepted["physical_id"], accepted["native_hash"], accepted["state_root"], accepted["parent"]) == (
        g["height"], g["position"], g["physical_digest"], g["native_hash"], g["native_block"]["post_state_root"], list(bytes.fromhex(decoded["parent"])))
         and hex_bytes(g["physical_digest"], 32).hex() == decoded["physical"] and g["source"]["block_hash"] == g["physical_digest"]
         and hex_bytes(g["source"]["cid"], 32).hex() == plan["cid"] and g["accept_seq"] == event["data"]["hub_seq"]
         and g["accepted_us"] == event["row"]["delivered_us"], "indexed G differs from controlled acceptance observation", g_file)
    commit = _one((blob for name, blob in supplementary.items() if "/g-commits/" in name), "supplemental G source commitment", g_file)
    commit_row = commit.json()
    need(commit_row["gpos"] == gpos.hex() and commit_row["record_position"] == g["position"]
         and commit_row["new_acceptances"] == [{"height": g["height"], "hub_accept_seq": g["accept_seq"], "tick_us": g["accepted_us"],
                                               "physical_ancestry_ref": g["physical_ancestry_ref"], "source_ref": g["publication_ref"]}],
         "supplemental batch source commitment differs from indexed G", commit)
    registry = _one((blob for name, blob in indexes["identity_journals"].items() if name.endswith("/registry.bin")), "indexed native registry", result_file)
    return g, decoded, plan, {"original": g_file.loc(), "controlled_acceptance": event["loc"], "result": result_file.loc(),
                              "supplemental_batch_source": commit.loc(), "descriptor": descriptor_file.loc(), "earliest_q": q,
                              "gpos": gpos.hex(), "physical_parent": decoded["parent"], "native_parent": native,
                              "computed_subject": decoded["physical"], "cid": plan["cid"],
                              "final": {"original": proof_loc, "publication": found["proof"][1], "registry": registry.loc(),
                                        "status": "BYTES_AND_SUBJECT_BOUND_BLS_UNVERIFIED",
                                        "reason": "existing standalone verifier has incompatible registry PoP domain"},
                              "public_body": found["body"][1]}


def _stage(archive, events, stage, reader=None, index=None):
    event = _one((row for row in events if row["row"]["kind"] == "DeliveryEvent" and row["data"].get("stage") == stage
                  and row["data"].get("reader") == reader), f"{reader or 'shared'} {stage} stage")
    data = event["data"]
    blob = _indexed(index, data["raw_ref"], event["raw"]) if index is not None else archive.ref(data["raw_ref"])
    value = blob.json()
    need(data["tick_us"] == event["row"]["delivered_us"] and value["_delivery_event"] == {
        **data, "raw_ref": {**data["raw_ref"], "sha256": ""}}, "stage/index/reader original identity", blob)
    return value, blob, event


def _accepted(value, recipient, batch, loc):
    evidence = value["evidence"]
    expected = {"block_hash": list(hex_bytes(batch["receipt"]["blockHash"], 32)), "chain_id": batch["chain"],
                "inbox": list(hex_bytes(batch["inbox"], 20)), "local_log": batch["position"]["log"],
                "transaction_hash": list(hex_bytes(batch["tx"]["hash"], 32))}
    need(value["identity"] == expected and value["position"] == batch["position"]
         and hex_bytes(value["config_ref"], 32) == batch["config_ref"] and value["submission"] == batch["submission"]
         and value["rpc_log_index"] == batch["rpc_log_index"] and evidence["reader"] == recipient
         and evidence["receipt"] == batch["receipt"] and evidence["transaction"] == batch["tx"]
         and evidence["header"]["hash"] == batch["receipt"]["blockHash"]
         and value["inclusion_timestamp_seconds"] == batch["timestamp_s"]
         and batch["position"]["block"] <= min(value["finalized_through"], value["reader_visible_through"], evidence["included_through"]),
         "accepted Inbox submission/reader/visibility differs from original RPC receipt", loc)
    return evidence["reference_us"]


def _batch(archive, indexes, events, headers, record, config, helpers, *, previous_cursor=None,
           indexed_acceptance=None, included_only=False):
    codec, _, abi, _, _ = helpers
    tx, receipt, proof, raw, send_loc, sender, chain = record
    loc = proof["receipt"]
    kind, args = abi.decode_call(tx)
    rid, value = args
    prev, nxt, commitment, da_signature, first, last, gpos, certifier_signature = value
    block, tx_index = proof["block_tx"]
    timestamp = int(headers[block][0]["timestamp"], 16)
    signature_checker = abi.Checker({"config": config})
    if last - first > 1:
        catchup = _catchup_helper("anvil-l1", "catchup_receipts")
        catchup.verify_batch_args(signature_checker, args, sender)
    else:
        signature_checker.batch_args(args, sender)
    logs = receipt["logs"]
    need(kind == "submitBatch" and tx["to"] == config["inbox"] and chain == config["chainId"]
         and len(logs) == 1 and logs[0]["address"] == config["inbox"]
         and abi.decode_event(logs[0]) == ("CursorAdvanced", [sender, rid, prev, nxt, commitment]),
         "actual Inbox calldata/receipt cursor and commitment", loc)
    origin = config["genesisOrigin"]
    if previous_cursor is None:
        need(prev == [0, origin, bytes(32), 0, b""] and nxt == [1, origin, bytes(32), 1, gpos] and first == last == 1,
             "original h1 Inbox cursor/range", loc)
    else:
        need(prev == previous_cursor and first == prev[0] + 1 and last == nxt[0] and 0 <= last - first < 256,
             "original Inbox cursor chain and batch range", loc)
    keys = ("height", "origin", "frames_digest", "source_kind", "source")
    submission = abi.jsonable({"request_id": rid, "prev": dict(zip(keys, prev)), "next": dict(zip(keys, nxt)), "commitment": commitment,
                               "da_certificate": da_signature, "first_height": first, "last_height": last,
                               "gpos": gpos, "certifier_signature": certifier_signature})
    batch = {"position": {"block": block, "tx": tx_index, "log": 0}, "rpc_log_index": int(logs[0]["logIndex"], 16),
             "receipt": receipt, "tx": tx, "timestamp_s": timestamp, "chain": chain, "inbox": config["inbox"],
             "config_ref": hex_bytes(config["configRef"], 32), "submission": submission, "commitment": commitment,
             "gpos": gpos, "cursor_wire": nxt}
    _, inc_file, inc = _stage(archive, events, "INCLUDED")
    included_us = inc["data"]["tick_us"]
    need(inc_file.json()["receipt"] == receipt and included_us == timestamp * 1_000_000, "original included Inbox stage", inc_file)
    visible = finalized_us = finalized_loc = accepted_loc = None
    if not included_only:
        bfile = indexed_acceptance
        if bfile is None:
            bfile = _one((blob for blob in indexes["inbox_rows"].values() if blob.json()["position"] == batch["position"]),
                         "indexed batcher Inbox acceptance", loc)
        indexed = bfile.json()
        visible = _accepted(indexed["accepted"], "batcher", batch, bfile)
        need(indexed["reader"] == "batcher" and indexed["visible_us"] == visible and indexed["position"] == batch["position"]
             and (indexed["first_height"], indexed["last_height"], indexed["rpc_log_index"]) == (first, last, batch["rpc_log_index"]),
             "indexed Inbox position/range and batcher visibility", bfile)
        fin, fin_file, finalized = _stage(archive, events, "FINALIZED")
        finalized_us = finalized["data"]["tick_us"]
        need(fin["inclusion"] == inc["data"]["raw_ref"] and included_us < finalized_us <= visible,
             "distinct included/finalized Inbox stage bind", fin_file)
        finalized_loc, accepted_loc = fin_file.loc(), bfile.loc()
    released = _event(events, "BatchActionReleased")
    prepared = _event(events, "BatchPreparedAck")
    detail, ack = released["data"]["detail"], prepared["data"]
    action, queue = detail["action"], detail["receipt"]
    raw_file, job_file = archive.ref(action["raw_tx_ref"]), archive.ref(action["request_or_job_ref"])
    grant_file = archive.ref(ack["grant_ref"])
    need(detail["ack"] == prepared["row"]["raw_ref"] and action["release_seq"] == prepared["row"]["seq"]
         and action["request_or_job_ref"] == ack["job_ref"] and action["raw_tx_ref"] == ack["raw_tx_ref"] and raw_file.raw == raw
         and action["lane"] == "batch" and action["action_id"] == hex_bytes(ack["job_id"], 32).hex() == rid.hex()
         and action["nonce"] == ack["nonce"] == int(tx["nonce"], 16) and action["tx_hash"] == ack["tx_hash"] == queue["tx_hash"]
         and hex_bytes(queue["tx_hash"], 32) == hex_bytes(tx["hash"], 32), "batch action/Ack/nonce/RLP and queue join", released["raw"])
    return batch, {"position": batch["position"], "rpc_log_index": batch["rpc_log_index"], "tx_hash": tx["hash"], "nonce": action["nonce"],
                   "queue_seq": queue["queue_seq"], "timestamp_s": timestamp, "cursor": submission["next"], "commitment": commitment.hex(),
                   "signature_status": "CERTIFIER_AND_DA_VERIFIED", "included_us": included_us, "batcher_visible_us": visible,
                   "finalized_us": finalized_us, "receipt": loc, "rpc_send": send_loc, "included": inc_file.loc(),
                   "finalized": finalized_loc, "indexed_acceptance": accepted_loc, "batch_ack": prepared["raw"].loc(),
                   "batch_grant": grant_file.loc(), "job": job_file.loc(), "original_raw_transaction": raw_file.loc()}


def _reader(archive, reader, checkpoint, indexes, events, headers, public, genesis, credits, batch, frame, execute, crypto):
    row, visible_file, visible_event = _stage(archive, events, "READER_VISIBLE", reader)
    reference = _accepted(row["acceptance"], reader, batch, visible_file)
    visible = row["visible_us"]
    need(reference <= visible == visible_event["data"]["tick_us"], "reader-local visibility follows shared L1 reference", visible_file)
    da, da_file, da_event = _stage(archive, events, "DA_READ", reader, indexes["da_frames"])
    d, d_file, d_event = _stage(archive, events, "D_EXECUTED", reader, indexes["d_rows"])
    da_bytes = hex_bytes(da["frame_bytes"])
    need(crypto.keccak256(da_bytes) == batch["commitment"] == hex_bytes(da["commitment"], 32)
         and da["attestation"] == batch["submission"] and da["position"] == batch["position"],
         "DA bytes do not open original accepted commitment", da_file)
    records = frame.decode(da_bytes)
    record = _one(records, "certified h1 frame record", da_file)
    height, origin = record["height"], record["origin"]
    raw_txs = [list(raw) for raw in record["transactions"]]
    need(da["frame"] == {"channel_id": list(da_bytes[6:22]), "records": [{"block_number": height, "epoch_num": origin, "transactions": raw_txs}]},
         "archived DA frame summary differs from independently decoded original", da_file)
    prefix = {}
    for event in (row for row in events if row["row"]["kind"] == "DeliveryL1Visible" and row["row"]["recipient"] == reader):
        h = event["data"]["number"]
        header = event["data"]["header_and_transactions"]
        need(h == len(prefix) and h in headers and all(header[key] == headers[h][0][key] for key in ("hash", "parentHash", "timestamp", "number")),
             "reader's own visible L1 prefix differs from canonical archive", event["raw"])
        prefix[h] = event
    b = batch["position"]["block"]
    need(b in prefix and origin in prefix and prefix[b]["row"]["delivered_us"] == visible
         and visible <= da_event["data"]["tick_us"] <= d_event["data"]["tick_us"], "reader-specific finalized visibility and D ordering", visible_file)
    cp = checkpoint.json()
    identity = cp["identity"]
    need(hex_bytes(identity["config_ref"], 32) == batch["config_ref"] and identity["sequence_window_blocks"] == 64
         and hex_bytes(identity["l1"]["inbox"], 20) == hex_bytes(batch["inbox"], 20) and cp["genesis"] == public["genesis"]
         and cp["cursor"] == {"block": max(prefix), "kind": "end"} and cp["batch_actions"] == 1
         and [entry["reference"] for entry in cp["covered"]] == [{"height": h, "hash": list(hex_bytes(event["data"]["hash"], 32))}
                                                               for h, event in prefix.items()], "reader checkpoint/prefix/config identity", checkpoint)
    anchor, parent_meta, accounts, parent_native = genesis
    timestamp = parent_meta[1] + (height - parent_meta[0]) * public["config"]["l2_slot_us"]
    need(height == parent_meta[0] + 1 and origin == anchor["origin"] and b <= min(anchor["origin"], origin) + identity["sequence_window_blocks"],
         "Inbox record/parent origin and inclusive N64 bound", d_file)
    metadata = {"height": height, "timestamp_us": timestamp, "origin": origin}
    independent = execute.execute(parent_meta, accounts, parent_native, _metadata(metadata), credits, [struct.unpack(">BBQQ", raw[1:]) for raw in record["transactions"]])
    pre = list(bytes.fromhex(independent["pre_state_root"]))
    post = list(bytes.fromhex(independent["post_state_root"]))
    native_hash = list(bytes.fromhex(independent["native_hash"]))
    dep = [list(bytes.fromhex(raw)) for raw in independent["dep"]]
    kept = [list(bytes.fromhex(raw)) for raw in independent["kept"]]
    virtual = {"metadata": metadata, "dep": dep, "pre_state_root": pre, "transactions": raw_txs}
    native = {"metadata": metadata, "dep": dep, "kept": kept, "post_state_root": post, "parent": list(bytes.fromhex(parent_native))}
    state = {"metadata": metadata, "accounts": independent["accounts"]}
    expected = {"virtual_block": virtual, "native_block": native, "state": state, "native_hash": native_hash,
                "physical_block": {"metadata": metadata, "pre_state_root": pre, "transactions": raw_txs, "parent": list(bytes.fromhex(anchor["physical"]))},
                "cause": {"kind": "accepted_batch", "position": batch["position"], "record_index": 0, "substituted": False,
                          "commitment": list(batch["commitment"])}}
    need(d["derived"] == expected and d["post_root"] == post and d["native_hash"] == native_hash and d["parent"] == public["genesis"]
         and d["height"] == height and d["parent_origin"] == origin and d["parent_deadline"] == origin + 64
         and d["inclusion"] == {"block_hash": batch["receipt"]["blockHash"], "inclusion_block": b, "position": batch["position"],
                               "record_deadline": origin + 64, "record_index": 0, "record_origin": origin, "timestamp": batch["timestamp_s"]},
         "independently executed D row differs in parent, DEP, Kept, state, native hash or inclusion", d_file)
    need(cp["derived"] == [expected], "reader checkpoint differs from independent h1 execution", checkpoint)
    return expected, {"reader": reader, "visibility_us": visible, "l1_reference_us": reference,
                      "da_read_us": da_event["data"]["tick_us"], "executed_us": d_event["data"]["tick_us"],
                      "own_l1_visible_through": max(prefix), "own_l1_prefix": [event["loc"] for event in prefix.values()],
                      "accepted": visible_file.loc(), "da": da_file.loc(), "checkpoint": checkpoint.loc(), "executed": d_file.loc(),
                      "pre_state_root": independent["pre_state_root"], "post_state_root": independent["post_state_root"],
                      "native_hash": independent["native_hash"], "accounts": independent["accounts"], "kept_indices": independent["kept_indices"],
                      "inclusive_parent_and_record_cutoff": origin + 64}


def check_delivery(archive, pins, files, indexes, events, espresso, headers, batch_tx, config, helpers):
    wire, frame, execute, shared = _helpers(pins)
    provenance, supplementary = _supplemental(archive, pins)
    public_file, dep_file = archive.ref(files["public_config"]), archive.ref(files["dep"])
    public, dep = public_file.json(), dep_file.json()["fixture"]
    genesis = _genesis(supplementary["runtime/genesis.bin"], wire, public["genesis"])
    need(execute.digest("PoC/ExecutionState/v1", execute.state_bytes(genesis[1], genesis[2]))
         == hex_bytes(public["config"]["genesis_state_root"], 32).hex(), "original genesis pre-state root", public_file)
    g, body, descriptor, publication = _publication(archive, indexes, espresso, events, supplementary, wire, genesis)
    need(descriptor["config_ref"] == hex_bytes(config["configRef"], 32).hex(), "publication and actual Authority config differ", public_file)
    decoded = wire.decode_dep(supplementary["runtime/dep.bin"].raw, "supplemental DEP")
    need(decoded == dict(enumerate(dep["rows"], dep["first_height"])), "package DEP and original runtime DEP differ", dep_file)
    credits = [(entry["to"], entry["amount"]) for entry in decoded[1]]
    batch, batch_report = _batch(archive, indexes, events, headers, batch_tx, config, helpers)
    readers = []
    for label in ("d-a", "d-b"):
        checkpoint = _one((blob for path, blob in supplementary.items() if path.endswith(f"/{label}/checkpoint.json")), f"{label} supplemental checkpoint")
        expected, report = _reader(archive, label, checkpoint, indexes, events, headers, public, genesis, credits, batch, frame, execute, helpers[0])
        need(_metadata(body) == _metadata(expected["physical_block"]["metadata"]),
             "original physical body metadata differs from independent D execution", publication["result"])
        need(expected["virtual_block"] == g["virtual_block"] and expected["native_block"] == g["native_block"] and expected["state"] == g["state"]
             and expected["native_hash"] == g["native_hash"] and hex_bytes(expected["virtual_block"]["pre_state_root"], 32).hex() == body["pre_state_root"]
             and body["transactions"] == [dict(zip(("from", "to", "nonce", "amount"), struct.unpack(">BBQQ", bytes(raw)[1:])))
                                          for raw in expected["virtual_block"]["transactions"]],
             "independent D h1 output or physical body differs from indexed G", publication["original"])
        readers.append(report)
    need(batch["gpos"].hex() == publication["gpos"], "signed Inbox gpos does not match independently located publication", batch_report["receipt"])
    return {"h1_publication": publication, "batch": batch_report, "readers": readers, "independent_execution_through": 1,
            "execution_uses_g_as_input": False, "supplemental_provenance": provenance,
            "supplemental_originals": [blob.loc() for blob in supplementary.values()], "package_dep": dep_file.loc(),
            "package_public_config": public_file.loc(), "shared_primitives": shared}
