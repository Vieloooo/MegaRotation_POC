"""Decoders and source-based replay for v1 evidence wired by the runner."""

from collections import defaultdict
from dataclasses import dataclass
from importlib.util import module_from_spec, spec_from_file_location
import struct
import subprocess
import sys

from archive import HERE, REPO, decode, digest, l1_position, position, uint
from d_inputs import advance as advance_d, authenticate, read_events as read_d_inputs
from prefixes import d_rows, hex_value, l1_records
from rules import CONTROL_DELAY, DRIVER_READER, D_READERS, G_READERS, SIGNERS, cut_position

VERIFICATION = HERE.parent


def load_codec(name, subpath):
    spec = spec_from_file_location(name, VERIFICATION / subpath)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


WIRE = load_codec("rs05_public_wire", "m1-gfr-replay/wire.py")
NATIVE = load_codec("rs05_native_wire", "m2-healthy-force/wire.py")
PROTO = NATIVE.NativeProto(REPO / "poc/proto/native.proto")


@dataclass
class Derived:
    block: int
    tick_us: int
    event_seq: int
    source: dict
    by_height: dict
    controls: list
    resumes: list
    batches: list
    committee: list


def pelg(data, label):
    """Use the public codec's framing and retain RESUME descriptor bytes."""
    reader = WIRE.Reader(data, label, "little")
    reader.expect(b"PELG\x01\x00")
    source = reader.frame(256).decode("ascii")
    q, key_us, proposal_us = (reader.uint(8) for _ in range(3))
    live = reader.uint(1)
    reader.check(bool(source) and live in (0, 1), "invalid finalized publication header")
    finalized_us = reader.uint(8)
    reader.check(finalized_us >= proposal_us, "finalization before proposal")
    objects, messages = [], []
    for index in range(reader.count(1024)):
        reader.check(reader.uint(4) == 0x47465201, "unexpected publication codec")
        message = reader.frame(65_536)
        messages.append(digest(message))
        obj = WIRE.Reader(message, label)
        obj.expect(b"GFRP\x00\x01")
        tag = obj.uint(1)
        obj.check(tag in (0, 1), "unknown publication message")
        if tag == 0:
            body = obj.frame(65_536)
            objects.append(("body", WIRE.decode_physical(body, label)["physical"], digest(body), index))
        else:
            descriptor, target, proof = obj.frame(16_384), obj.digest(), obj.frame(32_768)
            objects.append(("proof", target, digest(descriptor), digest(proof), index))
        obj.finish(None)
    reader.check(live or not objects, "frozen-timestamp block contains publication objects")
    return reader.finish(dict(source=source, q=q, key_us=key_us, finalized_us=finalized_us,
                              proposal_us=proposal_us, live=bool(live), objects=objects, message_sha256=messages))


def h3rs(raw, label):
    reader = WIRE.Reader(raw, label)
    reader.expect(b"H3RS\x00\x01")
    descriptor, target, proof = reader.frame(16_384), reader.frame(186), reader.frame(32_768)
    chain = [reader.frame(186) for _ in range(reader.count(10))]
    reader.check(bool(chain) and chain[-1] == target, "H3RS ancestry endpoint")
    source_tag = reader.uint(1)
    reader.check(source_tag in (0, 1, 2), "H3RS anchor evidence kind")
    source = reader.frame((34, 66, 26)[source_tag])
    reader.check(len(source) == (34, 66, 26)[source_tag], "H3RS anchor evidence extent")
    for _ in range(reader.count(16)):
        reader.frame(4096)
    reader.finish(None)
    return descriptor, target, proof, chain


def final_child(executable, pinned_digest, inputs):
    path = executable.resolve(strict=True)
    if digest(path.read_bytes()) != pinned_digest:
        raise ValueError("Final verifier executable digest mismatch")
    command = [str(path), *(str(blob.path) for blob in inputs.values())]
    result = subprocess.run(command, capture_output=True, check=False, timeout=30)
    value = decode(result.stdout)
    if (value["version"] != "fs04-final-crypto-v1"
            or value["input_sha256"] != {key: blob.sha256 for key, blob in inputs.items()}
            or type(value["crypto_valid"]) is not bool
            or result.returncode != int(not value["crypto_valid"])):
        raise ValueError("Final verifier report does not bind all original inputs")
    return value


