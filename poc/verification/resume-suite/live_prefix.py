"""Snapshot and review only complete original v1 EventRecords in a live E2 attempt."""

import argparse
from collections import Counter, defaultdict
from datetime import datetime, timezone
import json
import os
from pathlib import Path

from archive import Archive, Original, decode, digest, l1_position, scenario_files
from authorization import independently_signed, request_slot, verify_releases
from check import evidence_events
from live_evidence import L1_KINDS, l1_delivery, original_observation
from native_probe import load_old_oracles
from prefixes import hex_value
from replay import NATIVE, PROTO, WIRE, compare_g_anchors, final_child, h3rs, positioned_g, public_inputs, replay_d
from rules import DRIVER_READER, GState, Results, SIGNERS


def ref(blob):
    return {"path": blob.relative, "sha256": blob.sha256}


def driver_prefix(archive, through):
    boot = decode(archive.read("runtime/l1/bootstrap.json").raw)
    config = boot["config"]
    startup = decode(archive.read("runtime/l1/00000000-rpc.json").raw)
    genesis = next(x["response"]["result"] for x in startup if x["request"]["method"] == "eth_getBlockByNumber")
    blocks, receipts, rows = [genesis], [], [{"startup_rpc": startup}]
    for i in range(1, through+1):
        step = decode(archive.read(f"runtime/l1/{i:08}-command.json").raw)
        rpc = decode(archive.read(f"runtime/l1/{i:08}-rpc.json").raw)
        if step["command"]["id"] != i or step["reply"]["id"] != i:
            raise ValueError(f"driver original command or reply differs from id {i}")
        if step["command"]["op"] == "mine" and step["reply"]["status"] == "ready":
            included = step["reply"]["result"]["included_block"]
            blocks.append(included["header_and_transactions"])
            receipts.extend(included["receipts"])
        rows.append({**step, "rpc": rpc})
    keys = {
        "announcementSeconds": "announcement_seconds", "chainId": "chain_id", "configRef": "config_ref",
        "genesisHeight": "genesis_height", "genesisOrigin": "genesis_origin",
        "genesisTimestampSeconds": "genesis_timestamp_seconds", "slotSeconds": "slot_seconds",
        "authority": "authority", "inbox": "inbox", "submitter": "submitter",
    }
    config = {k: config[v] for k, v in keys.items()}
    config.update(committee=boot["committee"], threshold=2,
                  signers={role: boot[role] for role in ("certifier", "da")})
    return {"config": config, "blocks": blocks, "receipts": receipts, "historicalCursorReads": []}, rows


def public_h1(archive, snapshot, rows, public, result, proof, materials):
    """Bind authoritative h1 execution to the real Final, q and captured old trace row."""
    from derive_oracle import genesis_from_bytes
    from independent_reference import execute

    if not proof["crypto_valid"]:
        raise ValueError("first original H3RS Final did not verify")
    descriptor, body, signature, _ = h3rs(result.raw.raw, result.raw.relative)
    physical = WIRE.decode_physical(body, result.raw.relative)
    if physical["height"] != 1:
        raise ValueError("first E2 regional result is not h1")
    accepted = next((e for e in rows if e.row["kind"] == "g_append" and e.reader == "gfr_a"), None)
    if accepted is None:
        return None
    effect = decode(accepted.outcome.raw)
    q = effect["first_complete_q"]
    pubs = [public[e.raw.sha256] for e in rows if e.raw and e.raw.sha256 in public
            and e.reader == "gfr_a" and e.row["seq"] < accepted.row["seq"]]
    source = next(p for p in pubs if p["q"] == q)
    objects = {(kind, *values[:-1]) for kind, *values in source["objects"]}
    if (("body", physical["physical"], digest(body)) not in objects
            or ("proof", physical["physical"], digest(descriptor), digest(signature)) not in objects
            or accepted.position != (source["key_us"], "espresso", (q,))):
        raise ValueError("first h1 G position not bound to original q and Final")
    genesis = genesis_from_bytes(archive.read("runtime/genesis.bin").raw, WIRE)
    config = WIRE.decode_config(materials["public_config"].raw, materials["public_config"].relative)
    credits = WIRE.decode_dep(materials["dep"].raw, materials["dep"].relative)
    meta = genesis["state"]["metadata"]
    after = execute([meta["height"], meta["timestamp_us"], meta["origin"]], genesis["state"]["accounts"],
                    bytes(genesis["native_hash"]).hex(), [1,physical["timestamp_us"],physical["origin"]],
                    [(x["to"],x["amount"]) for x in credits[1]], [tuple(t[k] for k in ("from","to","nonce","amount"))
                                                                for t in physical["transactions"]])
    if config["genesis_native_hash"] != bytes(genesis["native_hash"]).hex() or physical["pre_state_root"] != after["pre_state_root"]:
        raise ValueError("independent h1 execution does not match the original parent state")
    trace = archive.read("runtime/trace.jsonl").raw
    for line in trace[:trace.rfind(b"\n")+1].splitlines():
        record = decode(line)
        if record["kind"] != "GAccepted" or record["detail"]["height"] != 1:
            continue
        d = record["detail"]
        if (record["tick_us"] != accepted.tick or bytes(d["physical_id"]).hex() != physical["physical"]
                or bytes(d["native_hash"]).hex() != after["native_hash"]
                or bytes(d["state_root"]).hex() != after["post_state_root"]):
            raise ValueError("legacy original authoritative h1 differs from independent replay")
        trace_path = snapshot / "h1-gaccepted.jsonl"
        trace_path.write_bytes(line+b"\n")
        return {"v1_seq":accepted.row["seq"],"trace_seq":record["seq"],"trace_row_sha256":digest(line+b"\n"),
                "q":q,"tick_us":accepted.tick,"physical_hash":physical["physical"],
                "genesis_native_hash":config["genesis_native_hash"],"native_hash":after["native_hash"],
                "post_state_root":after["post_state_root"]}
    return None


