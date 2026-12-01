"""Project recorded facts. Keep source order and identify every displayed value."""

from archive import check_order, require


PAIR_EVENT_REFS = ("raw_ref", "outcome_ref", "committed_ack_ref")
PAIR_FAULT_REFS = ("operations_ref", "hit_ref", "before_after_ref")
TRACKS = ("gfr_a", "gfr_b", "d_a", "d_b")
TRACE_DETAILS = {
    "Create", "Ready", "Enter", "LocalStopped", "ProofObserved", "RegionalDelivered",
    "ResumeFaultCommitted", "ResumeEspressoFinalized", "ResumePublicComplete",
    "ResumePublicHalt", "ResumeHistoricalCut", "ResumeActivated", "ResumeRecoveryEndpoint",
    "ResumeDeliveryWait", "ResumeDerivationView", "ResumePublisherProgress", "ResumePublisherPath", "ResumeBatcherOpened",
    "GReset", "GAccepted", "GPadding", "GDerived", "SessionAssigned",
    "L1Included", "L1Finalized", "L1ReaderVisible",
}


def take(record, *fields):
    return {key: record[key] for key in fields if record.get(key) is not None}


def hex_value(value):
    if isinstance(value, list):
        return bytes(value).hex()
    return value.removeprefix("0x").lower() if isinstance(value, str) else None


def ref_at(ref, locator=""):
    return {"artifact": ref["path"], "sha256": ref["sha256"], "bytes": ref["bytes"], "locator": locator}


def source_at(archive, ref, pointer):
    return ref_at(archive.used[ref["path"]], pointer)


def compact_preview(raw, limit=3072):
    if len(raw) <= limit:
        return raw.decode("utf-8").rstrip("\n")
    return raw[:limit].decode("utf-8", errors="ignore") + "\n[…预览截断；完整原件见字节范围…]"


def runtime_detail(archive, row, pause):
    kind, d = row["kind"], row["detail"]
    if kind == "Grant" and pause and d.get("native_frame", {}).get("event_id") == pause["value"]["event_id"]:
        value = pause["value"]
        require(row["tick_us"] == value["tick_us"] and row["pid"] == value["pid"]
                and hex_value(d["grant_hash"]) == value["grant_hash"], "wall pause Grant mismatch")
        return {"wall_pause": take(value, "duration_us", "elapsed_us", "grant_boundary"),
                "wall_source": ref_at(pause["ref"], "/elapsed_us"), "grant_event_id": value["event_id"]}
    if kind not in TRACE_DETAILS:
        return None
    if kind == "ResumeFaultCommitted":
        receipt = d["receipt"]
        ops = receipt["operations_ref"]
        after = receipt["before_after_ref"]
        changes = archive.json(after)
        return {**take(receipt, "batch_id", "trigger", "resolved_tick_us", "status"),
                "operations": archive.json(ops), "operations_source": source_at(archive, ops, ""),
                "change": {k: v for k, v in changes["after"].items() if changes["before"].get(k) != v},
                "change_source": source_at(archive, after, "/after")}
    if kind == "ResumeActivated":
        return {**take(d, "position", "resume_position", "set_position"),
                "height": d.get("target", {}).get("anchor", {}).get("block", {}).get("height"),
                "cut_digest": hex_value(d.get("cut_digest"))}
    if kind == "ResumeRecoveryEndpoint":
        return take(d, "height", "target_height", "branch", "position", "resume_position")
    if kind == "ResumeDerivationView":
        if d["reader"] in TRACKS[2:]:
            result = take(d, "reader", "d", "missing")
            if (d.get("d") or {}).get("prefix_ref"):
                pin = archive.verify(d["d"]["prefix_ref"])
                result["d"] = {**d["d"], "prefix_ref": pin}
            return result
        return None
    if kind == "ResumeHistoricalCut":
        ref = d["raw_ref"]
        cut = archive.json(ref)
        require(d["position"] == cut["resume_position"], "runtime cut position mismatch")
        return {**take(d, "reader", "position", "raw_ref"),
                **take(cut, "cursor_set_position", "target_height", "resume_position"),
                "evidence": source_at(archive, ref, "")}
    if kind == "SessionAssigned" or kind == "Create":
        desc = d.get("descriptor", {})
        p = desc.get("plan", {})
        return {**take(d, "position"), "descriptor": {
            "plan": take(p, "cause", "session", "region", "source_region", "window"),
            "anchor": {"block": take(desc.get("anchor", {}).get("block", {}), "height", "origin")},
            "cid": hex_value(desc.get("cid"))}}
    if kind in ("GAccepted", "GPadding", "GDerived"):
        return {**take(d, "height", "position", "resume_position"),
                **{k: hex_value(d[k]) for k in ("native_hash", "state_root", "cid") if k in d}}
    if kind == "Enter":
        return {**take(d, "local_time_us", "join_not_before_us", "action"),
                "cid": hex_value(d.get("cid"))}
    result = take(d, "height", "position", "reader", "l1_position", "missing", "q", "theta_us", "key", "stage",
                  "local_time_us", "local_stop_us", "join_not_before_us", "region", "ready", "observed_tick_us",
                  "old_height", "common_height", "target_height", "resume_position", "view", "raw_ref")
    if result.get("raw_ref"):
        result["raw_ref"] = archive.verify(result["raw_ref"])
    return result