def ack_effects(events, archive, manifest, results):
    """Read native output only from original Grant/Ack with matching durable root."""
    if not __debug__:
        raise ValueError("native codec requires Python assertions")
    grants, roots, effects = {}, {}, {}
    samples, stopped, signatures = {}, set(), {}
    for event in events:
        kind = event.row["kind"]
        if event.raw is None or event.row["outcome"] != "COMMITTED" or kind not in {"native_grant", "native_ack"}:
            continue
        try:
            obj = PROTO.decode("Grant" if kind == "native_grant" else "Ack", event.raw.raw)
            binding = obj["binding"]
            pid = binding["worker_id"]
            if (not 0 <= pid < 15 or binding["schema_version"] != 1 or binding["member_id"] != pid % 5
                    or bytes(binding["run_id"]).hex() != event.row["run_id"] or binding["incarnation"] < 1):
                raise ValueError("native worker/run identity differs")
            key = pid, binding["incarnation"], obj["event_id"], obj["logical_step_id"]
            if kind == "native_grant":
                if bytes(obj["grant_hash"]) != NATIVE.h("I1b/fresh-grant/v1", NATIVE.only_variants(event.raw.raw, {8})):
                    raise ValueError("Grant digest does not bind its wire bytes")
                grants[key] = obj, event.raw.loc()
                continue
            if key not in grants:
                raise FileNotFoundError("matching original native Grant")
            grant, grant_source = grants[key]
            if (grant["grant_hash"] != obj["grant_hash"] or grant["binding"] != binding
                    or obj["status"] not in (1, 2) or obj["recovery_receipt"] is not None
                    or bytes(obj["logical_ack_hash"]) != NATIVE.h(
                        "I1b/fresh-ack/v1", NATIVE.only_variants(event.raw.raw, {11, 12}))):
                raise ValueError("Ack wire binding differs")
            identity = pid, bytes(binding["config_hash"])
            if identity not in roots:
                root_ref = manifest.get("native_roots", {}).get(str(pid))
                if root_ref is None:
                    raise FileNotFoundError("sealed durable root-step and head")
                root = archive.ref(root_ref["body"])
                head = archive.ref(root_ref["head"])
                if head.path != root.path.with_name(root.path.name + ".head"):
                    raise ValueError("root-step head locator differs")
                data = {
                    2: bytes(binding["run_id"]), 3: bytes(binding["config_hash"]), 4: pid,
                }
                roots[identity] = {seq: (checksum, row) for seq, checksum, row in
                                   NATIVE.journal(root.path, b"I1SHEAD1", "root-step", data)}
            seq = obj["durable_step_sequence"]
            if seq not in roots[identity]:
                raise FileNotFoundError(f"durable root-step record {seq}")
            checksum, disk = roots[identity][seq]
            persisted_ack = {**obj, "durable_step_hash": []}
            if (checksum != bytes(obj["durable_step_hash"]) or disk["grant"] != grant
                    or {"recovery_receipt": None, **disk["ack"]} != persisted_ack):
                raise ValueError("durable root-step does not bind original Grant/Ack")
            at = grant["tick_us"]
            step_input = grant["input"]["kind"]
            if "Sample" in step_input:
                samples[pid] = step_input["Sample"]
            for record in obj["effects"]:
                name, value = next(iter(record["kind"].items()))
                cid = bytes(value.get("cid", []))
                if name == "Lifecycle" and value["event"] == "terminated":
                    stopped.add((pid, cid))
                if name == "Sign" and value["action"] in (1, 2):
                    sample = samples.get(pid)
                    if sample is None:
                        raise FileNotFoundError("original Clock Sample Grant for signing worker")
                    local = value["local_time_us"]
                    if ((pid, cid) in stopped or value["grant_id"] != grant["logical_step_id"]
                            or value["tick_us"] != at or local >= value["local_stop_us"]
                            or abs(local - at) > 1_000 or local != sample["node_time_at_as_of_us"] + at - sample["as_of_tick_us"]
                            or value["lease_end_tick_us"] != sample["lease_end_tick_us"]
                            or at >= value["lease_end_tick_us"] or value["sample_sequence"] != sample["sequence"]):
                        raise ValueError("signature creation exceeds grant/lease/terminal boundary")
                    signature_key = pid, cid, value["view"], value["kind"]
                    content = bytes(value["subject_bytes"]), bytes(value["attestation_bytes"])
                    if not content[1] or (value["action"] == 1 and signature_key in signatures):
                        raise ValueError("duplicate creation or empty signature")
                    if value["action"] == 2:
                        if signature_key not in signatures:
                            raise FileNotFoundError("created signature for cache hit")
                        if signatures[signature_key][0] != content:
                            raise ValueError("signature cache hit differs from prior signature")
                    signatures.setdefault(signature_key, (content, event.row["seq"], at))
            effects[event.raw.sha256] = (event.row["seq"], [record["kind"] for record in obj["effects"]])
            for record in obj["effects"]:
                lifecycle = record["kind"].get("Lifecycle")
                if lifecycle and lifecycle["event"] == "prepared" and obj["status"] == 1:
                    cid = hex_value(lifecycle["cid"])
                    results.native_prepared.setdefault((cid,pid), {
                        "tick_us":at, "seq":event.row["seq"], "logical_step":grant["logical_step_id"],
                        "durable_hash":hex_value(obj["durable_step_hash"]), "original":event.raw.loc(),
                    })
                if lifecycle and lifecycle["event"] == "started":
                    cid = bytes(lifecycle["cid"]).hex()
                    start = step_input.get("Start")
                    if (obj["status"] != 1 or start is None or hex_value(start["cid"]) != cid):
                        raise ValueError("native started effect is not an accepted same-CID Start Grant")
                    results.native_enter[cid].setdefault(pid, {
                        "tick_us":at, "seq":event.row["seq"], "original":event.raw.loc(),
                        "event":event.location, "grant":grant_source, "logical_step":grant["logical_step_id"],
                        "durable_step":seq, "durable_hash":hex_value(obj["durable_step_hash"]),
                        "genesis_digest":hex_value(start["genesis_digest"]), "epoch":start["epoch"],
                        "native_config_hash":hex_value(start["native_config_hash"]),
                    })
            results.ok(event, "Final/durable-ack", "regional")
        except FileNotFoundError as error:
            results.add(event, "INCONCLUSIVE", "Final/durable-ack", "regional", "controlled native output",
                        "bound Grant/Ack and durable root record", str(error), event.raw)
        except (AssertionError, KeyError, TypeError, ValueError, struct.error) as error:
            results.add(event, "FAIL", "Final/durable-ack", "regional", "controlled native output",
                        "bound Grant/Ack and durable root record", str(error), event.raw)
    return effects, signatures


