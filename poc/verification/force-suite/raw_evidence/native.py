"""Original R2a two-cid worker journals, archived IPC and personal Notarize bytes."""

from dataclasses import dataclass
import re
import struct
import subprocess

from common import Missing, POC, Rejected, hex_bytes, json_value, need, shared_module

ROOT_MAGIC = b"I1SHEAD1"
WITNESS_MAGIC = b"I1WHEAD1"
MAX_RECORD = 16 * 1024 * 1024
TRACKS = ("t1-close", "t2-lease")


@dataclass(frozen=True)
class Record:
    value: dict
    checksum: bytes
    locator: dict


def ledger(body, head, binding, wire, magic, domain):
    run, config, worker = binding
    prefix = head.raw[:56]
    need(len(head.raw) == 88 and prefix[:8] == magic
         and head.raw[56:] == wire.h(f"I1b/{domain}-head/v1", run, config, worker.to_bytes(4, "big"), prefix),
         f"{domain} identity-bound head", head)
    extent, count = struct.unpack_from(">QQ", prefix, 8)
    need(extent == len(body.raw) and count <= extent // 49, f"{domain} committed extent/count", head)
    previous = bytes(32)
    records = []
    pos = 0
    for seq in range(1, count + 1):
        need(pos + 16 <= extent, f"{domain} truncated frame header", head)
        length, complement = struct.unpack_from(">QQ", body.raw, pos)
        end = pos + 16 + length
        need(0 < length <= MAX_RECORD and length ^ complement == (1 << 64) - 1 and end + 32 <= extent,
             f"{domain} framed length/complement", body.loc(pos, 16, root_seq=seq) if domain == "root-step" else body.loc(pos, 16))
        raw, checksum = body.raw[pos + 16:end], body.raw[end:end + 32]
        locator = body.loc(pos, length + 48, **({"root_seq": seq} if domain == "root-step" else {"witness_seq": seq}))
        need(checksum == wire.h(f"I1b/{domain}-record/v1", raw), f"{domain} framed SHA-256", locator)
        row = json_value(raw, locator)
        need(type(row["schema"]) is int and row["schema"] == 1 and type(row["sequence"]) is int
             and row["sequence"] == seq and hex_bytes(row["previous_record_hash"], 32) == previous,
             f"{domain} record sequence/previous digest", locator)
        records.append(Record(row, checksum, locator))
        pos, previous = end + 32, checksum
    need(pos == extent and previous == prefix[24:56], f"{domain} terminal extent/head digest", head)
    return records


def dispatch(raw, grant, cid, locator):
    need(len(raw) >= 37 and raw[0] in (0, 1) and raw[1:33] == cid, "private dispatch kind/cid", locator)
    end = 37 + int.from_bytes(raw[33:37], "big")
    need(end <= len(raw) and raw[37:end] == grant and bool(raw[end:]) == bool(raw[0]),
         "private dispatch embedded Grant/install bytes", locator)
    return raw[end:]


def _binding(grant):
    binding = grant["binding"]
    worker = binding["worker_id"]
    need(binding["schema_version"] == 1 and type(worker) is int and 0 <= worker < 15
         and binding["member_id"] == worker % 5 and binding["incarnation"] > 0, "native worker binding")
    return hex_bytes(binding["run_id"], 32), hex_bytes(binding["config_hash"], 32), worker


def _effects(ack, name):
    return [effect["kind"][name] for effect in ack["effects"] if name in effect["kind"]]


def _decode(proto, kind, blob):
    try:
        return proto.decode(kind, blob.raw)
    except (AssertionError, ValueError, TypeError, KeyError, IndexError) as error:
        raise Rejected(f"invalid native {kind}: {error}", blob.loc() if blob.raw else None) from error


def _vote(ack, grant, cid, witness, sample, wire, loc):
    audits = [a for a in _effects(ack, "Sign") if a["action"] == 1]
    if not audits:
        return None
    need(len(audits) == 1, "one original sign audit in Notarize step", loc)
    audit, = audits
    need(sample is not None and audit["sample_sequence"] == sample["sequence"]
         and audit["lease_end_tick_us"] == sample["lease_end_tick_us"]
         and audit["kind"] == 1 and hex_bytes(audit["cid"], 32) == cid and audit["grant_id"] == grant["logical_step_id"]
         and audit["tick_us"] == grant["tick_us"] < audit["lease_end_tick_us"]
         and audit["local_time_us"] < audit["local_stop_us"], "Notarize audit cid/step/live clock", loc)
    votes = [send for send in _effects(ack, "Send") if send["channel"] == 1]
    need(bool(votes), "missing original VOTE payload", loc)
    raw = hex_bytes(votes[0]["payload_bytes"])
    entries = [entry for frame in witness for entry in frame.value["entries"]]
    eligible = {hex_bytes(e["value"]["witness_id"], 32): e["value"] for e in entries if e["entry"] == "eligible"}
    submissions = {hex_bytes(e["value"]["id"], 32): e["value"] for e in entries if e["entry"] == "submission"}
    wire_hash = wire.h("I1b/native-wire/v1", (1).to_bytes(4, "big"), raw)
    for send in votes:
        proof = send["provenance"].get("LocalWitness")
        need(proof is not None and proof["receipt"] == ack["witness_receipt"] and len(proof["witness_ids"]) == 1,
             "VOTE witness reference/receipt", loc)
        authorization = submissions.get(hex_bytes(proof["authorization_id"], 32))
        witness_id = hex_bytes(proof["witness_ids"][0], 32)
        material = eligible.get(witness_id)
        need(material is not None and authorization is not None and authorization["payload_id"] == material["id"]
             and authorization["destination"] == send["dst_member_id"] and material["wire"]["channel"] == 1
             and hex_bytes(material["wire"]["bytes"]) == raw and hex_bytes(material["wire_hash"]) == wire_hash,
             "VOTE witness eligibility/submission bytes", loc)
        need(hex_bytes(send["cid"], 32) == cid and send["run_id"] == grant["binding"]["run_id"]
             and send["epoch"] == audit["epoch"] and send["src_member_id"] == grant["binding"]["member_id"]
             and hex_bytes(send["payload_bytes"]) == raw and hex_bytes(send["payload_hash"], 32) == wire_hash,
             "VOTE wire payload binding", loc)
    return audit, raw


def _track(archive, track, wire, proto):
    file = lambda name: archive.file(f"{track}/{name}")
    fixture, launch = file("fixture.json").json(), file("frames/000-launch.bin")
    cids = [hex_bytes(fixture[f"{lane}_cid"], 32) for lane in ("a", "b")]
    a, b = cids
    need(a != b and hex_bytes(launch.json()["install"]["descriptor"]["cid"], 32) == a
         and file("worker/install.json").raw == launch.raw, "initial private launch/cid binding", launch)
    second = file(f"worker/install-{b.hex()}.json")
    need(hex_bytes(second.json()["descriptor"]["cid"], 32) == b, "second installation descriptor cid", second)
    body, head = file("worker/root-step"), file("worker/root-step.head")
    first_size = int.from_bytes(body.raw[:8], "big")
    if not (0 < first_size <= MAX_RECORD and 16 + first_size + 32 <= len(body.raw)):
        header = body.loc(0, min(16, len(body.raw)), root_seq=1) if body.raw else None
        raise Rejected("root first committed frame length", header)
    first = json_value(body.raw[16:16 + first_size], body)
    binding = first["grant"]["binding"]
    identity = _binding(first["grant"])
    run, config, worker = identity
    need(worker == fixture["pid"] == file("process.json").json()["pid"], "archive worker identity", body)
    records = ledger(body, head, identity, wire, ROOT_MAGIC, "root-step")
    hashes = {cid: wire.h("PoC/Force/M1-install/v1", material.raw) for cid, material in zip(cids, (launch, second))}
    witnesses, witness_heads, namespaces = {}, {}, {}
    for lane, cid, name in (("a", a, "witness"), ("b", b, f"witness-{b.hex()}")):
        wbody, whead = file("worker/" + name), file("worker/" + name + ".head")
        namespaces[cid] = file(f"namespace-{lane}.bin")
        witnesses[cid] = ledger(wbody, whead, identity, wire, WITNESS_MAGIC, "witness")
        witness_heads[cid.hex()] = whead.loc()
        need(bool(witnesses[cid]), "missing per-cid witness policy", whead)
        policy = witnesses[cid][0].value["entries"][0]
        scope = policy["value"]["config"]
        need(policy["entry"] == "policy" and hex_bytes(scope["cid"], 32) == cid and scope["worker"] == worker
             and scope["member"] == binding["member_id"] and hex_bytes(scope["run_id"], 32) == run
             and hex_bytes(scope["config_hash"], 32) == config
             and hex_bytes(policy["value"]["namespace_hash"], 32) == namespaces[cid].raw,
             "per-cid witness policy identity/namespace", witnesses[cid][0].locator)
        for entry in witnesses[cid]:
            owner = entry.value["identity"]
            need((hex_bytes(owner["run_id"], 32), hex_bytes(owner["config_hash"], 32), owner["worker"]) == identity,
                 "per-cid witness record identity", entry.locator)
    by_step = {r.value["grant"]["logical_step_id"]: r for r in records}
    need(len(by_step) == len(records), "duplicate root logical step", body)
    archive_acks = sorted(path.rsplit("/", 1)[1] for path in archive.entries
                          if re.fullmatch(re.escape(track) + r"/frames/[0-9]{3}-.+-ack\.bin", path))
    seen, commits, replays, votes, terminals = {}, [], [], [], {}
    event_ids = set()
    active = a
    sample = sample_loc = None
    proof_count = delivery_count = 0
    for name in archive_acks:
        stem = name.removesuffix("-ack.bin")
        exchange = int(stem[:3])
        original_ack, original_grant, private = [file(f"frames/{stem}-{s}.bin") for s in ("ack", "grant", "input")]
        ack = _decode(proto, "Ack", original_ack)
        grant = _decode(proto, "Grant", original_grant)
        step = grant["logical_step_id"]
        record = by_step.get(step)
        need(record is not None, "archived Ack missing committed root step", original_ack)
        seq = record.value["sequence"]
        keys = {"root_seq": seq, "logical_step": step, "exchange": exchange}
        loc = {label: value.loc(**keys) for label, value in (("grant", original_grant), ("ack", original_ack), ("private_input", private))}
        loc["root"] = {**record.locator, **keys}
        dispatch_row = record.value["m1_dispatch"]
        cid = hex_bytes(dispatch_row["cid"], 32)
        need(cid in hashes and hex_bytes(dispatch_row["install_hash"], 32) == hashes[cid]
             and hex_bytes(dispatch_row["frame"]) == private.raw, "root private input/cid/install hash join", loc["root"])
        install = dispatch(private.raw, original_grant.raw, cid, loc["private_input"])
        if install:
            need(cid == b and install == second.raw, "exact archived second installation bytes", loc["private_input"])
        disk_ack = {"recovery_receipt": None, **record.value["ack"]}  # Unset optional field in the older JSON DTO.
        need(disk_ack["durable_step_hash"] == [] and ack == {**disk_ack, "durable_step_hash": list(record.checksum)}
             and grant == record.value["grant"], "original Grant/Ack bytes disagree with committed root", loc["root"])
        need(grant["binding"] == ack["binding"] == binding and step > 0 and grant["event_id"] > 0
             and all(grant[k] == ack[k] for k in ("logical_step_id", "event_id", "grant_hash"))
             and ack["status"] == 1 and ack["durable_step_sequence"] == seq,
             "Grant/Ack identity/event/status/sequence join", loc["ack"])
        need(hex_bytes(grant["grant_hash"], 32) == wire.h("I1b/fresh-grant/v1", wire.only_variants(original_grant.raw, {8}))
             and hex_bytes(ack["logical_ack_hash"], 32) == wire.h("I1b/fresh-ack/v1", wire.only_variants(original_ack.raw, {11, 12})),
             "Grant/Ack logical hashes", loc["ack"])
        kind, data = next(iter(grant["input"]["kind"].items()))
        need("cid" not in data or hex_bytes(data["cid"], 32) == cid, "Grant input cid disagrees with private dispatch", loc["grant"])
        receipt = ack["witness_receipt"]
        history = witnesses[cid]
        end = receipt["sequence"]
        need(type(end) is int and 1 <= end <= len(history) and hex_bytes(receipt["hash"], 32) == history[end-1].checksum,
             "Ack per-cid witness receipt mismatch", loc["ack"])
        loc["witness_receipt"] = {**history[end-1].locator, **keys}
        if step in seen:
            prior_exchange, prior = seen[step]
            need(all(loc[name]["sha256"] == prior[name]["sha256"] for name in ("grant", "ack", "private_input")),
                 "changed archived replay target", loc["ack"])
            need(cid == a and a in terminals and step == terminals[a]["logical_step"]
                 and (stem.endswith("-replay-before-b") and active == a or stem.endswith("-replay-after-b") and active == b),
                 "named fixture replay does not target the old terminal Ack", loc["ack"])
            replays.append({**keys, "original_exchange": prior_exchange, "cid": cid.hex(), "originals": loc})
            continue
        need("-replay-" not in stem, "named replay added a new commit", loc["ack"])
        need(seq == len(commits) + 1 and grant["event_id"] not in event_ids, "archive commit order/event reuse", loc["root"])
        seen[step] = exchange, loc
        event_ids.add(grant["event_id"])
        if install:
            need(active == a and a in terminals and kind == "DriveReady", "second cid installed before old terminal", loc["root"])
            active = b
        need(cid == active and (cid not in terminals or kind in ("RequestSample", "Sample")), "new activity on terminal/inactive cid", loc["root"])
        if kind == "Sample":
            need(data["run_id"] == binding["run_id"] and data["worker_id"] == worker
                 and data["incarnation"] == binding["incarnation"] and data["as_of_tick_us"] <= grant["tick_us"] < data["lease_end_tick_us"]
                 and (sample is None or data["sequence"] > sample["sequence"]), "archived clock sample binding/lease", loc["grant"])
            sample, sample_loc = data, loc["grant"]
        for lifecycle in _effects(ack, "Lifecycle"):
            need(hex_bytes(lifecycle["cid"], 32) == cid, "lifecycle cid mismatch", loc["ack"])
            if lifecycle["event"] == "terminated":
                need(cid not in terminals and not _effects(ack, "Sign"), "terminal step signed or repeated", loc["ack"])
                need(sample is not None, "no original clock sample for terminal", loc["ack"])
                reason = lifecycle["reason"]
                tick, lease = grant["tick_us"], sample["lease_end_tick_us"]
                need(reason == "Close" and kind == "Close" and tick < lease
                     or reason == "ClockUnsafe" and tick == lease,
                     "archived fixture terminal reason/input/lease boundary", loc["ack"])
                terminals[cid] = {**keys, "tick_us": tick, "reason": reason, "lease_end_tick_us": lease,
                                  "originals": {**loc, "clock_sample": sample_loc}}
        proof_count += len(_effects(ack, "Proof"))
        delivery_count += len(_effects(ack, "Delivered"))
        vote = _vote(ack, grant, cid, history[:end], sample, wire, loc["ack"])
        if vote:
            audit, raw = vote
            lane = "a" if cid == a else "b"
            derived = {}
            for suffix, payload in (("vote", raw), ("subject", hex_bytes(audit["subject_bytes"])),
                                    ("attestation", hex_bytes(audit["attestation_bytes"]))):
                artifact = archive.file(f"derived/{track}-{lane}-{suffix}.bin")
                need(artifact.raw == payload, f"archived personal {suffix} bytes differ from Ack", artifact)
                derived[suffix] = artifact.loc(**keys)
            votes.append({**keys, "run": track, "lane": lane, "cid": cid.hex(), "pid": worker,
                          "signer_index": audit["signer_index"], "tick_us": audit["tick_us"], "epoch": audit["epoch"], "view": audit["view"],
                          "originals": {**loc, **derived, "namespace": namespaces[cid].loc(), "registry": file("registry.bin").loc()}})
        commits.append({**keys, "event_id": grant["event_id"], "tick_us": grant["tick_us"], "cid": cid.hex(),
                        "input_kind": kind, "second_install": bool(install), "originals": loc})
    need(len(commits) == len(records), "unjoined committed root steps", body)
    need(active == b and a in terminals and b in terminals and terminals[a]["reason"] == fixture["terminal"],
         "missing expected cid-specific terminal/install chain", body)
    need({v["cid"] for v in votes} == {a.hex(), b.hex()}, "missing both cid-specific personal votes", body)
    return {"track": track, "worker": worker, "binding": binding, "commits": commits, "exact_replays": replays,
            "terminal": {cid.hex(): value for cid, value in terminals.items()}, "personal_notarize": votes,
            "archived_proof_observed_effects": proof_count, "archived_regional_delivery_effects": delivery_count,
            "root_head": head.loc(), "witness_heads": witness_heads}


def check_native(archive, helper_dir=None):
    need(__debug__, "shared NativeProto assertions must be enabled")
    wire, wire_ref = shared_module(archive.pins, "verification/m2-healthy-force/wire.py", "fs04_shared_native_wire")
    proto_file = archive.pins.bound("proto/native.proto", POC / "proto/native.proto")
    proto = wire.NativeProto(proto_file.path)
    tracks = [_track(archive, track, wire, proto) for track in TRACKS]
    votes = [vote for track in tracks for vote in track["personal_notarize"]]
    verification = crypto_gap = None
    if helper_dir is not None:
        try:
            verification = _crypto(archive, helper_dir, votes)
        except (Missing, subprocess.TimeoutExpired) as error:
            crypto_gap = str(error)
    return {"tracks": tracks, "archived_personal_notarize_rows": len(votes),
            "distinct_personal_vote_bytes": len({v["originals"]["vote"]["sha256"] for v in votes}),
            "shared": {"NativeProto,h,wire/only_variants": wire_ref, "native.proto": proto_file.loc()},
            "crypto": verification, "crypto_gap": crypto_gap}


def _crypto(archive, helper_dir, votes):
    pins = archive.pins
    source, binary, recorded = [pins.bound(f"fs01/r2a/crypto-verifier/{name}", helper_dir / name)
                                for name in ("check_votes.rs", "check_votes", "results.jsonl")]
    need(not archive.fixture_only, "pinned crypto helper requires the original verification archive")
    process = subprocess.run([str(binary.path), str(archive.root)], capture_output=True, timeout=15, check=False)
    need(process.returncode == 0 and process.stdout == recorded.raw,
         "cached crypto helper output differs from pinned original", recorded)
    records = {(vote["run"], vote["lane"]): vote for vote in votes}
    offset = 0
    for line in recorded.raw.splitlines(keepends=True):
        row = json_value(line, recorded)
        locator = recorded.loc(offset, len(line))
        offset += len(line)
        vote = records.pop((row["run"], row["lane"]), None)
        need(vote is not None and all(row[k] == vote[k] for k in ("pid", "cid", "signer_index", "tick_us", "epoch", "view", "root_seq"))
             and row["grant_id"] == vote["logical_step"] and row["root_offset"] == vote["originals"]["root"]["byte_offset"]
             and all(row[f"{name}_sha256"] == vote["originals"][name]["sha256"]
                     for name in ("vote", "subject", "attestation", "grant", "ack", "namespace", "registry"))
             and (row["correct_namespace"], row["other_cid_namespace"], row["altered_subject"]) == ("verified", "rejected", "rejected"),
             "shared Notarize verification result does not bind original vote/namespace/controls", locator)
        vote["crypto_result"] = locator
    need(not records, "shared Notarize verification omitted an original vote", recorded)
    return {"source": source.loc(), "binary": binary.loc(), "output": recorded.loc(), "seed": 42,
            "checks": ["correct namespace", "wrong cid namespace", "altered subject", "registry PoP"]}
