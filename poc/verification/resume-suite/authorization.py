"""Join RS04 request material to original signer deliveries and accepted transactions."""

from collections import defaultdict
import struct

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from archive import decode, uint
from live_evidence import original_observation
from native_probe import load_old_oracles
from prefixes import hex_value, projection
from replay import WIRE, NATIVE
from rules import DRIVER_READER, motion, recovery_reason, target_height


def hex_bytes(value):
    return bytes.fromhex(hex_value(value))


def signer_number(value):
    return int(str(value).removeprefix("signer").lstrip("-_"))


def independently_signed(archive, intent, tx_ref):
    """Authenticate the released bytes and exact EIP-712 signature pack."""
    load_old_oracles()
    import golden_vectors as golden
    import independent_codec as crypto
    from receipt_checker import decode_call

    request, signed, context = (intent[k] for k in ("request", "signed", "domain"))
    name, args = decode_call({"input": signed["calldata"]})
    if name != "submitResume":
        raise ValueError("released calldata is not submitResume")
    rid, seq, policy, target, origin, packed = args
    if (int.from_bytes(rid, "big"), seq, list(policy), target, origin) != (
            request["request_id"], request["control_seq"],
            [request["enabled_mask"], *request["order"], request["signed_floor"]],
            request["target_height"], request["signed_origin"]):
        raise ValueError("signed calldata and governed request differ")
    caller, authority, config = (hex_bytes(x) for x in (
        context["caller"], context["authority"], intent["config_ref"]))
    policy_hash = golden.struct("Policy", golden.POLICY, policy)[1]
    struct = golden.struct("Resume", ["address", "bytes32", "uint64", "bytes32", "uint64", "uint64"],
                           [caller, rid, seq, policy_hash, target, origin])[1]
    domain = crypto.domain_separator(golden.NAMES["authority"], "1", context["chain_id"], authority, config)
    digest = crypto.typed_digest(domain, struct)
    raw = archive.ref(tx_ref)
    if (raw.raw != hex_bytes(signed["raw"]) or crypto.keccak256(raw.raw) != hex_bytes(signed["hash"])
            or digest != hex_bytes(signed["digest"]) or caller != hex_bytes(signed["caller"])):
        raise ValueError("release intent differs from signed EIP-712 / transaction bytes")
    members = tuple(hex_bytes(address) for address in context["members"])
    by_signer = {}
    for reference in intent["signatures"]:
        if reference is None:
            continue
        original = archive.ref(reference)
        row = decode(original.raw)
        proof = row["proof"]
        index, signature = proof["signer"], hex_bytes(proof["bytes"])
        member = crypto.recover_address(signature, digest)
        if (row["kind"] != "signature" or row["request"] != request or not 0 <= index < len(members)
                or member != members[index] or member != hex_bytes(proof["address"])
                or digest != hex_bytes(proof["digest"]) or index in by_signer):
            raise ValueError("signature is duplicated, wrong signer, domain or request")
        by_signer[index] = (member, signature, row)
    ordered = sorted((address, sig) for address, sig, _ in by_signer.values())
    if len(members) != 3 or len(set(members)) != 3 or len(ordered) != 2 or packed != b"".join(s for _, s in ordered):
        raise ValueError("calldata must contain the two original signatures in address order")
    return by_signer, raw, members


def delivered_at(evidence, reference, reader, seq):
    row = evidence[reader].get(reference["sha256"])
    if row is None or row.row["seq"] > seq:
        raise FileNotFoundError(f"{reader} prior original delivery: {reference['path']}")
    return row


def registered_keys(blob):
    scanner = WIRE.canonical(blob.raw, blob.relative)
    keys = {}
    for _ in range(scanner.count(15)):
        pid = scanner.uint(1)
        keys[pid] = Ed25519PublicKey.from_public_bytes(scanner.take(32))
        scanner.take(96 + 48)
    scanner.finish(None)
    if set(keys) != set(range(15)):
        raise ValueError("not the bound 15-worker probe registry")
    return keys