def public_inputs(events, results):
    parsed, canonical = {}, {}
    for event in events:
        if event.raw is None or not event.raw.raw.startswith(b"PELG"):
            continue
        try:
            block = parsed.get(event.raw.sha256)
            if block is None:
                block = pelg(event.raw.raw, event.raw.relative)
                parsed[event.raw.sha256] = block
            identity = block["source"], block["q"]
            old = canonical.setdefault(identity, event.raw.sha256)
            if old != event.raw.sha256 or event.tick < block["finalized_us"]:
                raise ValueError("conflicting PELG bytes or delivery before finalization")
        except ValueError as error:
            results.add(event, "FAIL", "G/espresso-original", "espresso", "finalized public input",
                        "one finalized PELG object per source/q", str(error), event.raw)
    return parsed


def final_and_public(events, results, public, archive, profile, materials, manifest, helper):
    """Join exact Final bytes to their first complete public position per reader."""
    witnesses, verified_bodies = {}, {}
    effects, signatures = ack_effects(events, archive, manifest, results)
    observed_proofs, delivered = defaultdict(set), defaultdict(set)
    args = manifest.get("final_inputs")
    for event in events:
        if event.raw is not None and event.raw.sha256 in effects:
            for record in effects[event.raw.sha256][1]:
                if "Proof" in record:
                    datum = record["Proof"]
                    observed_proofs[bytes(datum["cid"]).hex()].add((
                        bytes(datum["payload_digest"]).hex(), digest(bytes(datum["finalization_bytes"]))))
                if "Delivered" in record:
                    datum = record["Delivered"]
                    delivered[bytes(datum["cid"]).hex()].add((
                        bytes(datum["digest"]).hex(), digest(bytes(datum["block_bytes"]))))
        if event.row["kind"] != "regional_result" or event.raw is None:
            continue
        if event.ack is None:
            results.add(event, "INCONCLUSIVE", "Final/ack", "regional", "controlled publication",
                        "committed Ack original", None, event.raw)
        if args is None or helper is None:
            results.add(event, "INCONCLUSIVE", "Final/crypto", "regional", "native Final",
                        "pinned verifier and original registry/config package materials", None, event.raw)
            continue
        try:
            desc, body, proof, chain = h3rs(event.raw.raw, event.raw.relative)
            target = WIRE.decode_physical(body, event.raw.relative)
            inputs = {"registry": materials["registry"], "config": materials["public_config"],
                      "result": event.raw, "package_registry": archive.ref(args["package_registry"]),
                      "package_config": archive.ref(args["package_config"])}
            checked = final_child(*helper, inputs)
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            results.add(event, "INCONCLUSIVE", "Final/crypto", "regional", "native Final",
                        "independent verifier bound to original bytes", str(error), event.raw)
            continue
        if not checked["crypto_valid"]:
            results.add(event, "FAIL", "Final/crypto", "regional", "native Final signature",
                        "valid canonical 4/5 Final", checked["reason"], event.raw)
            continue
        context = checked["context"]
        if profile["config_ref"] != context["config_ref"]:
            results.add(event, "FAIL", "Final/config", "regional", "bound native configuration",
                        profile["config_ref"], context["config_ref"], event.raw)
            continue
        key = target["physical"], digest(desc), digest(proof)
        ancestry = [(WIRE.decode_physical(b, event.raw.relative)["physical"], digest(b)) for b in chain]
        results.ok(event, "Final/crypto", "regional")
        cid = context["cid"]
        releasing = effects.get(event.ack.sha256) if event.ack else None
        if (releasing is None or releasing[0] >= event.row["seq"]
                or (key[0], key[2]) not in observed_proofs[cid] or not set(ancestry) <= delivered[cid]):
            results.add(event, "INCONCLUSIVE", "Final/effects", "regional", "proof/body/ancestor durable origins",
                        "releasing Ack and same-cid original proof and body effects", None, event.raw)
            continue
        cursor = 0
        for field in ("epoch", "view", "parent_view"):
            number, cursor = NATIVE.varint(proof, cursor)
            if number != context[field]:
                raise ValueError("verified proposal prefix differs from native round")
        subject = proof[:cursor + 32]
        backed = True
        for signer in context["signer_pids"]:
            signed = signatures.get((signer, bytes.fromhex(cid), context["view"], 3))
            if signed is None or signed[1] >= event.row["seq"]:
                backed = False
                results.add(event, "INCONCLUSIVE", "Final/sign-audit", "regional", "finalize vote source",
                            {"pid": signer, "view": context["view"]}, None, event.raw)
            elif signed[0][0] != subject:
                backed = False
                results.add(event, "FAIL", "Final/sign-audit", "regional", "finalize vote subject",
                            subject.hex(), signed[0][0].hex(), event.raw)
        if backed:
            witnesses[key] = ancestry
            results.native_finals.setdefault((cid, target["physical"]), {
                "seq":event.row["seq"], "tick_us":event.tick, "source":event.raw.loc(),
                "signers":[{"pid":pid, "sign_seq":signatures[pid,bytes.fromhex(cid),context["view"],3][1],
                            "sign_tick_us":signatures[pid,bytes.fromhex(cid),context["view"],3][2]}
                           for pid in context["signer_pids"]],
            })
            for b in chain:
                physical = WIRE.decode_physical(b, event.raw.relative)
                verified_bodies[cid, physical["physical"]] = physical, desc, event
            results.ok(event, "Final/effects", "regional")

    bodies, proofs, first, buffered = (defaultdict(dict) for _ in range(4))
    next_q = defaultdict(int)
    for event in events:
        if event.reader not in G_READERS | SIGNERS:
            continue
        reader = event.reader
        if event.raw is not None and event.raw.sha256 in public and event.row["outcome"] == "COMMITTED":
            block = public[event.raw.sha256]
            q, source = block["q"], block["source"]
            lane = reader, source
            if q >= next_q[lane]:
                buffered[lane].setdefault(q, block)
            while next_q[lane] in buffered[lane]:
                q = next_q[lane]
                block = buffered[lane].pop(q)
                next_q[lane] += 1
                for kind, *values in block["objects"]:
                    identity, index = tuple(values[:-1]), values[-1]
                    if kind == "body":
                        bodies[reader].setdefault(identity, (q, index))
                    elif identity in witnesses:
                        proofs[reader].setdefault(identity, (q, index))
                for identity, proof_pos in proofs[reader].items():
                    if all(body in bodies[reader] for body in witnesses[identity]):
                        bound = max(proof_pos, *(bodies[reader][body] for body in witnesses[identity]))
                        target = identity[0]
                        if target not in first[reader] or bound < first[reader][target][0]:
                            first[reader][target] = (bound, block["key_us"], block["finalized_us"])
        if event.row["kind"] == "g_append" and event.outcome is not None:
            value = decode(event.outcome.raw)
            physical = hex_value(value["physical_hash"])
            if physical not in first[reader]:
                results.add(event, "INCONCLUSIVE", "G/first-complete", "g", "v10 GFR §4.2",
                            "verified proof and all physical ancestors in this prefix", None, event.outcome)
            elif value["first_complete_q"] != first[reader][physical][0][0]:
                results.add(event, "FAIL", "G/first-complete", "g", "v10 GFR §4.2",
                            first[reader][physical][0][0], value["first_complete_q"], event.outcome)
            else:
                cid = hex_value(value["cid"])
                original = verified_bodies.get((cid, physical))
                if original is None:
                    results.add(event, "FAIL", "G/selected-cid", "g", "same native certificate CID",
                                cid, physical, event.outcome)
                    continue
                results.g_witnesses.append((event, original, first[reader][physical]))
                results.ok(event, "G/first-complete", "g")


