"""Case obligations over independently joined Force, G, Inbox and D originals."""

from bisect import bisect_right
from itertools import pairwise
from pathlib import Path
from statistics import median

from common import Missing, hex_bytes, need

US = 1_000_000
ENDS = {
    "K1": ({"kind": "first_g_covering", "height": 60}, "both_d_cover_frozen_prefix", 120 * US),
    "K2": ({"kind": "first_g_covering", "height": 40}, "both_d_cover_frozen_prefix", 100 * US),
    "K4": ({"kind": "none"}, "at_hard_end", 46 * US),
    "long": ({"kind": "at_tick", "tick_us": 1800 * US}, "at_hard_end", 1860 * US),
}


def check_scenario(case_id, end):
    need(case_id in ENDS and (end["freeze"], end["stop"], end["hard_end_us"]) == ENDS[case_id],
         "approved final case has an incorrect freeze or end policy")


def _selected(events, kind):
    return events.select(kind) if hasattr(events, "select") else (e for e in events if e["row"]["kind"] == kind)


def _assert(report, name, expected, observed, loc, detail, *, check=None):
    passed = observed == expected if check is None else check
    row = {"id": name, "verdict": "PASS" if passed else "FAIL", "expected": expected,
           "observed": observed, "original": loc, "detail": detail}
    report["protocol_assertions"].append(row)
    if not passed and report["verdict"] != "FAIL":
        report.update(verdict="FAIL", first_difference=row)
    return row


def _gap(report, name, detail, loc=None):
    report["protocol_assertions"].append({"id": name, "verdict": "INCONCLUSIVE", "detail": detail, "original": loc})
    report["missing_facts"].append(detail)


def _regular(records, initial, g, cfg, grace, prefix, applied):
    """Join successful regular duty assignments to actual prior G and installed policy."""
    descriptor = initial["data"]["detail"]["descriptor"]
    force = {entry["record"]["row"]["seq"]: entry for entry in applied}
    mask, order, head = 7, [0, 1, 2], 0
    result = []
    for event in records:
        body, seq = event["data"]["detail"], event["row"]["seq"]
        pos = body["position"]
        for interval in body["append"]:
            head = interval["last"]
        if seq in force:
            entry = force[seq]
            descriptor = entry["descriptor"]
            payload = entry["control"]["payload"]
            mask, order = payload["enabled_mask"], payload["order"]
            continue
        closes = [e for e in body["events"] if "SessionClosed" in e["body"] and e["body"]["SessionClosed"]["reason"] == "Complete"]
        successors = [e for e in body["events"] if "SessionAssigned" in e["body"]]
        if not closes and not successors:
            continue
        if len(closes) != 1 or len(successors) != 1:
            raise Missing("regular transition without exactly one verifiable NEXT successor")
        close, = closes
        opening, = successors
        successor = opening["body"]["SessionAssigned"]["descriptor"]
        old, new = descriptor["plan"], successor["plan"]
        h_max, cursor = old["window"]["h_max"], order.index(old["region"])
        # Native cyclic selection can wrap to the old region if it is the only enabled one.
        region = next((candidate for candidate in order[cursor + 1:] + order[:cursor + 1] if mask & (1 << candidate)), None)
        end_key = cfg["genesis"]["timestamp_us"] + (h_max + 1) * cfg["l2_slot_us"] + grace
        timed = pos == {"kind": "SessionEnd", "key_us": end_key, "index": {"Session": old["session"]}}
        same_record = pos["kind"] == "Espresso" and any(interval["last"] == h_max for interval in body["append"])
        need(timed or same_record, "regular transition lacks the actual completed window or timed SessionEnd", event["raw"])
        # Advance just through this predecessor's final row if the same Espresso record appends again.
        prior_height = h_max if same_record else head
        need(prior_height in g, "regular successor lacks an independently verified anchor row", event["raw"])
        prior = g[prior_height]
        metadata = prior["state"]["metadata"]
        anchor = {"timestamp_us": metadata["timestamp_us"],
                  "block": {"height": prior_height, "origin": metadata["origin"], "block_id": list(bytes.fromhex(prior["last_physical"]))}}
        expected = {"cause": "Handoff", "session": {"beta": old["session"]["beta"], "r": old["session"]["r"] + 1},
                    "region": region, "source_region": old["region"], "window": {"h_min": h_max + 1, "h_max": h_max + 10},
                    "reference_block": descriptor["anchor"]["block"]}
        need(close["body"]["SessionClosed"]["session"] == old["session"] and close["position"] == opening["position"] == pos
             and successor["anchor"] == anchor and successor["cid"] != descriptor["cid"]
             and all(new[key] == value for key, value in expected.items()), "regular handoff changes the verified anchor, installed policy or duty", event["raw"])
        result.append({"height": prior_height, "from": old["region"], "to": new["region"], "position": pos, "cid": successor["cid"], "original": event["loc"]})
        descriptor = successor
    return result