def signer_halt_prefix(rows, public, releases, h1, results):
    """Reconstruct the same h1/HALT head independently for each E2 signer."""
    first_release = min(r["seq"] for r in releases.values())
    received = defaultdict(dict)
    clocks = [h1["genesis_native_hash"],h1["native_hash"]]
    for e in rows:
        if e.row["seq"] >= first_release:
            break
        if e.reader not in SIGNERS or e.row["outcome"] != "COMMITTED":
            continue
        if e.raw and e.raw.sha256 in public:
            block = public[e.raw.sha256]
            received[e.reader][block["q"]] = block
        if e.row["kind"] == "g_append":
            out = decode(e.outcome.raw)
            q = out["first_complete_q"]
            if out["last_height"] != 1 or bytes(out["physical_hash"]).hex() != h1["physical_hash"]:
                raise ValueError("actual signer pre-RESUME G changed from original E2 h1")
            if q != h1["q"] or not all(i in received[e.reader] for i in range(q+1)):
                raise ValueError("signer h1 append lacks its original contiguous PELG")
            results.g_history[e.reader].append(GState(e.row["seq"],e.tick,clocks,None,None,e.position,0,e.location))
        if e.row["kind"] == "g_expire":
            visible = results.l1_read.get(DRIVER_READER[e.reader],{})
            if not results.g_history[e.reader] or e.position != (24_000_000,"expire",(2,)):
                raise ValueError("actual signer does not expire missing h2 after h1")
            tip = 0
            while tip in received[e.reader]:
                tip += 1
            if tip == 0 or received[e.reader][tip-1]["key_us"] < 24_000_000 or visible.get(7, e.tick+1) > e.tick:
                raise ValueError("signer expired h2 without its suitable named watermarks")
            results.g_history[e.reader].append(GState(e.row["seq"],e.tick,clocks,1,None,e.position,0,e.location))


