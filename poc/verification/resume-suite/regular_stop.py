"""Independently close a positive recovery at the first verified next regular block."""

from archive import decode, l1_position, position, uint
from authorization import request_slot
from live_evidence import original_observation
from prefixes import hex_value

G_READERS = ("gfr_a", "gfr_b")
D_READERS = ("d_a", "d_b")


def assigned(event):
    source = decode(event.raw.raw)
    matches = [row["body"]["SessionAssigned"]["descriptor"] for row in source["events"]
               if "SessionAssigned" in row["body"]]
    if len(matches) != 1:
        raise FileNotFoundError(f"one original SessionAssigned after {event.location['record']}")
    return matches[0]


def assignment(descriptor):
    p = descriptor["plan"]
    return (hex_value(descriptor["cid"]), p["cause"], (p["session"]["beta"],p["session"]["r"]),
            (p["window"]["h_min"],p["window"]["h_max"]),
            hex_value(descriptor["anchor"]["block"]["block_id"]))


def chain_coordinates(events, results, resume, case):
    first, end = resume.target+1, resume.target+11
    seqs = {e.row["seq"]:e for e in events}
    verified = results.g_verified
    coordinates = {}
    for reader in G_READERS:
        segment = [verified.get((reader,h)) for h in range(first,end+1)]
        if any(row is None or not row["state_observed"] for row in segment):
            raise FileNotFoundError(f"{reader} original executed recovery window and next regular block")
        original = results.g_history[reader]
        activation = next((p for p in original if p.position == (resume.act_us,"resume",resume.position)), None)
        last, head = segment[-2:]
        regular = next((p for p in original if p.row is not None and p.row.get("physical_hash") == head.get("physical_hash")
                        and p.row["metadata"][0] == end), None)
        handoff = next((p for p in original if p.row is not None and p.row.get("physical_hash") == last.get("physical_hash")
                        and p.row["metadata"][0] == end-1), None)
        if activation is None or regular is None or handoff is None:
            raise FileNotFoundError(f"{reader} original RESUME, handoff and successor positions")
        beginning, switch = seqs[activation.seq], seqs[handoff.seq]
        if beginning.raw is None or switch.raw is None:
            raise FileNotFoundError(f"{reader} original activation and handoff GRecords")
        cut_reader = D_READERS[G_READERS.index(reader)]
        cut = results.d_cuts.get((cut_reader,resume.position))
        if cut is None:
            raise FileNotFoundError(f"{cut_reader} historical cut behind {reader}")
        restore, successor = assignment(assigned(beginning)), assignment(assigned(switch))
        initial = (segment[0]["cid"],"Resume",(activation.branch,0),(first,end-1),cut[1]["derived_anchor_id"])
        following = (head["cid"],"Handoff",(activation.branch,1),(end,end+9),last.get("physical_hash"))
        valid = (restore == initial and successor == following and head["physical"] and last["physical"]
                 and head.get("physical_parent") == successor[-1]
                 and all(r["cid"] == restore[0] and tuple(r["session"]) == restore[2] for r in segment[:-1])
                 and tuple(head["session"]) == successor[2] and restore[0] != successor[0]
                 and activation.seq < handoff.seq < regular.seq)
        case.check(valid, f"stop/{reader}/regular", "g", "real Resume and regular CIDs, parent and same branch",
                   {"restore":initial,"regular":following}, {"restore":restore,"regular":successor},
                   switch.location, switch.tick)
        coordinates[reader] = {"seq":regular.seq,"tick_us":regular.tick_us,"original":regular.source,
                               "restore_cid":restore[0],"regular_cid":successor[0],"parent":successor[-1]}
    first_g, second_g = (coordinates[role] for role in G_READERS)
    shared = ("restore_cid","regular_cid","parent")
    case.check(all(first_g[k] == second_g[k] for k in shared), "stop/same-regular", "g",
               "same selected branch and successor on both named readers", first_g, second_g, second_g["original"],
               second_g["tick_us"])
    wanted = execution_rows([verified["gfr_a",h] for h in range(first,end+1)])
    witnessed = execution_rows([verified["gfr_b",h] for h in range(first,end+1)])
    for height, (a,b) in enumerate(zip(wanted,witnessed,strict=True),first):
        if a != b:
            source = next(row for row in results.g_history["gfr_b"] if row.row is not None
                          and row.row["metadata"][0] == height)
            case.check(False, "stop/same-g-execution", "g", "two independently executed original recovery rows",
                       a, b, source.source, source.tick_us)
            break
    else:
        case.check(True, "stop/same-g-execution", "g", "two independently executed original recovery windows",
                   wanted, witnessed)
    for reader in D_READERS:
        current = next((d for d in results.d_history[reader] if end in d.by_height), None)
        if current is None or any(h not in current.by_height for h in range(first,end+1)):
            raise FileNotFoundError(f"{reader} independently executed recovery window through h{end}")
        derived = [current.by_height[h] for h in range(first,end+1)]
        actual = execution_rows(derived)
        case.check(actual == wanted and derived[-1]["cause"][0] == "batch", f"stop/{reader}/regular", "d",
                   "same complete recovery window with an actual ordinary batch at the regular first block",
                   wanted, actual, current.source, current.tick_us)
        coordinates[reader] = {"seq":current.event_seq,"tick_us":current.tick_us,"original":current.source,
                               "included_batch":derived[-1]["cause"]}
    return coordinates