def _probe(report, probes, logs, region, pattern):
    evidence = {(entry["round"], entry["region"]): entry for entry in probes["rounds"]}
    for number, pids, status in pattern:
        original = evidence.get((number, region))
        if original is None:
            _gap(report, "AUTHENTICATED_PROBE_TRANSITION", f"original probe report round {number} region {region} unavailable")
            continue
        matching = [(item, log) for log in logs for item in log["step"]["probe_log"]
                    if item["round"] == number and item["region"] == region and item["responsive_count"] is not None]
        states = [(item["signer"], item["responsive_count"], item["state"]) for item, _ in matching]
        wanted = {"pids": pids, "states": [(signer, len(pids), status) for signer in range(3)]}
        observed = {"pids": original["counted_pids"], "states": sorted(states)}
        _assert(report, "AUTHENTICATED_PROBE_TRANSITION", wanted, observed, original["report"], "independent registered replies and named signer state")


def _force_reference(report, applied, g, expected):
    observed = []
    physical = {}
    for height, row in g.items():
        if row["kind"] == "PHYSICAL":
            physical.setdefault(row["cid"], (height, row))
    for item in applied:
        control, descriptor = item["control"], item["descriptor"]
        keys = item.get("recovery_keys")
        first, extension = physical.get(hex_bytes(descriptor["cid"], 32).hex(), (None, None))
        timely = extension is not None and (keys is None or extension["position"]["key_us"] < keys["deadline_us"])
        observed.append([control["position"]["block"], control["act_us"], control["payload"]["enabled_mask"], descriptor["anchor"]["block"]["height"],
                         item["expected"]["source_region"], item["expected"]["region"], item["expected"]["session"], first if timely else None])
    loc = applied[0]["record"]["loc"] if applied else None
    _assert(report, "FINAL_CASE_EFFECTIVE_FORCE_SEQUENCE", expected, observed, loc, "included original receipts, actual public anchor/duty and first physical successor")