def recovery_path(archive, snapshot, rows, public, results, bundle, profile, materials, helper):
    """Verify observed cut/activation and the first recovered ordinary G block."""
    from check_cut import check_positioned_cut
    from derive_oracle import genesis_from_bytes
    from independent_reference import execute

    last_tick = rows[-1].tick
    trace = archive.read("runtime/trace.jsonl").raw
    original = [(decode(line), line) for line in trace[:trace.rfind(b"\n")+1].splitlines()]
    original = [(r,line) for r,line in original if r["tick_us"] <= last_tick]
    cfg = WIRE.decode_config(materials["public_config"].raw, materials["public_config"].relative)
    genesis = genesis_from_bytes(archive.read("runtime/genesis.bin").raw, WIRE)
    driver = decode(archive.read("runtime/l1/bootstrap.json").raw)["config"]
    output = {"cuts": {}, "authoritative_activate": None, "named_activations": {},
              "first_recovered": None, "enter_observations": None}
    for r, _ in original:
        if r["kind"] != "ResumeHistoricalCut" or r["detail"]["reader"] not in {"d_a","d_b"}:
            continue
        d = r["detail"]
        pos = l1_position(d["position"])
        stored = results.d_cuts.get((d["reader"],pos))
        if stored is None:
            continue
        seq, anchor, resume = stored
        raw = archive.ref(d["raw_ref"])
        captured = next(o for o in results.d_history[d["reader"]] if o.event_seq == seq)
        prefix = [captured.by_height[h] for h in sorted(captured.by_height)]
        checked = check_positioned_cut(raw.raw, decode(raw.raw), resume, prefix,
                                       genesis, cfg, bundle, driver, profile["sequence_window_blocks"])
        output["cuts"][d["reader"]] = {"original_trace_seq":r["seq"],"ref":ref(raw),
                                       "tick_us":r["tick_us"],"position":pos,"target":resume.target,
                                       "act_us":resume.act_us,"origin":anchor["metadata"][2],
                                       "native_hash":anchor["native_hash"],"cut_digest":checked["cut_digest"]}
    apply = next((e for e in rows if e.reader == "gfr_a" and e.row["kind"] == "g_replace"),None)
    if apply is None or "d_a" not in output["cuts"]:
        return output
    raw = decode(apply.raw.raw)
    cut = output["cuts"]["d_a"]
    expected = (cut["act_us"],"resume",tuple(cut["position"]))
    if apply.position != expected or len(raw["effects"]) == 0:
        raise ValueError("authoritative Resume position differs from true cut")
    source = next((b for e in rows if e.raw and e.row["seq"] < apply.row["seq"] and e.reader == "gfr_a"
                   and (b := public.get(e.raw.sha256)) and b["key_us"] >= cut["act_us"]),None)
    if source is None:
        raise ValueError("authoritative Resume has no original delivered act watermark")
    records = {k:v for e in raw["events"] for k,v in e["body"].items()}
    assigned = records["SessionAssigned"]["descriptor"]
    actual_anchor = records["Resumed"]["anchor"]["block"]
    seq, anchor, resume = results.d_cuts["d_a",tuple(cut["position"])]
    reset = next(e for e in raw["effects"] if e["kind"] == "reset")
    if (actual_anchor["height"],actual_anchor["origin"],bytes(actual_anchor["block_id"]).hex(),
            bytes(reset["cut_digest"]).hex(),assigned["plan"]["region"]) != (
            resume.target,anchor["metadata"][2],anchor["derived_anchor_id"],cut["cut_digest"],2):
        raise ValueError("published activation anchor/cut/R2 differs from independently derived cut")
    cid = bytes(assigned["cid"]).hex()
    output["authoritative_activate"] = {"seq":apply.row["seq"],"tick_us":apply.tick,
                                       "position":apply.position,"watermark_q":source["q"],"cid":cid}
    output["named_activations"]["gfr_a"] = output["authoritative_activate"]
    other = next((e for e in rows if e.reader == "gfr_b" and e.row["kind"] == "g_replace"),None)
    if other and "d_b" in output["cuts"]:
        raw_other = decode(other.raw.raw)
        reset_b = next(e for e in raw_other["effects"] if e["kind"] == "reset")
        source_b = next((b for e in rows if e.raw and e.row["seq"] < other.row["seq"] and e.reader == "gfr_b"
                         and (b := public.get(e.raw.sha256)) and b["key_us"] >= cut["act_us"]),None)
        branches = [bytes(e["body"]["SessionAssigned"]["descriptor"]["cid"]).hex()
                    for e in raw_other["events"] if "SessionAssigned" in e["body"]]
        if (other.position != expected or source_b is None or branches != [cid]
                or bytes(reset_b["cut_digest"]).hex() != output["cuts"]["d_b"]["cut_digest"]):
            raise ValueError("independent GFR B activation differs at same true cut/cid")
        output["named_activations"]["gfr_b"] = {"seq":other.row["seq"],"tick_us":other.tick,
                                              "position":other.position,"watermark_q":source_b["q"],"cid":cid}
    enters = [(record,line) for record,line in original if record["kind"] == "Enter"
              and bytes(record["detail"]["cid"]).hex() == cid and record["tick_us"] >= apply.tick]
    if enters:
        excerpt = b"".join(line+b"\n" for _,line in enters)
        (snapshot/"recovered-enter.jsonl").write_bytes(excerpt)
        observations = [{"pid":r["pid"],"trace_seq":r["seq"],"hub_tick_us":r["tick_us"],
                         "local_us":r["detail"]["local_time_us"]} for r,_ in enters]
        distinct = {o["hub_tick_us"] for o in observations}
        fourth = sorted({o["pid"]:o["hub_tick_us"] for o in observations}.values())
        output["enter_observations"] = {"rows":observations,"trace_excerpt_sha256":digest(excerpt),
            "distinct_hub_ticks":len(distinct),"specified_stagger_observed":len(set(fourth[:4]))==4,
            "fourth_enter_within_500ms":len(fourth)>=4 and fourth[3] <= cut["act_us"]+500_000}
    target = None
    for e in rows:
        if e.row["kind"] == "regional_result" and e.row["seq"] > apply.row["seq"]:
            desc, raw_body, cert, chain = h3rs(e.raw.raw, e.raw.relative)
            block = WIRE.decode_physical(raw_body, e.raw.relative)
            if block["height"] == resume.target+1 and desc[-32:].hex() == cid:
                target = e
                break
    if target is None or helper is None:
        return output
    packages = decode(archive.read("runtime/final-inputs.json").raw)
    proof = final_child(*helper, {"registry":materials["registry"],"config":materials["public_config"],
                                  "result":target.raw,"package_registry":archive.ref(packages["package_registry"]),
                                  "package_config":archive.ref(packages["package_config"])})
    if not proof["crypto_valid"] or proof["context"]["cid"] != cid or block["parent"] != anchor["derived_anchor_id"]:
        raise ValueError("first recovered H3RS/Final does not match the actual new cid and parent")
    dep = WIRE.decode_dep(materials["dep"].raw,materials["dep"].relative)
    h = block["height"]
    state = execute(anchor["metadata"],anchor["accounts"],anchor["native_hash"],
                    [h,block["timestamp_us"],block["origin"]],[(item["to"],item["amount"]) for item in dep[h]],
                    [tuple(tx[k] for k in ("from","to","nonce","amount")) for tx in block["transactions"]])
    if not state["kept"] or state["pre_state_root"] != block["pre_state_root"]:
        raise ValueError("first recovered original does not independently execute ordinary transaction")
    output["first_recovered"] = {"regional_seq":target.row["seq"],"height":h,"source":ref(target.raw),
                                 "signers":proof["context"]["signer_pids"],"tick_us":target.tick,
                                 "origin":block["origin"],"native_hash":state["native_hash"]}
    pubs = [e for e in rows if e.reader == "gfr_a" and e.raw and e.raw.sha256 in public]
    for e in rows:
        if e.reader != "gfr_a" or e.row["kind"] != "g_append" or e.row["seq"] <= target.row["seq"]:
            continue
        out = decode(e.outcome.raw)
        if bytes(out["physical_hash"]).hex() != block["physical"]:
            continue
        q = out["first_complete_q"]
        obj = next(public[a.raw.sha256] for a in pubs if a.row["seq"] < e.row["seq"] and public[a.raw.sha256]["q"] == q)
        indexed = {(tag,*values[:-1]) for tag,*values in obj["objects"]}
        if (("body",block["physical"],digest(raw_body)) not in indexed or
                ("proof",block["physical"],digest(desc),digest(cert)) not in indexed):
            raise ValueError("authoritative recovered append lacks exact original proof and body")
        published = next(((v,line) for v,line in original if v["kind"] == "GAccepted"
                          and v["detail"]["height"] == h and bytes(v["detail"]["physical_id"]).hex() == block["physical"]),None)
        if published:
            observed, line = published
            if (bytes(observed["detail"]["native_hash"]).hex(),bytes(observed["detail"]["state_root"]).hex()) != (
                    state["native_hash"],state["post_state_root"]):
                raise ValueError("actual authoritative first G block differs from independent post-state")
            (snapshot/"first-recovered-gaccepted.jsonl").write_bytes(line+b"\n")
        output["first_recovered"].update(g_seq=e.row["seq"],g_tick_us=e.tick,q=q,
                                        g_state_verified=published is not None)
        break
    if output["first_recovered"].get("g_state_verified"):
        output["window"] = recovery_window(archive, rows, public, original, results, resume, cut, target, state, block,
                                           output["first_recovered"], dep, materials, packages, helper)
        first_d = output["window"][0]
        if all(role in first_d for role in ("d_a", "d_b")):
            first_batch = first_d["d_a"]["cause"]
            if first_batch[0] == "batch":
                l1_block = first_batch[1][0]
                g_tick = output["first_recovered"]["g_tick_us"]
                actual_include = results.l1_mined[l1_block]
                output["reference_observations"] = {
                    "first_block_g_read": {"reference_us": 79_280_000, "actual_us": g_tick},
                    "first_batch_inclusion": {"reference_block": 41, "actual_block": l1_block,
                                              "actual_us": actual_include,
                                              "within_6s": 0 <= actual_include - g_tick <= 6_000_000},
                    "first_named_d_execution_tick_us": {
                        role: next(view.tick_us for view in results.d_history[role] if h in view.by_height)
                        for role in ("d_a","d_b")},
                }
    return output