def probe_round(raw, observed, keys, run, config):
    number, region = raw["round"], raw["region"]
    start, close = number * 1_000_000, number * 1_000_000 + 300_000
    if (observed["number"], observed["region"], observed["close_us"]) != (number, region, close):
        raise ValueError("probe summary does not identify the original round")
    base = int.from_bytes(NATIVE.h("PoC/ForceSuite/ProbeNonce/v1", run, config)[:8], "big")
    originals = {}
    for request in raw["requests"]:
        pid = request["pid"]
        nonce = (base + number*15 + pid) % 2**64
        wire = (b"PoC/ForceSuite/ProbeChallenge/v1" + run + config + bytes((region, pid))
                + struct.pack(">QQQQ", number, start, close, nonce))
        if (pid not in range(region * 5, region * 5 + 5) or pid in originals
                or wire != hex_bytes(request["challenge_bytes"])):
            raise ValueError("probe original challenge differs from round, run or registry")
        originals[pid] = wire
    if len(originals) != 5:
        raise FileNotFoundError("complete round of five issued probe challenges")
    counted = set()
    domain = b"PoC/ForceSuite/ProbeReply/v1"
    for reply in raw["replies"]:
        pid, tick = reply["pid"], reply["received_us"]
        if not start <= tick <= close or originals.get(pid) != hex_bytes(reply["challenge_bytes"]):
            continue
        try:
            keys[pid].verify(hex_bytes(reply["signature"]), bytes((len(domain),)) + domain + originals[pid])
        except (InvalidSignature, ValueError):
            continue
        counted.add(pid)
    if len(counted) != observed["distinct_replies"]:
        raise ValueError("committee projection counted different probe replies")
    return len(counted)


def request_slot(checkpoint, run_id, config_ref, tick, prior=None):
    """Read the original RS04 persistent checkpoint, shared by Force and RESUME."""
    binding, state = checkpoint["binding"], checkpoint["state"]
    if (hex_value(binding["run_id"]), hex_value(binding["config_hash"]), state["last_tick"]) != (
            run_id, config_ref, tick):
        raise ValueError("governance checkpoint has another binding or commit tick")
    slot = state["requests"]
    terminal = {"ABANDONED", "APPLIED", "FAILED", "NOOP"}
    pending, released, old_id, old_control = [], {}, -1, -1
    for key, value in sorted(slot["history"].items(), key=lambda item: int(item[0])):
        request = value["payload"]
        stage = value["stage"] if isinstance(value["stage"], str) else next(iter(value["stage"]))
        if (int(key) != request["request_id"] or request["request_id"] <= old_id
                or request["control_seq"] <= old_control
                or ("target_height" in request) == ("target_beta" in request)):
            raise ValueError("shared control slot sequence or request identity changed")
        old_id, old_control = request["request_id"], request["control_seq"]
        if stage not in terminal:
            pending.append(request["request_id"])
        if value["released"]:
            tx = value["prepared"]
            if tx is None:
                raise ValueError("released slot lacks original prepared transaction")
            hash_ = "0x" + hex_value(tx["hash"])
            if hash_ in released or tx["nonce"] in released.values():
                raise ValueError("different requests reused one released transaction or nonce")
            released[hash_] = tx["nonce"]
        if prior is not None and key in prior:
            original = prior[key]
            if request != original["payload"] or (original["released"] and (
                    not value["released"] or original["prepared"] != value["prepared"])):
                raise ValueError("prior slot was replaced or rebound after release")
            before, after = original.get("signatures", {}), value.get("signatures", {})
            if any(after.get(signer) != proof for signer, proof in before.items()):
                raise ValueError("durable historical signer proof was removed or rewritten")
    active = slot["active"]
    if pending != ([] if active is None else [active]) or prior is not None and not prior.keys() <= slot["history"].keys():
        raise ValueError("Force and RESUME do not share a single persistent slot")
    outbox = state["outbox"]
    active_request = slot["history"].get(str(active))
    active_released = active_request is not None and active_request["released"]
    if bool(outbox) != active_released or outbox and released.get(
            "0x" + hex_value(outbox["tx_hash"])) != outbox["nonce"]:
        raise ValueError("active request/outbox identities differ")
    return slot["history"], released


def note_signature(results, event, request, proof, source, member=None, tick=None):
    signer = proof["signer"]
    if (not uint(signer) or signer >= 3 or (member is not None and str(signer) != member)
            or len(hex_bytes(proof["bytes"])) != 65 or len(hex_bytes(proof["digest"])) != 32
            or len(hex_bytes(proof["address"])) != 20 or not uint(request["request_id"])):
        raise ValueError("durable signature has wrong member or signature bytes")
    key = (request["request_id"], signer)
    tick = event.tick if tick is None else tick
    previous = results.control_signatures.get(key)
    if previous is None or tick < previous["tick_us"]:
        results.control_signatures[key] = {"request_id": key[0], "signer": signer,
                                          "tick_us": tick, "original": source}


