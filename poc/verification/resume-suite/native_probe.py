"""Reproduce the independently scoped N4 native handoff probe from raw files."""

import argparse
from collections import defaultdict
from itertools import zip_longest
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from archive import Archive, decode, digest
from components import Difference, Missing, Originals, equal, first_full, public_log
from replay import NATIVE, PROTO, WIRE, final_child, h3rs

VERIFICATION = Path(__file__).resolve().parent.parent


def load_old_oracles():
    import sys

    for name in ("m4-resume", "m2-healthy-force", "anvil-l1", "m3-auto-force",
                 "batch-services", "derivation"):
        path = str(VERIFICATION / name)
        if path not in sys.path:
            sys.path.append(path)


def package_projections(archive, config, genesis, directory):
    """Lossless JSON projections required by the audited BLS helper."""
    original = archive.read("runtime/registry.bin")
    reader = WIRE.canonical(original.raw, original.relative)
    entries = [dict(pid=reader.uint(1), identity_key=list(reader.take(32)),
                    vote_key=list(reader.take(96)), pop=list(reader.take(48)))
               for _ in range(reader.count(15))]
    reader.finish(None)
    equal("15 registered native identities", original.relative, [x["pid"] for x in entries], list(range(15)))
    indices = [0] * 15
    for i in (0, 5, 10):
        for index, member in enumerate(sorted(entries[i:i + 5], key=lambda item: item["identity_key"])):
            indices[member["pid"]] = index
    registr = dict(format="force-registry-v1", registry=dict(entries=entries), signer_index_by_pid=indices)
    projection = {key: list(bytes.fromhex(value)) if isinstance(value, str) else value
                  for key, value in config.items() if key != "ref"}
    projection["genesis"] = genesis["anchor"]
    for name, value in (("registry.json", registr), ("config.json", dict(
            format="force-public-v1", config=projection, genesis=genesis))):
        (directory / name).write_text(json.dumps(value), encoding="utf-8")
    path = Archive(directory)
    return original, path.read("registry.json"), path.read("config.json")


