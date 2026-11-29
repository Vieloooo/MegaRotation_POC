"""Bounded authorization and recorded K4 control checks for the sealed completed attempt."""

from collections import Counter
from hashlib import sha256 as sha256_stream
from importlib.metadata import version
from importlib.util import module_from_spec, spec_from_file_location
import json
from pathlib import Path
import re
import sys
from types import SimpleNamespace

from common import Missing, digest as sha256, hex_bytes, json_value, need, read
from evidence import HASH, uint

SUITE = Path(__file__).resolve().parent.parent
US = 1_000_000


def _helpers(pins):
    modules, sources = {}, []
    dependencies = [(Path(item["path"]), item["sha256"]) for item in pins["shared_crypto_codec"]]
    # The sealed ABI loader imports golden_vectors by its module name.
    module_order = ("independent_codec", "golden_vectors", "receipt_checker", "authority")
    paths = {path.stem: (SUITE.parent / path.parent.name / path.name, checksum) for path, checksum in dependencies}
    paths["fs04_actual_g1_budget"] = (SUITE / "oracle/rules.py", "76f03c1ec768983c70af125581fbef8f87408556021b62affb21b2713c6d3b3f")
    for name in (*module_order, "fs04_actual_g1_budget"):
        path, expected = paths[name]
        blob = read(path)
        need(blob.sha256 == expected, f"shared control helper source pin: {name}", blob)
        module = sys.modules.get(name)
        if module is None:
            spec = spec_from_file_location(name, path)
            module = module_from_spec(spec)
            sys.modules[name] = module
            spec.loader.exec_module(module)
        need(Path(module.__file__).resolve() == path, f"shared control helper import origin: {name}", blob)
        modules[name] = module
        sources.append(blob.loc())
    return tuple(modules[name] for name in (*module_order, "fs04_actual_g1_budget")), sources


def _number(value):
    n = int(value, 16)
    need(isinstance(value, str) and value == f"0x{n:x}", "invalid RPC transaction quantity")
    return n