def replay_d(events, results, archive, profile, materials, manifest):
    indexes = {key: defaultdict(dict) for key in ("da", "l1", "delivered_l1")}
    readers = D_READERS | SIGNERS
    regional_bytes = {event.raw.sha256 for event in events if event.raw is not None and
                      event.row["kind"] in ("g_append", "g_commit", "regional_result")}
    isolated = []
    for event in events:
        if event.reader not in readers or event.raw is None or event.row["outcome"] not in {"COMMITTED", "WAIT"}:
            continue
        if event.row["kind"] in ("d_l1_prefix", "d_da") and (event.raw.sha256 in regional_bytes
                or event.raw.raw.startswith((b"H3RS", b"PELG"))):
            results.add(event, "FAIL", "D/source", "d", "L1/DA input isolation",
                        "raw receipt prefix or DA commitment opening", "G/region/Espresso bytes", event.raw)
        else:
            isolated.append(event)
    arguments = manifest.get("derivation_inputs")
    if arguments is None:
        return
    for directory in ("m4-resume", "m2-healthy-force", "anvil-l1", "m3-auto-force",
                      "batch-services", "derivation"):
        sys.path.append(str(VERIFICATION / directory))
    import check_cut
    from derive_oracle import Derive, genesis_from_bytes
    from independent_codec import keccak256
    from independent_reference import state_bytes
    from receipt_checker import q

    authority = archive.ref(arguments["committee_artifact"])
    genesis_blob = archive.ref(arguments["genesis"])
    config = WIRE.decode_config(materials["public_config"].raw, materials["public_config"].relative)
    if profile["config_ref"] != config["ref"]:
        raise ValueError("scenario profile does not bind the raw D configuration")
    if WIRE.domain_hash("PoC/DepFixture/v1", materials["dep"].raw) != config["dep_fixture_hash"]:
        raise ValueError("config/DEP commitment differs")
    genesis = genesis_from_bytes(genesis_blob.raw, WIRE)
    genesis_state = genesis["state"]
    meta = [genesis_state["metadata"][key] for key in ("height", "timestamp_us", "origin")]
    if (bytes(genesis["native_hash"]).hex() != config["genesis_native_hash"]
            or genesis_state["metadata"] != {k: config["genesis"][k] for k in (
                "height", "timestamp_us", "origin")}
            or bytes(genesis["anchor"]["block"]["block_id"]).hex() != config["genesis"]["physical"]
            or WIRE.domain_hash("PoC/ExecutionState/v1", state_bytes(meta, genesis_state["accounts"]))
                != config["genesis_state_root"]):
        raise ValueError("genesis differs from public configuration")
    credits = WIRE.decode_dep(materials["dep"].raw, materials["dep"].relative)
    audited, verified_receipts = None, None
    if arguments.get("l1_bundle") and arguments.get("driver_trace"):
        from check_l1 import audit
        canonical = decode(archive.ref(arguments["l1_bundle"]).raw)
        driver_trace = decode(archive.ref(arguments["driver_trace"]).raw)
        audited = audit(canonical, driver_trace)
        verified_receipts = authenticate(canonical, authority.path)
        results.l1_batch_context = canonical, driver_trace, verified_receipts[2]
        results.l1_send_ticks = audited["submit_us"]
        results.l1_finalized = audited["finalized_us"]
        results.l1_mined = audited["mine_us"]
        results.l1_read = audited["read_us"]
        results.l1_control_sends = control_sends(canonical["config"], driver_trace)
        receipts_by_tx = {row["transactionHash"].lower(): row for row in canonical["receipts"]}
        for step in driver_trace:
            command = step.get("command", {})
            if command.get("op") == "submit":
                data = bytes.fromhex(command["raw"].removeprefix("0x"))
                tx_hash = "0x" + keccak256(data).hex()
                if tx_hash in audited["submit_us"]:
                    results.l1_raw_tx[tx_hash] = digest(data)
    for event in isolated:
        reader, kind = event.reader, event.row["kind"]
        if kind == "d_da":
            commitment = "0x" + keccak256(event.raw.raw).hex()
            indexes["da"][reader][commitment] = event.raw.relative
        elif kind == "d_l1_prefix":
            indexes["l1"][reader] = event.raw
        elif kind == "d_l1_block":
            indexes["delivered_l1"][reader][event.raw.sha256] = event
        elif kind == "d_snapshot" and event.outcome is not None:
            snapshot = decode(event.outcome.raw)
            is_chained = {"genesis", "previous", "reader", "rows"} <= snapshot.keys()
            original = event.outcome if is_chained else indexes["l1"].get(reader)
            if original is None:
                results.add(event, "INCONCLUSIVE", "D/inputs", "d", "independent derivation",
                            f"{reader} original finalized L1 prefix", None, event.outcome)
                continue
            try:
                if is_chained:
                    if audited is None:
                        raise FileNotFoundError("canonical RPC bundle and original driver trace")
                    blocks, receipts = l1_records(archive, event.row["raw_ref"], reader,
                                                  indexes["delivered_l1"][reader])
                    bundle = {**canonical, "blocks": blocks, "receipts": receipts,
                              "historicalCursorReads": []}
                    _, claimed = d_rows(archive, event.row["outcome_ref"], reader, genesis)
                else:
                    bundle = decode(original.raw)
                    claimed = snapshot["blocks"]
                if bundle["config"]["configRef"].lower().removeprefix("0x") != config["ref"]:
                    raise ValueError("receipt bundle public configuration differs")
                if audited is not None:
                    expected_blocks = canonical["blocks"][:len(bundle["blocks"])]
                    txs = {tx["hash"].lower() for block in expected_blocks for tx in block["transactions"]}
                    expected_receipts = {r["transactionHash"].lower(): r for r in canonical["receipts"]
                                         if r["transactionHash"].lower() in txs}
                    actual_receipts = {r["transactionHash"].lower(): r for r in bundle["receipts"]}
                    if bundle["blocks"] != expected_blocks or expected_receipts != actual_receipts:
                        raise ValueError("reader RPC originals differ from the canonical driver history")
                committee, ledger, headers, work = read_d_inputs(
                    bundle, authority.path, indexes["da"][reader], archive, verified_receipts)
                if len(committee.members) != 3 or committee.threshold != 2:
                    raise ValueError("expected the frozen 2-of-3 committee")
                timestamps = {height: q(header["timestamp"]) * 1_000_000 for height, header in headers.items()}
                complete = max(timestamps)
                if audited is not None:
                    delivered = audited["read_us"].get(DRIVER_READER[reader], {})
                    if any(height != 0 and (height not in delivered or delivered[height] > event.tick
                           or header != canonical["blocks"][height]) for height, header in headers.items()):
                        raise ValueError("claimed L1 view crosses its original delivery frontier")
                model = Derive(config, genesis, credits, timestamps, profile["sequence_window_blocks"])
                batches, resumes, waiting = advance_d(model, complete, work)
            except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
                results.add(event, "INCONCLUSIVE", "D/inputs", "d", "independent derivation",
                            f"{reader} complete authenticated inputs with opened DA", str(error), original)
                continue
            declared = model.complete if is_chained else snapshot["through_block"]
            if waiting:
                reported = event.row["l1_position"]
                # A producer may commit a snapshot of the unchanged derived prefix
                # while its original input is blocked. An explicit WAIT has a position.
                if reported is not None and l1_position(reported) != waiting[0]:
                    results.add(event, "FAIL", "D/accepted-da-wait", "d", "unresolved DA blocks exact cursor position",
                                waiting, {"outcome": event.row["outcome"], "position": reported}, original)
                    continue
            if len(claimed) != len(model.blocks) or declared != model.complete:
                results.add(event, "FAIL", "D/frontier", "d", "derived prefix at complete L1 block",
                            {"blocks": len(model.blocks), "through_block": model.complete},
                            {"blocks": len(claimed), "through_block": declared}, event.outcome)
                continue
            for item, expected in zip(claimed, model.blocks, strict=True):
                try:
                    check_cut.verify_item(item, expected)
                except (KeyError, ValueError, TypeError) as error:
                    results.add(event, "FAIL", "D/native-row", "d", "independent per-height execution",
                                {"height": expected["metadata"][0], "native_hash": expected["native_hash"],
                                 "origin": expected["metadata"][2]}, str(error), event.outcome)
                    break
            else:
                results.ok(event, "D/native-row", "d")
                if waiting and event.row["outcome"] == "WAIT" and reported is not None:
                    results.ok(event, "D/accepted-da-wait", "d")
                if audited is not None:
                    verified = Derived(model.complete, event.tick, event.row["seq"], original.loc(),
                                       {row["metadata"][0]: row for row in model.blocks},
                                       [r for r in ledger["events"] if r["kind"] in ("ResumeRecorded", "ForceRecorded")],
                                       resumes, batches, [bytes(m).hex() for m in committee.members])
                    results.d_frontiers[reader] = verified
                    results.d_history[reader].append(verified)
            for resume in resumes:
                prefix = model.cuts[resume.position]
                anchor = prefix[resume.target - genesis["state"]["metadata"]["height"] - 1]
                evidence = (resume.target, anchor["metadata"][2], anchor["native_hash"], anchor["post_state_root"])
                results.derived_anchors[reader, resume.position] = evidence
                if audited is not None and results.d_frontiers.get(reader) is not None and (
                        results.d_frontiers[reader].event_seq == event.row["seq"]):
                    results.d_cuts.setdefault((reader, resume.position), (event.row["seq"], anchor, resume))
                    results.d_cut_sources.setdefault((reader, resume.position), (
                        prefix, genesis, receipts_by_tx[resume.tx_hash], config["ref"],
                        profile["sequence_window_blocks"]))
            for cut in snapshot.get("cuts", []):
                position = cut_position(cut)
                resume = next((row for row in resumes if row.position == position), None)
                if resume is None or resume.set_position != cut_position_of_set(cut):
                    results.add(event, "FAIL", "T10/D-cut", "d", "paired original control/log position",
                                "ResumeRecorded and its exact marker", cut, event.outcome)
                    continue
                expected = results.derived_anchors[reader, resume.position]
                actual = (cut["target_height"], cut["actual_origin"], cut["native_hash"], cut["post_state_root"])
                if actual != expected:
                    results.add(event, "FAIL", "T10/D-cut", "d", "independent positioned D anchor",
                                expected, actual, event.outcome)
                else:
                    results.ok(event, "T10/D-cut", "d")


