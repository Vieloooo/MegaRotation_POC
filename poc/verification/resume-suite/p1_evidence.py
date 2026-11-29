"""Replay the fault-specific Publisher originals for the P1 release case."""

from archive import decode, digest, position
from prefixes import hex_value
from live_evidence import original_observation
from replay import WIRE, pelg
from rules import CONTROL_DELAY, SIGNERS


def publisher_path(archive, manifest, scenario, case, public, events, profile):
    facts = case.results
    findings = {}
    facts.publisher_evidence = findings
    if "runtime_files" not in manifest or "fault_receipts" not in manifest:
        raise FileNotFoundError("sealed Publisher and fault inventories")
    inventory = archive.ref(manifest["runtime_files"])
    original = archive.ref(manifest["fault_receipts"])
    fault = next((row for line in original.raw.splitlines()
                  if (row := decode(line))["batch_id"] == 1 and row["status"] == "committed"), None)
    if fault is None or fault["hit_ref"] is None:
        raise FileNotFoundError("committed P1 before-submit fault")
    hit_blob = archive.ref(fault["hit_ref"])
    findings["queued_h2"] = hit_blob.loc()
    queued = decode(hit_blob.raw)
    before = queued["detail"]
    old_key = before["regional"]["key"]
    old_cid, old_body = (hex_value(old_key[name]) for name in ("cid", "block_hash"))
    same_old = facts.native_finals.get((old_cid, old_body))
    case.check(before["regional"]["height"] == 2 and before["phase"] == "queued" and before["attempt_count"] == 0,
               "P1/original-queued-h2", "publisher", "actual h2 held before first submission",
               "queued h2 with zero attempts", before, hit_blob.loc(), queued["delivery"]["delivered_tick_us"])
    case.check(True if same_old else None, "P1/original-h2-final", "regional",
               "queued h2 matches an independently verified native Final", old_key, same_old, hit_blob.loc())

    records = {}
    for line in inventory.raw.splitlines():
        if b'"raw/upstream/events/' not in line:
            continue
        row = decode(line)
        name = row["path"].rsplit("/", 1)[-1].split("-",1)[1].removesuffix(".json")
        if name in {"queue-suspended", "queue-reopened"} or name.startswith(("public-stop-", "recorded-")):
            blob = archive.ref({"path":row["path"], "sha256":row["sha256"]})
            records.setdefault(name.split("-",1)[0] if name.startswith("recorded-") else name, []).append(
                (decode(blob.raw),blob))

    def one(key):
        rows = records.get(key, ())
        if len(rows) != 1:
            raise FileNotFoundError(f"one sealed Publisher {key}, found {len(rows)}")
        return rows[0]

    stopped, _ = one("queue-suspended")
    resumed, reopened_blob = one("queue-reopened")
    findings["queue_reopen"] = reopened_blob.loc()
    identity = ("run_id", "publisher_id", "endpoint_id")
    stopped_task = next((item for item in stopped["detail"]["tasks"] if item["key"] == old_key), None)
    resumed_task = next((item for item in resumed["detail"]["tasks"] if item["key"] == old_key), None)
    same_queue = (all(queued[k] == stopped[k] == resumed[k] for k in identity)
                  and queued["run_id"] == scenario["run_id"] and resumed["service_generation"] == stopped["service_generation"]+1
                  and stopped["detail"]["queue"] == resumed["detail"]["queue"] == before["queue"]
                  and stopped["detail"]["store_generation"] == resumed["detail"]["store_generation"]
                  and stopped["delivery"]["delivered_tick_us"] == fault["resolved_tick_us"]
                  and stopped_task == resumed_task and stopped_task is not None
                  and stopped_task["result_sha256"] == before["regional"]["ancestry_ref"]["sha256"]
                  and (stopped_task["height"], stopped_task["task_number"], stopped_task["phase"],
                       stopped_task["attempt_count"]) == (2, before["task_number"], "queued", 0)
                  and resumed["delivery"]["delivered_tick_us"] == 30_000_000)
    case.check(same_queue, "P1/queue-reopen", "publisher", "same persistent Publisher task after actual stop and reopen",
               "unchanged h2 task and queue with next service generation", {"before":stopped_task,"after":resumed_task},
               reopened_blob.loc(), resumed["delivery"]["delivered_tick_us"])
    exclusion, exclusion_blob = one(f"public-stop-{before['task_number']}")
    findings["old_h2_public_stop"] = exclusion_blob.loc()
    excluded = exclusion["detail"]
    halt = next((row for row in facts.g_history["gfr_a"] if row.halted_height == 1), None)
    if halt is None:
        raise FileNotFoundError("independent GFR-A original Expire(h2)")
    expire = next((e for e in events if e.row["seq"] == halt.seq and e.raw is not None), None)
    if expire is None:
        raise FileNotFoundError("GFR-A original Expire record")
    record = decode(expire.raw.raw)
    basis = excluded["basis"]
    reader = WIRE.Reader(bytes.fromhex(basis["public_basis_hex"]),exclusion_blob.relative)
    reader.expect(b"H3STOP\0\x01")
    config, source, _ = (reader.frame(256) for _ in range(3))
    parameters = tuple(reader.uint(8) for _ in range(3))
    pc, record_id, event_id = position(reader.frame(128).hex()),reader.digest(),reader.digest()
    reader.finish(None)
    closed = [event["body"]["BranchClosed"] for identity,event in
              zip(record["event_ids"],record["events"],strict=True)
              if hex_value(identity) == event_id and "BranchClosed" in event["body"]]
    exclusion_matches = (excluded["key"] == old_key and excluded["phase"] == "stopped"
                         and basis["reason"] == "BranchClosed" and pc == halt.position
                         and hex_value(record["record_id"]) == record_id
                         and config.hex() == "0001"+profile["config_ref"]
                         and any(row["source"] == source.decode("ascii") for row in public.values())
                         and parameters == (CONTROL_DELAY,profile["session_end_grace_us"],profile["expire_us"])
                         and closed == [{"branch":halt.branch,"reason":"Expired"}]
                         and ("gfr_a",2) not in facts.g_verified)
    case.check(exclusion_matches, "P1/old-result-excluded", "publisher",
               "old h2 task is excluded by the exact original Expire branch closure",
               "h2 excluded by original public stop", excluded, exclusion_blob.loc())

    first = facts.g_verified.get(("gfr_a",69))
    recorded = next(((row,blob) for row,blob in records.get("recorded", ())
                     if row["detail"]["height"] == 69 and first is not None
                     and hex_value(row["detail"]["key"]["block_hash"]) == first["physical_hash"]), None)
    if recorded is None:
        raise FileNotFoundError("recorded Publisher h69 for the independently accepted physical block")
    row, recorded_blob = recorded
    complete_blob = archive.ref(row["detail"]["complete_ref"])
    done = decode(complete_blob.raw)["detail"]
    endpoint_blob = archive.ref(done["endpoint_ref"])
    endpoint = decode(endpoint_blob.raw)
    finalized = archive.ref(done["finalized_ref"])
    actual = pelg(finalized.raw, finalized.relative)
    q = done["first_complete_q"]
    body = first["physical_hash"]
    submit = endpoint["basis"]
    payload = [digest(bytes.fromhex(item["bytes_hex"].removeprefix("0x"))) for item in endpoint["messages"]
               if item["codec"] == 0x47465201]
    bound = (all(row[k] == endpoint[k] == resumed[k] for k in identity)
             and row["service_generation"] == endpoint["service_generation"] == resumed["service_generation"]
             and submit["kind"] == "submission" and submit["height"] == done["height"] == 69
             and submit["key"] == done["key"] == row["detail"]["key"]
             and hex_value(submit["key"]["cid"]) == first["cid"]
             and submit["task_number"] == row["detail"]["task_number"]
             and len(payload) == len(endpoint["messages"]) > 0 and payload == actual["message_sha256"]
             and endpoint["admissible_q"] == actual["q"]
             and finalized.sha256 in public and first["position"] == (done["theta_us"], "espresso", (q,)))
    if done["proof_position"]["q"] == actual["q"]:
        index = done["proof_position"]["message_index"]
        bound &= any(obj[0] == "proof" and obj[-1] == index and obj[1] == body for obj in actual["objects"])
    case.check(bound, "P1/restored-publisher-h69", "publisher", "restored path submits exact h69 and binds finalized G position",
               first["position"], {"endpoint":endpoint_blob.loc(),"complete":complete_blob.loc(),"q":q},
               recorded_blob.loc(), row["delivery"]["delivered_tick_us"])
    findings["h69_recorded"] = {"recorded":recorded_blob.loc(), "finalized":finalized.loc(),
                                "endpoint":endpoint_blob.loc(), "complete":complete_blob.loc(), "q":q}