def runtime_tape(archive, pause):
    pin = archive.index["runtime/trace.jsonl"]
    last = (-1, -1)
    tape = []
    pause_found = False
    for row, start, end, raw in archive.lines(pin):
        last = check_order(row, row["tick_us"], last)
        seq, tick = last
        d = runtime_detail(archive, row, pause)
        pause_found |= d is not None and "wall_pause" in d
        preview = compact_preview(raw) if d is not None else None
        tape.append([seq, tick, row["kind"], row["event_id"], row["pid"], start, end, preview, d])
    require(bool(tape), "runtime trace is empty")
    require(not pause or pause_found, "wall pause receipt has no matching trace Grant")
    return tape, archive.used[pin["path"]]


def pair_events(archive, manifest):
    event_rows = {}
    pins = {}
    for lane, ref in manifest.get("pair_streams", {}).items():
        if lane == "frames":
            pins[lane] = archive.verify(ref)
            continue
        last = (-1, -1)
        rows = {}
        for row, start, end, _ in archive.lines(ref):
            require(row["run_id"] == manifest["run_id"], f"{lane} contains a different run")
            if lane == "fault_receipts":
                rows[row["batch_id"]] = row
                continue
            last = check_order(row, row["delivery"]["delivered_tick_us"], last)
            seq = row["seq"]
            require(seq not in event_rows, f"same event appears in multiple pair streams: {seq}")
            event_rows[seq] = (lane, row, start, end)
        pins[lane] = archive.used[ref["path"]]
        if lane == "fault_receipts":
            pin = manifest["fault_receipts"]
            for row, *_ in archive.lines(pin):
                require(rows.pop(row["batch_id"], None) == normalized(row, PAIR_FAULT_REFS),
                        "pair fault receipt differs from original")
            require(not rows, "pair fault stream has unmatched records")
    return event_rows, pins


def normalized(row, fields):
    return {k: v["sha256"] if k in fields and v is not None else v for k, v in row.items()}


def g_audits(archive):
    audits = {}
    for path, ref in archive.index.items():
        if not path.startswith("rs03/g-execution/"):
            continue
        value = archive.json(ref)
        if value["reader"] not in TRACKS[:2] or not value["rows"]:
            continue
        pos = value["rows"][-1]["gpos"]
        key = value["reader"], pos, value["delivery"]["delivered_tick_us"]
        require(key not in audits, f"duplicate G execution audit {key}")
        audits[key] = (value["rows"], ref)
    return audits