def cut_position_of_set(cut):
    marker = cut["cursor_set"]
    return marker["block"], marker["tx"], marker["log"]


def control_sends(config, trace):
    """Recognize actual writes even when no matching Hub release or mined receipt exists."""
    from check_m2_driver_and_crash import decode_rlp, transaction
    from receipt_checker import SELECTORS

    authority = bytes.fromhex(config["authority"].removeprefix("0x"))
    sends = {}
    for row in trace:
        command = row.get("command", {})
        if command.get("op") != "submit":
            continue
        encoded = bytes.fromhex(command["raw"].removeprefix("0x"))
        fields, end = decode_rlp(encoded)
        if end != len(encoded) or not isinstance(fields, list) or len(fields) != 9 or fields[3] != authority:
            continue
        control = SELECTORS.get(fields[5][:4])
        if control not in {"submitResume", "submitForce"}:
            continue
        if not any(item["request"]["method"] == "eth_sendRawTransaction"
                   and item["request"]["params"] == [command["raw"]] for item in row["rpc"]):
            continue
        tx = transaction(command["raw"], config["chainId"], config["submitter"])
        sends.setdefault(tx["hash"], {"command_id":command["id"], "tick_us":row["reply"]["reference_us"],
                                      "nonce":tx["nonce"], "control":control, "raw_sha256":digest(encoded)})
    return sends


