"""Bounded adapter for original frozen G and independently delivered D prefixes."""

from bisect import bisect_right
from collections import defaultdict
from pathlib import Path
import struct

from common import Missing, digest, hex_bytes, need
from evidence import uint
from intake import _frozen_source_ledger, _local_decoder

US = 1_000_000
FIELDS = ("height", "timestamp_us", "origin")


def _detail(event):
    return event["data"].get("detail", event["data"])


def _selected(events, kind):
    return list(events.select(kind)) if hasattr(events, "select") else [event for event in events if event["row"]["kind"] == kind]


def _h(value):
    return hex_bytes(value, 32).hex()


def _array(hexstring):
    return list(bytes.fromhex(hexstring))


def _key(position):
    return tuple(position[key] for key in ("block", "tx", "log"))


def _stage_rows(archive, events, indexes):
    groups, consumed = defaultdict(list), defaultdict(set)
    index_role = {"DA_READ": "da_frames", "D_EXECUTED": "d_rows"}
    for e in _selected(events, "DeliveryEvent"):
        event, ref = e["data"], e["data"]["raw_ref"]
        blob = archive.ref(ref)
        body = blob.json()
        need(body["_delivery_event"] == {**event, "raw_ref": {**ref, "sha256": ""}}
             and e["row"]["delivered_us"] == event["tick_us"] and e["row"]["outcome"] == "COMMITTED",
             "DeliveryEvent raw ref/stage/reader identity", blob)
        stage = event["stage"]
        if stage in index_role:
            role = index_role[stage]
            member = indexes[role].get(ref["path"])
            need(member is not None and member.sha256 == blob.sha256 and ref["path"] not in consumed[role],
                 "reader stage does not bind its original DA/D index member", blob)
            consumed[role].add(ref["path"])
        groups[stage].append((event, body, blob, e))
    need(all(consumed[role] == indexes[role].keys() for role in index_role.values()), "unjoined indexed DA/D rows")
    return groups


def _views(events, headers, receipts):
    result = defaultdict(dict)
    for event in _selected(events, "DeliveryL1Visible"):
        row, raw = event["row"], event["data"]
        prefix = result[row["recipient"]]; h = raw["number"]
        need(h == len(prefix) and h in headers, "reader visible L1 prefix is not contiguous", event["raw"])
        original = headers[h][0]
        need(all(raw["header_and_transactions"][k] == original[k] for k in ("number", "hash", "parentHash", "timestamp", "transactions", "receiptsRoot"))
             and raw["hash"] == original["hash"] and raw["timestamp"] == int(original["timestamp"], 16)
             and raw["receipts"] == [receipts[tx["hash"]] for tx in original["transactions"]],
             "reader-visible L1 header/receipts differ from canonical RPC originals", event["raw"])
        prefix[h] = event
    return result


def _published(espresso, indexed, wire):
    by_path = {str(blob.path): blob for blob in indexed.values()}
    messages = []
    for record in espresso["records"]:
        q = record["q"]
        blob = by_path[record["original"]["absolute_original_path"]]
        for m in record["messages"]:
            offset, width = m["payload_offset"], m["length"]
            obj = wire.Reader(blob.raw[offset:offset + width], str(blob.path))
            obj.expect(b"GFRP\0\1")
            tag = obj.uint(1)
            if tag == 0:
                body = obj.finish(obj.frame(65_536)); parsed = wire.decode_physical(body, str(blob.path))
                messages.append((q, "body", parsed["physical"], (body,), blob.loc(offset, width)))
            else:
                need(tag == 1, "unexpected GFRP public object tag", blob)
                descriptor, target, proof = obj.frame(16_384), obj.digest(), obj.finish(obj.frame(32_768))
                messages.append((q, "proof", target, (descriptor, proof), blob.loc(offset + obj.offset - len(proof), len(proof))))
    return messages


def _assignments(records, prefix):
    out = []
    for event in records:
        detail = _detail(event)
        for item in detail["events"]:
            if "SessionAssigned" in item["body"]:
                need(prefix.compare_positions(item["position"], detail["position"]) == 0,
                     "SessionAssigned differs from its full public record position", event["raw"])
                out.append((detail["position"], item["body"]["SessionAssigned"]["descriptor"], event))
    return out


def _run_final(archive, publication, raw, final, tool, tool_inputs):
    if tool is None or archive.overlay is not None:
        return {"verdict": "INCONCLUSIVE", "detail": "no reviewed Final executable for this invocation"}
    manifest, _, binary = tool
    try:
        checked = final.invoke_final(binary, {**tool_inputs, "result": raw}, publication)
    except Missing as error:
        return {"verdict": "INCONCLUSIVE", "detail": str(error), "build_record": manifest.loc()}
    return {"verdict": "PASS" if checked["child"]["crypto_valid"] else "FAIL", "build_record": manifest.loc(), **checked}


def _through_freeze(records, assignments, cut, prefix):
    positions = {prefix.encode_position(_detail(event)["position"]): event for event in records if event["row"]["seq"] <= cut.trace_seq}
    duties = [(position, descriptor, event) for position, descriptor, event in assignments if event["row"]["seq"] <= cut.trace_seq]
    return positions, duties