def block(row, kind, source, position=None):
    native = row["native_block"]
    return {"height": native["metadata"]["height"], "origin": native["metadata"]["origin"],
            "hash": hex_value(row["native_hash"]), "root": hex_value(native["post_state_root"]),
            "kind": kind, "position": position, "source": source}


def g_update(archive, row, audits, gaps):
    recipient, pos = row["recipient"], row["replay_position"]
    outcome_ref = row["outcome_ref"]
    if not outcome_ref:
        gaps.add(f"{recipient} 部分 G 提交缺执行引用")
        return None
    outcome = archive.json(outcome_ref)
    reset = row["kind"] in ("g_replace", "gfr_resume")
    audit = audits.get((recipient, pos, row["delivery"]["delivered_tick_us"]))
    if audit:
        values, ref = audit
        # A cut records its historical prefix. Regional execution separately
        # records whether each row is an actual physical block or padding.
        result = [block(v, "切面前缀" if reset else "补位" if v["padding"] else "实体",
                        source_at(archive, ref, f"/rows/{i}"), v["gpos"]) for i, v in enumerate(values)]
        final = result[-1]
        require(final["height"] == outcome.get("target_height" if reset else "height")
                and final["hash"] == hex_value(outcome["native_hash"])
                and final["root"] == hex_value(outcome["post_state_root"]),
                f"G execution audit differs from G receipt: {recipient} {pos}")
        common = result[0]["height"] - 1 if reset else None
    else:
        height = outcome.get("target_height" if reset else "height")
        common = -1 if reset else None
        gaps.add(f"{recipient} 部分 G 提交只有端点，逐块证据未记录于投影")
        result = [{"height": height, "origin": outcome.get("origin"), "hash": hex_value(outcome.get("native_hash")),
                   "root": hex_value(outcome.get("post_state_root")), "kind": "切面锚" if reset else "实体",
                   "position": pos, "source": source_at(archive, outcome_ref, "")}] if height is not None else []
    return {"chain": {"reader": recipient, "rows": result, "clear_after": common},
            "fact": ("apply-"+recipient) if reset else "heads", "position": row.get("l1_position"),
            "target_height": outcome.get("target_height"), "cut_digest": hex_value(outcome.get("cut_digest")),
            "evidence": source_at(archive, outcome_ref, "")}


def d_update(archive, row, seen):
    ref = row["outcome_ref"]
    if not ref or ref["sha256"] in seen:
        return None
    value = archive.json(ref)
    reader = row["recipient"]
    require(value["reader"] == reader, f"D snapshot belongs to {value['reader']}, expected {reader}")
    seen.add(ref["sha256"])
    rows = []
    for i, v in enumerate(value["rows"]):
        cause = v["cause"]
        item = block(v, cause["kind"], source_at(archive, ref, f"/rows/{i}"), cause.get("position"))
        item["substituted"] = cause.get("substituted")
        rows.append(item)
    if not rows:
        return None
    return {"chain": {"reader": reader, "rows": rows}, "fact": "heads", "evidence": source_at(archive, ref, "/rows")}


def governance(archive, row, seen):
    ref = row["raw_ref"]
    value = archive.json(ref)
    kind, d = value["kind"], value.get("decision") or {}
    base = {"evidence": source_at(archive, ref, ""), "name": kind}
    if kind == "signer_decision":
        signer = value["signer"]
        observed = d.get("observation") or {}
        reason = (d.get("reason") or {}).get("kind")
        key = (value.get("phase"), d.get("wait"), reason, tuple(observed.get("missing") or []),
               (d.get("intent") or {}).get("target_height"))
        if seen.get(signer) == key:
            return None
        seen[signer] = key
        return {**base, "fact": f"signer-{signer}", "signer": signer, "phase": value["phase"],
                "wait": d.get("wait"), "reason": reason, "target_height": key[-1],
                "public_key_us": observed.get("theta_us"), "q": observed.get("q"),
                "missing": observed.get("missing"), "decision_tick_us": d.get("tick_us"),
                "local_clock": row.get("local_clock")}
    if kind == "signature":
        return {**base, "fact": f"signature-{value['proof']['signer']}", "signer": value["proof"]["signer"],
                "request": value["request"], "digest": hex_value(value["proof"]["digest"])}
    if kind == "transaction_observed":
        tx = value["transaction"]
        return {**base, "position": value.get("control"), "request": value.get("request"),
                "public_key_us": value.get("act_us"), "tx": {**take(tx, "status", "nonce"),
                "hash": hex_value(tx.get("tx_hash"))}}
    return {**base, "signer": value.get("signer", value.get("proposer")),
            **take(value, "request", "applied", "position", "inclusion_interval_us")}