def g_cut_projection(archive, event):
    """Bind the producer's nested cut witness to its original G commit."""
    outcome = decode(event.outcome.raw)
    if "cut" not in outcome:
        return outcome, None
    witness = outcome["cut"]
    cut_file = archive.ref(witness["cut_ref"])
    cut = decode(cut_file.raw)
    raw = decode(event.raw.raw)
    reset = [effect for effect in raw["effects"] if effect["kind"] == "reset"]
    anchor = cut["target_anchor"]
    metadata = anchor["anchor"]["block"]
    resume = l1_position(cut["resume_position"])
    source = {"gfr_a": "d_a", "gfr_b": "d_b"}[event.reader]
    cut_digest = WIRE.domain_hash("PoC/Derivation/ResumeCutCheckpoint/v1", cut_file.raw)
    ticks = [witness[key]["delivered_tick_us"] for key in ("produced", "delivered", "verified")]
    if (witness["source_reader"] != source or outcome["applied"] != event.row["delivery"]
            or not all(uint(tick) for tick in ticks) or ticks != sorted(ticks) or ticks[-1] > event.tick
            or raw["reader"] != event.reader or position(raw["position"]) != event.position
            or len(reset) != 1 or reset[0]["cut_ref"] != witness["cut_ref"]
            or any(l1_position(value) != resume for value in (event.row["l1_position"],
                                                             outcome["l1_position"], reset[0]["resume_position"]))
            or any(hex_value(value) != cut_digest for value in (outcome["cut_digest"], reset[0]["cut_digest"]))
            or any(height != metadata["height"] for height in
                   (cut["target_height"], outcome["target_height"], reset[0]["target_height"]))
            or hex_value(anchor["native_hash"]) != hex_value(outcome["native_hash"])):
        raise ValueError("named G apply and cut identity or delivery chain differ")
    evidence = cut["evidence"]
    return {
        "position": cut["resume_position"], "cursor_set": cut["cursor_set_position"],
        "cursor_set_rpc_log_index": evidence["cursor_set_rpc_log_index"],
        "resume_rpc_log_index": evidence["resume_rpc_log_index"], "target_height": cut["target_height"],
        "actual_origin": metadata["origin"], "native_hash": hex_value(outcome["native_hash"]),
        "post_state_root": hex_value(outcome["post_state_root"]),
    }, cut


