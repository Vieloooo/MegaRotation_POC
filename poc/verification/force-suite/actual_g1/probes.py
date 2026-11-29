"""Independent authentication of the actual indexed G1 probe reports."""

from collections import Counter
from importlib.metadata import version
import struct

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from common import Rejected, hex_bytes, need
from evidence import uint

REPLY_DOMAIN = b"PoC/ForceSuite/ProbeReply/v1"
CHALLENGE_DOMAIN = b"PoC/ForceSuite/ProbeChallenge/v1"


def _varint(value):
    raw = bytearray()
    while value >= 128:
        raw.append(128 | (value & 127))
        value >>= 7
    raw.append(value)
    return bytes(raw)


def _challenge(run, config, pid, number, base):
    start, close = number * 1_000_000, number * 1_000_000 + 300_000
    need(uint(close) and uint(number * 15 + pid), "probe round interval/bounded nonce")
    nonce = (base + number * 15 + pid) & ((1 << 64) - 1)
    region = pid // 5
    payload = CHALLENGE_DOMAIN + run + config + bytes((region, pid)) + struct.pack(">QQQQ", number, start, close, nonce)
    return {"region": region, "pid": pid, "round": number, "start_us": start, "close_us": close, "nonce": nonce,
            "run_id": list(run), "config_hash": list(config), "challenge_bytes": list(payload)}


def _reply(reply, expected, keys, counted, prefix):
    if not isinstance(reply, dict):
        return "MALFORMED_REPLY"
    pid, tick = reply.get("pid"), reply.get("received_us")
    if not uint(pid) or pid not in keys:
        return "UNREGISTERED_IDENTITY"
    if pid not in expected:
        return "WRONG_REGION"
    challenge = expected[pid]
    if not uint(tick) or not challenge["start_us"] <= tick <= challenge["close_us"]:
        return "OUTSIDE_ROUND"
    try:
        challenge_bytes = hex_bytes(reply.get("challenge_bytes"))
    except Rejected:
        return "WRONG_CHALLENGE"
    if challenge_bytes != bytes(challenge["challenge_bytes"]):
        return "WRONG_CHALLENGE"
    try:
        keys[pid].verify(hex_bytes(reply.get("signature"), 64), prefix + challenge_bytes)
    except (Rejected, InvalidSignature, ValueError):
        return "BAD_SIGNATURE"
    if pid in counted:
        return "DUPLICATE_IDENTITY"
    counted.add(pid)
    return "COUNTED"


def check_probes(files, registry, events, run_id, profile_hash, wire):
    run, config = hex_bytes(run_id, 32), hex_bytes(profile_hash, 32)
    material = registry.json()
    entries = material["registry"]["entries"]
    keys = {entry["pid"]: hex_bytes(entry["identity_key"], 32) for entry in entries}
    need(material["format"] == "force-registry-v1" and len(entries) == 15 and all(uint(e["pid"]) for e in entries)
         and set(keys) == set(range(15)) and len(set(keys.values())) == 15, "probe registry identity binding", registry)
    keys = {pid: Ed25519PublicKey.from_public_bytes(key) for pid, key in keys.items()}
    base = int.from_bytes(wire.h("PoC/ForceSuite/ProbeNonce/v1", run, config)[:8], "big")
    prefix = _varint(len(REPLY_DOMAIN)) + REPLY_DOMAIN
    issued, closed = {}, {}
    for event in events:
        row, raw = event["row"], event["data"]
        if row["kind"] == "ProbeChallenge":
            key = raw["round"], raw["pid"]
            need(uint(raw["round"]) and uint(raw["pid"]) and raw["pid"] in keys and key not in issued
                 and row["recipient"] == f"probe-pid-{raw['pid']}", "duplicate or wrong-role issued probe challenge", event["raw"])
            issued[key] = event
        elif row["kind"] == "ProbeRoundClosed":
            report = raw["report"]
            key = report["round"], report["region"]
            need(key not in closed, "duplicate producer probe close", event["raw"])
            closed[key] = event
    rows, outcomes = [], Counter()
    seen = set()
    for blob in files.values():
        report = blob.json()
        number, region = report["round"], report["region"]
        key = number, region
        need(uint(number) and uint(region) and region < 3 and key not in seen and key in closed,
             "indexed probe report identity/close", blob)
        seen.add(key)
        expected = {pid: _challenge(run, config, pid, number, base) for pid in range(5 * region, 5 * region + 5)}
        requests = report["requests"]
        need(isinstance(requests, list) and len(requests) == 5 and all(uint(request["pid"]) for request in requests)
             and {request["pid"]: request for request in requests} == expected, "complete canonical issued probe challenges", blob)
        issued_locations = []
        for pid, request in expected.items():
            event = issued.pop((number, pid), None)
            need(event is not None and event["data"] == request and request["start_us"] <= event["row"]["delivered_us"] <= request["close_us"],
                 "indexed challenge differs from original dispatch", blob)
            issued_locations.append(event["loc"])
        observed = closed[key]
        need(observed["row"]["delivered_us"] >= next(iter(expected.values()))["close_us"]
             and observed["data"]["report"]["requests"] == requests, "producer close interval/issued scope", observed["raw"])
        counted, checked = set(), []
        for index, reply in enumerate(report["replies"]):
            outcome = _reply(reply, expected, keys, counted, prefix)
            outcomes[outcome] += 1
            checked.append({"reply_index": index, "pid": reply.get("pid") if isinstance(reply, dict) else None,
                            "status": "COUNTED" if outcome == "COUNTED" else "NOT_COUNTED", "reason": outcome})
        rows.append({"round": number, "region": region, "counted_pids": sorted(counted), "replies": checked,
                     "indexed_replies_match_producer_close": report["replies"] == observed["data"]["report"]["replies"],
                     "producer_close_outcomes": observed["data"]["outcomes"], "report": blob.loc(),
                     "producer_close": observed["loc"], "issued_challenges": issued_locations})
    need(seen == closed.keys(), "closed probe report missing from original index", registry)
    return {"reports_checked": len(rows), "issued_challenges_checked": 5 * len(rows), "unclosed_issued_challenges": len(issued),
            "authenticated_distinct_replies": outcomes["COUNTED"], "not_counted_replies": sum(outcomes.values()) - outcomes["COUNTED"],
            "outcomes": dict(outcomes), "registry": registry.loc(), "rounds": rows,
            "ed25519_primitive": f"cryptography {version('cryptography')}", "reply_namespace_prefix_hex": prefix.hex(),
            "signer_decisions_verified": False}