def _frozen_g(archive, indexes, rows, cut, records, assignments, initial, public, credits, views, espresso,
              genesis, genesis_blob, prefix, final, tool, tool_inputs, grace):
    wire = prefix.WIRE
    config = public["config"]
    available = defaultdict(list)
    for q, tag, subject, objects, location in _published(espresso, indexes["public_bytes"], wire):
        available[tag, subject].append((q, objects, location))
    records_by_pos, assignments = _through_freeze(records, assignments, cut, prefix)
    results, physical_history = {}, {}
    parent, physical_parent = public["genesis"], genesis[0]["physical"]
    applied, sources = {}, []
    available_l1 = views["batcher"]
    timestamps = prefix.l1_schedule({"block": h, "timestamp_seconds": item["data"]["timestamp"]} for h, item in available_l1.items())
    l1_delivery_ticks = tuple(item["row"]["delivered_us"] for item in available_l1.values())
    need(all(a <= b for a, b in zip(l1_delivery_ticks, l1_delivery_ticks[1:])), "batcher L1 visibility is out of trace order")
    selected, duty_cursor = _detail(initial)["descriptor"], 0
    for interval in cut.appends:
        event = records_by_pos[interval.position]
        pos = prefix.decode_position(interval.position)
        need(pos["kind"] == "Espresso", "physical Append is not at an original Espresso position", event["raw"])
        tail = rows[interval.last].json()
        result = archive.ref(tail["physical_ancestry_ref"])
        parsed = wire.decode_result(result.raw, str(result.path))
        r = wire.Reader(result.raw, str(result.path))
        r.expect(b"H3RS\0\1")
        descriptor_bytes, target_body, proof = r.frame(16_384), r.frame(186), r.frame(32_768)
        proof_loc = result.loc(r.offset - len(proof), len(proof))
        chain = [r.frame(186) for _ in range(r.count(10))]
        anchor_tag, anchor_ref = r.uint(1), r.frame(66)
        anchor_objects = [r.frame(4096) for _ in range(r.count(16))]
        r.finish(None)
        plan = parsed["descriptor"]
        anchor = plan["anchor"]
        while duty_cursor < len(assignments) and assignments[duty_cursor][2]["row"]["seq"] < event["row"]["seq"]:
            pc, selected, assigned = assignments[duty_cursor]
            need(prefix.compare_positions(pc, pos) < 0, "prior selected duty does not precede Append", assigned["raw"])
            duty_cursor += 1
        if _h(selected["cid"]) != interval.cid and duty_cursor < len(assignments):
            pc, successor, assigned = assignments[duty_cursor]
            before = applied.get(interval.first - 1)
            need(assigned["row"]["seq"] == event["row"]["seq"] and prefix.compare_positions(pc, pos) == 0
                 and before is not None and before["position"] == pos and before["kind"] == "PHYSICAL"
                 and interval.first - 1 == selected["plan"]["window"]["h_max"] and successor["plan"]["cause"] == "Handoff"
                 and _h(successor["cid"]) == interval.cid, "same-record duty change lacks its completed physical predecessor", result)
            selected, duty_cursor = successor, duty_cursor + 1
        if not duty_cursor:
            need(plan["cause"] == 0 and anchor_tag == 0 and initial["row"]["seq"] < event["row"]["seq"],
                 "no selected duty for physical Append", event["raw"])
        observed_anchor = selected["anchor"]
        need((plan["beta"], plan["session"], plan["region"], plan["source_region"], plan["config_ref"], plan["window"], plan["cid"]) == (
            selected["plan"]["session"]["beta"], selected["plan"]["session"]["r"], selected["plan"]["region"], selected["plan"]["source_region"],
            _h(selected["plan"]["config_ref"]), [selected["plan"]["window"][k] for k in ("h_min", "h_max")], _h(selected["cid"]))
             and anchor == {"height": observed_anchor["block"]["height"], "origin": observed_anchor["block"]["origin"],
                            "timestamp_us": observed_anchor["timestamp_us"], "physical": _h(observed_anchor["block"]["block_id"])}
             and parsed["body"]["physical"] == interval.target and parsed["body"]["height"] == interval.last and plan["cid"] == interval.cid
             and bool(chain) and chain[-1] == target_body, "original physical result does not bind selected public duty and Append", result)
        if anchor_tag == 0:
            need(anchor_objects == [genesis_blob.raw] and anchor_ref == b"\0\1" + bytes.fromhex(plan["config_ref"]),
                 "H3RS genesis anchor evidence", result)
        elif anchor_tag == 1:
            prior = results.get(anchor["physical"])
            anchor_parent = applied.get(anchor["height"])
            need(prior is not None and anchor_parent is not None and prior["height"] <= anchor["height"],
                 "H3RS regional anchor lacks its earlier independently checked state", result)
            meta = tuple(anchor_parent["state"]["metadata"][k] for k in FIELDS)
            need(meta == (anchor["height"], anchor["timestamp_us"], anchor["origin"])
                 and anchor_parent["last_physical"] == anchor["physical"], "H3RS regional anchor height/origin/last physical join", result)
            anchor_bytes = (b"\0\1" + struct.pack(">QQ", anchor["height"], anchor["origin"]) + bytes.fromhex(anchor["physical"])
                            + struct.pack(">Q", anchor["timestamp_us"]) + prefix.EXECUTION.state_bytes(meta, anchor_parent["state"]["accounts"])[2:]
                            + hex_bytes(anchor_parent["native_hash"], 32))
            need(anchor_ref == b"\0\1" + bytes.fromhex(prior["cid"] + anchor["physical"])
                 and anchor_objects == [anchor_bytes], "H3RS regional anchor does not bind earlier independent execution", result)
        else:
            raise Missing("unimplemented H3RS anchor evidence type in frozen prefix")
        bodies = {}
        chain_parent, chain_height = anchor["physical"], anchor["height"]
        for body, raw_body in zip(parsed["chain"], chain, strict=True):
            h = body["height"]
            need(body["parent"] == chain_parent and h > chain_height and plan["window"][0] <= h <= plan["window"][1],
                 "sparse physical body height/parent through covered Append", result)
            if h < interval.first:
                need(physical_history.get(h) == raw_body, "known physical ancestor differs from earlier independently checked bytes", result)
            bodies[h] = (body, raw_body)
            chain_parent, chain_height = body["physical"], h
        body_fields = {body["physical"]: raw for body, raw in bodies.values()}
        observations = {}
        sources_wanted = [("body", subject, (raw_body,)) for subject, raw_body in body_fields.items()]
        sources_wanted.append(("proof", interval.target, (descriptor_bytes, proof)))
        for tag, subject, expected_bytes in sources_wanted:
            for q, objects, location in available[tag, subject]:
                if q > pos["index"]["Espresso"]:
                    break
                need(objects == expected_bytes, "public body, descriptor or Final differs from H3RS", location)
                observations.setdefault(subject if tag == "body" else "proof", (q, location))
        need(observations.keys() == body_fields.keys() | {"proof"}, "Append lacks original bodies or Final bytes", result)
        q = max(item[0] for item in observations.values())
        publication = espresso["records"][q]
        committed = espresso["records"][pos["index"]["Espresso"]]
        need(q <= committed["q"] and pos["key_us"] == committed["theta_us"]
             and committed["finalized_us"] <= event["row"]["delivered_us"]
             and pos["key_us"] < genesis[1][1] + (plan["window"][1] + 1) * config["l2_slot_us"] + grace,
             "earliest complete public result and strict SessionEnd", event["raw"])
        visible = bisect_right(l1_delivery_ticks, event["row"]["delivered_us"])
        for h in range(interval.first, interval.last + 1):
            blob = rows[h]; value = blob.json()
            meta = prefix.padding_at(observed_anchor, h, timestamps, visible, l2_slot_us=config["l2_slot_us"], t_dep_us=config["t_dep_us"],
                                     t_drift_us=config["t_drift_us"], loc=blob)
            need(pos["key_us"] < meta["timestamp_us"] + 30 * US and value["q_avail"] == q
                 and value["accepted_us"] == event["row"]["delivered_us"]
                 and value["physical_ancestry_ref"] == tail["physical_ancestry_ref"] and archive.ref(value["publication_ref"]).loc() == publication["original"],
                 "strict per-height Expire and original publication locator", blob)
            physical = bodies.get(h)
            parent = prefix.check_native_row(value, meta, parent, credits.get(h), physical_body=physical[1] if physical else None,
                                             physical_parent=physical_parent, loc=blob)
            if physical:
                physical_parent = physical[0]["physical"]
                physical_history[h] = physical[1]
            applied[h] = {**parent, "position": pos, "accepted_us": event["row"]["delivered_us"], "original": blob.loc(),
                          "physical_digest": value["physical_digest"], "source": value["source"], "last_physical": physical_parent,
                          "region": plan["region"], "session": selected["plan"]["session"], "cid": interval.cid}
        final_context = {"final": {"original": proof_loc}, "computed_subject": interval.target, "cid": interval.cid}
        verified = _run_final(archive, final_context, result, final, tool, tool_inputs)
        results[interval.target] = {"height": interval.last, "cid": interval.cid}
        sources.append({"target": interval.target, "cid": interval.cid, "q_avail": q, "append": [interval.first, interval.last], "result": result.loc(),
                        "proof": proof_loc, "publication": {key: item[1] for key, item in observations.items()}, "crypto": verified})
    return applied, sources