def recovery_window(archive, rows, public, original, results, resume, cut, first, state, block, initial,
                    dep, materials, packages, helper):
    """Verify the actual G chain, successor session and independent D convergence by height."""
    from case_replay import plan
    from independent_reference import execute

    last_height = resume.target + 11
    regional, observed, delivery = {}, {}, defaultdict(dict)
    for e in rows:
        if e.raw and e.raw.sha256 in public and e.reader in {"gfr_a","gfr_b"}:
            frame = public[e.raw.sha256]
            delivery[e.reader].setdefault(frame["q"],(e.row["seq"],frame))
        if e.row["kind"] == "regional_result" and e.raw is not None and e.row["seq"] >= first.row["seq"]:
            desc, body, proof, _ = h3rs(e.raw.raw, e.raw.relative)
            physical = WIRE.decode_physical(body,e.raw.relative)
            regional[physical["physical"]] = e, desc, body, proof, physical
        if e.row["kind"] == "g_append" and e.outcome is not None and e.reader in {"gfr_a","gfr_b"}:
            value = decode(e.outcome.raw)
            observed[e.reader,value["last_height"]] = (e,value)
    compared = [{"height":resume.target+1,"g_seq":initial["g_seq"],"native_hash":state["native_hash"],
                 "post_state_root":state["post_state_root"],"origin":block["origin"],"physical":block["physical"]}]
    parent, previous = block, state
    for h in range(resume.target+2,last_height+1):
        present = observed.get(("gfr_a",h))
        if not present:
            break
        event, effect = present
        body_key = bytes(effect["physical_hash"]).hex()
        if body_key not in regional:
            raise FileNotFoundError(f"h{h} original H3RS for accepted G")
        native, descriptor, body, proof, current = regional[body_key]
        verified = final_child(*helper, {"registry":materials["registry"],"config":materials["public_config"],
           "result":native.raw,"package_registry":archive.ref(packages["package_registry"]),
           "package_config":archive.ref(packages["package_config"])})
        expected = plan(descriptor,native.raw.relative)
        if (not verified["crypto_valid"] or current["parent"] != parent["physical"]
                or previous["metadata"][0]+1 != h or expected["beta"] != 1
                or (h == last_height and (expected["session"],expected["region"],expected["cause"]) != (1,0,1))):
            raise ValueError(f"h{h} recovered original Final/parent/successor session disagrees")
        q = effect["first_complete_q"]
        arrived, frame = delivery["gfr_a"].get(q,(event.row["seq"],None))
        if frame is None or arrived >= event.row["seq"]:
            raise ValueError(f"h{h} original body/proof has no earlier named publication")
        objects = {(tag,*parts[:-1]) for tag,*parts in frame["objects"]}
        if (("body",body_key,digest(body)) not in objects or
                ("proof",body_key,digest(descriptor),digest(proof)) not in objects):
            raise ValueError(f"h{h} published proof/body differs from actual Final")
        result = execute(previous["metadata"],previous["accounts"],previous["native_hash"],
                         [h,current["timestamp_us"],current["origin"]],[(v["to"],v["amount"]) for v in dep[h]],
                         [tuple(tx[k] for k in ("from","to","nonce","amount")) for tx in current["transactions"]])
        actual = next((v["detail"] for v,_ in original if v["kind"] == "GAccepted" and v["detail"]["height"] == h
                       and bytes(v["detail"]["physical_id"]).hex() == body_key),None)
        if (actual is None or current["pre_state_root"] != result["pre_state_root"]
                or bytes(actual["native_hash"]).hex() != result["native_hash"]
                or bytes(actual["state_root"]).hex() != result["post_state_root"]):
            raise ValueError(f"h{h} executed G row differs from actual authority archive")
        compared.append({"height":h,"g_seq":event.row["seq"],"native_hash":result["native_hash"],
                         "post_state_root":result["post_state_root"],"origin":current["origin"],
                         "session":expected["session"],"region":expected["region"],"physical":body_key})
        parent, previous = current,result
    by_seq = {event.row["seq"]: event for event in rows}
    for r in compared:
        h = r["height"]
        _, desc, body, proof, _ = regional[r["physical"]]
        for role in ("gfr_a", "gfr_b"):
            match = observed.get((role,h))
            if match is None:
                continue
            event, effect = match
            q = effect["first_complete_q"]
            arrived, frame = delivery[role].get(q, (event.row["seq"], None))
            objects = set() if frame is None else {(tag,*parts[:-1]) for tag,*parts in frame["objects"]}
            complete = (arrived < event.row["seq"] and event.position == (frame["key_us"],"espresso",(q,))
                        and ("body",r["physical"],digest(body)) in objects
                        and ("proof",r["physical"],digest(desc),digest(proof)) in objects)
            state_refs = all(effect.get(key) is not None for key in ("native_hash","post_state_root"))
            r[role] = {"commit_seq":event.row["seq"],"q":q,"original_publication_bound":complete,
                       "named_state_available":state_refs}
            if state_refs:
                r[role]["same_state"] = all(hex_value(effect[k]) == r[k] for k in ("native_hash","post_state_root"))
            if not complete or hex_value(effect["physical_hash"]) != r["physical"] or r[role].get("same_state") is False:
                results.add(event, "FAIL", "prefix/named-g-window", "g", "named publication and executed G height",
                            {k:r[k] for k in ("height","physical","native_hash","post_state_root")},
                            r[role], event.outcome)
        for role in ("d_a","d_b"):
            state = results.d_frontiers.get(role)
            if state is None or h not in state.by_height:
                continue
            d = state.by_height[h]
            r[role] = {"same_native":d["native_hash"] == r["native_hash"],
                      "same_post_root":d["post_state_root"] == r["post_state_root"],
                      "origin":d["metadata"][2],"cause":d["cause"],"frontier_seq":state.event_seq}
            if not (r[role]["same_native"] and r[role]["same_post_root"] and r[role]["origin"] == r["origin"]):
                event = by_seq[state.event_seq]
                results.add(event, "FAIL", "prefix/recovered-d-window", "d", "G and D execute the same height",
                            {"height":h, "native_hash":r["native_hash"], "post_state_root":r["post_state_root"],
                             "origin":r["origin"]}, r[role], event.outcome)
    return compared