def signing_history(archive, checkpoint, history, event, observations, live_observations, results, sealed_end):
    """A closed shared checkpoint must retain all proofs, including abandoned requests."""
    complete = True
    for item in history.values():
        signatures = item.get("signatures")
        if not isinstance(signatures, dict):
            complete = False
            continue
        for member, proof in signatures.items():
            if hex_value(proof["digest"]) != hex_value(item["digest"]):
                raise ValueError("persisted signature digest differs from its request")
            note_signature(results, event, item["payload"], proof, event.raw.loc(), member=member)
    if not complete or event.row["kind"] != "governance_frontier" or sealed_end != event.tick:
        return
    state = checkpoint["state"]
    signers = state.get("signers")
    if not isinstance(signers, list) or len(signers) != 3:
        return
    has_live = False
    for signer, entry in enumerate(signers):
        observation = entry.get("observation")
        if observation is None or observation.get("signer_id") != signer:
            return
        reference = observation.get("delivered_event")
        if not isinstance(reference, dict):
            return
        reader = f"signer{signer}"
        if reference.get("source") == "live-signer":
            has_live = True
            actual = live_observations.get(reader)
            if (actual is None or observation != actual[0] or actual[1].row["seq"] >= event.row["seq"]
                    or reference["outcome"] != "COMMITTED" or reference["delivered_us"] > state["last_tick"]):
                return
            continue
        original = observations.get(reader)
        if (original is None or original.row["seq"] >= event.row["seq"]
                or reference.get("run_id") != event.row["run_id"]
                or reference.get("recipient") not in (reader, f"signer-{signer}")
                or reference.get("raw_ref") != original.row["raw_ref"]
                or reference.get("event_id") != original.row["delivery"]["event_id"]
                or reference.get("delivered_us") != original.tick or reference.get("delivered_us") > event.tick):
            return
    if has_live:
        persisted = archive.read("rs04-governance/checkpoint.json")
        if persisted.raw != event.raw.raw:
            raise ValueError("sealed governance frontier differs from original durable checkpoint")
        due = state.get("sign_at")
        slot = state["requests"]
        if (not isinstance(due, list) or len(due) != 3
                or any(tick is not None and (not uint(tick) or tick <= event.tick) for tick in due)
                or (not results.control_signatures and state.get("sign_refs") != [None, None, None])
                or slot.get("last_request_id") != max((item["payload"]["request_id"] for item in history.values()), default=0)
                or slot.get("last_control_seq") != max((item["payload"]["control_seq"] for item in history.values()), default=0)):
            return
    results.signing_frontier = event.tick