def _batches(archive, indexes, events, stages, headers, raw_batches, cfg, helpers, prefix, replay, *, pending_tail=None):
    previous = [cfg["genesisHeight"], cfg["genesisOrigin"], bytes(32), 0, b""]
    included = {body["receipt"]["transactionHash"]: (event, e) for event, body, _, e in stages["INCLUDED"]}
    finalized = {body["inclusion"]["path"]: e for _, body, _, e in stages["FINALIZED"]}
    prepared = {_h(e["data"]["tx_hash"]): e for e in _selected(events, "BatchPreparedAck")}
    enqueued = {_h(_detail(e)["action"]["tx_hash"]): e for e in _selected(events, "BatchActionReleased")}
    acceptances = {_key(blob.json()["position"]): blob for blob in indexes["inbox_rows"].values()}
    need(len(included) == len(prepared) == len(enqueued) == len(raw_batches) and len(acceptances) == len(indexes["inbox_rows"]),
         "batch trace roles and original receipts do not close")
    last_finalized = max((_detail(event)["height"] for event in _selected(events, "L1Finalized")), default=-1)
    results = []
    g_rows = {body["height"]: body for body in (blob.json() for blob in indexes["g_rows"].values())}
    for record in sorted(raw_batches, key=lambda value: value[2]["block_tx"]):
        tx = record[0]["hash"]
        evt, inc = included.pop(tx)
        group = [inc, prepared.pop(_h(tx)), enqueued.pop(_h(tx))]
        finalized_event = finalized.pop(evt["raw_ref"]["path"], None)
        bfile = acceptances.pop((*record[2]["block_tx"], 0), None)
        included_only = pending_tail is not None and finalized_event is None and bfile is None and record[2]["block_tx"][0] > last_finalized
        if not included_only:
            need(bfile is not None and finalized_event is not None and not pending_tail,
                 "indexed finalized batcher Inbox acceptance missing at original receipt position", record[2]["receipt"])
            group.append(finalized_event)
        batch, report = _local_decoder("delivery")._batch(archive, indexes, group, headers, record, cfg, helpers,
                                                          previous_cursor=previous, indexed_acceptance=bfile, included_only=included_only)
        previous = batch["cursor_wire"]
        pc = prefix.decode_position(batch["gpos"], report["receipt"])
        last = batch["submission"]["last_height"]
        need(last in g_rows and prefix.compare_positions(g_rows[last]["position"], pc) <= 0 and prefix.encode_position(pc) in replay,
             "signed batch gpos does not cover its original terminal height", report["receipt"])
        if included_only:
            pending_tail.append({**report, "status": "INCLUDED_NOT_FINALIZED_AT_STOP"})
        else:
            results.append((batch, report))
    need(not finalized and not acceptances, "unjoined finalized batcher Inbox acceptances")
    return results


def _keyed(stages, stage, reader):
    pairs = [(body["height"] if stage == "D_EXECUTED" else _key(body["position"]), (e, body, blob, outer))
             for e, body, blob, outer in stages[stage] if e["reader"] == reader]
    keys = dict(pairs)
    need(len(keys) == len(pairs), f"duplicate {reader} {stage} position or height")
    return keys


def _reader_genesis(reader, first, observations, genesis, terminal_only, prefix):
    if first is None:
        raise Missing(f"{reader} original D row h1")
    stage, row, blob, execution = first
    need(stage["reader"] == reader and prefix._same_json(genesis, row["parent"]),
         f"{reader} first D execution does not bind its own genesis parent", blob)
    if terminal_only:
        need((execution["row"]["source"], execution["row"]["recipient"]) == ("batch-delivery", reader),
             f"{reader} first D execution trace has a different reader", blob)
        need(not observations, "no-freeze reader unexpectedly emitted a freeze-tracker genesis observation",
             observations[0]["raw"] if observations else None)
    else:
        need(len(observations) == 2 and all(prefix._same_json(genesis, _detail(event)) for event in observations),
             "original D genesis observations differ from bound genesis")
    return blob.loc()


def _derived_rows(reader, batches, stages, views, events, cfg, genesis, public, credits, helpers, frame, prefix, window, *, allow_tail=False, terminal_only=False):
    delivery = _local_decoder("delivery")
    own_visible = _keyed(stages, "READER_VISIBLE", reader)
    own_da = _keyed(stages, "DA_READ", reader)
    own_d = _keyed(stages, "D_EXECUTED", reader)
    genesis_events = _selected(events, "DGenesisObserved")
    first_parent = _reader_genesis(reader, own_d.get(1), genesis_events, public["genesis"], terminal_only, prefix)
    parent, physical_parent = public["genesis"], genesis[0]["physical"]
    output, pending_tail, opened = {}, None, 0
    previous_execution = (-1, -1)
    for batch, report in batches:
        pos, submission = batch["position"], batch["submission"]
        b = pos["block"]
        key = _key(pos)
        if key not in own_visible and allow_tail:
            pending_tail = {"stage": "READER_VISIBLE", "position": pos, "original_receipt": report["receipt"]}
            break
        if key not in own_visible:
            raise Missing(f"{reader} original Inbox visibility at {pos}")
        ve, observed, vis_blob, _ = own_visible.pop(key)
        service_ref_us = delivery._accepted(observed["acceptance"], reader, batch, vis_blob)
        visible = observed["visible_us"]
        need(b in views[reader] and views[reader][b]["row"]["delivered_us"] == visible == ve["tick_us"]
             and report["finalized_us"] <= service_ref_us <= visible, "D reader's own finalized Inbox visibility", vis_blob)
        if key not in own_da and allow_tail:
            pending_tail = {"stage": "DA_READ", "position": pos, "original_receipt": report["receipt"]}
            break
        if key not in own_da:
            raise Missing(f"{reader} original DA opening at {pos}")
        de, da, da_blob, _ = own_da.pop(key)
        raw_frame = hex_bytes(da["frame_bytes"])
        need(helpers[0].keccak256(raw_frame) == batch["commitment"] == hex_bytes(da["commitment"], 32)
             and da["attestation"] == submission and da["position"] == pos and visible <= de["tick_us"],
             "own reader DA bytes do not open accepted Inbox commitment", da_blob)
        records = _local_decoder("delivery").decode_frame(frame, raw_frame)
        need([record["height"] for record in records] == list(range(submission["first_height"], submission["last_height"] + 1))
             and records[-1]["origin"] == submission["next"]["origin"]
             and da["frame"] == {"channel_id": list(raw_frame[6:22]), "records": [
                 {"block_number": x["height"], "epoch_num": x["origin"], "transactions": [list(tx) for tx in x["transactions"]]} for x in records]},
             "full certified batch frame range/origin and raw summary", da_blob)
        opened += 1
        for index, record in enumerate(records):
            h, origin = record["height"], record["origin"]
            if h not in own_d and allow_tail:
                pending_tail = {"stage": "D_EXECUTED", "position": pos, "height": h, "original_receipt": report["receipt"]}
                break
            if h not in own_d:
                raise Missing(f"{reader} original independent execution h{h}")
            row_event, row, blob, execution_event = own_d.pop(h)
            current_execution = (row_event["tick_us"], execution_event["row"]["seq"])
            need(current_execution > previous_execution, "reader execution precedes its own verified parent", blob)
            previous_execution = current_execution
            last = parent["state"]["metadata"]
            ts = genesis[1][1] + (h - genesis[1][0]) * cfg["l2_slot_us"]
            cutoff = min(last["origin"], origin) + window
            need(origin in views[reader] and views[reader][origin]["row"]["delivered_us"] <= visible
                 and (h, ts) == (last["height"] + 1, last["timestamp_us"] + cfg["l2_slot_us"])
                 and 0 <= origin - last["origin"] <= 1 and b <= cutoff,
                 "D adopted origin, contiguous slot or inclusive native cutoff", blob)
            t_origin = views[reader][origin]["data"]["timestamp"] * US
            need(t_origin <= ts <= t_origin + cfg["t_drift_us"] and de["tick_us"] <= row_event["tick_us"], "D drift or DA/execute ordering", blob)
            need(row["parent"] == parent, "D row parent differs from this reader's earlier independent state", blob)
            if h not in credits:
                raise Missing(f"original DEP row {h} for {reader}")
            txs = record["transactions"]
            ran = prefix.EXECUTION.execute([last[k] for k in FIELDS], parent["state"]["accounts"], _h(parent["native_hash"]),
                                           [h, ts, origin], credits[h], [struct.unpack(">BBQQ", tx[1:]) for tx in txs])
            md = dict(zip(FIELDS, (h, ts, origin)))
            virtual = {"metadata": md, "pre_state_root": _array(ran["pre_state_root"]), "dep": [_array(x) for x in ran["dep"]],
                       "transactions": [list(tx) for tx in txs]}
            native = {"metadata": md, "parent": parent["native_hash"], "dep": virtual["dep"], "kept": [_array(x) for x in ran["kept"]],
                      "post_state_root": _array(ran["post_state_root"])}
            physical = {"metadata": md, "parent": _array(physical_parent), "pre_state_root": virtual["pre_state_root"], "transactions": virtual["transactions"]}
            encoded = (b"\0\1" + bytes.fromhex(physical_parent) + struct.pack(">QQQ", h, ts, origin) + bytes(virtual["pre_state_root"])
                       + prefix.EXECUTION.byte_vector(txs))
            physical_parent = prefix.WIRE.domain_hash("PoC/PhysicalBlock/v1", encoded)
            state = {"metadata": md, "accounts": ran["accounts"]}
            expected = {"virtual_block": virtual, "native_block": native, "native_hash": _array(ran["native_hash"]), "state": state,
                        "physical_block": physical, "cause": {"kind": "accepted_batch", "position": pos, "record_index": index,
                                                               "substituted": False, "commitment": list(batch["commitment"])}}
            need(row["derived"] == expected and row["height"] == h and row["native_hash"] == expected["native_hash"]
                 and row["post_root"] == native["post_state_root"] and row["parent_origin"] == last["origin"]
                 and row["parent_deadline"] == last["origin"] + window and row["inclusion"] == {
                     "block_hash": batch["receipt"]["blockHash"], "inclusion_block": b, "position": pos, "record_deadline": origin + window,
                     "record_index": index, "record_origin": origin, "timestamp": batch["timestamp_s"]},
                 "D row disagrees with independent execution, parent, inclusion or native cutoff", blob)
            parent = {"state": state, "native_hash": expected["native_hash"], "anchor": {"timestamp_us": ts,
                       "block": {"height": h, "origin": origin, "block_id": _array(ran["derived_anchor_id"])}}}
            output[h] = {**expected, "original": blob.loc(), "execution_trace": row_event["event_id"], "included_us": report["included_us"],
                         "finalized_us": report["finalized_us"], "visible_us": visible, "da_us": de["tick_us"], "executed_us": row_event["tick_us"],
                         "position": pos, "inclusive_native_cutoff": cutoff, "accepted": vis_blob.loc(), "da": da_blob.loc()}
        if pending_tail:
            break
    need(not own_visible and not own_da and not own_d, "unjoined reader-specific accepted/DA/D evidence")
    return {"reader": reader, "genesis_parent_in_own_first_execution": first_parent,
            "unlabelled_genesis_observations": [event["loc"] for event in genesis_events], "rows": output, "own_l1_prefix_through": max(views[reader]),
            "owned_frames_opened": opened, "execution_uses_g_as_input": False,
            **({"independent_terminal_head": parent} if terminal_only else {}),
            **({"post_prefix_pending": pending_tail} if allow_tail else {})}