def execution_rows(rows):
    return [(row["native_hash"],row["post_state_root"],row["metadata"][2],row["kept"]) for row in rows]


def terminal_slot(archive, events, profile, resume, case):
    last = events[-1]
    if last.row["kind"] != "governance_frontier" or last.row["outcome"] != "COMMITTED" or last.raw is None:
        raise FileNotFoundError("final distinct original shared governance checkpoint")
    raw = decode(last.raw.raw)
    state = raw["state"]
    stored_tick = state["last_tick"]
    if not uint(stored_tick) or stored_tick > last.tick:
        raise ValueError("terminal shared slot is after the final committed tick")
    history, released = request_slot(raw,last.row["run_id"],profile["config_ref"],stored_tick)
    request = next((entry for entry in history.values() if entry["released"] and
                    "0x" + hex_value(entry["prepared"]["hash"]) == resume.tx_hash),None)
    release = case.results.releases.get(resume.tx_hash)
    if request is None or release is None:
        raise FileNotFoundError("durable shared slot and independently verified original release")
    final = request["finalized"]
    target = {"block":resume.position[0], "tx":resume.position[1], "log":resume.position[2]}
    expected = {"key_us":resume.act_us,"kind":"Resume","index":{"L1":target}}
    receipt_matches = (set(released) == {resume.tx_hash} and final["succeeded"]
                       and hex_value(final["block_hash"]) == hex_value(resume.block_hash)
                       and hex_value(final["hash"]) == hex_value(resume.tx_hash)
                       and final["control"] == target and (final["block"],final["tx"]) == resume.position[:2]) if final else None
    case.check(receipt_matches, "stop/shared-slot-receipt", "governance", "durable slot retains the one verified original receipt",
               target, final, last.raw.loc(), last.tick)
    stage = request["stage"]
    applied = stage.get("APPLIED") if isinstance(stage,dict) else None
    if applied is not None:
        case.check(applied == state["applied_floor"] == expected, "stop/shared-slot-applied", "governance",
                   "durable exact public Resume application", expected, applied, last.raw.loc(), last.tick)
    cleared = (applied == expected and state["requests"]["active"] is None and state["outbox"] is None
               and state["send_at"] is None and state["eligible_at"] is None
               and not any(x is not None for field in ("sign_at","sign_refs") for x in state[field]))
    case.check(True if cleared else None, "stop/terminal-shared-slot", "governance", "applied control with settled shared slot",
               expected, {"applied":state["applied_floor"],"active":state["requests"]["active"],"released":released},
               last.raw.loc(), last.tick)

    sources = {}
    for event in events:
        if event.row["kind"] != "governance_evidence" or event.raw is None or event.row["outcome"] != "COMMITTED":
            continue
        decision = decode(event.raw.raw).get("decision")
        obs = None if decision is None else decision.get("observation")
        if obs is None:
            continue
        envelope = obs["delivered_event"]
        if envelope.get("source") != "live-signer" or envelope["delivered_us"] > stored_tick:
            continue
        member = obs["signer_id"]
        if member not in sources or envelope["seq"] > sources[member][0]["delivered_event"]["seq"]:
            sources[member] = obs,event
    views = {}
    for member in range(3):
        stored = state["signers"][member]["observation"]
        if stored is None or member not in sources:
            case.check(None, f"stop/signer{member}/terminal", "governance", "last named signer observation in shared slot",
                       member, stored, last.raw.loc(), last.tick)
            continue
        actual,event = sources[member]
        linked,_ = original_observation(archive,actual,event)
        envelope = actual["delivered_event"]
        if linked is None:
            raise FileNotFoundError(f"signer{member} original terminal observation")
        wrapper = linked[1]
        delivery = wrapper["delivery"]
        valid = (actual == stored and wrapper["trace_seq"] == envelope["seq"]
                 and (delivery["event_id"],delivery["producer_seq"],delivery["produced_tick_us"],delivery["delivered_tick_us"])
                 == (envelope["event_id"],envelope["source_seq"],envelope["produced_us"],envelope["delivered_us"]))
        case.check(valid, f"stop/signer{member}/terminal", "governance", "matching latest original signer input and settled slot",
                   envelope, stored["delivered_event"], event.location, last.tick)
        views[f"signer{member}"] = {"seq":event.row["seq"],"tick_us":envelope["delivered_us"],
                                    "source":envelope["raw_ref"],"outer":event.location}
    return {"seq":last.row["seq"],"tick_us":last.tick,"store_tick_us":stored_tick,"checkpoint":last.raw.loc(),
            "signers":views}


