"""Independent public execution from admitted native witnesses and receipt-bound cuts."""

from collections import defaultdict

from archive import decode, position
from native_probe import load_old_oracles
from prefixes import hex_value
from replay import WIRE
from rules import DRIVER_READER, G_READERS, GState, SIGNERS


def plan(descriptor, label):
    """The historical decoder predates cause 3. Decode its unchanged v1 body."""
    head = WIRE.canonical(descriptor, label)
    head.take(16)
    cause = head.uint(1)
    if cause == 3:
        # The independent native verifier has already checked the original descriptor.
        # The legacy Python parser accepts the equivalent historic rule shape for Force.
        offset = head.offset - 1
        parsed = WIRE.decode_descriptor(descriptor[:offset] + b"\x02" + descriptor[offset + 1:], label)
        parsed["cause"] = 3
        return parsed
    return WIRE.decode_descriptor(descriptor, label)


def verify_g(events, results, public, archive, profile, materials, manifest):
    if "derivation_inputs" not in manifest:
        return
    load_old_oracles()
    from derive_oracle import genesis_from_bytes
    from independent_reference import execute

    inputs = manifest["derivation_inputs"]
    config = WIRE.decode_config(materials["public_config"].raw, materials["public_config"].relative)
    if config["ref"] != profile["config_ref"]:
        raise ValueError("public G execution requires bound native config")
    dep = materials["dep"]
    if WIRE.domain_hash("PoC/DepFixture/v1", dep.raw) != config["dep_fixture_hash"]:
        raise ValueError("public G DEP does not bind to the configuration")
    credits = WIRE.decode_dep(dep.raw, dep.relative)
    genesis = genesis_from_bytes(archive.ref(inputs["genesis"]).raw, WIRE)
    genesis_meta = [genesis["state"]["metadata"][key] for key in ("height", "timestamp_us", "origin")]
    base = (genesis_meta, genesis["state"]["accounts"], hex_value(genesis["native_hash"]),
            hex_value(genesis["anchor"]["block"]["block_id"]))
    branches = defaultdict(lambda: (base, None, None, [hex_value(genesis["native_hash"])]))
    selected = defaultdict(int)
    tips = defaultdict(dict)
    public_q = defaultdict(lambda: -1)
    witness_by_seq = {event.row["seq"]: (original, first) for event, original, first in results.g_witnesses}
    blocked, halted = set(), set()
    for event in events:
        reader = event.reader
        if reader in blocked or reader not in G_READERS | SIGNERS:
            continue
        if event.raw is not None and event.raw.sha256 in public and event.row["outcome"] == "COMMITTED":
            block = public[event.raw.sha256]
            tips[reader][block["q"]] = block["key_us"]
            while public_q[reader]+1 in tips[reader]:
                public_q[reader] += 1
        if event.row["outcome"] != "COMMITTED" or event.position is None:
            continue
        previous, duty, resume, hashes = branches[reader]
        meta, accounts, native, physical = previous
        key, kind, index = event.position
        observations = results.l1_read.get(DRIVER_READER[reader], {})
        view = max((h for h, tick in observations.items() if tick <= event.tick), default=-1)
        watermark = tips[reader].get(public_q[reader], -1)
        required_l1 = max(0, (key-10_000_000+1_999_999)//2_000_000)
        if event.row["kind"] in {"gfr_resume", "g_replace"} and kind == "resume":
            named_d = {"gfr_a": "d_a", "gfr_b": "d_b"}.get(reader, reader)
            raw_cut = results.d_cuts.get((named_d, index))
            if raw_cut is None or view < index[0] or watermark < key:
                results.add(event, "INCONCLUSIVE", "G/resume-original", "g", "RESUME eligible at public key",
                            "named historical cut and same-reader Espresso watermark", None, event.outcome)
                blocked.add(reader)
                continue
            seq, anchor, actual_resume = raw_cut
            if key != actual_resume.act_us or seq > event.row["seq"]:
                results.add(event, "FAIL", "G/resume-original", "g", "atomic apply only after original verified cut",
                            {"act": actual_resume.act_us, "cut_available_seq": seq}, event.position, event.raw)
                blocked.add(reader)
                continue
            if event.raw is not None:
                recorded = decode(event.raw.raw)
                if "effects" in recorded and "events" in recorded:
                    actual = [e["body"]["Resumed"] for e in recorded["events"] if "Resumed" in e["body"]]
                    expected = (actual_resume.target, anchor["metadata"][2], anchor["derived_anchor_id"])
                    got = None
                    if len(actual) == 1:
                        inserted = actual[0]["anchor"]["block"]
                        got = (inserted["height"], inserted["origin"], hex_value(inserted["block_id"]))
                    if (got != expected or recorded["branch_before"] != selected[reader]
                            or recorded["branch_after"] != selected[reader]+1):
                        results.add(event, "FAIL", "G/resume-actual-anchor", "g",
                                    "actual published anchor and branch agree with exact independent cut",
                                    expected, got, event.raw)
                        blocked.add(reader)
                        continue
            parts = anchor["metadata"], anchor["accounts"], anchor["native_hash"], anchor["derived_anchor_id"]
            derived = next(entry for entry in results.d_history[named_d] if entry.event_seq == seq)
            hashes = [hex_value(genesis["native_hash"])] + [
                derived.by_height[h]["native_hash"] for h in range(1, actual_resume.target + 1)]
            branches[reader] = parts, None, actual_resume, hashes
            selected[reader] += 1
            halted.discard(reader)
            results.g_history[reader].append(GState(event.row["seq"], event.tick, hashes, None, None,
                                                    event.position, selected[reader], event.location))
            results.ok(event, "G/resume-original", "g")
            continue
        if kind == "expire" and event.row["kind"] in {"gfr_expire", "g_expire", "g_commit"}:
            height, = index
            expected = (10 + height) * 1_000_000 + profile["expire_us"]
            if reader not in halted and height == meta[0] + 1 and key == expected and watermark >= key and view >= required_l1:
                if event.row["kind"] == "g_commit":
                    record = decode(event.raw.raw)
                    expected = (reader, event.position, selected[reader], selected[reader], height)
                    actual = (record["reader"], position(record["position"]), record["branch_before"],
                              record["branch_after"], record["input"].get("height"))
                    if actual != expected:
                        results.add(event, "FAIL", "G/expire-commit", "g", "Expire preserves selected G",
                                    expected, actual, event.raw)
                        blocked.add(reader)
                        continue
                halted.add(reader)
                results.g_history[reader].append(GState(event.row["seq"], event.tick, hashes.copy(), meta[0], None,
                                                        event.position, selected[reader], event.location))
                results.ok(event, "G/public-halt", "g")
            continue
        if event.row["kind"] == "g_commit":
            if event.raw is None:
                continue
            record = decode(event.raw.raw)
            if not {"reader", "position", "branch_before", "branch_after", "input", "effects"} <= record.keys():
                continue
            if (kind == "espresso" and (public_q[reader] < index[0] or tips[reader].get(index[0]) != key)
                    or watermark < key or view < required_l1
                    or kind in {"force", "resume", "expire"}
                    or any(effect["kind"] != "duty" for effect in record["effects"])):
                continue  # An unsupported transition cannot stand in for a verified p*.
            input_ = ({"kind": "espresso", "q": index[0]} if kind == "espresso" else
                      {"kind": "session_end", "session": dict(zip(("beta", "r"), index, strict=True))})
            expected = (reader, event.position, selected[reader], selected[reader], input_)
            actual = (record["reader"], position(record["position"]), record["branch_before"],
                      record["branch_after"], record["input"])
            if actual != expected:
                results.add(event, "FAIL", "G/lifecycle-commit", "g", "original lifecycle commit preserves selected G branch",
                            expected, actual, event.raw)
                blocked.add(reader)
                continue
            results.g_history[reader].append(GState(event.row["seq"], event.tick, hashes, meta[0] if reader in halted else None,
                                                    None, event.position, selected[reader], event.location))
            results.ok(event, "G/lifecycle-commit", "g")
            continue
        if event.row["kind"] != "g_append":
            continue
        if event.row["seq"] not in witness_by_seq:
            blocked.add(reader)
            continue
        original, complete = witness_by_seq[event.row["seq"]]
        block, descriptor, original_event = original
        p = plan(descriptor, original_event.raw.relative)
        h = block["height"]
        if view < max(block["origin"], required_l1):
            results.add(event, "INCONCLUSIVE", "G/l1-frontier", "g", "same-reader original finalized L1 read",
                        {"reader": DRIVER_READER[reader], "origin": block["origin"], "key": key}, view,
                        original_event.raw)
            blocked.add(reader)
            continue
        current = p["beta"], p["session"]
        registered = p["cid"] == hex_value(decode(event.outcome.raw)["cid"])
        active = duty is None or current == duty["session"] or (
            current == (duty["session"][0], duty["session"][1] + 1)
            and meta[0] == duty["last"] and p["cause"] == 1 and p["anchor"]["physical"] == physical
            and p["source_region"] == duty["region"])
        if duty is None:
            if resume is None:
                active = current == (0, 0) and p["cause"] == 0 and p["region"] == 0
            else:
                expected_region = next(r for r in resume.policy["order"]
                                       if resume.policy["enabled_mask"] & (1 << r))
                active = p["cause"] == 3 and current[1] == 0 and p["region"] == expected_region
        elif current != duty["session"] and resume is not None:
            order = resume.policy["order"]
            start = order.index(duty["region"])
            expected_region = next(order[(start+i) % len(order)] for i in range(1, len(order)+1)
                                   if resume.policy["enabled_mask"] & (1 << order[(start+i) % len(order)]))
            active &= p["region"] == expected_region
        earliest_expire = (11 + meta[0]) * 1_000_000 + profile["expire_us"]
        session_end = (11 + p["window"][1]) * 1_000_000 + profile["session_end_grace_us"]
        if (reader in halted or p["beta"] != selected[reader] or not registered or not active
                or kind != "espresso" or public_q[reader] < index[0] or tips[reader].get(index[0]) != key
                or index[0] < complete[0][0] or complete[1] >= session_end or key >= earliest_expire
                or block["parent"] != physical or not p["window"][0] <= h <= p["window"][1]
                or h <= meta[0] or block["timestamp_us"] != (10+h)*1_000_000):
            results.add(event, "FAIL", "G/eligibility", "g", "public CID, parent, watermark and deadline",
                        "selected native extension before all open deadlines",
                        {"position": event.position, "body": block, "plan": current}, event.outcome)
            blocked.add(reader)
            continue
        current_hashes = hashes.copy()
        added = {}
        for height in range(meta[0] + 1, h + 1):
            basis = p["anchor"]
            origin = min(basis["origin"] + height - basis["height"], max(basis["origin"], (height+5)//2))
            transfers = [tuple(tx[k] for k in ("from", "to", "nonce", "amount"))
                         for tx in block["transactions"]] if height == h else ()
            next_meta = [height, (10+height)*1_000_000, origin]
            out = execute(meta, accounts, native, next_meta,
                          [(row["to"], row["amount"]) for row in credits[height]], transfers)
            out.update(tick_us=event.tick, position=event.position, session=current, cid=p["cid"],
                       reader=reader, region=p["region"], physical=(height == h))
            if height == h:
                out["physical_hash"] = block["physical"]
                out["physical_parent"] = block["parent"]
            current_hashes.append(out["native_hash"])
            meta, accounts, native = next_meta, out["accounts"], out["native_hash"]
            added[reader, height] = out
        actual = decode(event.outcome.raw)
        state_root = actual.get("post_state_root", actual.get("state_root"))
        if actual.get("rows_ref") is not None:
            rows = decode(archive.ref(actual["rows_ref"]).raw)["rows"]
            selected_row = next((r for r in rows if r["native_block"]["metadata"]["height"] == h), None)
            if selected_row is not None:
                actual = {**actual, "native_hash": selected_row["native_hash"]}
                state_root = selected_row["native_block"]["post_state_root"]
        state_observed = actual.get("native_hash") is not None and state_root is not None
        seen = (block["origin"], block["pre_state_root"])
        wanted = (meta[2], out["pre_state_root"])
        if actual.get("native_hash") is not None:
            seen += (hex_value(actual["native_hash"]),)
            wanted += (native,)
        if state_root is not None:
            seen += (hex_value(state_root),)
            wanted += (out["post_state_root"],)
        if seen != wanted:
            results.add(event, "FAIL", "G/native-row", "g", "independently executed physical row",
                        wanted, seen, event.outcome)
            blocked.add(reader)
        else:
            for verified in added.values():
                verified["state_observed"] = state_observed
            results.g_verified.update(added)
            duty = dict(session=current, last=p["window"][1], region=p["region"])
            branches[reader] = (meta, accounts, native, block["physical"]), duty, resume, current_hashes
            results.g_history[reader].append(GState(event.row["seq"], event.tick, current_hashes, None, out,
                                                    event.position, selected[reader], event.location))
            results.ok(event, "G/native-row" if state_observed else "G/independent-execution", "g")