def native_frames(archive, trace):
    blob = archive.read("runtime/frames.bin")
    tape = NATIVE.frames(blob.path)
    source = (row for row in trace if row["kind"] in {"Grant", "AckCommitted"})
    offset, roots, issued, receipts = 9, {}, {}, {}
    proofs, bodies, signs, entered, stopped, samples = defaultdict(set), defaultdict(set), {}, {}, set(), {}
    for frame, row in zip_longest(tape, source):
        if frame is None or row is None:
            raise Missing("native tape or matching committed trace row")
        direction, pid, raw = frame
        tag = "Ack" if direction else "Grant"
        at = {"artifact": blob.relative, "offset": offset, "seq": row["seq"], "tick_us": row["tick_us"]}
        detail = row["detail"]
        pointer = detail["native_frame"]
        equal("native frame role, location and length", at,
              (row["kind"], row["pid"], pointer["path"], pointer["offset"], pointer["length"], pointer["codec"]),
              ("AckCommitted" if direction else "Grant", pid, blob.relative, offset, len(raw),
               "rotation.native.v1/" + tag))
        offset += 9 + len(raw)
        obj = PROTO.decode(tag, raw)
        run = bytes(obj["binding"]["run_id"])
        config = bytes(obj["binding"]["config_hash"])
        key = pid, obj["event_id"], obj["logical_step_id"]
        equal("same worker and logical step", at,
              (obj["binding"]["worker_id"], obj["binding"]["member_id"], key[1], key[2]),
              (pid, pid % 5, pointer["event_id"], detail["logical_step_id"]))
        if not direction:
            equal("raw Grant hash and tick", at, (bytes(obj["grant_hash"]), obj["tick_us"]),
                  (NATIVE.h("I1b/fresh-grant/v1", NATIVE.only_variants(raw, {8})), row["tick_us"]))
            issued[key] = obj
            continue
        grant = issued.pop(key)
        equal("Ack binds raw Gate, logical step and wire hash", at,
              (obj["binding"], obj["grant_hash"], bytes(obj["logical_ack_hash"])),
              (grant["binding"], grant["grant_hash"],
               NATIVE.h("I1b/fresh-ack/v1", NATIVE.only_variants(raw, {11, 12}))))
        if pid not in roots:
            root = archive.read(f"runtime/worker-{pid}/root-step")
            archive.read(f"runtime/worker-{pid}/root-step.head")
            roots[pid] = NATIVE.journal(root.path, b"I1SHEAD1", "root-step", {2: run, 3: config, 4: pid})
        step, checksum, disk = next(roots[pid])
        equal("worker commit exactly stores matching Grant/Ack", at,
              (step, checksum.hex(), disk["grant"], {"recovery_receipt": None, **disk["ack"]}),
              (obj["durable_step_sequence"], bytes(obj["durable_step_hash"]).hex(),
               grant, {**obj, "durable_step_hash": []}))
        equal("Hub acknowledged same durable record", at,
              (detail["root_step"]["record"], bytes(detail["root_hash"])),
              (step, checksum))
        receipts[pid, obj["logical_step_id"], checksum] = row["seq"]
        sample = grant["input"]["kind"].get("Sample")
        if sample is not None:
            samples[pid] = sample
        for effect in obj["effects"]:
            kind, value = next(iter(effect["kind"].items()))
            cid = bytes(value.get("cid", [])).hex()
            if kind == "Proof":
                proofs[cid].add((bytes(value["payload_digest"]).hex(),
                                 digest(bytes(value["finalization_bytes"])), row["seq"]))
            if kind == "Delivered":
                body = bytes(value["block_bytes"])
                equal("durable delivered body digest", at, bytes(value["digest"]).hex(),
                      WIRE.domain_hash("PoC/PhysicalBlock/v1", body))
                bodies[cid].add((digest(body), row["seq"]))
            if kind == "Lifecycle" and value["event"] == "started":
                entered[pid, cid] = (grant["tick_us"], obj["binding"]["incarnation"])
            if kind == "Lifecycle" and value["event"] == "terminated":
                stopped.add((pid, cid))
            if kind == "Sign" and value["action"] in (1, 2):
                sample = samples[pid]
                tick, local = value["tick_us"], value["local_time_us"]
                equal("signed with active cid, granted time and unexpired lease", at,
                      (pid, cid) in entered and (pid, cid) not in stopped
                      and value["grant_id"] == grant["logical_step_id"] and tick == grant["tick_us"]
                      and local == sample["node_time_at_as_of_us"] + tick - sample["as_of_tick_us"]
                      and local < value["local_stop_us"] and abs(local - tick) <= 1_000
                      and tick < sample["lease_end_tick_us"] == value["lease_end_tick_us"]
                      and sample["sequence"] == value["sample_sequence"], True)
                if value["kind"] == 3 and value["action"] == 1:
                    coordinate = pid, cid, value["view"]
                    equal("one created Finalize per signer/view", at, coordinate in signs, False)
                    signs[coordinate] = bytes(value["subject_bytes"]), local, row["seq"], value["signer_index"]
    equal("drained complete controlled native tape", blob.relative, (len(issued), len(roots)), (0, 15))
    for iterator in roots.values():
        equal("no additional worker committed steps", blob.relative, next(iterator, None), None)
    return receipts, proofs, bodies, signs, entered