def _scalar(n):
    return n.to_bytes((n.bit_length() + 7) // 8, "big")


def _rlp(data, base):
    n = len(data)
    if base == 128 and n == 1 and data[0] < 128:
        return data
    if n < 56:
        return bytes([base + n]) + data
    width = _scalar(n)
    return bytes([base + 55 + len(width)]) + width + data


def _tx_sender(tx, raw, codec, location):
    fields = [_scalar(_number(tx[key])) for key in ("nonce", "gasPrice", "gas")]
    fields.extend([hex_bytes(tx["to"], 20) if tx["to"] is not None else b"", _scalar(_number(tx["value"])), hex_bytes(tx["input"])])
    v, r, s = (_number(tx[key]) for key in ("v", "r", "s"))
    chain = _number(tx["chainId"])
    recovery = v - (2 * chain + 35)
    need(_number(tx["type"]) == 0 and recovery in (0, 1), "expected archived legacy EIP-155 transaction", location)
    received = _rlp(b"".join(_rlp(piece, 128) for piece in (*fields, *map(_scalar, (v, r, s)))), 192)
    need(received == raw and codec.keccak256(raw) == hex_bytes(tx["hash"], 32), "raw L1 send differs from included signed RLP", location)
    preimage = _rlp(b"".join(_rlp(piece, 128) for piece in (*fields, _scalar(chain), b"", b"")), 192)
    signature = r.to_bytes(32, "big") + s.to_bytes(32, "big") + bytes([27 + recovery])
    sender = codec.recover_address(signature, codec.keccak256(preimage))
    need(sender == hex_bytes(tx["from"], 20), "original transaction EOA sender", location)
    return sender, chain


def _event(events, kind):
    matched = [event for event in events if event["row"]["kind"] == kind]
    need(len(matched) == 1, f"expected one original {kind} event")
    return matched[0]


def _loc(event):
    return event["raw"].loc(trace_seq=event["row"]["seq"])


def _create(sender, nonce, codec):
    encoded = _rlp(_rlp(sender, 128) + _rlp(_scalar(nonce), 128), 192)
    return codec.keccak256(encoded)[-20:]


def _transactions(originals, helpers):
    codec, _, abi, _, _ = helpers
    headers, receipts, sends = originals
    records, unique = {}, {}
    tx_hashes = {tx["hash"] for header, _ in headers.values() for tx in header["transactions"]}
    for receipt, proof in receipts:
        previous, context = unique.setdefault(receipt["transactionHash"], (receipt, proof))
        need(previous == receipt and context["block_tx"] == proof["block_tx"], "conflicting duplicate original L1 receipt", proof["receipt"])
    need(tx_hashes == set(sends) == set(unique),
         "recorded block transactions, raw sends and receipts do not close")
    for pos, (header, loc) in sorted(headers.items()):
        if pos:
            need(pos - 1 in headers and header["parentHash"] == headers[pos - 1][0]["hash"], "archived L1 header prefix link", loc)
    for receipt, proof in unique.values():
        block, tx_index = proof["block_tx"]
        header, _ = headers[block]
        tx = header["transactions"][tx_index]
        raw, send_loc = sends[tx["hash"]]
        sender, chain = _tx_sender(tx, raw, codec, send_loc)
        need(receipt["status"] == "0x1" and receipt["from"] == tx["from"] and receipt["to"] == tx["to"]
             and receipt["blockHash"] == tx["blockHash"] == header["hash"] and _number(tx["transactionIndex"]) == tx_index,
             "successful RPC receipt/transaction binding", proof["receipt"])
        for log in receipt["logs"]:
            need(log["blockHash"] == header["hash"] and log["transactionHash"] == tx["hash"]
                 and _number(log["blockNumber"]) == block and _number(log["transactionIndex"]) == tx_index
                 and log["removed"] is False, "original receipt log block/transaction identity", proof["receipt"])
        call = abi.decode_call(tx) if tx["to"] is not None else None
        need(tx["to"] is None or call is not None, "unrecognized included L1 transaction role", proof["receipt"])
        kind = "creation" if tx["to"] is None else call[0]
        records.setdefault(kind, []).append((tx, receipt, proof, raw, send_loc, sender, chain))
    return records


def _bootstrap(record, headers, artifact, events, helpers):
    codec, _, abi, authority, _ = helpers
    birth, receipt, proof, _, send_loc, caller, chain = record
    addr = _create(caller, 0, codec)
    inbox = _create(addr, 1, codec)
    loc = proof["receipt"]
    need(_number(birth["nonce"]) == 0 and receipt["contractAddress"] == codec.hx(addr), "Authority CREATE address/nonce", loc)
    bytecode = hex_bytes(artifact.json()["bytecode"]["object"])
    init = hex_bytes(birth["input"])
    need(bool(bytecode) and init.startswith(bytecode), "creation bytecode differs from sealed Authority artifact", artifact)
    constructor = init[len(bytecode):]
    types = ["bytes32", "uint256", "uint8", "address", "address", "address", "uint64", "uint64", "uint64"]
    head = len(types) * 32
    config, offset, threshold, submitter, certifier, da, notice, height, origin = abi.abi_decode(types, constructor[:head])
    need(offset == head and len(constructor) == head + 4 * 32 and abi.w(constructor, offset) == 3
         and (threshold, notice, height, origin) == (2, 10, 0, proof["block_tx"][0]), "sealed constructor parameters", loc)
    members = abi.abi_decode(["address"] * 3, constructor[offset + 32:])
    cfg = {"authority": codec.hx(addr), "inbox": codec.hx(inbox), "chainId": chain, "configRef": codec.hx(config),
           "submitter": codec.hx(submitter), "signers": {"certifier": codec.hx(certifier), "da": codec.hx(da)},
           "announcementSeconds": notice, "genesisHeight": height, "genesisOrigin": origin,
           "committee": [codec.hx(member) for member in members], "threshold": threshold}
    committee = authority.decode_deployment({"config": cfg, "receipts": [receipt],
                                            "blocks": {i: h for i, (h, _) in headers.items()}}, artifact.path)
    logs = receipt["logs"]
    need(len(logs) == 1 and logs[0]["address"] == cfg["inbox"] and _number(logs[0]["logIndex"]) == 0
         and abi.decode_event(logs[0]) == ("CursorInitialized", [[height, origin, bytes(32), 0, b""]]),
         "child Inbox genesis cursor at receipt-local log 0", loc)
    boot = _event(events, "AuthorityDeployed")
    need(boot["data"]["detail"]["receipts"] == [receipt] and boot["data"]["detail"]["height"] == proof["block_tx"][0],
         "AuthorityDeployed trace differs from actual creation receipt", _loc(boot))
    bootstrap = {"authority": cfg["authority"], "inbox": cfg["inbox"], "cursor": {"height": height, "origin": origin},
                 "committee": cfg["committee"], "threshold": threshold, "announcement_seconds": notice, "config_ref": cfg["configRef"],
                 "position": [*proof["block_tx"], 0], "rpc_log_index": _number(logs[0]["logIndex"]),
                 "originals": {"artifact": artifact.loc(), "rpc_send": send_loc, "receipt": loc, "trace": _loc(boot)}}
    return bootstrap, cfg, committee, caller


def _force(record, all_records, headers, events, helpers, cfg, committee, caller, *, allow_unfinalized_after=None):
    codec, vectors, abi, authority, _ = helpers
    chain, notice, members = cfg["chainId"], cfg["announcementSeconds"], committee.members
    tx, receipt, proof, raw, send_loc, sender, tx_chain = record
    loc = proof["receipt"]
    nonce = _number(tx["nonce"])
    prior_sender = [record for record in all_records if record[2]["block_tx"] < proof["block_tx"] and record[5] == caller]
    need(tx["to"] == cfg["authority"] and sender == caller and tx_chain == chain
         and sorted(_number(row[0]["nonce"]) for row in prior_sender) == list(range(nonce)),
         "Force caller/nonce/chain differs from configured archive transaction", loc)
    block, tx_index = proof["block_tx"]
    timestamp = _number(headers[block][0]["timestamp"])
    call = abi.decode_call(tx)
    need(call is not None and call[0] == "submitForce", "original Authority calldata is not submitForce", loc)
    rid, seq, target, policy, packed = call[1]
    need(0 < policy[0] < 8 and sorted(policy[1:4]) == [0, 1, 2], "invalid included Force policy", loc)
    ctx = SimpleNamespace(committee=committee, domains={"authority": vectors.domain(cfg, "authority")[1]})
    _, digest, signers = authority.CommitteeReceiptChecker.force_signers(ctx, caller, rid, seq, target, policy, packed)
    logs = receipt["logs"]
    need(len(logs) == 1 and logs[0]["address"] == cfg["authority"]
         and abi.decode_event(logs[0]) == ("ForceRecorded", [caller, rid, seq, target, policy, timestamp + notice]),
         "original Force receipt event/payload/activation", loc)
    position = {"block": block, "tx": tx_index, "log": 0}
    mark = {}
    for kind, finalized in (("ForceIncluded", False), ("ForceFinalized", True)):
        candidates = events.select(kind) if hasattr(events, "select") else (e for e in events if e["row"]["kind"] == kind)
        matched = [e for e in candidates if hex_bytes(e["data"]["position"]["hash"], 32) == hex_bytes(tx["hash"], 32)]
        if finalized and not matched and allow_unfinalized_after is not None and block > allow_unfinalized_after:
            mark[kind] = None
            continue
        event = _event(matched, kind)
        payload, tick = event["data"], event["row"]["delivered_us"]
        original = payload["position"]
        need(payload["receipt"] == receipt and payload["finalized"] is finalized and original["control"] == position
             and (original["block"], original["tx"], original["timestamp_s"], original["succeeded"]) == (block, tx_index, timestamp, True)
             and hex_bytes(original["hash"], 32) == hex_bytes(tx["hash"], 32)
             and hex_bytes(original["block_hash"], 32) == hex_bytes(receipt["blockHash"], 32),
             "Force trace position/log disagrees with original receipt", _loc(event))
        mark[kind] = {"tick_us": tick, "trace_seq": event["row"]["seq"], "original": _loc(event)}
    need(mark["ForceFinalized"] is None or mark["ForceIncluded"]["tick_us"] < mark["ForceFinalized"]["tick_us"],
         "Force finalized observation must follow inclusion", loc)
    claim = dict(request_id=int.from_bytes(rid, "big"), control_seq=seq, target_beta=target, enabled_mask=policy[0], order=policy[1:4], signed_floor=policy[4])
    cfg_inputs = {"authority": cfg["authority"], "caller": codec.hx(caller), "chain_id": chain, "config_ref": cfg["configRef"]}
    verified = {"position": position, "rpc_log_index": _number(logs[0]["logIndex"]), "payload": claim, "nonce": nonce,
                "caller": cfg_inputs["caller"], "tx_hash": tx["hash"], "raw_bytes": len(raw), "digest": digest.hex(),
                "signers": [codec.hx(signer) for signer in signers], "block_timestamp_seconds": timestamp,
                "act_us": (timestamp + notice) * US, "observed": mark, "originals": {"receipt": loc, "rpc_send": send_loc}}
    return verified, (cfg_inputs, raw, digest, packed, signers, [members.index(s) for s in signers])


def _on_chain(originals, artifact, events, helpers, delivery):
    records = _transactions(originals, helpers)
    expected = {"creation", "submitForce"} | ({"submitBatch"} if delivery else set())
    need(set(records) == expected and all(len(group) == 1 for group in records.values()),
         "completed K4 archive must close all transaction roles")
    headers = originals[0]
    bootstrap, cfg, committee, caller = _bootstrap(records["creation"][0], headers, artifact, events, helpers)
    verified, domain = _force(records["submitForce"][0], [group[0] for group in records.values()], headers,
                              events, helpers, cfg, committee, caller)
    return bootstrap, verified, domain, records.get("submitBatch", [None])[0], cfg


def _pending_action(archive, pending, kind, step, digest, recipient, release_refs, loc):
    payload = step["payload"]
    transaction = kind in ("Submit", "Reconcile")
    fields = {"control_seq", "digest", "kind", "payload_ref", "proof_ref", "request_id", "signer_or_sender"}
    if transaction:
        fields.update(("nonce", "raw_tx_ref", "tx_hash"))
    need(isinstance(pending, dict) and pending.keys() == fields, "pending action fields or role", loc)
    if kind == "Propose":
        actor, step_digest = f"signer-{step['signer']}", step["digest"]
    elif kind == "Sign":
        actor, step_digest = f"signer-{step['proof']['signer']}", step["proof"]["digest"]
    else:
        actor, step_digest = "governance-caller", step["tx"]["digest"]
    need(pending["kind"] == kind.lower() and pending["signer_or_sender"] == actor
         and recipient == ("governance" if transaction else actor)
         and all(uint(pending[key]) and pending[key] == payload[key] for key in ("request_id", "control_seq")),
         "pending action kind/request/sequence/actor differs from indexed Step", loc)
    need(hex_bytes(pending["digest"], 32) == hex_bytes(step_digest, 32) == digest,
         "pending action digest differs from indexed Step or authorized Force", loc)
    roles = ("payload_ref", "proof_ref", "raw_tx_ref") if transaction else ("payload_ref", "proof_ref")
    for role in roles:
        ref = pending[role]
        need(isinstance(ref, dict) and set(ref) == {"path", "sha256"}, f"pending action lacks a {role} FileRef", loc)
    material = {role: archive.ref(pending[role]) for role in roles}
    payload_file, proof_file = material["payload_ref"], material["proof_ref"]
    need(json.dumps(payload_file.json(), sort_keys=True) == json.dumps(payload, sort_keys=True),
         "pending action payload FileRef differs from indexed Step", loc)
    need(json.dumps(proof_file.json(), sort_keys=True) == json.dumps({kind: step}, sort_keys=True),
         "pending action proof FileRef differs from indexed Step", loc)
    if transaction:
        tx = step["tx"]
        need(uint(pending["nonce"]) and pending["nonce"] == tx["nonce"] and hex_bytes(pending["tx_hash"], 32) == hex_bytes(tx["hash"], 32)
             and material["raw_tx_ref"].raw == hex_bytes(tx["raw"]), "pending action raw transaction/hash/nonce differs from indexed Step", loc)
        need((pending["payload_ref"], pending["raw_tx_ref"]) == release_refs,
             "released Force uses different FileRefs than the pending action", loc)
    return {"kind": kind, "request_id": pending["request_id"], "actor": actor, "decision": loc,
            "originals": {role: blob.loc() for role, blob in material.items()}}


def _state_prefix(binding):
    return b"[" + json.dumps(binding, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode() + b","


def _state_head(binding, raw, journal, source, scene, loc):
    need(sha256(raw) == binding["state_sha256"], "release State original bytes differ from bound State SHA", loc)
    envelope = sha256_stream(_state_prefix(binding))
    envelope.update(raw)
    envelope.update(b"]")
    need(envelope.hexdigest() == journal["state_head_sha256"], "release State original envelope differs from committed head", loc)
    state = json_value(raw, loc)
    need((state["log_seq"], state["last_trace_seq"], state["ticks_us"], state["requests"]) == (
        binding["sequence"], source["seq"], source["delivered_us"], journal["requests"])
         and hex_bytes(state["run_id"], 32).hex() == scene["run_id"]
         and state["config_hash"] == list(hex_bytes(scene["profile_hash"], 32)), "release State scope/request/log binding", loc)
    seen = state["seen"].get(source["recipient"], {}).get(str(source["event_id"]))
    need(seen is not None and seen["output"] == journal["step"]
         and all(seen[key] == source[key] for key in ("source", "source_seq", "produced_us", "kind", "raw_ref")),
         "release State seen/output differs from original source and decision", loc)


def _reserved_digest(context, payload, codec, loc):
    vectors, cfg, caller = context
    rid, seq, target = (payload[key] for key in ("request_id", "control_seq", "target_beta"))
    mask, order, floor = (payload[key] for key in ("enabled_mask", "order", "signed_floor"))
    need(all(map(uint, (rid, seq, target, mask, floor))) and rid > 0 and seq > 0 and 0 < mask <= 7 and sorted(order) == [0, 1, 2],
         "invalid recorded unbroadcast proposal fields", loc)
    policy = vectors.struct("Policy", vectors.POLICY, [mask, *order, floor])[1]
    force = vectors.struct("Force", ["address", "bytes32", "uint64", "uint64", "bytes32"],
                           [caller, rid.to_bytes(32, "big"), seq, target, policy])[1]
    return codec.typed_digest(vectors.domain(cfg, "authority")[1], force)


def _governance(index, archive, events, kinds, authorized, authority_bytes, committee, codec, scene, *, unreleased_context=None, keep_decision_logs=True):
    pairs = list(zip(authorized, authority_bytes, strict=True)) if isinstance(authorized, list) else [(authorized, authority_bytes)]
    requests = {force["payload"]["request_id"]: (force, domain) for force, domain in pairs}
    if pairs:
        cfg = pairs[0][1][0]
    else:
        need(unreleased_context is not None, "no authorized Force transaction in this intake")
        _, chain, caller = unreleased_context
        cfg = {"authority": chain["authority"], "caller": codec.hx(caller), "chain_id": chain["chainId"], "config_ref": chain["configRef"]}
    need(len(requests) == len(pairs) and all(domain[0] == cfg for _, domain in pairs), "duplicate Force request or foreign prepared domain")
    source_events = events.select(*sorted(kinds)) if hasattr(events, "select") else (e for e in events if e["row"]["kind"] in kinds)
    lookups = {e["row"]["seq"]: (e["row"], e["loc"]) for e in source_events}
    roles, release_files = {}, set()
    for path, blob in index.items():
        match = re.fullmatch(r"runtime/governance/([0-9]{8})-(ack|decision)\.json", path)
        if match is not None:
            roles.setdefault(int(match[1]), {})[match[2]] = path, blob
        elif scene is not None:
            if re.fullmatch(r"runtime/governance/[0-9]{8}-release-state\.json", path):
                release_files.add(path)
            else:
                need(path == "runtime/governance/state-current.json"
                     or re.fullmatch(r"runtime/governance/observation-[012]-[0-9]{8}\.json", path),
                     "unsupported governance index role", blob)
        else:
            need(False, "unsupported governance index role", blob)
    need(sorted(roles) == list(range(1, len(roles) + 1)), "governance index has a serial gap")
    counts, per_request, logs, actions, signed, pending_rows = Counter(), Counter(), [], {}, {}, {}
    unreleased = {}
    previous, state_checks = "0" * 64, []
    for serial, pair in sorted(roles.items()):
        need(set(pair) == {"ack", "decision"}, f"incomplete indexed governance pair {serial}")
        _, ack_file = pair["ack"]
        decision_path, decision_file = pair["decision"]
        ack, journal = ack_file.json(), decision_file.json()
        state = journal["state_binding"]["state_sha256"] if scene is not None else journal["state_sha256"]
        step, source = journal["step"], ack["event"]
        event = lookups.pop(source["seq"], None)
        need(event is not None and source == event[0] == step["event"] and source["seq"] == ack["release_seq"]
             and ack["outcome"] == source["outcome"] == "COMMITTED" and step["tick_us"] == source["delivered_us"]
             and step["log_seq"] == serial and ack["inputs"] == cfg and isinstance(state, str) and HASH.fullmatch(state)
             and state != "0" * 64 and ack["state_sha256"] == state
             and ack["decision"] == {"path": decision_path, "sha256": decision_file.sha256},
             "indexed governance Ack/decision/trace/state-label join", ack_file)
        loc = decision_file.loc(trace_seq=source["seq"], governance_serial=serial)
        pending = journal.get("pending_actions")
        need(isinstance(pending, list) and isinstance(step["actions"], list) and len(pending) == len(step["actions"]),
             "pending action count differs from indexed Step", loc)
        if scene is not None:
            binding, head = journal["state_binding"], journal["state_head_sha256"]
            need(binding == {"codec": "fs02-governance-state-json-v1", "sequence": serial, "source_event_id": source["event_id"],
                             "trace_seq": source["seq"], "event_raw_ref": source["raw_ref"], "previous_head_sha256": previous,
                             "state_sha256": state} and isinstance(head, str) and HASH.fullmatch(head) and head != "0" * 64
                 and head == ack["state_head_sha256"], "governance previous-head/State binding/Ack chain", loc)
            release_state = journal["release_state"]
            need(ack["release_state"] == release_state and bool(release_state) == bool(pending), "governance release State presence/Ack bind", loc)
            if release_state:
                path = release_state["path"]
                need(path in release_files and release_state["sha256"] == index[path].sha256, "release State original index bind", loc)
                release_files.remove(path)
                release_blob = index[path]
                _state_head(binding, release_blob.raw, journal, source, scene, release_blob)
                state_checks.append({"sequence": serial, "head": head, "original": release_blob.loc(), "decision": loc})
            previous = head
        for item in step["decisions"]:
            for key in ("observation", "budget_ref"):
                if item[key] is not None:
                    archive.ref(item[key], contents=False)
        for ordinal, entry in enumerate(step["actions"]):
            need(isinstance(entry, dict) and len(entry) == 1, "governance action shape", loc)
            kind, value = next(iter(entry.items()))
            seq = source["seq"]
            request = value["payload"]["request_id"]
            need(kind in ("Propose", "Sign", "Submit", "Reconcile") and seq not in actions,
                 "unmatched or duplicate recorded governance action", loc)
            if request in requests:
                force, (_, raw, digest, packed, _, signer_ids) = requests[request]
                need(value["payload"] == force["payload"], "indexed governance action payload differs from included Force", loc)
            else:
                if unreleased_context is not None and kind in ("Submit", "Reconcile"):
                    raise Missing(f"released governance request {request} has no canonical finalized transaction in available originals")
                need(unreleased_context is not None and kind in ("Propose", "Sign"), "unmatched or duplicate recorded governance action", loc)
                payload = value["payload"]
                digest = _reserved_digest(unreleased_context, payload, codec, loc)
                first = unreleased.setdefault(request, {"payload": payload, "digest": digest.hex(), "original": loc})
                need(first["payload"] == payload and first["digest"] == digest.hex(), "unbroadcast request changed its reserved payload", loc)
                signer_ids = []
            if kind == "Sign":
                proof = value["proof"]
                signer = proof["signer"]
                need(uint(signer) and signer < len(committee) and (request, signer) not in signed, "missing, duplicate or foreign indexed Force signer", loc)
                signature = hex_bytes(proof["bytes"], 65)
                recovered = codec.recover_address(signature, digest)
                offset = signer_ids.index(signer) * 65 if signer in signer_ids else None
                need(hex_bytes(proof["digest"], 32) == digest and hex_bytes(proof["address"], 20) == committee[signer] == recovered
                     and (offset is None or signature == packed[offset:offset + 65]),
                     "indexed signer proof does not bind included signature pack/digest", {**loc, "action_index": ordinal})
                signed[request, signer] = {"request_id": request, "address": "0x" + recovered.hex(),
                                           "included": offset is not None, "original": {**loc, "action_index": ordinal}}
            elif kind in ("Submit", "Reconcile"):
                tx = value["tx"]
                need(hex_bytes(tx["raw"]) == raw and hex_bytes(tx["hash"], 32) == hex_bytes(force["tx_hash"], 32)
                     and hex_bytes(tx["digest"], 32) == digest and hex_bytes(tx["sender"], 20) == hex_bytes(cfg["caller"], 20)
                     and tx["nonce"] == force["nonce"] and tx["signers"] == signer_ids,
                     "indexed Submit/Reconcile changes original Force transaction", loc)
            counts[kind] += 1
            per_request[request, kind] += 1
            actions[seq] = kind, value, loc
            pending_rows[seq] = pending[ordinal], source["recipient"], {**loc, "action_index": ordinal}, digest
        if keep_decision_logs:
            logs.append({"seq": source["seq"], "tick_us": step["tick_us"], "step": step, "ack": ack_file.loc(trace_seq=source["seq"]),
                         "decision": loc, "trace": event[1], "state_label": state})
    current = None
    if scene is not None:
        need(not release_files and bool(roles), "unjoined indexed release States")
        state_file = index["runtime/governance/state-current.json"]
        prefix = _state_prefix(binding)
        need(state_file.raw.startswith(prefix) and state_file.raw.endswith(b"]"), "final State-current original envelope binding", state_file)
        _state_head(binding, state_file.raw[len(prefix):-1], journal, source, scene, state_file)
        current = {"sequence": binding["sequence"], "head": previous, "original": state_file.loc()}
        for request, evidence in unreleased.items():
            row = journal["requests"]["history"].get(str(request))
            need(row is not None and row["payload"] == evidence["payload"] and hex_bytes(row["digest"], 32).hex() == evidence["digest"]
                 and row["released"] is False and per_request[request, "Propose"] == 1, "unbroadcast request missing immutable final State history", state_file)
            stage = row["stage"]
            need(stage in ("PROPOSED", "SIGNED") or isinstance(stage, dict) and set(stage) == {"ABANDONED"},
                 "unbroadcast request has an incompatible final stage", state_file)
            evidence["stage"] = stage
    need(not lookups and all((request, signer) in signed for request, (_, domain) in requests.items() for signer in domain[-1]),
         "governance index doesn't close original trace events or signed packs")
    need(all(per_request[request, "Propose"] == per_request[request, "Submit"] == 1 for request in requests),
         "unexpected extra or missing Force proposal/submit")
    releases, released = [], {}
    queues = {}
    release_events = events.select("GovernanceActionReleased") if hasattr(events, "select") else (e for e in events if e["row"]["kind"] == "GovernanceActionReleased")
    for event in release_events:
        detail, loc = event["data"]["detail"], _loc(event)
        tx, receipt = detail["tx"], detail["receipt"]
        seq = tx["release_seq"]
        action = actions.get(seq)
        need(action is not None and action[0] in ("Submit", "Reconcile") and seq not in released
             and seq + 1 == event["row"]["seq"], "released control does not join pending indexed action", loc)
        request = action[1]["payload"]["request_id"]
        force, domain = requests[request]
        raw = domain[1]
        payload_file, raw_file = archive.ref(tx["request_or_job_ref"]), archive.ref(tx["raw_tx_ref"])
        need(payload_file.json() == action[1]["payload"] == force["payload"],
             "released or reconciled Force payload differs from original included calldata", payload_file)
        need(raw_file.raw == raw and tx["lane"] == "governance" and tx["action_id"] == f"gov/{request}/submit"
             and tx["nonce"] == force["nonce"] and hex_bytes(tx["tx_hash"], 32) == hex_bytes(force["tx_hash"], 32)
             and receipt["tx_hash"] == tx["tx_hash"] and uint(receipt["queue_seq"]) and receipt["queue_seq"] > 0
             and queues.get(request, receipt["queue_seq"]) == receipt["queue_seq"],
             "retry changed Force raw bytes/hash/nonce/action/queue identity", loc)
        queues[request] = receipt["queue_seq"]
        released[seq] = tx["request_or_job_ref"], tx["raw_tx_ref"]
        releases.append({"request_id": request, "action": action[0], "queue_seq": receipt["queue_seq"], "trace_seq": event["row"]["seq"],
                         "original": loc, "payload": payload_file.loc(), "raw_transaction": raw_file.loc(), "decision": action[2]})
        if unreleased_context is not None:
            need(receipt["status"] in ("queued", "unknown", "included"), "recorded governance enqueue receipt status", loc)
            releases[-1].update(tick_us=event["row"]["delivered_us"], enqueue=tx, receipt=receipt)
    need(released.keys() == {seq for seq, value in actions.items() if value[0] in ("Submit", "Reconcile")},
         "indexed Submit/Reconcile actions lack complete recorded release joins")
    joined = [_pending_action(archive, pending, actions[seq][0], actions[seq][1], digest, recipient, released.get(seq), loc)
              for seq, (pending, recipient, loc, digest) in pending_rows.items()]
    facts = {"pairs": len(roles), "action_counts": dict(counts), "signatures": list(signed.values()), "releases": releases,
                           "pending_action_joins": joined, "queue_seq": next(iter(queues.values())) if len(queues) == 1 else None,
                           "queues_by_request": queues, "release_state_joins": state_checks,
                           "final_state": current, "full_state_snapshot_and_replay_verified": False}
    if unreleased_context is not None:
        facts["unbroadcast_requests"] = list(unreleased.values())
    return logs, actions, facts


def _budget(archive, log, projected, signer, expected_target, expected_height, expected_begin, rules, *, event_observation=False):
    loc, now = log["decision"], log["tick_us"]
    observation, budget = archive.ref(projected["observation"]), archive.ref(projected["budget_ref"])
    observed, value = observation.json(), budget.json()
    source = archive.ref(value["commitment_ref"])
    quote = source.json()
    tail, g, clock = (archive.ref(observed[role]) for role in ("tail", "g", "clock"))
    duty = tail.json()["duty"]["Next"]
    tip, timer = g.json(), clock.json()
    first_missing = tip["height"] + 1
    begin = max(10 * US + expected_height * US, duty["assignment_key_us"])
    need(observed["budget"] == projected["budget_ref"] and (not event_observation or projected["observation"] == log["step"]["event"]["raw_ref"])
         and rules.submission_budget_valid(value, now) and quote["capacity"] is True and quote["lane"] == "governance"
         and quote["next_slot_s"] == value["inclusion_min_s"] == value["inclusion_max_s"]
         and timer["received_us"] <= now < timer["sample"]["lease_end_tick_us"] and not observed["missing"]
         and duty["h_min"] == expected_height and begin == projected["begin_us"] == expected_begin
         and projected["target"] == expected_target and projected["candidate_mask"] == 1 << expected_target,
         "recorded signer observation/quote/clock/candidate budget binding", loc)
    for role in ("l1", "espresso"):
        archive.ref(observed[role]["prefix_ref"], contents=False)
    bounds = rules.force_budget(quote["next_slot_s"], first_missing)
    act = (quote["next_slot_s"] + 10) * US
    recovery = projected["recovery_budget"]
    need(recovery["act_max_us"] == act and recovery["completion_max_us"] == bounds["completion_us"]
         and recovery["earliest_missing_expiry_us"] == bounds["cutoff_us"]
         and observed["espresso"]["theta_us"] - projected["progress_us"] >= 3 * US,
         "source Force budget arithmetic or required stall", loc)
    return {"signer": signer, "tick_us": now, "begin_us": begin, "progress_us": projected["progress_us"],
            "candidate_mask": projected["candidate_mask"], "quote_inclusion_s": quote["next_slot_s"], "act_max_us": act,
            "earliest_missing_height": first_missing, **bounds, "originals": {"decision": loc, "observation": observation.loc(),
            "budget": budget.loc(), "quote": source.loc(), "tail": tail.loc(), "g": g.loc(), "clock": clock.loc()}}


def _round_counts(probes, number):
    rows = sorted((row for row in probes["rounds"] if row["round"] == number), key=lambda row: row["region"])
    need([row["region"] for row in rows] == [0, 1, 2], f"missing independent reports for probe round {number}")
    return {"round": number, "counts": [len(row["counted_pids"]) for row in rows], "originals": [row["report"] for row in rows]}


def _probe_delivery(round_report, delivered, signer, decision, tick, loc):
    number = round_report["round"]
    refs = round_report["originals"]
    need(0 <= tick - (number * US + 300_000) <= 2_300_000
         and [hex_bytes(value, 32).hex() for value in decision["probe_reports"]] == [ref["sha256"] for ref in refs],
         "recorded signer probe report references or freshness", loc)
    result = []
    for region, ref in enumerate(refs):
        event = delivered.get((number, region, f"signer-{signer}"))
        need(event is not None and event["row"]["delivered_us"] <= tick and event["raw"].sha256 == ref["sha256"],
             "signer lacks delivered authenticated probe report", loc)
        result.append(_loc(event))
    return result


def _halt_suffix(events, halt_seq, *, allow_prior_prefix_delivery=False):
    forbidden = {"GAccepted", "GovernanceActionReleased", "ForceResolution", "ForceIncluded", "ForceFinalized", "Handoff",
                 "Create", "Prepare", "Ready", "Enter"}
    if allow_prior_prefix_delivery:
        forbidden.update(("GPadding", "Resume", "ResumeApplied", "ResumeIncluded", "ResumeFinalized", "Wake", "PublicWake"))
    else:
        forbidden.update(("ProofObserved", "RegionalDelivered", "BatchActionReleased", "DeliveryEvent"))
    permitted = Counter()
    for event in events:
        if event["row"]["seq"] <= halt_seq:
            continue
        kind = event["row"]["kind"]
        replay = event["data"]["detail"] if kind == "GfrReplayRecord" else None
        need(kind not in forbidden and (replay is None or not (replay["append"] or replay["events"]
             or allow_prior_prefix_delivery and replay["position"]["kind"] in ("Force", "Resume"))),
             "recorded output or assignment after PublicHalt", _loc(event))
        if kind in ("ProofObserved", "RegionalDelivered", "BatchActionReleased", "DeliveryEvent"):
            permitted[kind] += 1
    return dict(permitted)


def _public(events, authorized, bootstrap, grace, probes, espresso, l1, logs, frontier, *, allow_prior_prefix_delivery=False):
    force = _event(events, "ForceResolution")
    accepted = _event(events, "GAccepted")
    resolution, g = force["data"], accepted["data"]["detail"]
    public = [e for e in events if e["row"]["kind"] == "GfrReplayRecord"]
    pos = {"kind": "Force", "key_us": authorized["act_us"], "index": {"L1": authorized["position"]}}
    applied, = [e for e in public if e["data"]["detail"]["position"] == pos]
    need(resolution["record_position"] == pos and resolution["events"] == applied["data"]["detail"]["events"]
         and applied["row"]["seq"] < force["row"]["seq"] and applied["row"]["delivered_us"] == force["row"]["delivered_us"],
         "ForceResolution does not bind original public Force replay record", _loc(force))
    assigned, = [e["body"]["SessionAssigned"]["descriptor"] for e in resolution["events"] if "SessionAssigned" in e["body"]]
    before = [e["data"]["detail"]["descriptor"]["plan"] for e in events if e["row"]["kind"] == "Create"
              and e["data"]["detail"]["descriptor"]["cid"] == g["cid"]]
    need(bool(before) and all(plan == before[0] for plan in before), "no consistent reported initial assignment", _loc(accepted))
    old = before[0]
    new = assigned["plan"]
    height = g["height"]
    branch = authorized["payload"]["target_beta"]
    mask, order = authorized["payload"]["enabled_mask"], authorized["payload"]["order"]
    target = next(region for region in order if mask & (1 << region))
    h_min = max(height + 1, (authorized["act_us"] + 3 * US - 10 * US) // US + 1)
    h_max = h_min + 9
    block = assigned["anchor"]["block"]
    need(accepted["row"]["seq"] < force["row"]["seq"] and height == block["height"]
         and block["block_id"] == g["physical_id"] and block["origin"] == bootstrap["cursor"]["origin"]
         and old["session"]["beta"] == branch and new["source_region"] == old["region"] and new["region"] == target
         and new["session"] == {"beta": branch + 1, "r": old["session"]["r"] + 1}
         and new["window"] == {"h_min": h_min, "h_max": h_max} and resolution["applied"]["cid"] == assigned["cid"]
         and resolution["applied"]["branch"] == branch + 1,
         "reported Force assignment disagrees with included policy/time and reported initial G", _loc(force))
    expire = (10 + height + 1 + 30) * US
    session_end = (10 + h_max + 1) * US + grace
    deadline = min(expire, session_end)
    recorded = resolution["applied"]["deadline_us"]
    keys = {"deadline_us": deadline, "earliest_missing_expiry_us": expire, "session_end_us": session_end,
            "next_missing_height": height + 1, "frontier_sha256": frontier} if frontier is not None else None
    observed_keys = resolution.get("public_recovery_keys")
    assertion = {"id": "C2_WAIT_FIRST_G_PUBLIC_DEADLINE", "verdict": "PASS" if recorded == deadline and observed_keys == keys else "FAIL",
                 "detail": "WAIT_FIRST_G deadline is the earlier of public SessionEnd and next missing-height Expire",
                 "expected": deadline, "observed": recorded, "original": _loc(force), "public_session_end_us": session_end,
                 "earliest_missing_expiry_us": expire, "scope": "conditional on the recorded G height and applied assignment"}
    if keys is not None:
        assertion.update(expected_recovery_keys=keys, observed_recovery_keys=observed_keys)
    halt = _event(events, "PublicHalt")
    expire_pos = {"kind": "Expire", "key_us": expire, "index": {"Height": height + 1}}
    expiry, = [e for e in public if e["data"]["detail"]["position"] == expire_pos]
    close, halt_detail = expiry["data"]["detail"], halt["data"]["detail"]
    stop = _event(events, "ForceRuntimeStopped")
    stop_detail = stop["data"]["detail"]
    need(halt_detail["position"] == expire_pos and halt_detail["record_id"] == close["id"] and not close["append"]
         and close["events"] == [{"body": {"BranchClosed": {"branch": branch + 1, "reason": "Expired"}}, "position": expire_pos}]
         and expiry["row"]["seq"] < halt["row"]["seq"] and expiry["row"]["delivered_us"] == halt["row"]["delivered_us"],
         "PublicHalt does not bind original Expire replay record", _loc(halt))
    halt_seq = halt["row"]["seq"]
    permitted = _halt_suffix(events, halt_seq, allow_prior_prefix_delivery=allow_prior_prefix_delivery)
    tail_logs = [log for log in logs if log["seq"] > halt_seq]
    for log in tail_logs:
        need(not log["step"]["actions"], "recorded governance action after PublicHalt", log["decision"])
    tail_frames = [frame for frame in espresso["records"] if frame["finalized_us"] >= halt["row"]["delivered_us"]]
    need(bool(tail_frames) and (allow_prior_prefix_delivery or all(not frame["messages"] for frame in tail_frames))
         and (stop_detail["branch"], stop_detail["height"], stop_detail["hard_end_us"]) == (branch + 1, height, stop["row"]["delivered_us"])
         and stop_detail["independent_delivery_wired"] is (frontier is not None)
         and stop_detail["replay_pc"] == public[-1]["data"]["detail"]["position"],
         "recorded public/runtime suffix no longer binds completed halted prefix", _loc(stop))
    latest = []
    for kind in ("L1Included", "L1Finalized"):
        event = next(e for e in reversed(events) if e["row"]["kind"] == kind)
        last_height = event["data"]["detail"]["height"]
        header, = [row for row in l1["headers"] if row["block"] == last_height]
        if kind == "L1Included":
            need(header["hash"] == event["data"]["detail"]["block"]["hash"], "last included L1 header binding", _loc(event))
        latest.append({"block": last_height, "tick_us": event["row"]["delivered_us"], "original": _loc(event), "rpc_header": header["original"]})
    rounds = [_round_counts(probes, number) for number in range(halt["row"]["delivered_us"] // US + 2, stop["row"]["delivered_us"] // US)]
    need(len(rounds) == 2 and all(row["counts"] == [5, 5, 5] for row in rounds), "expected authenticated recovery probes in recorded HALT suffix", _loc(halt))
    return {"resolution": {"tick_us": force["row"]["delivered_us"], "public_position": pos, "anchor_height": height,
                           "session": new["session"], "target": target, "window": [h_min, h_max], "deadline_us": recorded,
                           "original": _loc(force), "public_record": _loc(applied), "g_observation": _loc(accepted)},
            "halt": {"trace_seq": halt_seq, "tick_us": halt["row"]["delivered_us"], "position": expire_pos, "original": _loc(halt),
                     "expire_record": _loc(expiry), "no_action_governance_steps": len(tail_logs), "observed_recovery_probes": rounds,
                     "terminal": _loc(stop), "terminal_trace_seq": stop["row"]["seq"], "l1_included": latest[0], "l1_finalized": latest[1],
                     "scope": "recorded trace, indexed governance and PELG suffix only",
                     **({"late_observations_or_delivery_events": permitted, "nonempty_pelg_objects": sum(bool(row["messages"]) for row in tail_frames)}
                        if allow_prior_prefix_delivery else {})},
            "earliest_missing_expire_us": expire, "reported_progress_us": g["position"]["key_us"]}, assertion


def check_controls(archive, pins, files, index, events, originals, facts, scenario, governance_kinds, delivery, indexes, frontier=None):
    helpers, shared = _helpers(pins)
    artifact = archive.ref(files["binary_committee_authority"])
    bootstrap, authority, domain, batch, config = _on_chain(originals, artifact, events, helpers, delivery)
    committee = tuple(hex_bytes(member, 20) for member in bootstrap["committee"])
    scene = {"run_id": scenario["run_id"], "profile_hash": files["profile"]["sha256"]} if delivery else None
    logs, actions, governance = _governance(index, archive, events, governance_kinds, authority, domain, committee, helpers[0], scene)
    public, monitor = _public(events, authority, bootstrap, scenario["grace_us"], facts["probes"], facts["espresso"], facts["l1"], logs, frontier)
    checked_delivery = {}
    if delivery:
        checked_delivery = delivery.check_delivery(archive, pins, files, indexes, events, facts["espresso"], originals[0], batch, config, helpers)
        need(governance["queue_seq"] == checked_delivery["batch"]["queue_seq"] + 1, "Force queue does not follow the actual batch queue")
    checks = _k4_observations(archive, events, facts["probes"], logs, authority, domain, public, helpers[-1])
    return {"assertions": [monitor], "facts": {"bootstrap": bootstrap, "authority": authority, "authorized_authority_records": 1,
            "producer_force_resolutions": 1, "governance": governance, **checks, "public": public,
            "recorded_authority_control_count_complete": True, "independent_gfr_effective_controls_verified": False,
            "shared_primitives": shared, "secp256k1_primitive": f"coincurve {version('coincurve')}",
            **({"delivery": checked_delivery, "authorized_inbox_batches": 1} if delivery else {})}}


def _k4_observations(archive, events, probes, logs, authority, domain, public, rules):
    proposals = [log for log in logs if any("Propose" in action for action in log["step"]["actions"])]
    submits = [log for log in logs if any("Submit" in action for action in log["step"]["actions"])]
    need(bool(proposals) and len(submits) == 1, "K4 must supply the original proposal and unique Submit")
    submit, = submits
    before_propose = [log["decision"] for log in logs if log["seq"] < proposals[0]["seq"]
                      and any(decision["reason"] == "NO_TARGET" for decision in log["step"]["decisions"])]
    need(bool(before_propose), "missing recorded NO_TARGET phase before the first proposal")
    target = public["resolution"]["target"]
    first = [_budget(archive, submit, submit["step"]["decisions"][signer], signer, target, 1, 11 * US, rules) for signer in domain[-1]]
    delivered = {}
    for event in (e for e in events if e["row"]["kind"] == "ProbeRoundDelivered"):
        report = event["data"]
        key = report["round"], report["region"], event["row"]["recipient"]
        need(key not in delivered, "duplicate recorded signer probe delivery", _loc(event))
        delivered[key] = event
    initial_round = _round_counts(probes, (submit["tick_us"] - 300_000) // US)
    need(initial_round["counts"] == [0, 4, 0], "first Force lacks independently authenticated candidate B round", submit["decision"])
    for row in first:
        need(row["allowed"] and row["act_max_us"] == authority["act_us"] and row["completion_us"] < public["earliest_missing_expire_us"]
             and row["progress_us"] == public["reported_progress_us"], "first recorded Force budget does not cover actual act/report context", row["originals"]["decision"])
        signer = row["signer"]
        row["originals"]["probe_deliveries"] = _probe_delivery(initial_round, delivered, signer,
                                                              submit["step"]["decisions"][signer], row["tick_us"], submit["decision"])
    blocked = {}
    for log in logs:
        ev = log["step"]["event"]
        if ev["kind"] != "SignerObservation":
            continue
        signer = int(ev["recipient"].removeprefix("signer-"))
        decision = log["step"]["decisions"][signer]
        if decision["reason"] != "WINDOW_BUDGET" or signer in blocked:
            continue
        row = _budget(archive, log, decision, signer, 2, public["resolution"]["window"][0], 30 * US, rules, event_observation=True)
        recent = _round_counts(probes, (log["tick_us"] - 300_000) // US)
        need(not row["allowed"] and not log["step"]["actions"] and row["progress_us"] == row["begin_us"]
             and row["cutoff_us"] == public["earliest_missing_expire_us"] and recent["counts"] == [0, 0, 5],
             "recorded C candidate/window budget does not reject the later Force", log["decision"])
        row["originals"]["probe_deliveries"] = _probe_delivery(recent, delivered, signer, decision, row["tick_us"], log["decision"])
        blocked[signer] = {**row, "authenticated_round": recent}
    need(set(blocked) == {0, 1, 2}, "missing first WINDOW_BUDGET observation for a configured signer")
    return {"first_force_budget": first, "first_authenticated_round": initial_round,
            "initial_no_target_original": before_propose[0], "later_window_budget": list(blocked.values())}