def verify_stop(archive, manifest, scenario, profile, events, case):
    last = events[-1] if events else None
    declared = manifest.get("last_committed_event")
    if last is None or declared is None:
        case.check(None, "stop/last-committed", "schedule", "actual final EventRecord", "last complete row", declared)
        return
    actual = {"seq":last.row["seq"],"tick_us":last.tick,"reader":last.reader,
              **{k:last.row[k] for k in ("public_key_us","replay_position","l1_position")}}
    positions = manifest.get("positions") or {}
    cursors = {}
    for reader in G_READERS:
        marked = next((e for e in reversed(events) if e.reader == reader and e.position is not None
                       and e.row["outcome"] == "COMMITTED" and e.row["kind"] in {
                           "g_replace","gfr_resume","g_expire","gfr_expire","g_append","g_commit"}),None)
        if marked is not None:
            cursors[reader] = marked.position
    valid = (actual == declared and last.tick == manifest["last_tick_us"] and len(events) == manifest["event_count"]
             and len(events) <= manifest["limits"]["max_events"] and last.tick <= scenario["end"]["hard_end_us"])
    case.check(valid, "stop/last-committed", "schedule", "actual committed tick and exact sealed prefix",
               declared, actual, last.location,last.tick)
    if len(cursors) == 2:
        case.check(all(pc == capture_pc(positions.get(reader)) for reader,pc in cursors.items()),
                   "stop/final-public-cursors", "g", "sealed G positions match the last committed reader originals",
                   cursors, positions, last.location,last.tick)
    else:
        case.check(None, "stop/final-public-cursors", "g", "both original final public cursors", 2, cursors)
    frontier = case.results.d_frontiers.get("d_a")
    if frontier is None or len(frontier.resumes) != 1:
        raise FileNotFoundError("one independently verified historical RESUME in named D-A")
    resume = frontier.resumes[0]
    readers = chain_coordinates(events,case.results,resume,case)
    slot = terminal_slot(archive,events,profile,resume,case)
    first_cover = max(readers.values(),key=lambda row:row["seq"])
    case.results.regular_stop_evidence = {"target":resume.target,"next_regular":resume.target+11,
                                         "first_reader_cover":first_cover,"readers":readers,"slot":slot,"last":actual}
    case.check(first_cover["seq"] <= last.row["seq"] and first_cover["tick_us"] <= last.tick,
               "stop/after-reader-and-slot", "schedule", "actual final commitment follows independent endpoint",
               first_cover, actual, last.location,last.tick)


def capture_pc(raw):
    if isinstance(raw,str):
        return position(raw)
    if not isinstance(raw,dict):
        return None
    kind, key, index = raw["kind"].lower(),raw["key_us"],raw["index"]
    if kind in {"resume","force"}:
        indexes = l1_position(index["L1"])
    elif kind in {"expire","espresso"}:
        indexes = (next(iter(index.values())),)
    else:
        session = next(iter(index.values()))
        indexes = session["beta"],session["r"]
    return key,kind,indexes
