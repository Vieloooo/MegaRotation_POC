"""Bounded adapter for original frozen G and independently delivered D prefixes."""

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
    return [event for event in events if event["row"]["kind"] == kind]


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
    available = _published(espresso, indexes["public_bytes"], wire)
    records_by_pos, assignments = _through_freeze(records, assignments, cut, prefix)
    results = {}
    parent, physical_parent = public["genesis"], genesis[0]["physical"]
    applied, sources = {}, []
    for interval in cut.appends:
        event = records_by_pos[interval.position]
        pos = prefix.decode_position(interval.position)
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
        choices = [d for pc, d, assigned in assignments if assigned["row"]["seq"] < event["row"]["seq"] and prefix.compare_positions(pc, pos) < 0]
        if not choices:
            need(plan["cause"] == 0 and anchor_tag == 0 and initial["row"]["seq"] < event["row"]["seq"],
                 "no selected duty for physical Append", event["raw"])
        selected = choices[-1] if choices else _detail(initial)["descriptor"]
        observed_anchor = selected["anchor"]
        need((plan["beta"], plan["session"], plan["region"], plan["source_region"], plan["config_ref"], plan["window"], plan["cid"]) == (
            selected["plan"]["session"]["beta"], selected["plan"]["session"]["r"], selected["plan"]["region"], selected["plan"]["source_region"],
            _h(selected["plan"]["config_ref"]), [selected["plan"]["window"][k] for k in ("h_min", "h_max")], _h(selected["cid"]))
             and anchor == {"height": observed_anchor["block"]["height"], "origin": observed_anchor["block"]["origin"],
                            "timestamp_us": observed_anchor["timestamp_us"], "physical": _h(observed_anchor["block"]["block_id"])}
             and parsed["body"]["physical"] == interval.target and parsed["body"]["height"] == interval.last and plan["cid"] == interval.cid
             and chain[-1] == target_body, "original physical result does not bind selected public duty and Append", result)
        if anchor_tag == 0:
            need(anchor_objects == [genesis_blob.raw] and anchor_ref == b"\0\1" + bytes.fromhex(plan["config_ref"]),
                 "H3RS genesis anchor evidence", result)
        elif anchor_tag == 1:
            prior = results.get(anchor["physical"])
            meta = tuple(parent["state"]["metadata"][k] for k in FIELDS)
            anchor_bytes = (b"\0\1" + struct.pack(">QQ", anchor["height"], anchor["origin"]) + bytes.fromhex(anchor["physical"])
                            + struct.pack(">Q", anchor["timestamp_us"]) + prefix.EXECUTION.state_bytes(meta, parent["state"]["accounts"])[2:]
                            + hex_bytes(parent["native_hash"], 32))
            need(prior is not None and anchor_ref == b"\0\1" + bytes.fromhex(prior["cid"] + anchor["physical"])
                 and anchor_objects == [anchor_bytes], "H3RS regional anchor does not bind earlier independent execution", result)
        else:
            raise Missing("unimplemented H3RS anchor evidence type in frozen prefix")
        bodies = {}
        chain_parent, chain_height = anchor["physical"], anchor["height"]
        for body, raw_body in zip(parsed["chain"], chain, strict=True):
            h = body["height"]
            need(body["parent"] == chain_parent and h > chain_height and plan["window"][0] <= h <= plan["window"][1],
                 "sparse physical body height/parent through covered Append", result)
            bodies[h] = (body, raw_body)
            chain_parent, chain_height = body["physical"], h
        body_fields = {body["physical"]: raw for body, raw in bodies.values()}
        observations = {}
        for q, tag, subject, objects, location in available:
            if tag == "body" and subject in body_fields:
                need(objects == (body_fields[subject],), "public physical body bytes differ from H3RS", location)
                observations.setdefault(subject, (q, location))
            if tag == "proof" and subject == interval.target:
                need(objects == (descriptor_bytes, proof), "published descriptor or Final differs from H3RS", location)
                observations.setdefault("proof", (q, location))
        need(observations.keys() == body_fields.keys() | {"proof"}, "Append lacks original bodies or Final bytes", result)
        q = max(item[0] for item in observations.values())
        publication = espresso["records"][q]
        need(pos == {"kind": "Espresso", "key_us": publication["theta_us"], "index": {"Espresso": q}}
             and publication["finalized_us"] <= event["row"]["delivered_us"]
             and pos["key_us"] < genesis[1][1] + (plan["window"][1] + 1) * config["l2_slot_us"] + grace,
             "earliest complete public result and strict SessionEnd", event["raw"])
        headers = [{"block": h, "timestamp_seconds": item["data"]["timestamp"]}
                   for h, item in views["batcher"].items() if item["row"]["delivered_us"] <= event["row"]["delivered_us"]]
        for h in range(interval.first, interval.last + 1):
            blob = rows[h]; value = blob.json()
            meta = prefix.padding_metadata(observed_anchor, h, headers, l2_slot_us=config["l2_slot_us"], t_dep_us=config["t_dep_us"],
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
            applied[h] = {**parent, "position": pos, "accepted_us": event["row"]["delivered_us"], "original": blob.loc(),
                          "physical_digest": value["physical_digest"], "source": value["source"]}
        final_context = {"final": {"original": proof_loc}, "computed_subject": interval.target, "cid": interval.cid}
        verified = _run_final(archive, final_context, result, final, tool, tool_inputs)
        results[interval.target] = {"raw": result, "cid": interval.cid}
        sources.append({"target": interval.target, "cid": interval.cid, "q_avail": q, "append": [interval.first, interval.last], "result": result.loc(),
                        "proof": proof_loc, "publication": {key: item[1] for key, item in observations.items()}, "crypto": verified})
    return applied, sources


def _batches(archive, indexes, events, stages, headers, raw_batches, cfg, helpers, prefix, replay):
    previous = [cfg["genesisHeight"], cfg["genesisOrigin"], bytes(32), 0, b""]
    included = {body["receipt"]["transactionHash"]: (event, e) for event, body, _, e in stages["INCLUDED"]}
    finalized = {body["inclusion"]["path"]: e for _, body, _, e in stages["FINALIZED"]}
    prepared = {_h(e["data"]["tx_hash"]): e for e in _selected(events, "BatchPreparedAck")}
    enqueued = {_h(_detail(e)["action"]["tx_hash"]): e for e in _selected(events, "BatchActionReleased")}
    need(len(included) == len(finalized) == len(prepared) == len(enqueued) == len(raw_batches), "batch trace roles and original receipts do not close")
    results = []
    g_rows = {body["height"]: body for body in (blob.json() for blob in indexes["g_rows"].values())}
    for record in sorted(raw_batches, key=lambda value: value[2]["block_tx"]):
        tx = record[0]["hash"]
        evt, inc = included.pop(tx)
        group = [inc, finalized.pop(evt["raw_ref"]["path"]), prepared.pop(_h(tx)), enqueued.pop(_h(tx))]
        batch, report = _local_decoder("delivery")._batch(archive, indexes, group, headers, record, cfg, helpers, previous_cursor=previous)
        previous = batch["cursor_wire"]
        pc = prefix.decode_position(batch["gpos"], report["receipt"])
        last = batch["submission"]["last_height"]
        need(last in g_rows and prefix.compare_positions(g_rows[last]["position"], pc) <= 0 and prefix.encode_position(pc) in replay,
             "signed batch gpos does not cover its original terminal height", report["receipt"])
        results.append((batch, report))
    return results


def _keyed(stages, stage, reader):
    pairs = [(body["height"] if stage == "D_EXECUTED" else _key(body["position"]), (e, body, blob, outer))
             for e, body, blob, outer in stages[stage] if e["reader"] == reader]
    keys = dict(pairs)
    need(len(keys) == len(pairs), f"duplicate {reader} {stage} position or height")
    return keys


def _derived_rows(reader, batches, stages, views, events, cfg, genesis, public, credits, helpers, frame, prefix, window):
    delivery = _local_decoder("delivery")
    own_visible = _keyed(stages, "READER_VISIBLE", reader)
    own_da = _keyed(stages, "DA_READ", reader)
    own_d = _keyed(stages, "D_EXECUTED", reader)
    genesis_events = _selected(events, "DGenesisObserved")
    need(len(genesis_events) == 2 and all(_detail(event) == public["genesis"] for event in genesis_events),
         "original D genesis observations differ from bound genesis")
    first_parent = own_d[1][2].loc()
    parent, physical_parent = public["genesis"], genesis[0]["physical"]
    output = {}
    for batch, report in batches:
        pos, submission = batch["position"], batch["submission"]
        b = pos["block"]
        ve, observed, vis_blob, _ = own_visible.pop(_key(pos))
        service_ref_us = delivery._accepted(observed["acceptance"], reader, batch, vis_blob)
        visible = observed["visible_us"]
        need(b in views[reader] and views[reader][b]["row"]["delivered_us"] == visible == ve["tick_us"]
             and report["finalized_us"] <= service_ref_us <= visible, "D reader's own finalized Inbox visibility", vis_blob)
        de, da, da_blob, _ = own_da.pop(_key(pos))
        raw_frame = hex_bytes(da["frame_bytes"])
        need(helpers[0].keccak256(raw_frame) == batch["commitment"] == hex_bytes(da["commitment"], 32)
             and da["attestation"] == submission and da["position"] == pos and visible <= de["tick_us"],
             "own reader DA bytes do not open accepted Inbox commitment", da_blob)
        records = frame.decode(raw_frame)
        need([record["height"] for record in records] == list(range(submission["first_height"], submission["last_height"] + 1))
             and records[-1]["origin"] == submission["next"]["origin"]
             and da["frame"] == {"channel_id": list(raw_frame[6:22]), "records": [
                 {"block_number": x["height"], "epoch_num": x["origin"], "transactions": [list(tx) for tx in x["transactions"]]} for x in records]},
             "full certified batch frame range/origin and raw summary", da_blob)
        for index, record in enumerate(records):
            h, origin = record["height"], record["origin"]
            row_event, row, blob, _ = own_d.pop(h)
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
    need(not own_visible and not own_da and not own_d, "unjoined reader-specific accepted/DA/D evidence")
    return {"reader": reader, "genesis_parent_in_own_first_execution": first_parent,
            "unlabelled_genesis_observations": [event["loc"] for event in genesis_events], "rows": output, "own_l1_prefix_through": max(views[reader]),
            "owned_frames_opened": len(batches), "execution_uses_g_as_input": False}


def _applied(controls, records, assignments, frozen, terminal, events, prefix, cfg):
    force_records = [event for event in records if _detail(event)["position"]["kind"] == "Force"]
    applied = []
    for control in controls:
        pos = {"kind": "Force", "key_us": control["act_us"], "index": {"L1": control["position"]}}
        matching = [event for event in force_records if prefix.compare_positions(_detail(event)["position"], pos) == 0]
        time_eligible = pos["key_us"] <= terminal
        need(len(matching) <= 1 and (time_eligible or not matching), "duplicate Force application or application before activation", control["originals"]["receipt"])
        status = "APPLIED" if matching else "TIME_ELIGIBLE_UNAPPLIED" if time_eligible else "INCLUDED_AND_FINALIZED_FUTURE_ACTIVATION"
        control.update(activation_time_eligible_at_stop=time_eligible, application_records=len(matching),
                       activation_status=status)
        if not matching:
            continue
        rec, = matching
        need(uint(rec["row"]["delivered_us"]) and rec["row"]["delivered_us"] >= pos["key_us"],
             "original public Force application before activation", rec["raw"])
        before = [(pc, desc, event) for pc, desc, event in assignments if prefix.compare_positions(pc, pos) < 0]
        need(bool(before), "no observed predecessor duty for original Force", rec["raw"])
        old_pc, old, previous_event = before[-1]
        nexts = [desc for pc, desc, _ in assignments if prefix.compare_positions(pc, pos) == 0]
        need(len(nexts) == 1, "Force record does not bind one actual assignment", rec["raw"])
        new, = nexts
        prior = {h: row for h, row in frozen.items() if prefix.compare_positions(row["position"], pos) < 0}
        need(bool(prior) and sorted(prior) == list(range(1, max(prior)+1)), "missing independent G before Force predecessor", rec["raw"])
        old_plan, c = old["plan"], control["payload"]
        contributions = [h for h, row in prior.items() if row["kind"] == "PHYSICAL" and row["source"]["cid"] == old["cid"]
                         and prefix.compare_positions(row["position"], old_pc) > 0]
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
        need(c["target_beta"] == old_plan["session"]["beta"] and new["anchor"] == anchor
             and all(new["plan"][k] == value for k, value in wanted.items()), "Force differs from rule on actual predecessor G and duty", rec["raw"])
        resolution = [e for e in _selected(events, "ForceResolution") if e["data"]["record_position"] == pos]
        need(len(resolution) == 1 and resolution[0]["data"]["events"] == _detail(rec)["events"]
             and uint(resolution[0]["row"]["delivered_us"]) and resolution[0]["row"]["delivered_us"] >= pos["key_us"]
             and resolution[0]["data"]["applied"]["cid"] == new["cid"] and resolution[0]["row"]["delivered_us"] == rec["row"]["delivered_us"],
             "ForceResolution does not match actual public record and assigned context", rec["raw"])
        applied.append({"position": pos, "record": rec, "descriptor": new, "old_descriptor": old, "control": control,
                        "predecessor": previous_event, "expected": wanted, "contributions": contributions, "prior": prior})
    need(len(applied) == len(force_records) == len(_selected(events, "ForceResolution")), "unmatched original Force application records")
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
    helpers, shared = ctrl._helpers(pins)
    headers, receipt_rows, _ = originals
    receipts = {raw["transactionHash"]: raw for raw, _ in receipt_rows}
    transactions = ctrl._transactions(originals, helpers)
    need(set(transactions) == {"creation", "submitForce", "submitBatch"}, "unexpected original L1 transaction role")
    birth = delivery._one(transactions["creation"], "original Authority CREATE")
    boot, cfg, committee, caller = ctrl._bootstrap(birth, headers, archive.ref(files["binary_committee_authority"]), events, helpers)
    all_included = [tx for group in transactions.values() for tx in group]
    verified = [ctrl._force(record, all_included, headers, events, helpers, cfg, committee, caller) for record in transactions["submitForce"]]
    controls, domains = [v[0] for v in verified], [v[1] for v in verified]
    scene = {"run_id": scenario["run_id"], "profile_hash": files["profile"]["sha256"]}
    kinds = {"SignerObservation", "Poll", "ProbeRoundDelivered", "SignDue", "Prepared", "ForceIncluded", "ForceFinalized", "ForceResolution"}
    _, _, governance = ctrl._governance(indexes["signer_decisions"], archive, events, kinds, controls, domains,
                                       committee.members, helpers[0], scene)
    for control in controls:
        control["queue"] = governance["queues_by_request"][control["payload"]["request_id"]]
    facts["controls"] = {"bootstrap": boot, "authority": controls, "governance": governance, "shared": shared}
    report["independently_verified_controls"] = len(controls)
    report["missing_facts"].extend(["independent full H3 delivery-record digest and scheduler wave remain unverified",
                                    "full governance State transition replay and complete general G authorization remain unverified"])

    frozen = bundle["frozen_prefix"]
    original_index = archive.ref(frozen["rows"])
    refs = original_index.json()
    genesis_ref = refs[0]
    genesis_blob = archive.ref(genesis_ref)
    public = archive.ref(files["public_config"]).json()
    config = public["config"]
    genesis = delivery._genesis(genesis_blob, prefix.WIRE, public["genesis"])
    need(prefix.EXECUTION.digest("PoC/ExecutionState/v1", prefix.EXECUTION.state_bytes(genesis[1], genesis[2])) == _h(config["genesis_state_root"])
         and genesis[3] == _h(config["genesis_native_hash"]), "frozen original genesis roots", genesis_blob)
    records = _selected(events, "GfrReplayRecord")
    cut = prefix.first_covering(records, scenario["end"]["freeze"]["height"], genesis_height=genesis[1][0], first_source_seq=0)
    marker = delivery._event(events, "FrozenPrefix")
    start, length = marker["loc"]["byte_offset"], marker["loc"]["byte_length"]
    checked = prefix.verify_frozen_index(archive, cut, marker, trace_blob.raw[start:start+length], frozen, genesis_ref)
    rows = dict(enumerate(archive.index(original_index).values()))
    need(all(ref["path"] in indexes["g_rows"] and indexes["g_rows"][ref["path"]].sha256 == ref["sha256"] for ref in refs[1:]),
         "frozen rows do not bind indexed G originals", original_index)
    checked.update(source_seq=cut.source_seq, record_id=cut.record_id, previous_height=cut.previous_height,
                   record_original=cut.loc, marker_event=marker["loc"], record_id_is_original_join=True)
    facts["frozen"] = checked
    provenance, supplementary = delivery._supplemental(archive, pins)
    dep = prefix.WIRE.decode_dep(supplementary["runtime/dep.bin"].raw, "registered runtime DEP")
    dep_input = archive.ref(files["dep"])
    source_dep = dep_input.json()["fixture"]
    need(dep == dict(enumerate(source_dep["rows"], source_dep["first_height"]))
         and prefix.WIRE.domain_hash("PoC/DepFixture/v1", supplementary["runtime/dep.bin"].raw) == _h(config["dep_fixture_hash"]),
         "original config-bound DEP package and runtime bytes disagree", dep_input)
    credits = {h: [(row["to"], row["amount"]) for row in values] for h, values in dep.items()}
    source = _frozen_source_ledger(pins["producer_candidate"], pins).json()
    expected = source["final_build_record"]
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
    g, sources = _frozen_g(archive, indexes, rows, cut, records, assignments, launch[0], public, credits, views, facts["espresso"],
                           genesis, genesis_blob, prefix, final, tool, tool_inputs, scenario["grace_us"])
    facts["frozen"].update(g=g, physical_results=sources, supplemental_provenance=provenance,
                           supplemental_originals=[blob.loc() for blob in supplementary.values()], dep=dep_input.loc())
    assertions = report["protocol_assertions"]
    for item in sources:
        assertions.append({"id": "FROZEN_PHYSICAL_FINAL", "subject": item["target"], "verdict": item["crypto"]["verdict"],
                           "original": item["proof"], "detail": "actual canonical physical result Final"})
    terminal = end["row"]["delivered_us"]
    applied = _applied(controls, records, assignments, g, terminal, events, prefix, config)
    first = delivery._one(applied, "applied K3 Force before terminal")
    assignments_after = [event for _, _, event in assignments]
    need(first["predecessor"] in assignments_after, "Force predecessor not bound to actual assignment")
    observed = {"pre_force_physical_heights": first["contributions"], "anchor_height": first["descriptor"]["anchor"]["block"]["height"],
                "session": first["expected"]["session"], "source_region": first["expected"]["source_region"], "target": first["expected"]["region"],
                "window": first["expected"]["window"], "actual_h14": g.get(14, {}).get("kind")}
    facts["controls"].update(authorized_inclusions=len(controls), finalized_inclusions=len(controls), applied=len(applied),
                             future_at_stop=sum(not c["activation_time_eligible_at_stop"] for c in controls), actual_first_force=observed)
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

    stages = _stage_rows(archive, events, indexes)
    replay = {prefix.encode_position(_detail(record)["position"]) for record in records}
    batches = _batches(archive, indexes, events, stages, headers, transactions["submitBatch"], cfg, helpers, prefix, replay)
    inbox = [row for _, row in batches]
    facts["inbox"] = inbox
    _, frame, _, _ = delivery._helpers(pins)
    window = scenario["profile"]["sequence_window_blocks"]
    ds = [_derived_rows(name, batches, stages, views, events, config, genesis, public, credits, helpers, frame, prefix, window)
          for name in ("d-a", "d-b")]
    expected_d_tip = batches[-1][0]["cursor_wire"][0]
    latest = []
    for reader in ds:
        got = reader["rows"]
        need(sorted(got) == list(range(1, expected_d_tip + 1)) and expected_d_tip >= cut.height, "reader's independent prefix has missing heights")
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
    need(max(latest) == terminal == drain["both_d_covered_at_us"] == drain["stop_tick_us"] and drain["stop_reason"] == "END_CONDITION"
         and drain["freeze_tick_us"] == cut.tick_us and drain["end"] == scenario["end"] and not drain["unmet"], "terminal END_CONDITION does not match independently replayed full coverage", end["raw"])
    for declared, reader in zip(drain["readers"], ds, strict=True):
        reached = reader["rows"][cut.height]
        need(declared["reader"] == reader["reader"] and declared["matched_through"] == cut.height and declared["last_observed_height"] == expected_d_tip
             and declared["matched_at_us"] == reached["executed_us"] and archive.ref(declared["last_matched_ref"]).loc() == reached["original"],
             "terminal reader matched reference differs from independent execution", end["raw"])
    assertions.append({"id": "FROZEN_INDEPENDENT_D_AND_DRAIN", "verdict": "PASS", "height": cut.height, "stop_us": terminal, "original": end["loc"],
                       "detail": "each independently executed full certified frame and matches G through the frozen height"})
    service_ok = all(0 <= reader["rows"][h]["g_to_inclusion_us"] <= 40 * US for reader in ds for h in range(1, cut.height + 1))
    service_assertion = {"id": "FROZEN_G_TO_L1_SERVICE", "verdict": "PASS" if service_ok else "FAIL", "original": end["loc"],
                         "observed_max_us": maximum, "budget_us": 40 * US, "detail": "virtual G acceptance to actual L1 inclusion"}
    assertions.append(service_assertion)
    if not service_ok and report["verdict"] != "FAIL":
        report.update(verdict="FAIL", first_difference=service_assertion)