class ProjectionArchive(Archive):
    def __init__(self, root, originals):
        super().__init__(root)
        self.originals = originals

    def read(self, locator):
        path = self.originals.get(locator)
        if path is not None:
            raw = path.read_bytes()
            return Original(path, locator, raw, digest(raw))
        return super().read(locator)


def scan(archive, events, scenario, profile, materials, snapshot, helper):
    results = Results()
    rows = evidence_events(archive, events, scenario["run_id"], results)
    public = public_inputs(rows, results)
    observed, g_missing, roles, native = set(), {}, set(), {}
    releases = {}
    release_rows = Counter()
    release_points = {}
    stage, through, paired, d_count = {}, 0, 0, 0
    for e in rows:
        if e.raw is None:
            continue
        try:
            kind = e.row["kind"]
            if kind in L1_KINDS:
                reader, _, ids, _ = l1_delivery(archive, e)
                roles.add(reader)
                through = max(through, *ids)
            elif kind == "governance_evidence":
                obs = (decode(e.raw.raw).get("decision") or {}).get("observation")
                if obs is not None:
                    sha = obs["delivered_event"]["raw_ref"]["sha256"]
                    if sha not in observed:
                        original_observation(archive, obs, e)
                        observed.add(sha)
            elif kind == "g_append" and e.outcome is not None:
                value = decode(e.outcome.raw)
                if not (value.get("rows_ref") or value.get("native_hash") and value.get("post_state_root")):
                    g_missing.setdefault(e.reader, {"seq":e.row["seq"], "source":e.outcome.loc()})
            elif kind in {"native_grant","native_ack"}:
                grant = kind == "native_grant"
                frame = PROTO.decode("Grant" if grant else "Ack", e.raw.raw)
                b = frame["binding"]
                key = b["worker_id"], b["incarnation"], frame["event_id"], frame["logical_step_id"]
                lane = e.reader if grant else e.row["producer"]
                if lane != f"worker-{key[0]}" or not grant and e.reader != "hub":
                    raise ValueError("native wire owner differs from its captured direction")
                if grant:
                    if bytes(frame["grant_hash"]) != NATIVE.h("I1b/fresh-grant/v1",NATIVE.only_variants(e.raw.raw,{8})):
                        raise ValueError("original grant hash differs")
                    native[key] = frame["grant_hash"]
                else:
                    if (frame["grant_hash"] != native.pop(key,None)
                            or bytes(frame["logical_ack_hash"]) != NATIVE.h(
                                "I1b/fresh-ack/v1",NATIVE.only_variants(e.raw.raw,{11,12}))):
                        raise ValueError("Ack hash or original paired Grant differs")
                    paired += 1
            elif kind == "d_snapshot":
                d_count += 1
            elif kind == "control_release":
                sent = decode(e.raw.raw)
                identity = "0x" + bytes(sent["tx_hash"]).hex()
                key = (identity, sent["nonce"], sent["raw_tx_ref"]["sha256"], sent["request_or_job_ref"]["sha256"])
                release_rows[key] += 1
                if identity in releases:
                    old = releases[identity]
                    if key != old["identity"]:
                        raise ValueError("same hash reconciliation changed original bytes, nonce or request")
                    continue
                intent = decode(archive.ref(sent["request_or_job_ref"]).raw)
                signers, tx, _ = independently_signed(archive, intent, sent["raw_tx_ref"])
                signed = intent["signed"]
                if bytes(sent["tx_hash"]).hex() != signed["hash"].removeprefix("0x") or sent["nonce"] != signed["nonce"]:
                    raise ValueError("actual Hub release and independently checked original packet differ")
                releases.setdefault(signed["hash"], {
                    "seq":e.row["seq"],"tick_us":e.tick,"signers":sorted(signers),
                    "released_original_sha256":tx.sha256,"nonce":signed["nonce"],"request":intent["request"],"identity":key,
                })
                release_points[identity] = e
        except (OSError, KeyError, ValueError, TypeError, AssertionError) as error:
            results.add(e, "INCONCLUSIVE" if isinstance(error,OSError) else "FAIL",
                        "prefix/source", "schedule", "original named evidence binding", None, str(error), e.raw)
    if through:
        try:
            load_old_oracles()
            bundle, trace = driver_prefix(archive, through)
            paths = {name: snapshot / name for name in ("rs05-l1-bundle.json","rs05-l1-driver-trace.json","rs05-authority.json")}
            for key, obj in (("rs05-l1-bundle.json",bundle),("rs05-l1-driver-trace.json",trace)):
                paths[key].write_text(json.dumps(obj,sort_keys=True)+"\n",encoding="utf-8")
            tool = decode(archive.read("inputs/runtime-invocation.json").raw)["runtime_tools"]["RESUME_SUITE_AUTHORITY_ARTIFACT"]
            paths["rs05-authority.json"].write_bytes(Path(tool["path"] if isinstance(tool,dict) else tool).read_bytes())
            reader = ProjectionArchive(archive.root,paths)
            derivation = {key:ref(reader.read(path)) for key,path in (
                ("committee_artifact","rs05-authority.json"),("genesis","runtime/genesis.bin"),
                ("l1_bundle","rs05-l1-bundle.json"),("driver_trace","rs05-l1-driver-trace.json"))}
            replay_d(rows,results,reader,profile,materials,{"derivation_inputs":derivation})
            positioned_g(rows,results,profile,reader)
            compare_g_anchors(rows,results,reader)
            if releases:
                from independent_codec import keccak256

                submits = defaultdict(list)
                for step in trace:
                    cmd = step.get("command",{})
                    if cmd.get("op") != "submit":
                        continue
                    raw = bytes.fromhex(cmd["raw"].removeprefix("0x"))
                    tx = "0x" + keccak256(raw).hex()
                    if tx in releases:
                        submits[tx].append({"command_id":cmd["id"],"driver_tick_us":step["reply"]["reference_us"],
                                            "raw_sha256":digest(raw),"status":step["reply"]["status"],
                                            "eth_send_raw_calls":sum(r["request"]["method"]=="eth_sendRawTransaction"
                                                                    for r in step["rpc"])})
                actual = sorted(results.l1_control_sends.items(), key=lambda item:item[1]["command_id"])
                if len(actual) > 1:
                    tx, duplicate = actual[1]
                    event = release_points.get(tx, rows[-1])
                    source = archive.read(f"runtime/l1/{duplicate['command_id']:08}-rpc.json")
                    results.add(event,"FAIL","prefix/distinct-governance-broadcast","governance",
                                "one original E2 control broadcast",1,actual,source)
                if through:
                    for tx, info in releases.items():
                        info["driver_submits"] = submits[tx]
                        info["effective_receipts"] = {
                            role:[{"position":list(r.position),"act_us":r.act_us,"target":r.target}
                                  for r in state.resumes if r.tx_hash == tx]
                            for role,state in results.d_frontiers.items()
                        }
                checkpoint = snapshot/"governance-checkpoint-sample.json"
                if checkpoint.exists():
                    cp_raw = checkpoint.read_bytes()
                    state = decode(cp_raw)
                    tick = state["state"]["last_tick"]
                    _, original = request_slot(state,scenario["run_id"],profile["config_ref"],tick)
                    stage["governance_durable_sample"] = {"tick_us":tick,"sha256":digest(cp_raw),"released":original,
                        "scope":"within prefix" if rows and tick <= rows[-1].tick else "later than event prefix"}
            stage["l1"] = {"driver_commands_through":through,"blocks":len(bundle["blocks"]),
                           "receipts":len(bundle["receipts"]),"named_readers":sorted(roles),
                           "original_control_sends":results.l1_control_sends}
            if releases:
                stage["recovery"] = recovery_path(archive,snapshot,rows,public,results,bundle,profile,materials,helper)
        except (OSError, KeyError, ValueError, TypeError, AssertionError) as error:
            stage["d_replay_limitation"] = str(error)
    if helper:
        targets = [e for e in rows if e.row["kind"] == "regional_result" and e.raw is not None]
        if targets:
            packages = decode(archive.read("runtime/final-inputs.json").raw)
            proof = final_child(*helper, {"registry":materials["registry"],"config":materials["public_config"],
                                          "result":targets[0].raw,"package_registry":archive.ref(packages["package_registry"]),
                                          "package_config":archive.ref(packages["package_config"])})
            stage["first_native_final"] = {"seq":targets[0].row["seq"],"verification":proof}
            try:
                load_old_oracles()
                stage["authoritative_h1"] = public_h1(archive, snapshot, rows, public, targets[0], proof, materials)
                if releases and stage["authoritative_h1"]:
                    signer_halt_prefix(rows,public,releases,stage["authoritative_h1"],results)
                    verify_releases(rows,results,archive,public,profile,materials)
                    stage["verified_automatic_release"] = results.releases
            except (OSError, KeyError, StopIteration, ValueError) as error:
                stage["authoritative_h1_limitation"] = str(error)
    return {"scope":"unsealed complete-row prefix","sha256":events.sha256,"stages":stage,
            "events":dict(Counter(e.row["kind"] for e in rows)),"PELGs":len(public),
            "named_observations":len(observed),"paired_native_wire":paired,
            "grants_without_complete_ack_line":len(native),"G_state_reference_missing":g_missing,
            "original_releases_checked": releases,
            "release_accounting_rows": [{"identity":key,"rows":count} for key,count in release_rows.items()],
            "D_snapshots_observed":d_count,"D_replayed_views":len([v for r in results.d_history.values() for v in r]),
            "D_frontiers":{k:{"block":v.block,"seq":v.event_seq,"height":max(v.by_height,default=0)}
                           for k,v in results.d_frontiers.items()},
            "differences":results.differences,"first_gap":results.gaps[0] if results.gaps else None}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle",type=Path,required=True)
    parser.add_argument("--snapshot-parent",type=Path,required=True)
    parser.add_argument("--manifest-sha256")
    parser.add_argument("--final-helper",type=Path)
    parser.add_argument("--final-helper-sha256")
    args = parser.parse_args()
    source = args.bundle.resolve(strict=True)
    archive = Archive(source)
    if args.snapshot_parent.resolve().is_relative_to(source):
        parser.error("snapshot would write into producer archive")
    original = source/"runtime/events.jsonl"
    try:
        checkpoint = (source/"rs04-governance/checkpoint.json").read_bytes()
    except FileNotFoundError:
        checkpoint = None
    with original.open("rb") as stream:
        data = stream.read(os.fstat(stream.fileno()).st_size)
    end = data.rfind(b"\n")+1
    if not end:
        parser.error("source has no complete row")
    prefix = data[:end]
    last = decode(prefix.splitlines()[-1])
    sealed = None
    if args.manifest_sha256:
        manifest_blob = archive.read("manifest.json")
        if manifest_blob.sha256 != args.manifest_sha256:
            parser.error("sealed manifest SHA-256 differs")
        manifest = decode(manifest_blob.raw)
        events = archive.ref(manifest["events"])
        if (events.relative != "runtime/events.jsonl" or events.raw != prefix
                or manifest["run_id"] != last["run_id"] or manifest["last_tick_us"] != last["delivery"]["delivered_tick_us"]):
            parser.error("complete-row cutoff does not match the sealed event stream")
        sealed = {"manifest":ref(manifest_blob),"candidate_commit":manifest["candidate_commit"],
                  "termination":manifest["termination"],"stop_reason":manifest.get("stop_reason")}
    snapshot = args.snapshot_parent/source.parents[1].name/source.parent.name/f"prefix-{last['seq']:09}"
    snapshot.mkdir(parents=True,exist_ok=False)
    event_file = snapshot/"events.jsonl"
    event_file.write_bytes(prefix)
    if checkpoint is not None:
        (snapshot/"governance-checkpoint-sample.json").write_bytes(checkpoint)
    note = {"source":str(original),"snapshot_utc":datetime.now(timezone.utc).isoformat(),
            "complete_rows":prefix.count(b"\n"),"complete_prefix_bytes":end,"last":last,
            "incomplete_tail_bytes_excluded":len(data)-end,"sha256":digest(prefix)}
    if sealed is not None:
        note["seal"] = sealed
    (snapshot/"prefix.json").write_text(json.dumps(note,indent=2)+"\n",encoding="utf-8")
    scenario, profile, materials, _ = scenario_files(archive,ref(archive.read("cases/E2.json")))
    helper = (args.final_helper,args.final_helper_sha256) if args.final_helper else None
    report = scan(archive, Original(event_file,"runtime/events.jsonl",prefix,note["sha256"]),
                  scenario, profile, materials, snapshot, helper)
    if sealed is not None:
        report.update(scope="sealed EventRecord stream, scoped original replay", seal=sealed)
    path = snapshot/"review.json"
    path.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    print(path)
    print(json.dumps({"rows":note["complete_rows"],"seq":last["seq"],
                      "tick_us":last["delivery"]["delivered_tick_us"],"differences":len(report["differences"])}))
    return int(bool(report["differences"]))


if __name__ == "__main__":
    raise SystemExit(main())