def _applied(controls, records, assignments, frozen, terminal, events, prefix, cfg, *, initial=None, recovery_source=None, grace=None):
    force_records = [event for event in records if _detail(event)["position"]["kind"] == "Force"]
    resolution_events = _selected(events, "ForceResolution")
    applied, matched_count = [], 0
    for control in controls:
        pos = {"kind": "Force", "key_us": control["act_us"], "index": {"L1": control["position"]}}
        matching = [event for event in force_records if prefix.compare_positions(_detail(event)["position"], pos) == 0]
        time_eligible = pos["key_us"] <= terminal
        need(len(matching) <= 1 and (time_eligible or not matching), "duplicate Force application or application before activation", control["originals"]["receipt"])
        status = "APPLIED" if matching else "TIME_ELIGIBLE_UNAPPLIED" if time_eligible else "INCLUDED_AND_FINALIZED_FUTURE_ACTIVATION"
        if initial is not None and control["observed"]["ForceFinalized"] is None:
            need(not matching, "unfinalized original Authority record was applied", control["originals"]["receipt"])
            status = "INCLUDED_NOT_FINALIZED"
        control.update(activation_time_eligible_at_stop=time_eligible, application_records=len(matching),
                       activation_status=status)
        if not matching:
            continue
        rec, = matching
        matched_count += 1
        need(uint(rec["row"]["delivered_us"]) and rec["row"]["delivered_us"] >= pos["key_us"],
             "original public Force application before activation", rec["raw"])
        seq = rec["row"]["seq"]
        before = [(pc, desc, event) for pc, desc, event in assignments if event["row"]["seq"] < seq and prefix.compare_positions(pc, pos) < 0]
        need(bool(before) or (initial is not None and initial["row"]["seq"] < seq), "no observed predecessor duty for original Force", rec["raw"])
        old_pc, old, previous_event = before[-1] if before else (None, _detail(initial)["descriptor"], initial)
        old_plan, c = old["plan"], control["payload"]
        replay = _detail(rec)
        resolution = [e for e in resolution_events if prefix.compare_positions(e["data"]["record_position"], pos, e["raw"]) == 0]
        need(len(resolution) == 1 and resolution[0]["data"]["events"] == replay["events"], "ForceResolution does not bind its original replay effects", rec["raw"])
        resolved, = resolution
        need(uint(resolved["row"]["delivered_us"]) and resolved["row"]["delivered_us"] == rec["row"]["delivered_us"] and resolved["row"]["seq"] > seq,
             "ForceResolution does not follow actual public application at its virtual tick", resolved["raw"])
        if initial is not None:
            need(replay.get("input") == {"target_beta": c["target_beta"], "position": control["position"], "control_seq": c["control_seq"]},
                 "Force public input differs from independently verified receipt payload", rec["raw"])
        need(not replay["append"], "Force replay record unexpectedly modifies G", rec["raw"])
        halted = any(e["row"]["seq"] < seq for e in _selected(events, "PublicHalt"))
        if halted or c["target_beta"] != old_plan["session"]["beta"]:
            need(not replay["events"] and resolved["data"]["applied"] is None, "halted or stale Force changed the public branch", rec["raw"])
            control["activation_status"] = "NOOP_HALTED" if halted else "NOOP_STALE_BRANCH"
            continue
        nexts = [desc for pc, desc, event in assignments if event["row"]["seq"] == seq and prefix.compare_positions(pc, pos) == 0]
        need(len(nexts) == 1, "Force record does not bind one actual assignment", rec["raw"])
        new, = nexts
        prior = {h: row for h, row in frozen.items() if prefix.compare_positions(row["position"], pos) < 0}
        need(bool(prior) and sorted(prior) == list(range(1, max(prior)+1)), "missing independent G before Force predecessor", rec["raw"])
        contributions = [h for h, row in prior.items() if row["kind"] == "PHYSICAL" and row["source"]["cid"] == old["cid"]
                         and (old_pc is None or prefix.compare_positions(row["position"], old_pc) > 0)]
        anchor_height = max(prior)
        physical = max(h for h, row in prior.items() if row["physical_digest"] is not None)
        anchor = {"timestamp_us": prior[anchor_height]["state"]["metadata"]["timestamp_us"],
                  "block": {"height": anchor_height, "origin": prior[anchor_height]["state"]["metadata"]["origin"],
                            "block_id": prior[physical]["physical_digest"]}}
        region, order, mask = old_plan["region"], c["order"], c["enabled_mask"]
        at = order.index(region)
        target = next((candidate for candidate in order[at+1:] + order[:at+1] if mask & (1 << candidate)), None)
        ready = pos["key_us"] + 3 * US
        h_min = max(anchor_height + 1, (ready - cfg["genesis"]["timestamp_us"]) // cfg["l2_slot_us"] + 1)
        wanted = {"session": {"beta": old_plan["session"]["beta"] + 1, "r": old_plan["session"]["r"] + int(bool(contributions))},
                  "source_region": region, "region": target, "window": {"h_min": h_min, "h_max": h_min + 9}}
        need(new["anchor"] == anchor
             and all(new["plan"][k] == value for k, value in wanted.items()), "Force differs from rule on actual predecessor G and duty", rec["raw"])
        closure = {"body": {"BranchClosed": {"branch": old_plan["session"]["beta"], "reason": "Force"}}, "position": pos}
        need([e for e in replay["events"] if "BranchClosed" in e["body"]] == [closure]
             and resolved["data"]["applied"]["cid"] == new["cid"] and resolved["data"]["applied"]["branch"] == wanted["session"]["beta"],
             "Force does not close the actual old branch and bind its one successor", rec["raw"])
        keys = None
        if recovery_source is not None:
            first_missing = anchor_height + 1
            expire = cfg["genesis"]["timestamp_us"] + first_missing * cfg["l2_slot_us"] + 30 * US
            session_end = cfg["genesis"]["timestamp_us"] + (h_min + 10) * cfg["l2_slot_us"] + grace
            keys = {"next_missing_height": first_missing, "earliest_missing_expiry_us": expire, "session_end_us": session_end,
                    "deadline_us": min(expire, session_end), "frontier_sha256": recovery_source}
            need(resolved["data"].get("public_recovery_keys") == keys and resolved["data"]["applied"]["deadline_us"] == keys["deadline_us"],
                 "Force recovery keys differ from independent public Expire/SessionEnd minimum", resolved["raw"])
        applied.append({"position": pos, "record": rec, "descriptor": new, "old_descriptor": old, "control": control,
                        "predecessor": previous_event, "expected": wanted, "contributions": contributions, "prior": prior,
                        **({"recovery_keys": keys} if keys is not None else {})})
    need(matched_count == len(force_records) == len(resolution_events), "unmatched original Force application records")
    return applied


def _ordering_watermark(indexed, events, waits, reader, before, act, espresso):
    delivery = _local_decoder("delivery")
    received = []
    for event in _selected(events, "SlowGfrOrderingDelivered"):
        row = event["row"]
        if row["seq"] >= before:
            continue
        data = _detail(event)
        q = data["q"]
        need(uint(q) and q == len(received) and q < len(espresso["records"]) and row["source"] == "ordering"
             and row["recipient"] == reader and row["outcome"] == "COMMITTED", "slow ordering delivery role or contiguous q", event["raw"])
        record = espresso["records"][q]
        original = delivery._indexed(indexed, data["raw_ref"], event["raw"])
        need(original.loc() == record["original"] and uint(data["theta_us"]) and data["theta_us"] == record["theta_us"]
             and row["produced_us"] == record["finalized_us"] <= row["delivered_us"],
             "slow ordering delivery differs from original PELG or finalization time", event["raw"])
        received.append({"q": q, "theta_us": record["theta_us"], "event": event["loc"], "pelg": record["original"], "trace_seq": row["seq"]})
    need(received and received[-1]["theta_us"] >= act, "original slow ordering watermark does not cover Force activation")
    for wait in waits:
        prior = [item for item in received if item["trace_seq"] < wait["row"]["seq"]]
        tip = _detail(wait)["ordering_tip"]
        need(bool(prior) and tip == [prior[-1]["q"], prior[-1]["theta_us"]] and all(map(uint, tip)),
             "slow WAIT ordering tip differs from its earlier original deliveries", wait["raw"])
    return received[-1]


def _position_commit(events, claim, side, reader, pos, comparison, prefix):
    original = [e for e in _selected(events, "IndependentGfrCommitted") if _detail(e)["reader"] == reader
                and prefix.compare_positions(_detail(e)["projection"]["pc"], pos, e["raw"]) == 0]
    need(len(original) == 1, f"{side} {reader} commit at full public position", comparison)
    event, = original
    row = event["row"]
    need(claim["reader"] == reader and row["source"] == reader and row["recipient"] == "hub" and row["outcome"] == "COMMITTED"
         and row["raw_ref"] == claim["raw_ref"] and uint(claim["committed_us"]) and row["delivered_us"] == claim["committed_us"],
         f"{side} commit role/reference/capture time differs from original event", event["raw"])
    return event


def _slow(archive, indexes, events, active, headers, receipts, genesis, prefix, espresso):
    delivery = _local_decoder("delivery")
    reader = "slow-gfr-control"
    pos = active["position"]
    block = pos["index"]["L1"]["block"]
    restored = _selected(events, "SlowGfrL1Delivered")
    for h, event in enumerate(restored):
        body = _detail(event)
        need(body["height"] == h and event["row"]["recipient"] == reader and event["row"]["outcome"] == "COMMITTED",
             "slow reader original L1 delivery is not contiguous", event["raw"])
    arrival = delivery._one((event for event in restored if _detail(event)["height"] == block), "slow restored Force L1 block")
    act = _detail(arrival)
    command_rows = []
    for reference in act["commands"]:
        original = delivery._indexed(indexes["l1_transactions_receipts"], reference["command"], arrival["raw"])
        rpc = delivery._indexed(indexes["l1_transactions_receipts"], reference["rpc"], arrival["raw"])
        pair = original.json()
        req, reply = pair["command"], pair["reply"]
        need(req["id"] == reply["id"] == reference["id"] and req["reader"] == reader and reply["status"] == "ready"
             and reply["visible_heights"][reader] == block and reply["finalized_height"] >= block,
             "slow restore command/reply wrong reader or finalized prefix", original)
        command_rows.append((req, reply, original, rpc))
    (dq, dr, _, _), (rq, rr, reply_original, rpc_original) = command_rows
    need(dq["op"] == "deliver" and dq["through_height"] == block and dr["result"] == {"delivered_through": block, "reader": reader}
         and rq["op"] == "read" and rq["query"] == {"kind": "block", "height": block}, "slow deliver plus named original block read", reply_original)
    body = rr["result"]["block"]
    upstream, upstream_loc = headers[block]
    need(body["number"] == block and body["hash"] == act["block_hash"] == upstream["hash"]
         and all(body["header_and_transactions"][k] == upstream[k] for k in ("number", "hash", "parentHash", "timestamp", "transactions", "receiptsRoot"))
         and body["receipts"] == [receipts[tx["hash"]] for tx in upstream["transactions"]]
         and rr["result"]["control_coverage_through"] >= block, "slow cached named block does not bind upstream Anvil hex/receipts", reply_original)
    waits, withheld = _selected(events, "SlowGfrWait"), _selected(events, "SlowGfrL1Withheld")
    need(bool(waits and withheld), "no recorded slow-reader wait or withholding")
    for event in withheld:
        data = _detail(event)
        need(event["row"]["outcome"] == "WAIT" and event["row"]["seq"] < arrival["row"]["seq"]
             and data["height"] == block and data["verified_through"] == block - 1 and data["advertised_through"] >= block,
             "slow withheld label conflicts with verified L1 prefix", event["raw"])
    for event in waits:
        data = _detail(event)
        need(event["row"]["outcome"] == "WAIT" and event["row"]["seq"] < arrival["row"]["seq"]
             and data["l1_verified_through"] == block - 1 and {"height": block, "kind": "L1Header"} in data["missing"]
             and prefix.compare_positions(data["pc"], pos) < 0 and not data.get("append"),
             "slow WAIT applied unsupported Force or claimed verified missing block", event["raw"])
    matched = delivery._event(events, "SamePositionGfrComparison")
    compare = _detail(matched)
    need(compare["position"] == pos and compare["gpos"] == prefix.encode_position(pos).hex(), "comparison does not select exact Force position", matched["raw"])
    healthy, slow = (archive.ref(compare[k]["raw_ref"]) for k in ("healthy", "slow"))
    healthy_commit = _position_commit(events, compare["healthy"], "healthy", "batcher", pos, matched["raw"], prefix)
    slow_commit = _position_commit(events, compare["slow"], "slow", reader, pos, matched["raw"], prefix)
    need(healthy_commit["row"]["seq"] < matched["row"]["seq"] and arrival["row"]["seq"] < slow_commit["row"]["seq"] < matched["row"]["seq"],
         "comparison precedes a source commit or slow Force precedes original block restoration", slow)
    watermark = _ordering_watermark(indexes["public_bytes"], events, waits, reader, slow_commit["row"]["seq"], pos["key_us"], espresso)
    hp, sp = healthy.json(), slow.json()
    need(hp["reader"] == compare["healthy"]["reader"] == "batcher" and sp["reader"] == compare["slow"]["reader"] == reader
         and hp["gpos"] == sp["gpos"] == compare["gpos"] and hp["projection"] == sp["projection"],
         "healthy and slow original projections differ at full public position", matched["raw"])
    projection = hp["projection"]
    need(projection["pc"] == pos and projection["tail"] == {"next": active["descriptor"]}
         and projection["events"] == _detail(active["record"])["events"]
         and projection["branch"] == active["expected"]["session"]["beta"], "same-position Tail/events differ from independently checked Force", healthy)
    expected_rows = [{"height": h, "native_hash": row["native_hash"], "parent": row["native_block"]["parent"], "physical_digest": row["physical_digest"],
                      "position": row["position"], "post_root": row["native_block"]["post_state_root"]} for h, row in active["prior"].items()]
    need(projection["g_prefix"] == {"genesis": genesis, "rows": expected_rows}, "same-position full ordered prefix differs from independent G", healthy)
    payload = active["control"]["payload"]
    floor = max(block, payload["signed_floor"])
    basis_height = max(floor, active["descriptor"]["plan"]["reference_block"]["origin"])
    policy = {"branch": projection["branch"], "control_seq": payload["control_seq"], "floor": floor, "force": pos["index"]["L1"],
              "mask_and_order": [payload["enabled_mask"], *payload["order"]], "signed_floor": payload["signed_floor"]}
    basis = struct.pack(">4Q4B3Q", *_key(policy["force"]), policy["control_seq"], *policy["mask_and_order"],
                        policy["signed_floor"], floor, basis_height) + hex_bytes(headers[basis_height][0]["hash"], 32)
    need(projection["l1_floor"] == floor and projection["history"] == {"policies": [policy], "plan_bases": [
        {"cid": active["descriptor"]["cid"], "basis": basis.hex()}]}, "same-position policy history differs from independent receipt/header basis", healthy)
    control = next(c for c in _detail(active["record"])["events"] if "SessionAssigned" in c["body"])
    return {"position": pos, "comparison": matched["loc"], "healthy": healthy.loc(), "slow": slow.loc(), "waits": [e["loc"] for e in waits],
            "withheld": [e["loc"] for e in withheld], "restore_tick_us": arrival["row"]["delivered_us"], "restore": arrival["loc"],
            "cached_read": reply_original.loc(), "cached_rpc": rpc_original.loc(), "upstream_header": upstream_loc,
            "history": projection["history"], "assignment_event": control["position"], "ordering_watermark": watermark,
            "authority_activation_us": pos["key_us"], "actual_application_us": active["record"]["row"]["delivered_us"],
            "healthy_capture_us": healthy_commit["row"]["delivered_us"], "healthy_commit_event": healthy_commit["loc"],
            "slow_commit_us": slow_commit["row"]["delivered_us"], "slow_commit_event": slow_commit["loc"]}


def check_case(archive, report, pins, files, bundle, scenario, indexes, events, trace_blob, originals, end, final_build):
    facts = report["checked_prefix"]
    prefix, ctrl, delivery, final = (_local_decoder(name) for name in ("prefix", "controls", "delivery", "final_evidence"))
    case_id = scenario["case_id"]
    final_case = _local_decoder("final_cases") if pins.get("final_suite") and case_id != "K3" else None
    if final_case:
        final_case.check_scenario(case_id, scenario["end"])
        final_case.finish(report, case_id, None)
    helpers, shared = ctrl._helpers(pins)
    headers, receipt_rows, _ = originals
    receipts = {raw["transactionHash"]: raw for raw, _ in receipt_rows}
    transactions = ctrl._transactions(originals, helpers)
    roles = set(transactions)
    if final_case and case_id == "long":
        need({"creation", "submitBatch"} <= roles <= {"creation", "submitForce", "submitBatch"}, "unexpected original long L1 transaction role")
    else:
        need(roles == {"creation", "submitForce", "submitBatch"}, "unexpected original L1 transaction role")
    birth = delivery._one(transactions["creation"], "original Authority CREATE")
    boot, cfg, committee, caller = ctrl._bootstrap(birth, headers, archive.ref(files["binary_committee_authority"]), events, helpers)
    all_included = [tx for group in transactions.values() for tx in group]
    last_finalized = max((_detail(e)["height"] for e in _selected(events, "L1Finalized")), default=-1) if final_case and case_id == "long" else None
    verified = [ctrl._force(record, all_included, headers, events, helpers, cfg, committee, caller, allow_unfinalized_after=last_finalized)
                for record in transactions.get("submitForce", ())]
    controls, domains = [v[0] for v in verified], [v[1] for v in verified]
    scene = {"run_id": scenario["run_id"], "profile_hash": files["profile"]["sha256"]}
    kinds = {"SignerObservation", "Poll", "ProbeRoundDelivered", "SignDue", "Prepared", "ForceIncluded", "ForceFinalized", "ForceResolution"}
    logs, _, governance = ctrl._governance(indexes["signer_decisions"], archive, events, kinds, controls, domains,
                                          committee.members, helpers[0], scene,
                                          unreleased_context=(helpers[1], cfg, caller) if final_case else None,
                                          keep_decision_logs=case_id != "long")
    for control in controls:
        control["queue"] = governance["queues_by_request"][control["payload"]["request_id"]]
    facts["controls"] = {"bootstrap": boot, "authority": controls, "governance": governance, "shared": shared}
    report["independently_verified_controls"] = len(controls)
    report["missing_facts"].extend(["independent full H3 delivery-record digest and scheduler wave remain unverified",
                                    "full governance State transition replay and complete general G authorization remain unverified"])

    frozen = bundle["frozen_prefix"]
    need(not final_case or case_id != "K4" or frozen is None, "K4 requires an original null frozen-prefix field")
    terminal = end["row"]["delivered_us"]
    records = _selected(events, "GfrReplayRecord")
    provenance, supplementary = delivery._supplemental(archive, pins)
    if frozen is None and final_case and case_id == "K4":
        genesis_blob = supplementary.get("runtime/genesis.bin")
        if genesis_blob is None:
            raise Missing("original approved K4 runtime/genesis.bin")
    elif frozen is None:
        raise Missing("original frozen prefix index and marker")
    else:
        original_index = archive.ref(frozen["rows"])
        refs = original_index.json()
        genesis_ref = refs[0]
        genesis_blob = archive.ref(genesis_ref)
    public = archive.ref(files["public_config"]).json()
    config = public["config"]
    genesis = delivery._genesis(genesis_blob, prefix.WIRE, public["genesis"])
    need(prefix.EXECUTION.digest("PoC/ExecutionState/v1", prefix.EXECUTION.state_bytes(genesis[1], genesis[2])) == _h(config["genesis_state_root"])
         and genesis[3] == _h(config["genesis_native_hash"]), "frozen original genesis roots", genesis_blob)
    if final_case:
        tail = prefix.last_replay_at_tick(records, terminal, genesis_height=genesis[1][0], first_source_seq=0)
        tail_rows = {blob.json()["height"]: blob for blob in indexes["g_rows"].values()}
        need(len(tail_rows) == len(indexes["g_rows"]) and sorted(tail_rows) == list(range(1, tail.height + 1)),
             "terminal G index does not match complete authoritative Append extent", end["raw"])
        prefix.verify_append_rows(tail_rows, tail)
        terminal_detail = _detail(end)
        need(terminal_detail["height"] == tail.height and prefix.encode_position(terminal_detail["replay_pc"]) == tail.position,
             "terminal G head/public position differs from original record", end["raw"])
    if frozen is None:
        need(not _selected(events, "FrozenPrefix"), "K4 no-freeze case supplied a frozen marker", end["raw"])
        cut, rows, checked = tail, tail_rows, {"height": tail.height, "gpos": tail.position.hex(), "frozen": False}
        facts["frozen"] = None
        facts["terminal_g"] = checked
    else:
        freeze = scenario["end"]["freeze"]
        if freeze["kind"] == "at_tick":
            cut = prefix.last_replay_at_tick(records, freeze["tick_us"], genesis_height=genesis[1][0], first_source_seq=0)
        else:
            cut = prefix.first_covering(records, freeze["height"], genesis_height=genesis[1][0], first_source_seq=0)
        marker = delivery._event(events, "FrozenPrefix")
        start, length = marker["loc"]["byte_offset"], marker["loc"]["byte_length"]
        checked = prefix.verify_frozen_index(archive, cut, marker, trace_blob.raw[start:start+length], frozen, genesis_ref)
        rows = dict(enumerate(archive.index(original_index).values()))
        need(all(ref["path"] in indexes["g_rows"] and indexes["g_rows"][ref["path"]].sha256 == ref["sha256"] for ref in refs[1:]),
             "frozen rows do not bind indexed G originals", original_index)
        checked.update(source_seq=cut.source_seq, record_id=cut.record_id, previous_height=cut.previous_height,
                       record_original=cut.loc, marker_event=marker["loc"], record_id_is_original_join=True)
        facts["frozen"] = checked
    dep = prefix.WIRE.decode_dep(supplementary["runtime/dep.bin"].raw, "registered runtime DEP")
    dep_input = archive.ref(files["dep"])
    source_dep = dep_input.json()["fixture"]
    need(dep == dict(enumerate(source_dep["rows"], source_dep["first_height"]))
         and prefix.WIRE.domain_hash("PoC/DepFixture/v1", supplementary["runtime/dep.bin"].raw) == _h(config["dep_fixture_hash"]),
         "original config-bound DEP package and runtime bytes disagree", dep_input)
    credits = {h: [(row["to"], row["amount"]) for row in values] for h, values in dep.items()}
    expected = pins["final_build_record"] if final_case else _frozen_source_ledger(pins["producer_candidate"], pins).json()["final_build_record"]
    specified = final_build or (Path(expected["path"]), expected["sha256"])
    tool = None
    if not archive.overlay and specified[1] == expected["sha256"]:
        try:
            tool = final._trusted_build(*specified)
        except (Missing, ValueError, TypeError, KeyError, OSError) as error:
            report["missing_facts"].append(f"reviewed Final helper unavailable: {error}")
    need(any(blob.path == supplementary["runtime/registry.bin"].path and blob.sha256 == supplementary["runtime/registry.bin"].sha256
             for blob in indexes["identity_journals"].values()), "supplemental registry does not bind identity index")
    tool_inputs = {"registry": supplementary["runtime/registry.bin"], "config": supplementary["runtime/config.bin"],
                   "package_registry": archive.ref(files["registry"]), "package_config": archive.ref(files["public_config"])}
    views = _views(events, headers, receipts)
    assignments = _assignments(records, prefix)
    launch = [e for e in _selected(events, "Create") if _detail(e)["descriptor"]["plan"]["cause"] == "Genesis"]
    need(bool(launch) and all(_detail(e)["descriptor"] == _detail(launch[0])["descriptor"] for e in launch), "inconsistent original genesis duty")
    execution_cut, execution_rows = (tail, tail_rows) if final_case else (cut, rows)
    g, sources = _frozen_g(archive, indexes, execution_rows, execution_cut, records, assignments, launch[0], public, credits, views, facts["espresso"],
                           genesis, genesis_blob, prefix, final, tool, tool_inputs, scenario["grace_us"])
    visible_g = {h: row for h, row in g.items() if h <= cut.height}
    if not final_case:
        visible_g = {h: {k: value for k, value in row.items() if k not in ("last_physical", "region", "session", "cid")} for h, row in visible_g.items()}
    checked.update(g=visible_g, physical_results=[source for source in sources if source["append"][1] <= cut.height],
                   supplemental_provenance=provenance, supplemental_originals=[blob.loc() for blob in supplementary.values()], dep=dep_input.loc())
    if final_case and frozen is not None:
        facts["post_freeze_g"] = {"gpos": tail.position.hex(), "height": tail.height, "last_record": tail.loc,
                                  "rows": [row["original"] for h, row in g.items() if h > cut.height]}
    assertions = report["protocol_assertions"]
    for item in sources:
        assertions.append({"id": "FROZEN_PHYSICAL_FINAL", "subject": item["target"], "verdict": item["crypto"]["verdict"],
                           "original": item["proof"], "detail": "actual canonical physical result Final"})
        if final_case and assertions[-1]["verdict"] == "FAIL" and report["verdict"] != "FAIL":
            report.update(verdict="FAIL", first_difference=assertions[-1])
    frontier = next((ref["sha256"] for ref in report["binding"]["producer_codec_sources"] if ref["path"].endswith("viewer-gfr/src/frontier.rs")), None) if final_case else None
    if final_case and frontier is None:
        raise Missing("candidate-bound public frontier source for Force recovery deadlines")
    applied = _applied(controls, records, assignments, g, terminal, events, prefix, config,
                       initial=launch[0] if final_case else None, recovery_source=frontier, grace=scenario["grace_us"])
    facts["controls"].update(authorized_inclusions=len(controls), finalized_inclusions=sum(c["observed"]["ForceFinalized"] is not None for c in controls),
                             applied=len(applied), future_at_stop=sum(c["activation_status"] == "INCLUDED_AND_FINALIZED_FUTURE_ACTIVATION" for c in controls))
    if final_case:
        final_case.check_history(report, case_id, archive, supplementary, records, assignments, launch[0], applied, g, cfg=config,
                                 grace=scenario["grace_us"], prefix=prefix, facts=facts, events=events, logs=logs, controls=controls, bootstrap=boot,
                                 domains=domains, frontier=frontier, ctrl=ctrl, rules=helpers[-1], terminal=terminal,
                                 l1_originals=(indexes["l1_transactions_receipts"], headers, receipts) if case_id == "K2" else None,
                                 policy=archive.ref(files["policy_history"]) if case_id == "long" else None)
    else:
        _check_k3(archive, report, facts, events, applied, assignments, headers, receipts, indexes, public, prefix)

    _check_reader_coverage(archive, report, case_id if final_case else "K3", scenario, indexes, events, end, cut, g, credits,
                           original_headers=headers, raw_batches=transactions["submitBatch"], cfg=cfg, helpers=helpers, views=views,
                           config=config, genesis=genesis, public=public, pins=pins, prefix=prefix, records=records)
    if final_case:
        final_case.finish(report, case_id, cut.height)


def _check_k3(archive, report, facts, events, applied, assignments, headers, receipts, indexes, public, prefix):
    delivery = _local_decoder("delivery")
    assertions = report["protocol_assertions"]
    first = delivery._one(applied, "applied K3 Force before terminal")
    assignments_after = [event for _, _, event in assignments]
    need(first["predecessor"] in assignments_after, "Force predecessor not bound to actual assignment")
    h14 = facts["frozen"]["g"].get(14)
    observed = {"pre_force_physical_heights": first["contributions"], "anchor_height": first["descriptor"]["anchor"]["block"]["height"],
                "session": first["expected"]["session"], "source_region": first["expected"]["source_region"], "target": first["expected"]["region"],
                "window": first["expected"]["window"], "actual_h14": h14["kind"] if h14 is not None else None}
    facts["controls"]["actual_first_force"] = observed
    assertions += [{"id": "ACTUAL_PREDECESSOR_FORCE_RULE", "verdict": "PASS", "original": first["record"]["loc"],
                    "detail": "actual predecessor contribution determines r; receipt, window and target agree"},
                   {"id": "F1_K3_STIMULUS_COVERAGE", "verdict": "PASS" if 14 in first["contributions"] and observed["anchor_height"] == 14
                    and observed["session"] == {"beta": 1, "r": 2} else "FAIL", "original": first["record"]["loc"],
                    "detail": "K3 requires committed B physical h14 before Force, then anchor h14 and beta1/r2",
                    "expected": {"physical_height": 14, "anchor_height": 14, "session": {"beta": 1, "r": 2}}, "observed": observed}]
    failures = [row for row in assertions if row["verdict"] == "FAIL"]
    if failures:
        report.update(verdict="FAIL", first_difference=failures[0])
    facts["slow_reader"] = _slow(archive, indexes, events, first, headers, receipts, public["genesis"], prefix, facts["espresso"])
    assertions.append({"id": "SLOW_READER_ORIGINAL_RESTORE", "verdict": "PASS", "original": facts["slow_reader"]["comparison"],
                       "detail": "WAIT, cached original b8 restore and one matched full-position transition"})


def _check_reader_coverage(archive, report, case_id, scenario, indexes, events, end, cut, g, credits, *, original_headers,
                           raw_batches, cfg, helpers, views, config, genesis, public, pins, prefix, records):
    facts, assertions = report["checked_prefix"], report["protocol_assertions"]
    delivery = _local_decoder("delivery")
    terminal = end["row"]["delivered_us"]
    stages = _stage_rows(archive, events, indexes)
    replay = {prefix.encode_position(_detail(record)["position"]) for record in records}
    pending_batches = [] if case_id == "long" else None
    batches = _batches(archive, indexes, events, stages, original_headers, raw_batches, cfg, helpers, prefix, replay, pending_tail=pending_batches)
    if not batches:
        raise Missing("no original finalized Inbox batch for independent D coverage")
    inbox = [row for _, row in batches]
    facts["inbox"] = inbox
    if pending_batches is not None:
        facts["post_freeze_included_inbox"] = pending_batches
    _, frame, _, _ = delivery._helpers(pins)
    window = scenario["profile"]["sequence_window_blocks"]
    ds = [_derived_rows(name, batches, stages, views, events, config, genesis, public, credits, helpers, frame, prefix, window,
                        allow_tail=case_id == "long", terminal_only=case_id == "K4")
          for name in ("d-a", "d-b")]
    expected_d_tip = batches[-1][0]["cursor_wire"][0]
    latest = []
    for reader in ds:
        got = reader["rows"]
        tip = max(got, default=0)
        need(sorted(got) == list(range(1, tip + 1)) and (case_id == "long" or tip == expected_d_tip), "reader's independent prefix has missing heights")
        if tip < cut.height:
            raise Missing(f"{reader} independent prefix ends at {tip} before required frozen h{cut.height}")
        for h in range(1, cut.height + 1):
            d, row = got[h], g[h]
            need(all(d[key] == row[key] for key in ("virtual_block", "native_block", "native_hash", "state")), "independently executed D does not equal original G prefix", d["original"])
            d["g_to_inclusion_us"] = d["included_us"] - row["accepted_us"]
        latest.append(got[cut.height]["executed_us"])
        reader["matches_frozen_through"] = cut.height
    maximum = max(reader["rows"][h]["g_to_inclusion_us"] for reader in ds for h in range(1, cut.height + 1))
    facts["readers"] = {"original_independent_readers": ds, "frozen_g_to_inclusion_max_us": maximum, "service_budget_us": 40 * US,
                        "native_window_blocks": window}
    drain = _detail(end)["end_state"]
    stop_expected = terminal == max(latest) if case_id == "K3" else terminal == max(max(latest), cut.tick_us) if case_id in ("K1", "K2") else terminal == scenario["end"]["hard_end_us"]
    need(stop_expected and drain["stop_tick_us"] == terminal and drain["stop_reason"] == "END_CONDITION"
         and drain["freeze_tick_us"] == (None if case_id == "K4" else cut.tick_us) and drain["end"] == scenario["end"] and not drain["unmet"]
         and drain["both_d_covered_at_us"] == (None if case_id == "K4" else max(latest)),
         "terminal END_CONDITION does not match independently replayed full coverage", end["raw"])
    if case_id == "K4":
        _check_no_freeze_heads(end, ds, prefix)
    else:
        for declared, reader in zip(drain["readers"], ds, strict=True):
            reached = reader["rows"][cut.height]
            need(declared["reader"] == reader["reader"] and declared["last_observed_height"] == max(reader["rows"], default=0)
                 and (declared["matched_through"], declared["matched_at_us"]) == (cut.height, reached["executed_us"])
                 and archive.ref(declared["last_matched_ref"]).loc() == reached["original"],
                 "terminal reader matched reference differs from independent execution", end["raw"])
    deadline = 1_840_500_000 if case_id == "long" else terminal
    assertions.append({"id": "TERMINAL_INDEPENDENT_D" if case_id == "K4" else "FROZEN_INDEPENDENT_D_AND_DRAIN",
                       "verdict": "PASS" if max(latest) <= deadline else "FAIL", "height": cut.height, "stop_us": terminal,
                       **({"covered_at_us": max(latest), "deadline_us": deadline} if case_id != "K3" else {}), "original": end["loc"],
                       "detail": "each reader executed its certified frames and matches terminal G" if case_id == "K4" else
                                 "each independently executed full certified frame and matches G through the frozen height"})
    if max(latest) > deadline and report["verdict"] != "FAIL":
        report.update(verdict="FAIL", first_difference=assertions[-1])
    service_ok = all(0 <= reader["rows"][h]["g_to_inclusion_us"] <= 40 * US for reader in ds for h in range(1, cut.height + 1))
    service_assertion = {"id": "FROZEN_G_TO_L1_SERVICE", "verdict": "PASS" if service_ok else "FAIL", "original": end["loc"],
                         "observed_max_us": maximum, "budget_us": 40 * US, "detail": "virtual G acceptance to actual L1 inclusion"}
    assertions.append(service_assertion)
    if not service_ok and report["verdict"] != "FAIL":
        report.update(verdict="FAIL", first_difference=service_assertion)


def _check_no_freeze_heads(end, readers, prefix):
    detail = _detail(end)
    diagnostics = detail["end_state"]["readers"]
    heads = detail.get("d_heads")
    if heads is None:
        raise Missing("original no-freeze terminal D heads")
    need(len(diagnostics) == len(heads) == len(readers) == 2, "no-freeze terminal reader count", end["raw"])
    for reader, diagnostic, head in zip(readers, diagnostics, heads, strict=True):
        name = reader["reader"]
        expected = dict.fromkeys(("matched_through", "matched_at_us", "last_matched_ref",
                                  "last_observed_height", "missing_height", "conflicting_height"))
        need(diagnostic == {**expected, "reader": name}, f"{name} no-freeze coverage tracker has observations", end["raw"])
        if head is None:
            raise Missing(f"original {name} no-freeze terminal head")
        need(prefix._same_json(reader["independent_terminal_head"], head),
             f"{name} terminal head differs from independent execution", end["raw"])