def position_fact(archive, row, audits, seen, gaps):
    kind, reader = row["kind"], row["recipient"]
    if kind in ("g_append", "g_replace", "gfr_resume") and reader in TRACKS[:2] and row["outcome"] == "COMMITTED":
        return g_update(archive, row, audits, gaps)
    if kind == "d_snapshot" and reader in TRACKS[2:] and row["outcome"] == "COMMITTED":
        return d_update(archive, row, seen["d"])
    if kind == "governance_evidence":
        return governance(archive, row, seen["governance"])
    if kind not in ("d_cut", "g_cut_delivery", "GovernanceIncluded", "GovernanceFinalized",
                    "control_release", "l1_transaction", "inbox_receipt", "batch_release",
                    "d_wait", "delivery_wait", "service_capability", "l1_reconcile", "governance_frontier"):
        return None
    ref = row["raw_ref"]
    if ref is None:
        return None
    # Named D and G readers carry their own evidence past a prefix cut.
    if kind in ("inbox_receipt", "d_wait") and reader not in TRACKS[2:]:
        return None
    if kind in ("d_cut", "g_cut_delivery", "delivery_wait") and reader not in TRACKS:
        return None
    if kind == "d_wait" or kind == "delivery_wait":
        value = archive.json(ref)
        key = (kind, reader)
        note = {**take(value, "missing", "l1_position", "position", "reason"),
                "outcome": row["outcome"]}
        if seen.get(key) == note:
            return None
        seen[key] = note
        return {"fact": "wait-"+reader, "evidence": source_at(archive, ref, ""), **note}
    value = archive.json(ref)
    base = {"evidence": source_at(archive, ref, ""), "reader": reader}
    if kind == "d_cut":
        return {**base, "fact": "cut-"+reader,
                **take(value, "resume_position", "cursor_set_position", "target_height")}
    if kind == "g_cut_delivery":
        return {**base, **take(value, "delivered", "resume_position", "target_height", "cut_digest")}
    if kind in ("GovernanceIncluded", "GovernanceFinalized"):
        return {**base, "fact": "inclusion" if kind == "GovernanceIncluded" else "finality",
                **take(value, "blockNumber", "transactionIndex", "status", "transactionHash")}
    if kind in ("control_release", "batch_release"):
        rpc = value.get("driver", {}).get("rpc_ref")
        fact = {**base, "fact": "broadcast" if kind == "control_release" else None,
                **take(value, "action_id", "nonce"), "hash": hex_value(value.get("tx_hash"))}
        if rpc:
            exchanges = archive.json(rpc)
            for i, exchange in enumerate(exchanges):
                if exchange["request"]["method"] == "eth_sendRawTransaction":
                    fact["rpc"] = source_at(archive, rpc, f"/{i}")
                    fact["rpc_result"] = exchange.get("response", {}).get("result")
        return fact
    if kind == "l1_transaction" or kind == "inbox_receipt":
        batch_range = value.get("range") or {}
        return {**base, "fact": "inbox-"+reader if kind == "inbox_receipt" else "transaction-"+str(value.get("lane")),
                **take(batch_range, "first", "last"), **take(value, "first", "last", "lane", "position", "status"),
                "position": value.get("position") or row.get("l1_position"),
                "range_source": source_at(archive, ref, "/range") if batch_range else None,
                "tx_hash": hex_value(value.get("tx_hash"))}
    if kind == "governance_frontier":
        return {**base, "fact": "frontier", **take(value, "signature_count", "signed", "releases")}
    return {**base, **take(value, "service", "type", "kind", "position", "status", "command_id")}