def reader_inputs(archive, decision, signer, seq, at, evidence, publications, results, profile, keys, run, nonce):
    reader = f"signer{signer}"
    observation = decision["observation"]
    if signer_number(observation["signer_id"]) != signer:
        raise ValueError("signer observed another reader's inputs")
    g = next((row for row in reversed(results.g_history[reader]) if row[0] <= seq), None)
    d = next((row for row in reversed(results.d_history[reader]) if row.event_seq <= seq), None)
    if g is None or d is None:
        raise FileNotFoundError(f"{reader} independently replayed its G and D observation positions")
    services = decision["services"]
    original = services["d_prefix_ref"]
    delivered_at(evidence, original, reader, seq)
    projected = observation["d_head_ref"]
    claimed = projection(archive, original, projected, reader)
    dh = [d.by_height[h]["native_hash"] for h in sorted(d.by_height)]
    if [hex_value(row["native_hash"]) for row in claimed] != dh:
        raise ValueError("signer D prefix differs from independently re-executed original")
    live = observation["delivered_event"].get("source") == "live-signer"
    if live:
        original_g = decode(archive.ref(observation["g_head_ref"]).raw)
        if [hex_value(h) for h in original_g["hashes"]] != g.hashes:
            raise ValueError("signer G projection differs from independently re-executed original")
    reason = recovery_reason(g[2], [g[2][0], *dh], g[3])
    if reason is None or reason[0] != decision["reason"]["kind"]:
        raise ValueError("claimed RESUME reason differs from same-reader G/D")
    origin = d.by_height[len(dh)]["metadata"][2]
    if (services["d_height"], services["d_origin"]["height"]) != (len(dh), origin):
        raise ValueError("signer expected height/origin differs from D replay")

    clock_ref = observation["clock_sample_and_lease_ref"]
    delivery = delivered_at(evidence, clock_ref, reader, seq)
    clock = decode(archive.ref(clock_ref).raw)
    sample = clock["sample"]
    local = sample["node_time_at_as_of_us"] + at - sample["as_of_tick_us"]
    uncertainty = sample["uncertainty_us"]
    if not (0 <= uncertainty <= 1000 and abs(at-local) <= 1000
            and clock["received_us"] == delivery.tick <= at < sample["lease_end_tick_us"]):
        raise ValueError("signer original clock lease or receipt position is invalid")
    seen = []
    for record in decision["sorting"]:
        clock_ref = record["clock_ref"]
        poll = delivered_at(evidence, clock_ref, reader, seq)
        pos = record["tip"]
        original = pos["prefix_ref"]
        deliver = delivered_at(evidence, original, reader, seq)
        block = publications.get(original["sha256"])
        sample = decode(archive.ref(clock_ref).raw)["sample"]
        tick = record["delivery"]["delivered_tick_us"]
        if block is None:
            raise FileNotFoundError(f"{reader} sortable original PELG bytes")
        if (block["q"], block["key_us"]) != (pos["q"], pos["theta_us"]) or not deliver.tick <= tick <= at:
            raise ValueError("governance sorting view differs from original PELG receipt")
        if poll.tick > tick or tick >= sample["lease_end_tick_us"]:
            raise ValueError("sorting sample was not available to signer at observation")
        node = sample["node_time_at_as_of_us"] + tick - sample["as_of_tick_us"]
        seen.append((tick, block["q"], block["key_us"], node, sample["uncertainty_us"]))
    if not motion(seen, local, uncertainty):
        raise ValueError("three fresh strictly advancing original observations were absent")
    # Verify against every actually received PELG successor through the decision, including freeze.
    all_q = sorted(((row.tick, publications[row.raw.sha256]) for row in evidence[reader].values()
                    if row.row["seq"] <= seq and row.raw.sha256 in publications), key=lambda row: row[0])
    for tick, block in all_q:
        if seen and tick > seen[-1][0] and (block["q"] > seen[-1][1]
                                           and block["key_us"] <= seen[-1][2]):
            raise ValueError("observed frozen theta cleared signer readiness before broadcast")
    if decision["region"] not in range(3):
        raise ValueError("invalid target region")
    path = next((p for p in decision["paths"] if p["region"] == decision["region"] and p["ready"]), None)
    if path is None:
        raise FileNotFoundError("same-reader usable Publisher path")
    endpoint = delivered_at(evidence, path["evidence_ref"], reader, seq)
    endpoint_blob = archive.ref(path["evidence_ref"])
    proof = decode(endpoint_blob.raw)
    detail = proof.get("detail", {})
    probe = detail.get("probe")
    if not (detail.get("ready") and probe and detail.get("endpoint_ref")
            and endpoint.tick <= path["received_tick_us"] <= at and probe["region"] == path["region"]):
        raise FileNotFoundError("original successful Publisher endpoint round trip")
    response = decode(archive.ref(detail["endpoint_ref"]).raw)
    if (response["basis"] != probe or response["publisher_id"] != path["publisher_id"]
            or response["endpoint_id"] != path["endpoint_id"]):
        raise ValueError("Publisher path projection is not the delivered endpoint probe")
    for key in ("batcher_ready_ref", "certifier_ready_ref", "da_ready_ref", "write_ready_ref",
                "jobs_ref"):
        if not services.get(key):
            raise FileNotFoundError(f"{reader} observable {key}")
        delivered_at(evidence, services[key], reader, seq)
        archive.ref(services[key])
    rounds = [r for r in decision["rounds"] if r["region"] == decision["region"]]
    eligible_count = False
    for round in rounds:
        delivered_at(evidence, round["raw_ref"], reader, seq)
        original = decode(archive.ref(round["raw_ref"]).raw)
        count = probe_round(original, round, keys, run, bytes.fromhex(profile["config_ref"]))
        eligible_count |= count >= 4 and 0 <= at - round["close_us"] <= 2_300_000
    if not eligible_count:
        raise ValueError("no fresh eligible recovered region round")
    budget = decision["budget"]
    if live:
        original = decode(archive.ref(observation["delivered_event"]["raw_ref"]).raw)
        budget_ref = observation["submission_budget_ref"]
        if (original["budget_ref"] != budget_ref or decode(archive.ref(budget_ref).raw) != budget):
            raise ValueError("signer budget differs from its original committed observation")
        quote = decode(archive.ref(budget["commitment_ref"]).raw)
        at_quote = quote["quote_tick_us"]
        mined = max((height for height,tick in results.l1_mined.items() if tick <= at_quote),default=0)
        finalized = max((height for height,tick in results.l1_finalized.items() if tick <= at_quote),default=0)
        if (quote["recipient"] != reader or quote["lane"] != "governance" or quote["nonce"] != nonce
                or quote["included_height"] != mined or quote["finalized_height"] != finalized
                or quote["inclusion_interval_s"] != [budget["inclusion_min_s"],budget["inclusion_max_s"]]
                or quote["inclusion_interval_s"] != [slot*quote["slot_seconds"] for slot in quote["inclusion_slots"]]
                or not at_quote == budget["as_of_tick_us"] <= at <= budget["broadcast_by_us"]):
            raise ValueError("actual signer driver quote disagrees with canonical mined/finalized frontier or nonce")
    else:
        delivered_at(evidence, budget["commitment_ref"], reader, seq)
    lower, upper = (budget[key] * 1_000_000 for key in ("inclusion_min_s", "inclusion_max_s"))
    h = len(g[2]) - 1
    b_hi, window = upper // 2_000_000, profile["sequence_window_blocks"]
    epoch = max(0, b_hi - window + 1)
    inbox = services["inbox_cursor"]
    if services["bound_through"] < b_hi or services["pending_bound"] < inbox:
        raise ValueError("upper bound does not cover actual inclusion interval")
    if d.controls:
        # For a later recovery, the last cursor can also be written by a RESUME.
        inbox = max([inbox, *(r.target for r in d.resumes)])
    observed_inbox = max([0, *(r.target for r in d.resumes), *(b.records[-1]["height"] for b in d.batches)])
    if inbox != observed_inbox:
        raise ValueError("signer cursor conflicts with successful receipts")
    g_max = h if g[3] is not None else max(h, upper // 1_000_000 - 10)
    d_max = max(len(dh), services["pending_bound"], 2*epoch-10) + max(0, epoch-origin) + 1
    guard = max(g_max, d_max, services["pending_bound"])
    target = target_height(lower, upper, guard, 500_000)
    if (target, lower // 2_000_000, guard) != (
            decision["intent"]["target_height"], decision["intent"]["signed_origin"], decision["solution"]["h_guard"]):
        raise ValueError("governance solve disagrees with original frontier and minimum target")
    return {"reader": reader, "kind": reason[0], "height": reason[1], "tick_us": at,
            "g_seq": g.seq, "g_source": g.source, "d_seq": d.event_seq, "d_source": d.source}


def release_submission(archive, event, release):
    driver = release["driver"]
    observation = decode(archive.ref(driver["command_reply_ref"]).raw)
    command, reply = observation["command"], observation["reply"]
    receipt = driver["queue_receipt"]
    tx_hash = "0x" + hex_value(release["tx_hash"])
    raw = archive.ref(release["raw_tx_ref"])
    rpc = decode(archive.ref(driver["rpc_ref"]).raw)
    writes = [r for r in rpc if r["request"]["method"] == "eth_sendRawTransaction"]
    if (release["delivery"] != event.row["delivery"] or release["release_seq"] != event.row["delivery"]["event_id"]
            or driver["command_reply_ref"] != event.row["committed_ack_ref"]
            or command["id"] != driver["command_id"] or reply["id"] != command["id"]
            or command["op"] != "submit" or hex_bytes(command["raw"]) != raw.raw
            or reply["reference_us"] != event.tick or hex_value(receipt["tx_hash"]) != hex_value(tx_hash)
            or len(writes) != 1 or writes[0]["request"]["params"] != [command["raw"]]):
        raise ValueError("control release does not bind one original driver submit")
    if receipt["status"] == "queued" and (
            reply["status"] != "ready" or reply["result"]["submitted_tx_hash"] != tx_hash
            or (writes[0].get("response") or {}).get("result") != tx_hash):
        raise ValueError("driver queued a different original transaction")
    if receipt["status"] not in {"queued", "unknown"}:
        raise ValueError("unrecognized original control queue status")
    return command, reply, receipt


def reconcile_submission(archive, event, observed, original, command, reply, previous):
    value = decode(event.raw.raw)
    driver = value["driver"]
    current = driver["queue_receipt"]
    if (value["delivery"] != event.row["delivery"] or value["release_ref"] != observed.row["raw_ref"]
            or value["release_seq"] != original["release_seq"] or value["command_id"] != command["id"]
            or value["nonce"] != original["nonce"] or value["raw_tx_ref"] != original["raw_tx_ref"]
            or hex_value(value["tx_hash"]) != hex_value(original["tx_hash"])
            or value["previous_status"] != previous["status"]
            or current["queue_seq"] != previous["queue_seq"] or current["tx_hash"] != previous["tx_hash"]
            or driver["driver_observation_ref"] != event.row["committed_ack_ref"]):
        raise ValueError("reconcile changed the original control transaction or queue history")
    source = decode(archive.ref(driver["driver_observation_ref"]).raw)
    if source["command"] != command or source["reply"]["id"] != command["id"]:
        raise ValueError("reconcile used a different driver command")
    tx_hash = "0x" + hex_value(original["tx_hash"])
    if driver["original_command_reapplied"]:
        rpc = [row for row in source["rpc"] if row["request"]["method"] == "eth_getTransactionByHash"]
        if (reply["status"] != "wait" or previous["status"] != "unknown" or len(rpc) != 1
                or len(source["rpc"]) != len(rpc) or rpc[0]["request"]["params"] != [tx_hash]):
            raise ValueError("unknown submit reconciliation did not use the exact original hash lookup")
        resolved = (rpc[0].get("response") or {}).get("result")
        if current["status"] == "queued" and (not isinstance(resolved, dict) or resolved["hash"] != tx_hash):
            raise ValueError("no actual original transaction lookup for confirmed reconciliation")
    elif (driver["driver_observation_ref"] != original["driver"]["command_reply_ref"]
          or source["reply"] != reply):
        raise ValueError("known submit reconciliation did not reuse original reply")
    if (source["reply"]["reference_us"] > event.tick or
            current["status"] not in {"queued", "unknown"} or
            (current["status"] == "queued" and (source["reply"]["status"] != "ready"
              or source["reply"]["result"]["submitted_tx_hash"] != tx_hash))):
        raise ValueError("reconcile time or expected submit result differs")
    return current


def verify_releases(events, results, archive, publications, profile, materials, sealed_end=None, *, close_signing=False):
    delivered = defaultdict(dict)
    observations, live_observations = {}, {}
    owners = {}
    submissions = {}
    keys = None
    prior_slot = None
    observation_refs = set()
    live_delivery = {}
    for event in events:
        if event.row["outcome"] != "COMMITTED" or event.raw is None:
            continue
        delivered[event.reader].setdefault(event.raw.sha256, event)
        kind = event.row["kind"]
        if kind == "signer_observation" and event.reader in {"signer0", "signer1", "signer2"}:
            observations[event.reader] = event
        if kind in {"batch_release", "batch_tx_intent"}:
            try:
                intent = decode(event.raw.raw)
                load_old_oracles()
                from independent_codec import keccak256

                tx = archive.ref(intent["raw_tx_ref"])
                tx_hash = keccak256(tx.raw).hex()
                if tx_hash != hex_value(intent["tx_hash"]):
                    raise ValueError("batch intent is not the original signed transaction")
                results.batch_releases["0x" + tx_hash].append((event.tick, event.location))
            except (OSError, KeyError, TypeError, ValueError) as error:
                results.add(event, "INCONCLUSIVE", "batch/original-release", "l1",
                            "bound raw Batcher transaction", None, str(error), event.raw)
        if kind in {"governance_signature", "governance_evidence"}:
            try:
                record = decode(event.raw.raw)
                observation = (record.get("decision") or {}).get("observation")
                if observation is not None:
                    original = observation["delivered_event"]
                    identity = original["raw_ref"]["sha256"]
                    if original.get("source") == "live-signer" and identity not in observation_refs:
                        (reader, wrapper), material = original_observation(archive, observation, event)
                        for _, receipt in material:
                            delivered[reader].setdefault(receipt.raw.sha256, receipt)
                        observation_refs.add(identity)
                        if close_signing:
                            live_delivery[identity] = reader, wrapper["trace_seq"], wrapper["delivery"]
                    if close_signing and record.get("kind") == "signer_decision" and original.get("source") == "live-signer":
                        reader, trace_seq, delivery = live_delivery[identity]
                        seq = original["seq"]
                        if (not uint(seq) or seq != trace_seq
                                or reader != f"signer{observation['signer_id']}"
                                or original["kind"] != "SignerObservation" or original["outcome"] not in {"COMMITTED", "WAIT"}
                                or original["run_id"] != event.row["run_id"] or original["recipient"] != DRIVER_READER[reader]
                                or (original["event_id"], original["source_seq"], original["produced_us"], original["delivered_us"])
                                != (delivery["event_id"], delivery["producer_seq"], delivery["produced_tick_us"],
                                    delivery["delivered_tick_us"]) or original["delivered_us"] > event.tick):
                            raise ValueError("nested signer observation delivery differs from original bytes")
                        previous = live_observations.get(reader)
                        if previous is None or seq > previous[0]["delivered_event"]["seq"]:
                            live_observations[reader] = observation, event
                        elif seq == previous[0]["delivered_event"]["seq"] and observation != previous[0]:
                            raise ValueError("same signer observation sequence has different contents")
                if record.get("kind") == "signature":
                    birth = record["delivery"]["delivered_tick_us"]
                    if not uint(birth) or birth != event.row["delivery"]["produced_tick_us"]:
                        raise ValueError("signature lacks original committed birth tick")
                    note_signature(results, event, record["request"], record["proof"], event.raw.loc(), tick=birth)
            except (KeyError, TypeError, ValueError) as error:
                results.add(event, "INCONCLUSIVE", "governance/signature-original", "governance",
                            "committed signer proof and birth tick", None, str(error), event.raw)
        if kind in {"control_slot_checkpoint", "governance_frontier"}:
            original = decode(event.raw.raw)
            try:
                tick = original["state"]["last_tick"] if kind == "governance_frontier" else event.tick
                if not uint(tick) or tick > event.tick:
                    raise ValueError("checkpoint commit is after its observed delivery")
                prior_slot, persisted_releases = request_slot(original, event.row["run_id"], profile["config_ref"],
                                                              tick, prior_slot)
                signing_history(archive, original, prior_slot, event, observations, live_observations, results,
                                sealed_end if close_signing else None)
                results.ok(event, "governance/shared-slot", "governance")
                if kind == "governance_frontier":
                    if set(persisted_releases) != set(owners):
                        raise ValueError("controlled releases and durable request history do not agree")
                    if sealed_end == event.tick and event is events[-1]:
                        results.release_frontier = event.tick
                    else:
                        results.signing_frontier = None
            except (KeyError, TypeError) as error:
                results.add(event, "INCONCLUSIVE", "governance/shared-slot", "governance",
                            "original RS04 persistent checkpoint format", None, str(error), event.raw)
            except ValueError as error:
                results.add(event, "FAIL", "governance/shared-slot", "governance",
                            "one all-control slot and immutable original releases", None, str(error), event.raw)
        if kind == "l1_reconcile":
            try:
                observed_reconcile = decode(event.raw.raw)
                if observed_reconcile.get("lane") == "batch":
                    continue
                key = "0x" + hex_value(observed_reconcile["tx_hash"])
                if key not in submissions:
                    raise FileNotFoundError("original release and driver submit for reconciliation")
                release_event, original_release, command, reply, previous = submissions[key]
                current = reconcile_submission(archive, event, release_event, original_release, command, reply, previous)
                submissions[key] = release_event, original_release, command, reply, current
                results.release_details[key]["reconciliations"].append({
                    "seq":event.row["seq"], "tick_us":event.tick, "command_id":command["id"],
                    "source":event.raw.loc(), "status":current["status"],
                })
                results.ok(event, "governance/original-reconcile", "governance")
            except (OSError, KeyError) as error:
                results.add(event, "INCONCLUSIVE", "governance/original-reconcile", "governance",
                            "original driver command and observation", None, str(error), event.raw)
            except (ValueError, TypeError) as error:
                results.add(event, "FAIL", "governance/original-reconcile", "governance",
                            "reconciliation only observes original transaction", None, str(error), event.raw)
        if kind not in {"governance_release", "control_release"}:
            continue
        release = decode(event.raw.raw)
        raw_intent = release.get("request_or_job_ref")
        raw_tx = release.get("raw_tx_ref")
        if not raw_intent or not raw_tx:
            continue  # v1 lightweight observation vector, handled by rules.py.
        try:
            intent = decode(archive.ref(raw_intent).raw)
            load_old_oracles()
            from independent_codec import keccak256

            raw = archive.ref(raw_tx)
            tx_hash = intent["signed"]["hash"]
            if (hex_value(release["tx_hash"]) != tx_hash.removeprefix("0x")
                    or keccak256(raw.raw).hex() != hex_value(tx_hash)
                    or raw.raw != hex_bytes(intent["signed"]["raw"])
                    or release["nonce"] != intent["signed"]["nonce"]):
                raise ValueError("same nonce and released transaction bytes differ")
            if tx_hash in owners:
                if owners[tx_hash] != (raw.sha256, release["nonce"], raw_intent["sha256"]):
                    raise ValueError("reconcile replaced original transaction, nonce or request")
                if "driver" in release:
                    raise ValueError("new release envelope repeats an original driver submit")
                continue
            if "driver" in release:
                command, reply, queue = release_submission(archive, event, release)
                submissions[tx_hash] = event, release, command, reply, queue
                results.release_details[tx_hash] = {
                    "seq":event.row["seq"], "tick_us":event.tick, "command_id":command["id"],
                    "nonce":release["nonce"], "raw_tx_sha256":raw.sha256, "source":event.raw.loc(),
                    "reconciliations":[],
                }
            owners[tx_hash] = raw.sha256, release["nonce"], raw_intent["sha256"]
            results.control_releases[tx_hash] = {"tick_us": event.tick, "original": event.raw.loc()}
            if "target_beta" in intent["request"]:
                raise FileNotFoundError("Force release requires its separately replayed Force eligibility witness")
            by_signer, _, committee = independently_signed(archive, intent, raw_tx)
            verified = next(((d, r) for d in results.d_frontiers.values() for r in d.resumes
                             if r.tx_hash == tx_hash), None)
            if verified is None or tx_hash not in results.l1_send_ticks:
                raise FileNotFoundError("successful exact L1 receipt for released transaction")
            frontier, receipt = verified
            if (set(receipt.signers) != {"0x" + row[0].hex() for row in by_signer.values()}
                    or set(frontier.committee) != {member.hex() for member in committee}
                    or results.l1_send_ticks[tx_hash] < event.tick):
                raise ValueError("actual receipt authorizes a different signer packet")
            if tx_hash in results.release_details:
                results.release_details[tx_hash].update(position=receipt.position, act_us=receipt.act_us,
                                                         target=receipt.target, signers=sorted(by_signer))
            rechecks = [decode(archive.ref(ref).raw) for ref in intent["rechecks"]]
            if {x["signer"] for x in rechecks} != set(by_signer) or len(rechecks) != len(by_signer):
                raise ValueError("original broadcast recheck from each contributing signer")
            reasons = []
            if keys is None:
                keys = registered_keys(materials["registry"])
            for item in rechecks:
                signer = item["signer"]
                signed = by_signer[signer][2]
                if (item["request"] != intent["request"] or item["kind"] != "broadcast_recheck"
                        or not signed["delivery"]["delivered_tick_us"] <= item["delivery"]["delivered_tick_us"] <= event.tick):
                    raise ValueError("same request was not rechecked after actual signature")
                for witness in (signed, item):
                    ts = witness["delivery"]["delivered_tick_us"]
                    at_seq = max((row.row["seq"] for row in events
                                  if (row.tick, row.row["seq"]) <= (ts, event.row["seq"])),
                                 default=-1)
                    reasons.append(reader_inputs(archive, witness["decision"], signer, at_seq, ts,
                                                 delivered, publications, results, profile, keys,
                                                 bytes.fromhex(event.row["run_id"]),release["nonce"]))
            eligible = intent["eligible_at"]
            if not 0 <= event.tick - eligible <= 120_000:
                raise ValueError("broadcast exceeded 120 ms from both signer eligibility")
            results.releases[tx_hash] = dict(tick_us=event.tick, seq=event.row["seq"], reason=reasons[-1]["kind"],
                                            reason_witnesses=reasons,
                                            original=event.raw.loc(), target=receipt.target)
            results.ok(event, "governance/eligible-release", "governance")
        except FileNotFoundError as error:
            results.add(event, "INCONCLUSIVE", "governance/original-release", "governance",
                        "independent eligibility and real receipt", tx_ref(raw_tx), str(error), event.raw)
        except (ValueError, TypeError, KeyError) as error:
            results.add(event, "FAIL", "governance/original-release", "governance",
                        "independent eligibility and same signed release", tx_ref(raw_tx), str(error), event.raw)


def tx_ref(ref):
    return {"raw_transaction": ref}