def _recovery_measurements(applied, g, events, terminal):
    ready, first_physical = {}, {}
    for event in _selected(events, "Ready"):
        if event["row"]["outcome"] != "COMMITTED":
            continue
        raw = event["data"]
        cid, pid = raw["detail"].get("cid"), raw.get("pid")
        if cid is not None and type(pid) is int:
            ready.setdefault(hex_bytes(cid,32).hex(), {}).setdefault(pid,event)
    for height, row in g.items():
        if row["kind"] == "PHYSICAL":
            first_physical.setdefault(row["cid"],(height,row))
    rows = []
    for item in applied:
        control, successor = item["control"], item["descriptor"]
        cid, region = hex_bytes(successor["cid"],32).hex(), successor["plan"]["region"]
        applied_at = item["record"]["row"]["delivered_us"]
        deadline = item["recovery_keys"]["deadline_us"]
        first, row = first_physical.get(cid,(None,None))
        previous = next((old for old in reversed(item["prior"].values()) if old["kind"] == "PHYSICAL"),None)
        after = sorted((event for pid,event in ready.get(cid,{}).items() if pid//5 == region and event["row"]["delivered_us"] >= applied_at),key=lambda e:e["row"]["seq"])
        status = "RECOVERED" if row and row["position"]["key_us"] < deadline else "NO_VERIFIED_FIRST_G_BY_PUBLIC_DEADLINE" if terminal >= deadline else "OBSERVATION_ENDED_BEFORE_PUBLIC_DEADLINE"
        rows.append({"position":item["position"],"cid":cid,"first_height":first,"deadline_us":deadline,"status":status,
                     "inclusion_to_application_us":applied_at-control["observed"]["ForceIncluded"]["tick_us"],
                     "application_to_four_recorded_readies_us":after[3]["row"]["delivered_us"]-applied_at if len(after) >= 4 else None,
                     "application_to_first_g_us":row["accepted_us"]-applied_at if row else None,
                     "last_old_g_to_first_new_g_us":row["accepted_us"]-previous["accepted_us"] if row and previous else None,
                     "originals":{"application":item["record"]["loc"],"first_physical":row["original"] if row else None,
                                  "first_four_readies":[event["loc"] for event in after[:4]]}})
    stats = {}
    for field in ("inclusion_to_application_us","application_to_four_recorded_readies_us","application_to_first_g_us","last_old_g_to_first_new_g_us"):
        samples = sorted(row[field] for row in rows if row[field] is not None)
        stats[field] = {"count":len(samples),"median":median(samples),"p95_nearest_rank":samples[(95*len(samples)+99)//100-1],"max":samples[-1]} if samples else {"count":0}
    return {"per_force":rows,"statistics_us":stats}


def _lost_ack(supplementary, releases, first):
    request = first["payload"]["request_id"]
    rows = [row for row in releases if row["request_id"] == request]
    need(bool(rows) and rows[0]["action"] == "Submit" and rows[0]["receipt"]["status"] == "unknown", "first K2 caller did not observe an Unknown reply", first["originals"]["receipt"])
    original = rows[0]
    queue = original["queue_seq"]
    base = f"runtime/l1/queue-{queue:08}"
    stored, reply = (supplementary.get(base + suffix) for suffix in (".json", "-reply.json"))
    if stored is None or reply is None:
        raise Missing("K2 pinned original durable first enqueue and caller reply")
    need(stored.json() == {"queue_seq": queue, "slot": first["position"]["block"], "action": original["enqueue"]}
         and reply.json() == original["receipt"], "K2 trace differs from original durable first enqueue and Unknown reply", stored)
    retries = [row for row in rows[1:] if row["action"] == "Reconcile" and row["trace_seq"] < first["observed"]["ForceIncluded"]["trace_seq"]]
    need(bool(retries), "K2 did not reconcile the Unknown caller state before original inclusion", reply)
    for row in retries:
        need(row["queue_seq"] == queue and row["receipt"] == original["receipt"]
             and row["raw_transaction"]["sha256"] == original["raw_transaction"]["sha256"]
             and row["enqueue"]["nonce"] == first["nonce"] and hex_bytes(row["enqueue"]["tx_hash"], 32) == hex_bytes(first["tx_hash"], 32),
             "K2 reconciliation changes signed raw transaction, nonce, hash or queue", row["original"])
    return {"queue": stored.loc(), "caller_reply": reply.loc(), "retry_events": [row["original"] for row in retries],
            "request_id": request, "tx_hash": first["tx_hash"], "nonce": first["nonce"]}


def _long(report, archive, g, regular, applied, terminal, facts, assignments, initial):
    physical = [row for row in g.values() if row["kind"] == "PHYSICAL"]
    regions = sorted({row["region"] for row in physical})
    targets = sorted({item["expected"]["region"] for item in applied})
    masks = [7, *(item["control"]["payload"]["enabled_mask"] for item in applied)]
    reenabled = any(later & ~earlier for earlier, later in pairwise(masks))
    observed = {"effective_force": len(applied), "targets": targets, "regions": regions, "regular": len(regular), "reenabled": reenabled}
    _assert(report, "LONG_PROTOCOL_COVERAGE", {"effective_force_at_least": 3,"target_count_at_least": 2,"regions": [0,1,2],"regular_at_least":10,"reenabled":True},
            observed, physical[-1]["original"] if physical else None, "effective branch changes and original physical coverage",
            check=len(applied) >= 3 and len(targets) >= 2 and regions == [0,1,2] and len(regular) >= 10 and reenabled)
    boundaries = [(10 * US, None), *((row["accepted_us"], row["original"]) for row in physical), (terminal, None)]
    gaps = [(b - a, loc or left) for (a, left), (b, loc) in pairwise(boundaries)]
    gap, original = max(gaps, key=lambda row: row[0])
    _assert(report,"LONG_PHYSICAL_G_GAP", {"strict_upper_us":33_101_000}, {"maximum_us":gap}, original,
            "virtual acceptance gaps including the first and final unfinished intervals", check=gap < 33_101_000)
    receipts = facts["faults"]["receipts"]
    roots = facts["native"]["roots"]
    seen = sorted(row["pid"] for row in roots if row["head"] is not None and row["witness"] is not None)
    _assert(report,"LONG_ATOMIC_FAULTS_AND_NATIVE_CONTINUITY", {"batches":54,"persistent_pids":list(range(15))},
            {"batches":len(receipts),"persistent_pids":seen}, receipts[0]["receipt"] if receipts else None,
            "exact fixed schedule receipt joins and original worker ledger heads")
    actual_faults = []
    for entry in receipts:
        ref = entry["receipt"]
        relative = Path(ref["absolute_original_path"]).relative_to(archive.root).as_posix()
        actual_faults.append((archive.file(relative, ref["sha256"]).json(), ref))
    if actual_faults:
        fault, ref = actual_faults[0]
        _assert(report,"LONG_FIRST_R0_FAULT",[0,31,31],fault["after"]["reachability"],ref,
                "fixed initial R0 episode changes only region A's registered reachability")
    transitions = [(initial["row"]["delivered_us"], initial["data"]["detail"]["descriptor"]),
                   *((event["row"]["delivered_us"], descriptor) for _,descriptor,event in assignments)]
    duty_ticks = [tick for tick, _ in transitions]
    physical_times = [row["accepted_us"] for row in physical]
    submits = sorted(row["tick_us"] for row in facts["controls"]["governance"]["releases"] if row["action"] == "Submit")
    probes = {(row["round"],row["region"]):row for row in facts["probes"]["rounds"]}
    spare = None
    for fault, ref in actual_faults:
        tick = fault["batch"]["tick_us"]
        index = bisect_right(duty_ticks,tick) - 1
        if index < 0:
            continue
        active = transitions[index][1]
        after_physical = bisect_right(physical_times,tick)
        if after_physical == 0 or after_physical == len(physical):
            continue
        previous, current = physical[after_physical-1:after_physical+1]
        if previous["cid"] != current["cid"] or current["cid"] != hex_bytes(active["cid"],32).hex() or current["accepted_us"] - previous["accepted_us"] > 2_500_000:
            continue
        for region, (before, after) in enumerate(zip(fault["before"]["reachability"],fault["after"]["reachability"],strict=True)):
            if region == active["plan"]["region"] or not before.bit_count() < 4 <= after.bit_count():
                continue
            number = (tick + US-1)//US
            report_ref = probes.get((number,region))
            if report_ref is None or len(report_ref["counted_pids"]) < 4:
                continue
            through = max(current["accepted_us"],number*US + 310_000)
            if bisect_right(submits,through) == bisect_right(submits,tick):
                spare = {"region":region,"recovery":ref,"probe":report_ref["report"],"physical_before":previous["original"],"physical_after":current["original"]}
                break
        if spare is not None:
            break
    _assert(report,"LONG_SPARE_RECOVERY_WITHOUT_EXTRA_CONTROL",True,spare,spare["recovery"] if spare else None,
            "actual spare recovery and authenticated responses preserve the progressing duty without a governance send",check=spare is not None)


def check_history(report, case_id, archive, supplementary, records, assignments, initial, applied, g, *, cfg, grace,
                  prefix, facts, events, logs, controls, bootstrap, domains, frontier, ctrl, rules, terminal):
    if case_id != "K4":
        unexpected = list(_selected(events, "PublicHalt"))
        _assert(report, "POSITIVE_CASE_NO_PUBLIC_HALT", 0, len(unexpected), unexpected[0]["loc"] if unexpected else None,
                "positive case preserves active public processing")
    regular = _regular(records, initial, g, cfg, grace, prefix, applied)
    facts["controls"]["regular"] = regular
    facts["controls"]["recovery_measurements"] = _recovery_measurements(applied,g,events,terminal)
    releases = facts["controls"]["governance"]["releases"]
    if case_id in ("K1", "K2", "K4"):
        receipts = facts["faults"]["receipts"]
        _assert(report,"CASE_ORIGINAL_FAULT_BATCHES",6 if case_id == "K4" else 5,len(receipts),receipts[0]["receipt"] if receipts else None,
                "all pinned stimulus batches have original runtime receipts")
        _assert(report,"CASE_AUTHORITY_CONTROL_COUNT",2 if case_id == "K2" else 1,len(controls),
                controls[0]["originals"]["receipt"] if controls else None,"original unique authorized L1 controls")
    if case_id == "K1":
        milestones = [(row["height"],row["from"],row["to"]) for row in regular if row["height"] <= 40]
        wanted = [(10,0,1),(20,1,2),(30,2,0),(40,0,1)]
        _assert(report,"K1_REGULAR_HANDOFFS",wanted,milestones,regular[0]["original"] if regular else None,"physical regular duty succession through h40")
        first40 = [(h,row["region"]) for h,row in g.items() if h <= 40 and row["kind"] == "PHYSICAL"]
        _assert(report,"K1_UNINTERRUPTED_PHYSICAL_PREFIX",[(h,((h-1)//10)%3) for h in range(1,41)],first40,g.get(40,{}).get("original"),"independently verified physical h1 through h40")
        _force_reference(report,applied,g,[[28,66*US,5,40,1,2,{"beta":1,"r":4},60]])
        _probe(report,facts["probes"],logs,2,[(12,[10,11,12],"SUSPECT"),(13,[10,11,12],"UNREACHABLE"),(22,list(range(10,15)),"ONLINE")])
        through = g.get(40,{}).get("accepted_us",terminal)
        early = [log for log in logs if log["tick_us"] < through and any("Propose" in action for action in log["step"]["actions"])]
        _assert(report,"K1_NO_PREMATURE_GOVERNANCE_REQUEST",0,len(early),early[0]["decision"] if early else None,"A's healthy prefix and spare C transitions do not start a governance request")
    elif case_id == "K2":
        _force_reference(report,applied,g,[[8,26*US,2,1,0,1,{"beta":1,"r":1},20],[18,46*US,1,22,1,0,{"beta":2,"r":2},40]])
        _probe(report,facts["probes"],logs,0,[(31,list(range(5)),"ONLINE")])
        _assert(report,"K2_PHYSICAL_H22",["PHYSICAL",1],[g.get(22,{}).get(k) for k in ("kind","region")],g.get(22,{}).get("original"),"B contributes before its second independent stall")
        if len(applied) == 2:
            first, second = (item["control"] for item in applied)
            evidence = _lost_ack(supplementary,releases,first)
            facts["controls"]["lost_ack_reconciliation"] = evidence
            _assert(report,"K2_DURABLE_UNKNOWN_RECONCILIATION",True,True,evidence["caller_reply"],"same signed bytes and nonce retain one queue position and inclusion")
            first_second_release = next(row for row in releases if row["request_id"] == second["payload"]["request_id"])
            _assert(report,"K2_NO_RECOVERY_ONLY_SEND",{"minimum_tick_us":35_072_000},{"first_second_release_us":first_second_release["tick_us"]},
                    first_second_release["original"],"fresh A ONLINE is not a transaction; second Force follows actual B stall",
                    check=22 in g and first_second_release["tick_us"] >= g[22]["position"]["key_us"] + 3 * US)
    elif case_id == "K4":
        _assert(report,"K4_TERMINAL_UNCHANGED_PHYSICAL_PREFIX",[1],list(g),g.get(1,{}).get("original"),"terminal public HALT preserves the h1 prefix")
        _force_reference(report,applied,g,[[8,26*US,2,1,0,1,{"beta":1,"r":1},None]])
        if len(controls) == len(applied) == 1 and set(g) == {1}:
            public, monitor = ctrl._public(events,controls[0],bootstrap,grace,facts["probes"],facts["espresso"],facts["l1"],logs,frontier)
            report["protocol_assertions"].append(monitor)
            facts["controls"]["public"] = public
            checks = ctrl._k4_observations(archive, events, facts["probes"], logs, controls[0], domains[0], public, rules)
            facts["controls"].update(checks)
            _probe(report,facts["probes"],logs,1,[(14,[5,6,7],"UNREACHABLE"),(15,[5,6,7,8],"ONLINE")])
            _assert(report,"K4_AUTHORIZED_CONTROL_AND_HALT",True,True,public["halt"]["original"],"one submitted/applied control, strict budget rejection, recorded Expire/HALT and no wake")
        else:
            _assert(report,"K4_AUTHORIZED_CONTROL_AND_HALT",[1,1,1],[len(controls),len(applied),len(g)],None,"K4 must close exactly one Force and preserve h1")
    else:
        _long(report,archive,g,regular,applied,terminal,facts,assignments,initial)
    if case_id in ("K1","K2"):
        start, restore = (54*US,73_700_000) if case_id == "K1" else (14*US,33_700_000)
        batches = list(_selected(events,"BatchActionReleased"))
        observed = [e["row"]["delivered_us"] for e in batches]
        _assert(report,"CASE_BATCHER_OUTAGE",{"unavailable":[start,restore],"resumed":True},
                {"deferred_release_count":sum(start <= tick < restore for tick in observed),"resumed":any(tick >= restore for tick in observed)},
                next((e["loc"] for e in batches if e["row"]["delivered_us"] >= restore),None),"recorded batcher release respects the pinned outage and resumes on recovery",
                check=bool(observed) and not any(start <= tick < restore for tick in observed) and any(tick >= restore for tick in observed))


def finish(report, case_id, height):
    assertions = report["protocol_assertions"]
    external = ["INDEPENDENT_FORCE_GUARDS_AND_BROADCAST_BUDGET"]
    if case_id in ("K2", "long"):
        external.append("NAMED_GRANT_DETERMINISM_PAIR")
    if case_id == "long":
        external.append("INDEPENDENT_LONG_FIFO_HEALTHY_PREMISES_AND_SERVICE")
    verdict = "FAIL" if report["verdict"] == "FAIL" or any(row["verdict"] == "FAIL" for row in assertions) else "INCONCLUSIVE" if height is None or any(row["verdict"] != "PASS" for row in assertions) else "PASS"
    report["case_acceptance"] = {"case_id":case_id,"local_verdict":verdict,"required_external_gates":external,"longest_verified_prefix":height}
    if verdict == "FAIL" and report["verdict"] != "FAIL":
        report.update(verdict="FAIL",first_difference=next(row for row in assertions if row["verdict"] == "FAIL"))