def native(archive, helper, artifact, artifact_sha):
    load_old_oracles()
    from check_cut import check_positioned_cut
    from check_l1 import audit
    from derive_oracle import Derive, genesis_from_bytes
    from independent_reference import execute
    from verified_inputs import project

    artifact_blob = Archive(artifact.parent).read(artifact.name)
    equal("pinned compiled committee Authority", str(artifact), artifact_blob.sha256, artifact_sha)
    registry_path = archive.read("revision.txt")
    config_blob = archive.read("runtime/config.bin")
    config = WIRE.decode_config(config_blob.raw, config_blob.relative)
    genesis = genesis_from_bytes(archive.read("runtime/genesis.bin").raw, WIRE)
    dep = archive.read("runtime/dep.bin")
    equal("bound DEP", dep.relative, WIRE.domain_hash("PoC/DepFixture/v1", dep.raw), config["dep_fixture_hash"])
    credits = WIRE.decode_dep(dep.raw, dep.relative)
    bundle = decode(archive.read("runtime/l1/raw-rpc-bundle.json").raw)
    driver_cfg = decode(archive.read("runtime/l1/driver-config.json").raw)
    stages = audit(bundle, decode(archive.read("runtime/l1/driver-trace.json").raw))
    da_index = {Path(body.relative).stem: body.relative for body in archive.glob("runtime/derivation/da/0x*.bin")}
    committee, _, l1, batches, resumes = project(bundle, artifact, da_index, archive.root)
    equal("one b9 2-of-3 authorized native cut", "runtime/l1/raw-rpc-bundle.json",
          (committee.threshold, len(committee.members), [(r.position, r.set_position, r.target) for r in resumes]),
          (2, 3, [((9, 0, 1), (9, 0, 0), 20)]))
    resume = resumes[0]
    times = {b: int(l1[b]["timestamp"], 16) * 1_000_000 for b in range(10)}
    prefix, cuts = None, []
    for reader in ("A", "B"):
        if 9 not in stages["read_us"][reader]:
            raise Missing(f"original b9 driver read for {reader}")
        model = Derive(config, genesis, credits, times, 4).advance(9, batches, resumes)
        prefix = model.cuts[resume.position]
        raw = archive.read(f"runtime/derivation/cut-{reader}-9-0-1.json")
        cuts.append(check_positioned_cut(raw.raw, decode(raw.raw), resume, prefix,
                                         genesis, config, bundle, driver_cfg, 4))
    equal("both readers independently reach the historical cut", "runtime/derivation", cuts[0], cuts[1])
    trace_blob = archive.read("runtime/trace.jsonl")
    trace = [decode(line) for line in trace_blob.raw.splitlines()]
    receipts, proofs, bodies, signs, entered = native_frames(archive, trace)
    logs = public_log(archive, "runtime/espresso/*.bin")
    watermark = next(block for block, _ in logs.values() if block["key_us"] >= resume.act_us)
    activation, = [r for r in trace if r["kind"] == "ResumeActivated"]
    equal("positioned cut plus real public watermark", {"seq": activation["seq"]},
          (activation["detail"]["position"]["key_us"], bytes(activation["detail"]["cut_digest"]).hex(),
           activation["tick_us"] >= max(watermark["finalized_us"], stages["read_us"]["A"][9])),
          (resume.act_us, cuts[0]["cut_digest"], True))
    releases = {(bytes(row["detail"]["cid"]).hex(), row["detail"]["height"]): row for row in trace
                if row["kind"] == "PublishScheduled"}
    reports = []
    meta = [0, 10_000_000, 3]
    accounts, native_hash = genesis["state"]["accounts"], bytes(genesis["native_hash"]).hex()
    parent = bytes(genesis["anchor"]["block"]["block_id"]).hex()
    with TemporaryDirectory(prefix="rs05-native-config-") as temporary:
        registry, package_registry, package_config = package_projections(archive, config, genesis, Path(temporary))
        for row in (r for r in trace if r["kind"] == "GAccepted"):
            detail = row["detail"]
            h, cid = detail["height"], bytes(detail["cid"]).hex()
            at = {"seq": row["seq"], "tick_us": row["tick_us"], "height": h}
            if h == resume.target + 1:
                anchor = prefix[resume.target - 1]
                meta, accounts, native_hash = anchor["metadata"], anchor["accounts"], anchor["native_hash"]
                parent = anchor["derived_anchor_id"]
            record = archive.read(f"runtime/results/{h:02}.bin")
            desc, body, proof, chain = h3rs(record.raw, record.relative)
            physical = WIRE.decode_physical(body, record.relative)
            checked = final_child(*helper, {"registry": registry, "config": config_blob, "result": record,
                                           "package_registry": package_registry, "package_config": package_config})
            equal("audited original 4/5 Final", at, checked["reason"], "FINAL_VERIFIED")
            context = checked["context"]
            equal("same native certificate cid and quorum", at,
                  (context["cid"], context["height"], len(set(context["signer_pids"])) in (4, 5)),
                  (cid, h, True))
            released = releases[cid, h]
            release_seq = released["seq"]
            action = released["detail"]
            release_ack = receipts.get((action["action"]["worker"], action["logical_step_id"], bytes(action["ack"])))
            equal("released after matching committed Ack", at,
                  release_ack is not None and release_ack < release_seq < row["seq"], True)
            equal("durable same-cid proof and ancestry precede release", at,
                  any(target == physical["physical"] and sha == digest(proof) and seq < release_seq
                      for target, sha, seq in proofs[cid]) and all(
                      any(digest(b) == sha and seq < release_seq for sha, seq in bodies[cid]) for b in chain), True)
            cursor = 0
            for field in ("epoch", "view", "parent_view"):
                number, cursor = NATIVE.varint(proof, cursor)
                equal("verified certificate proposal index", at, number, context[field])
            subject = proof[:cursor + 32]
            for pid in context["signer_pids"]:
                signed, local, seq, index = signs[pid, cid, context["view"]]
                equal("certified signer contributed exact scoped Finalize", at,
                      (signed, seq < release_seq, physical["timestamp_us"] <= local < physical["timestamp_us"] + 1_000_000,
                       entered[pid, cid][1], context["sorted_pids"][index]),
                      (subject, True, True, 1, pid))
            complete = first_full(logs, physical["physical"], desc, proof, chain)
            if complete is None:
                raise Missing(f"full public proof/ancestry at h{h}")
            q, _, block, _ = complete
            equal("public G accepts verified physical after completion", at,
                  (detail["position"]["index"]["Espresso"], detail["position"]["key_us"],
                   row["tick_us"] >= block["finalized_us"]),
                  (q, block["key_us"], True))
            transfers = [tuple(tx[key] for key in ("from", "to", "nonce", "amount"))
                         for tx in physical["transactions"]]
            next_meta = [h, physical["timestamp_us"], physical["origin"]]
            expected = execute(meta, accounts, native_hash, next_meta,
                               [(credit["to"], credit["amount"]) for credit in credits[h]], transfers)
            equal("independent G execution and physical parent", at,
                  (physical["parent"], bytes(detail["physical_id"]).hex(), physical["pre_state_root"],
                   bytes(detail["native_hash"]).hex(), bytes(detail["state_root"]).hex(), h),
                  (parent, physical["physical"], expected["pre_state_root"],
                   expected["native_hash"], expected["post_state_root"], meta[0] + 1))
            meta, accounts, native_hash, parent = next_meta, expected["accounts"], expected["native_hash"], physical["physical"]
            descriptor = WIRE.canonical(desc, record.relative)
            beta, session, cause, source = (descriptor.uint(n) for n in (8, 8, 1, 1))
            if source:
                descriptor.uint(1)
            region = descriptor.uint(1)
            if h > resume.target:
                offset = h - resume.target
                a, e = (resume.target, prefix[resume.target - 1]["metadata"][2]) if offset <= 10 else (
                    resume.target + 10, reports[-1]["origin"])
                equal("actual policy selection, origin and next regular", at,
                      (beta, session, cause, region, physical["origin"], bool(expected["kept"])),
                      (1, int(offset == 11), 3 if offset <= 10 else 1,
                       resume.policy["order"][int(offset == 11)],
                       min(e + h - a, max(e, (h + 5)//2)), True))
            reports.append(dict(height=h, cid=cid, origin=physical["origin"], q=q,
                                signer_pids=context["signer_pids"], native_hash=native_hash))
    equal("native probe recovered window and next regular", trace_blob.relative,
          [r["height"] for r in reports], list(range(1, 18)) + list(range(21, 32)))
    equal("fourth same-cid regional Enter by readiness budget", trace_blob.relative,
          sorted(t for (pid, cid), (t, _) in entered.items() if cid == reports[-11]["cid"])[3]
          <= resume.act_us + 500_000, True)
    return dict(revision=registry_path.raw.decode().split()[0], cut=cuts[0], rows=reports,
                committed_ack_count=len(receipts), authority_artifact_sha256=artifact_sha,
                final_verifier_sha256=helper[1], l1_read_at={r: stages["read_us"][r][9] for r in ("A", "B")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--authority-artifact", type=Path, required=True)
    parser.add_argument("--authority-sha256", required=True)
    parser.add_argument("--final-helper", type=Path, required=True)
    parser.add_argument("--final-helper-sha256", required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    archive = Originals(args.bundle)
    report = {"layer": "component", "scope": "preset N4 native/receipt/cut/G through next regular"}
    try:
        report.update(status="PASS", result=native(archive, (args.final_helper, args.final_helper_sha256),
                                                  args.authority_artifact, args.authority_sha256))
    except Difference as error:
        report.update(status="FAIL", first_difference=error.fields)
    except (OSError, ValueError, KeyError, TypeError, StopIteration, AssertionError) as error:
        report.update(status="INCONCLUSIVE", first_gap=str(error))
    report["raw_sha256"] = archive.inventory
    with args.report.open("x", encoding="utf-8") as output:
        json.dump(report, output, ensure_ascii=False, indent=2, sort_keys=True, default=lambda x: x.hex())
        output.write("\n")
    print(f"N4 native probe {report['status']} {args.report}")
    return {"PASS": 0, "FAIL": 1, "INCONCLUSIVE": 2}[report["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