def positioned_g(events, results, profile, archive):
    for event in events:
        if (event.row["kind"] not in {"gfr_resume", "g_replace"}
                or event.position is None or event.position[1] != "resume" or event.outcome is None
                or event.reader not in G_READERS or event.row["outcome"] != "COMMITTED"):
            continue
        try:
            cut, checkpoint = g_cut_projection(archive, event)
            seen = cut_position(cut)
            key, _, position = event.position
            required_key = position[0] * 2_000_000 + CONTROL_DELAY
            if seen != position or key != required_key:
                raise ValueError("G cut identity or act differs from including L1 position")
            height = cut["target_height"]
            next_expire = (11 + height) * 1_000_000 + profile["expire_us"]
            session_end = (21 + height) * 1_000_000 + profile["session_end_grace_us"]
            if min(next_expire, session_end) < key:
                if checkpoint is not None:
                    lifecycle = [kind for row in decode(event.raw.raw)["events"] for kind in row["body"]]
                    required = ("BranchClosed", "Resumed", "SessionClosed")
                    if ("SessionAssigned" in lifecycle or any(lifecycle.count(kind) != 1 for kind in required)
                            or [kind for kind in lifecycle if kind in required] != list(required)):
                        raise ValueError("strictly expired RESUME must align and close without Assign")
                elif "tail" in cut and cut["tail"] != "HALT":
                    raise ValueError("strictly expired RESUME must align and HALT")
        except (OSError, KeyError, AttributeError) as error:
            results.add(event, "INCONCLUSIVE", "T10/G-cut", "g", "original cut or G record",
                        event.position, str(error), event.outcome)
        except (ValueError, TypeError) as error:
            results.add(event, "FAIL", "T10/G-cut", "g", "position-bound cut and actual act",
                        event.position, str(error), event.outcome)
        else:
            results.ok(event, "T10/G-cut", "g")