def force_window(archive, events, case, public, profile):
    """Reconstruct the negative Force budget from two actual early reader quotes."""
    readers = {reader:{} for reader in SIGNERS}
    qualified = {}
    facts = case.results
    expire = 12_000_000 + profile["expire_us"]
    for event in events:
        if event.tick >= 15_000_000:
            break
        if event.raw is None or event.row["outcome"] != "COMMITTED":
            continue
        if event.reader in readers and event.raw.sha256 in public:
            row = public[event.raw.sha256]
            readers[event.reader][row["q"]] = row
        if event.row["kind"] != "governance_evidence" or event.tick < 14_250_000:
            continue
        decision = decode(event.raw.raw).get("decision")
        if decision is None or not decision.get("budget"):
            continue
        observation = decision["observation"]
        original = observation["delivered_event"]
        reader = f"signer{observation['signer_id']}"
        if reader in qualified:
            continue
        rows = readers[reader]
        q = observation["q"]
        if type(q) is not int or q < 2 or any(i not in rows for i in range(q+1)):
            continue
        key = [rows[i]["key_us"] for i in range(q-2,q+1)]
        if not key[0] < key[1] < key[2] or event.tick-key[-1] > 1_000_000:
            continue
        if not any(len(row.hashes) == 2 and row.halted_height is None and row.tick_us <= event.tick
                   for row in facts.g_history[reader]):
            continue
        linked, _ = original_observation(archive, observation, event)
        if linked is None or linked[1]["budget_ref"] != observation["submission_budget_ref"]:
            continue
        budget = decision["budget"]
        if decode(archive.ref(observation["submission_budget_ref"]).raw) != budget:
            raise ValueError("P1 signer quote differs from the observed budget")
        quote_blob = archive.ref(budget["commitment_ref"])
        quote = decode(quote_blob.raw)
        at = quote["quote_tick_us"]
        earliest = budget["inclusion_min_s"]*1_000_000 + CONTROL_DELAY
        mined = max((height for height,tick in facts.l1_mined.items() if tick <= at),default=0)
        if (quote["recipient"] != reader or quote["lane"] != "governance" or quote["included_height"] != mined
                or not at == budget["as_of_tick_us"] <= original["delivered_us"] <= event.tick <= budget["broadcast_by_us"]
                or quote["inclusion_interval_s"][0] != budget["inclusion_min_s"]):
            raise ValueError("P1 actual Force budget not bound to named signer and original L1 clock")
        if earliest > expire:
            qualified[reader] = {"quote":quote_blob.loc(),"seq":event.row["seq"],"keys_us":key,
                                 "earliest_act_us":earliest}
    if facts.publisher_evidence is None:
        facts.publisher_evidence = {}
    facts.publisher_evidence.update(force_window=qualified, expire_us=expire)
    case.check(True if len(qualified) >= 2 else None, "P1/force-window-budget", "governance",
               "two live named ordering views and an actual budget whose earliest act is past Expire(h2)",
               2, qualified)