def positioned_tape(archive, manifest, gaps, pause=None):
    pair, pins = pair_events(archive, manifest)
    audits = g_audits(archive)
    tape = []
    last = (-1, -1)
    seen = {"d": set(), "governance": {}}
    pause_found = False
    for row, start, end, raw in archive.lines(manifest["events"]):
        delivery = row["delivery"]
        last = check_order(row, delivery["delivered_tick_us"], last)
        seq, tick = last
        require(row["run_id"] == manifest["run_id"], f"positioned event {seq} belongs to a different run")
        pair_ref = None
        if seq in pair:
            lane, p, at, through = pair.pop(seq)
            require(p == normalized(row, PAIR_EVENT_REFS), f"pair stream differs at {lane}/{seq}")
            pair_ref = ref_at(pins[lane], f"bytes:{at}:{through}")
        if pause and row["kind"] == "native_grant" and delivery["event_id"] == pause["value"]["event_id"]:
            value = pause["value"]
            require(row["raw_ref"] == value["grant_ref"] and delivery["delivered_tick_us"] == value["tick_us"]
                    and row["recipient"] == f"worker-{value['pid']}", "wall pause positioned Grant mismatch")
            d = {"fact": "wall", "wall_pause": take(value, "duration_us", "elapsed_us", "grant_boundary"),
                 "evidence": ref_at(pause["ref"], "/elapsed_us")}
            pause_found = True
        else:
            d = position_fact(archive, row, audits, seen, gaps)
        if d is None:
            continue
        tape.append([seq, tick, row["kind"], delivery["event_id"], row["producer"], row["recipient"],
                     delivery["produced_tick_us"], row["outcome"], start, end, compact_preview(raw),
                     take(row, "public_key_us", "l1_position", "replay_position", "local_clock"), d, pair_ref])
    require(not pair, "pair stream has unmatched original sequence")
    require(not pause or pause_found, "wall pause receipt has no matching positioned Grant")
    require(last[0] == manifest["last_committed_event"]["seq"] and last[1] == manifest["last_tick_us"],
            "positioned event endpoint differs from manifest")
    return tape, archive.used[manifest["events"]["path"]], pins


def boundary_tape(archive, manifest):
    """Runtime route receipts have a delivery coordinate and no source seq."""
    path = "runtime/boundary-receipts.jsonl"
    if path not in archive.index and not manifest.get("boundary_receipts"):
        return [], None
    ref = manifest.get("boundary_receipts") or archive.index[path]
    require(ref["path"] == path, "unexpected boundary receipt stream path")
    tape = []
    last = -1
    for row, start, end, raw in archive.lines(ref):
        delivery = row["delivery"]
        tick = row["tick_us"]
        require(type(tick) is int and tick >= last and tick == delivery["delivered_tick_us"],
                "boundary delivery tick out of order")
        require(row["run_id"] == manifest["run_id"] and row["case_id"] == manifest["case_id"],
                "boundary receipt belongs to a different run or case")
        last = tick
        obj = row.get("object") or {}
        facts = {**take(row, "status", "reason", "route"),
                 "raw_tx_sha256": (obj.get("raw_tx_ref") or {}).get("sha256"),
                 **take(obj, "action_id", "nonce", "actual_next_block"),
                 **take((obj.get("class") or {}).get("range") or {}, "first", "last")}
        tape.append([tick, delivery["event_id"], start, end, compact_preview(raw), facts])
    return tape, archive.used[path]