def compare_g_anchors(events, results, archive):
    deliveries = {
        (event.row["kind"], event.reader, event.row["delivery"]["event_id"]): event
        for event in events if event.row["kind"] in {"d_cut", "g_cut_delivery"}
    }
    for event in events:
        if (event.reader not in G_READERS or event.row["kind"] not in {"gfr_resume", "g_replace"}
                or event.position is None or event.position[1] != "resume"
                or event.outcome is None or event.row["outcome"] != "COMMITTED"):
            continue
        reader = {"gfr_a": "d_a", "gfr_b": "d_b"}[event.reader]
        key = reader, event.position[2]
        try:
            cut, checkpoint = g_cut_projection(archive, event)
            wanted = results.derived_anchors.get(key)
            if wanted is None:
                raise FileNotFoundError(f"{reader} independently replayed anchor at matching L1 position")
            if checkpoint is not None:
                if key not in results.d_cut_sources:
                    raise FileNotFoundError(f"{reader} authenticated positioned checkpoint and paired receipt")
                verify_g_cut_sources(archive, event, cut, checkpoint, results, key, deliveries)
            seen = (cut["target_height"], cut["actual_origin"], cut["native_hash"], cut["post_state_root"])
            if seen != wanted:
                raise ValueError(f"expected replayed D anchor {wanted}, saw {seen}")
        except (OSError, KeyError, AttributeError) as error:
            results.add(event, "INCONCLUSIVE", "T10/G-executed-anchor", "g", "v10 GFR §4.6",
                        f"{reader} independently replayed anchor at matching L1 position", str(error), event.outcome)
        except (ValueError, TypeError) as error:
            results.add(event, "FAIL", "T10/G-executed-anchor", "g", "v10 GFR §4.6",
                        f"{reader} independently replayed cut and actual anchor", str(error), event.outcome)
        else:
            results.ok(event, "T10/G-executed-anchor", "g")


def verify_g_cut_sources(archive, event, projection, cut, results, key, deliveries):
    import check_cut

    seq, anchor, resume = results.d_cuts[key]
    prefix, genesis, receipt, config, window = results.d_cut_sources[key]
    witness = decode(event.outcome.raw)["cut"]
    preceding = (("d_cut", key[0], "derivation", "produced"),
                 ("g_cut_delivery", event.reader, key[0], "delivered"))
    for kind, reader, producer, stage in preceding:
        delivery = witness[stage]
        row = deliveries.get((kind, reader, delivery["event_id"]))
        if row is None:
            raise FileNotFoundError(f"{reader} original {kind} delivery {delivery['event_id']}")
        if (row.row["delivery"] != delivery or row.row["producer"] != producer
                or row.row["raw_ref"] != witness["cut_ref"] or row.row["seq"] >= event.row["seq"]):
            raise ValueError(f"{reader} {kind} does not reference this actual cut delivery")
    original_receipt = decode(archive.ref(witness["receipt_ref"]).raw)
    evidence = cut["evidence"]
    if (seq > event.row["seq"] or resume.act_us != event.position[0]
            or l1_position(projection["cursor_set"]) != resume.set_position
            or projection["cursor_set_rpc_log_index"] != resume.set_log_index
            or projection["resume_rpc_log_index"] != resume.resume_log_index
            or hex_value(evidence["transaction_hash"]) != hex_value(resume.tx_hash)
            or hex_value(evidence["including_block"]["hash"]) != hex_value(resume.block_hash)
            or evidence["including_block"]["height"] != resume.position[0]
            or hex_value(evidence["request_id"]) != hex_value(resume.rid) or evidence["sequence"] != resume.seq
            or hex_value(evidence["derivation"]["config_ref"]) != config
            or evidence["derivation"]["sequence_window_blocks"] != window
            or original_receipt != receipt or cut["genesis"] != genesis
            or cut["target_anchor"] != check_cut.anchor(anchor) or len(cut["derived_prefix"]) != len(prefix)):
        raise ValueError("actual reset witness differs from named D checkpoint and L1 receipt")
    for claimed, expected in zip(cut["derived_prefix"], prefix, strict=True):
        check_cut.verify_item(claimed, expected)
