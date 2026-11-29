"""Bounded offline checks for original RS03 cuts and RS04 signer withdrawal."""

import argparse
from collections import defaultdict
import json
from pathlib import Path

from archive import REPO, decode, digest, l1_position, position
from components import Difference, Missing, Originals, equal, public_log
from d_inputs import advance, read_events
from native_probe import load_old_oracles
from prefixes import hex_value


RS03_STAGES = {
    "same-block": ("confirmed-h1", "intervening-missing", "intervening-released"),
    "missing-cut": ("confirmed-h1", "missing-at-acceptance", "missing-past-deadline", "partial-release", "all-released"),
    "before": ("confirmed-h1", "timely"),
    "boundary": ("confirmed-h1", "timely"),
    "after": ("confirmed-h1", "fallback", "late"),
    "recover-before": ("confirmed-h1", "fallback", "late", "cut", "pre-deadline", "first-recovered-batch",
                       "through-h74", "through-h76", "through-h78", "through-h80", "through-h81"),
    "recover-boundary": ("confirmed-h1", "fallback", "late", "cut", "pre-deadline", "first-recovered-batch",
                         "through-h74", "through-h76", "through-h78", "through-h80", "through-h81"),
    "recover-after": ("confirmed-h1", "fallback", "late", "cut", "pre-deadline",
                      "post-cut-fallback", "first-recovered-batch"),
}
NAMED = {"d_a": "A", "d_b": "B", "signer0": "signer0", "signer1": "signer1", "signer2": "signer2"}


def cuts_and_deadline(archive, arm):
    """Execute each named view from real signed L1/DA, ignoring candidate derived state as input."""
    load_old_oracles()
    import independent_codec as crypto
    from receipt_checker import Checker, q
    from check_cut import check_positioned_cut, verify_item
    from check_l1 import audit
    from derive_oracle import Derive
    from prefixes import d_rows

    class Legacy(Checker):
        def resume_signers(self, sender, rid, seq, policy, target, origin, packed):
            _, _, signed = self.control_args("submitResume", (rid, seq, policy, target, origin, packed), sender)
            return signed, [crypto.hx(self.signers["governance"])]

    bundle = decode(archive.read("raw-rpc-bundle.json").raw)
    decoder = Legacy(bundle)
    ledger = decoder.run()
    driver = decode(archive.read("driver-config.json").raw)
    traced = audit(bundle, decode(archive.read("driver-trace.json").raw))
    profile = decode(archive.read("derivation-profile.json").raw)
    equal("D and actual receipt identities", "derivation-profile.json",
          profile["config_ref"].lower(), bundle["config"]["configRef"].lower())
    n = profile["config"]["sequence_window_blocks"]
    config = {**profile["config"]["public"], "ref": profile["config_ref"][2:].lower()}
    genesis, dep = profile["genesis"], profile["deposits"]
    credits = {dep["first_height"]+i: row for i, row in enumerate(dep["rows"])}
    fixture_da = {Path(b.relative).stem: b.relative for b in archive.glob("da/*.bin")}
    verified = (None, decoder, ledger)
    _, _, l1, catalog = read_events(bundle, None, {}, archive, verified)
    commitments = {p: item for p, item in catalog if isinstance(item, str)}
    exposed = defaultdict(dict)
    saved, tail, ref_cuts, committed, reader_refs = {}, {}, defaultdict(dict), [], {}
    adapter = Originals(archive.root / "adapter")

    for label in RS03_STAGES[arm]:
        source = archive.read(label + ".json")
        row = decode(source.raw)
        equal("observation boundary identity", source.relative, row["label"], label)
        for exposure in row["exposed"]:
            pos = l1_position(exposure["position"])
            key = exposure["commitment"]
            equal("DA raw delivery names real acceptance", source.relative, key, commitments[pos])
            if not exposure["corrupt"]:
                exposed[exposure["reader"]][key] = fixture_da[key]
        for reader, name in NAMED.items():
            observed = row["candidate"][reader]
            block = observed["verified_l1"]["height"]
            equal("same named actual finalized Delivery/Read", source.relative,
                  all(h in traced["read_us"][name] for h in range(1, block+1)), True)
            equal("reader frontier is actual L1 block", source.relative,
                  hex_value(observed["verified_l1"]["hash"]), hex_value(l1[block]["hash"]))
            known = {b: q(l1[b]["timestamp"]) * 1_000_000 for b in range(block+1)}
            model = Derive(config, genesis, credits, known, n)
            _, _, _, work = read_events(bundle, None, exposed[name], archive, verified)
            batches, resumes, waiting = advance(model, block, work)
            at = f"{source.relative}/{reader}"
            if waiting is not None:
                equal("unopened accepted obligation stops exact log", at,
                      l1_position(observed["wait"]["position"]), waiting[0])
            equal("derived prefix length", at, len(observed["rows"]), len(model.blocks))
            _, rows = d_rows(adapter, observed["prefix_ref"], reader, genesis)
            reader_refs[reader] = observed["prefix_ref"]
            equal("immutable raw D prefix equals observed rows", at, rows, observed["rows"])
            for item, expected in zip(rows, model.blocks, strict=True):
                verify_item(item, expected)
            for lookup in observed["cuts"]:
                pos = l1_position(lookup["position"])
                cut = lookup["found"]
                equal("positioned cut availability", at, cut is not None, pos in model.cuts)
                if cut is None:
                    continue
                resume = next(r for r in resumes if r.position == pos)
                raw = adapter.ref(cut["ref"])
                checked = check_positioned_cut(raw.raw, cut["cut"], resume, model.cuts[pos], genesis,
                                               config, bundle, driver, n)
                previous = ref_cuts[reader].setdefault(pos, checked["cut_digest"])
                equal("later DA/D growth does not rewrite original cut", at, checked["cut_digest"], previous)
                if reader == "d_a":
                    saved[pos] = raw, resume, model.cuts[pos]
            if label == "post-cut-fallback" and reader == "d_a":
                equal("b61 establishes h71 before late receipt", at, model.blocks[70]["cause"][:2], ("fallback", 61))
            if block >= 6:
                tail[reader] = {"through_block": model.complete, "height": model.meta[0],
                                "missing_log": waiting and waiting[0], "head": model.native}
            if reader == "d_a":
                committed = batches
    output = {"window": n, "readers": tail, "cuts": {str(k): v for k, v in ref_cuts["d_a"].items()}}
    if arm == "same-block":
        original = sorted(saved)
        equal("two real controls with intervening batch", "raw-rpc-bundle.json", original, [(9, 0, 1), (9, 2, 1)])
        mid = next(b for b in committed if b.position[0] == 9)
        equal("intervening actual accepted log", "raw-rpc-bundle.json", mid.position, (9, 1, 0))
        early, later = (saved[p] for p in original)
        equal("intervening adopted only after first cut", "intervening-released.json",
              (len(early[2]), later[2][3]["cause"][:2], bool(later[2][3]["kept"])),
              (3, ("batch", (9, 1, 0)), True))
        try:
            check_positioned_cut(early[0].raw, decode(early[0].raw), later[1], later[2], genesis, config, bundle, driver, n)
        except ValueError as error:
            equal("taking first cut for second transaction rejects the position", early[0].relative,
                  str(error), "cut Resume position")
            output["wrong_cut_overlay"] = {"status": "REJECT", "reason": str(error),
                                           "cut_sha256": early[0].sha256, "requested": later[1].position}
        else:
            raise Difference("wrong cut was accepted", early[0].relative, "REJECT", "ACCEPT")
        # Independently reopen the original reader chain with no prior lookup cache.
        reopened = Originals(archive.root / "adapter")
        _, own = d_rows(reopened, reader_refs["d_b"], "d_b", genesis)
        equal("original D-B reopen reaches its own verified head", "d_b prefix",
              hex_value(own[-1]["native_hash"]), tail["d_b"]["head"])
        try:
            d_rows(reopened, reader_refs["d_a"], "d_b", genesis)
        except ValueError as error:
            if "belongs to 'd_a', expected 'd_b'" not in str(error):
                raise
            output["reopen_wrong_reader"] = {"status": "REJECT", "reason": str(error),
                                             "offered": reader_refs["d_a"], "reader": "d_b"}
        else:
            raise Difference("foreign persisted prefix was accepted", "d_b reopen", "REJECT", "ACCEPT")
    if arm != "same-block" and arm != "missing-cut":
        recovered = arm.startswith("recover-")
        target, deadline = (71, 61) if recovered else (2, 31)
        batch = next(b for b in committed if any(item["height"] == target for item in b.records))
        expected = {"before": deadline-1, "boundary": deadline, "after": deadline+1}[arm.split("-")[-1]]
        equal("actual deadline receipt position", "raw-rpc-bundle.json", batch.position[0], expected)
        chosen = model.blocks[target-1]
        equal("inclusive parent deadline with immutable later fallback", "native replay",
              bool(chosen["kept"]), expected <= deadline)
        equal("caused by accepted batch or completed parent deadline", "native replay",
              chosen["cause"][:2], ("batch", batch.position) if expected <= deadline else ("fallback", deadline))
        output.update(height=target, deadline=deadline, mined=batch.position,
                      origin=chosen["metadata"][2], kept=len(chosen["kept"]), native_hash=chosen["native_hash"])
    archive.inventory.update({f"adapter/{path}": sha for path, sha in adapter.inventory.items()})
    return output


def withdraw_before_send(archive):
    """Verify the two original signatures, the actual withdrawal and the cancelled slot."""
    load_old_oracles()
    import golden_vectors as golden
    import independent_codec as crypto

    def obj(ref):
        return decode(archive.ref(ref).raw)

    checkpoint = decode(archive.read("rs04-governance/checkpoint.json").raw)
    domain = checkpoint["binding"]["domain"]
    digest_domain = crypto.domain_separator(golden.NAMES["authority"], "1", domain["chain_id"],
                                           bytes(domain["authority"]), bytes(checkpoint["binding"]["config_hash"]))
    output_rows = []
    for bundle in archive.glob("result-*.json"):
        step = decode(bundle.raw)
        output_rows.extend((bundle.relative, output) for output in step["outputs"])
    evidence = [(source, obj(output["evidence"])) for source, output in output_rows if "evidence" in output]
    signatures = [record for _, record in evidence if record.get("kind") == "signature"]
    rechecks = [record for _, record in evidence if record.get("kind") == "broadcast_recheck"]
    abandoned = [record for _, record in evidence if record.get("reason") == "SEND_GUARD_LOST"
                 and record.get("kind") == "abandoned"]
    equal("one cancelled request", "result files", len(abandoned), 1)
    abandoned, = abandoned
    request = abandoned["request"]
    signatures = [r for r in signatures if r["request"] == request]
    rechecks = [r for r in rechecks if r["request"] == request]
    equal("two proofs and two pre-send original checks", "result files", (len(signatures), len(rechecks)), (2, 2))
    policy = [request["enabled_mask"], *request["order"], request["signed_floor"]]
    signed = golden.struct("Resume", ["address", "bytes32", "uint64", "bytes32", "uint64", "uint64"],
                           [bytes(domain["caller"]), request["request_id"].to_bytes(32, "big"), request["control_seq"],
                            golden.struct("Policy", golden.POLICY, policy)[1], request["target_height"],
                            request["signed_origin"]])[1]
    digest_bytes = crypto.typed_digest(digest_domain, signed)
    signers = set()
    for record in signatures:
        proof = record["proof"]
        member = proof["signer"]
        recovered = crypto.recover_address(bytes(proof["bytes"]), digest_bytes)
        equal("actual original identical-request signature", "signature evidence",
              (bytes(proof["digest"]), recovered, member in signers),
              (digest_bytes, bytes(domain["members"][member]), False))
        signers.add(member)
    disabled = next((record for record in rechecks if record["decision"].get("wait") == "PUBLISHER_PATH_NOT_READY"), None)
    if disabled is None:
        raise Missing("withdrawal in a named original broadcast recheck")
    detached = next(path for path in disabled["decision"]["paths"] if path["region"] == 2 and not path["ready"])
    probe = obj(detached["evidence_ref"])
    withdrawal = probe["probe_tick"]
    signed_until = max(r["delivery"]["delivered_tick_us"] for r in signatures)
    pre_send = disabled["delivery"]["delivered_tick_us"]
    equal("signed, then actual reader withdrawal, then failed send recheck", detached["evidence_ref"]["path"],
          (signed_until < withdrawal <= detached["received_tick_us"] < pre_send,
           probe["ready"], disabled["signer"] in signers), (True, False, True))
    slot = checkpoint["state"]["requests"]["history"][str(request["request_id"])]
    equal("historical persisted proofs survive cancellation", "rs04-governance/checkpoint.json",
          slot["signatures"], {str(r["proof"]["signer"]): r["proof"] for r in signatures})
    equal("same original rechecks explain abandoned slot", "broadcast rechecks",
          [obj(ref) for ref in abandoned["checks"]], rechecks)
    equal("signed request cancelled without tx intent or prepared outbox", "rs04-governance/checkpoint.json",
          (slot["stage"], slot["prepared"], slot["released"], checkpoint["state"]["outbox"],
           any("raw" in r and "request" in r for _, r in output_rows)),
          ({"ABANDONED": "SEND_GUARD_LOST"}, None, False, None, False))
    return {"request": request, "signers": sorted(signers), "digest": digest_bytes.hex(),
            "withdrawal_us": withdrawal, "pre_send_recheck_us": pre_send}


def historical_reopen(archive):
    """Compare the original fresh-process D restore to independent receipt-derived replay."""
    import runpy

    verify = runpy.run_path(str(REPO / "poc/verification/derivation/candidate_review/check_raw.py"))["check_case"]
    for name in ("raw-rpc-bundle.json", "driver-trace.json", "derivation-profile.json",
                 "checkpoint-first-45.json", "d-a.json", "d-b.json", "d-a-resumed.json"):
        archive.read(name)
    facts = verify(archive.root)
    uninterrupted = decode(archive.read("d-a.json").raw)
    resumed = decode(archive.read("d-a-resumed.json").raw)
    checkpoint = decode(archive.read("checkpoint-first-45.json").raw)
    for key in ("derived", "head", "native", "cuts"):
        equal("fresh-process original equals uninterrupted " + key, "d-a-resumed.json",
              resumed[key], uninterrupted[key])
    return {"independent_reference": facts, "checkpoint_fields": sorted(checkpoint),
            "checkpoint_sha256": archive.inventory["checkpoint-first-45.json"],
            "restored_sha256": archive.inventory["d-a-resumed.json"]}


def historical_force(archive, arm):
    manifest = decode(archive.read("manifest.json").raw)
    original = archive.ref(manifest["streams"]["trace"])
    trace = defaultdict(list)
    for line in original.raw.splitlines():
        row = decode(line)
        trace[row["kind"]].append(row)

    def raw(event):
        return decode(archive.ref(event["raw_ref"]).raw)

    if arm == "force-k3":
        shared, = trace["SamePositionGfrComparison"]
        item = raw(shared)
        healthy, slow = (decode(archive.ref(item[role]["raw_ref"]).raw) for role in ("healthy", "slow"))
        expected = (26_000_000, "force", (8, 0, 0))
        equal("both readers commit identical projection at actual control position", original.relative,
              (position(healthy["gpos"]), position(slow["gpos"]), slow["projection"]),
              (*[expected]*2, healthy["projection"]))
        wait = trace["SlowGfrWait"][-1]
        equal("named reader previously stopped before withheld L1 b8", original.relative,
              (raw(wait)["l1_verified_through"], raw(wait)["branch"], wait["delivered_us"],
               item["slow"]["committed_us"], item["healthy"]["committed_us"]),
              (7, 0, 27_006_000, 27_200_000, 26_001_000))
        return {"apply_pc": expected, "wait_seq": wait["seq"], "equal_projection_seq": shared["seq"]}
    included, = trace["ForceIncluded"]
    activate, = trace["ForceResolution"]
    halted, = trace["PublicHalt"]
    selected = raw(activate)["applied"]
    receipt = raw(included)
    fault_index = decode(archive.ref(manifest["streams"]["fault_receipts"]).raw)
    faults = [decode(archive.ref(ref).raw) for ref in fault_index]
    equal("candidate region loses all participating workers after acceptance", original.relative,
          ([x["after"]["participation"][1] for x in faults[1:4]],
           trace["FaultBatchCommitted"][2]["delivered_us"] < included["delivered_us"] <
           trace["FaultBatchCommitted"][3]["delivered_us"] < activate["delivered_us"]),
          ([7, 15, 0], True))
    next_cid = selected["cid"]
    equal("accepted Force assignment is kept through public HALT", original.relative,
          (receipt["position"]["succeeded"], receipt["position"]["timestamp_s"]*1_000_000+10_000_000,
           activate["delivered_us"], raw(halted)["detail"]["position"]["key_us"],
           any(raw(ev)["detail"]["cid"] == next_cid for ev in trace["GAccepted"])),
          (True, 26_000_000, 26_001_000, 42_000_000, False))
    return {"position": receipt["position"]["control"], "apply_seq": activate["seq"], "halt_seq": halted["seq"]}


def historical_rollback(archive):
    load_old_oracles()
    from receipt_checker import Checker, decode_call, q

    raw = archive.read("raw-rpc-bundle.json")
    bundle = decode(raw.raw)
    ledger = Checker(bundle).run()
    by_hash = {x["transactionHash"].lower(): x for x in bundle["receipts"]}
    for idx, wanted in ((116, 3), (117, 2)):
        tx = bundle["blocks"][3]["transactions"][idx]
        name, args = decode_call(tx)
        receipt = by_hash[tx["hash"].lower()]
        equal("equal or lower signed target rolls back all logs", raw.relative,
              (name, args[3], q(receipt["status"]), receipt["logs"]), ("submitResume", wanted, 0, []))
    same_block = [(row["kind"], tuple(row["position"])) for row in ledger["events"]
                  if row["position"][0] == 4]
    equal("real mixed Force/RESUME same-block log order", raw.relative, same_block, [
        ("ForceRecorded", (4, 0, 0)), ("CursorSet", (4, 1, 0)), ("ResumeRecorded", (4, 1, 1)),
        ("CursorSet", (4, 2, 0)), ("ResumeRecorded", (4, 2, 1)),
    ])
    recovered = next(row for row in ledger["events"] if row["position"] == [4, 1, 0])
    equal("real rollback leaves prior cursor and subsequent same request succeeds",
          raw.relative, (ledger["history"]["3"]["cursor"][0], recovered["cursor"][0], recovered["seq"]),
          (3, 8, 4))
    return {"cursor_at_b3": ledger["history"]["3"]["cursor"][0],
            "cursor_at_b4": ledger["history"]["4"]["cursor"][0],
            "reverted_equal_lower": [(3, 116), (3, 117)], "mixed_control_order": same_block}


def historical_late_resume(archive):
    load_old_oracles()
    from check_cut import check_positioned_cut
    from check_l1 import audit
    from derive_oracle import Derive, genesis_from_bytes
    from receipt_checker import q
    from replay import WIRE
    from verified_inputs import project

    bundle = decode(archive.read("raw/l1/raw-rpc-bundle.json").raw)
    stages = audit(bundle, decode(archive.read("raw/l1/driver-trace.json").raw))
    artifact = archive.read("forge-out/CommitteeControlAuthority.sol/CommitteeControlAuthority.json")
    da = {Path(b.relative).stem: b.relative for b in archive.glob("raw/derivation/da/*.bin")}
    committee, _, headers, batches, resumes = project(bundle, artifact.path, da, archive.root)
    resume, = resumes
    equal("actual late accepted Resume and real threshold", "raw/l1/raw-rpc-bundle.json",
          (resume.position, resume.target, committee.threshold, len(committee.members)),
          ((22, 0, 1), 30, 2, 3))
    config = WIRE.decode_config(archive.read("raw/config.bin").raw, "config")
    genesis = genesis_from_bytes(archive.read("raw/genesis.bin").raw, WIRE)
    dep = WIRE.decode_dep(archive.read("raw/dep.bin").raw, "DEP")
    driver = decode(archive.read("raw/l1/driver-config.json").raw)
    times = {h:q(headers[h]["timestamp"])*1_000_000 for h in range(23)}
    cuts = {}
    for reader in ("A", "B"):
        if 22 not in stages["read_us"][reader]:
            raise Missing(f"{reader} lacks original block b22 read")
        d = Derive(config, genesis, dep, times, 4).advance(22, batches, resumes)
        cut = archive.read(f"raw/derivation/cut-{reader}-22-0-1.json")
        cuts[reader] = check_positioned_cut(cut.raw, decode(cut.raw), resume, d.cuts[resume.position],
                                            genesis, config, bundle, driver, 4)["cut_digest"]
    equal("both source-first cuts agree", "raw/derivation", cuts["A"], cuts["B"])
    log = public_log(archive, "raw/espresso/*.bin")
    watermark = next(b for b, _ in log.values() if b["key_us"] >= resume.act_us)
    trace = archive.read("raw/trace.virtual.jsonl")
    rows = [decode(line) for line in trace.raw.splitlines()]
    act, = [r for r in rows if r["kind"] == "GfrReplayRecord"
            and r["detail"]["position"]["kind"] == "Resume"]
    events = [next(iter(r["body"])) for r in act["detail"]["events"]]
    expiry = (10 + resume.target+1+12)*1_000_000
    equal("strictly expired actual activation aligns and halts", trace.relative,
          (act["detail"]["position"]["key_us"], expiry, events, act["tick_us"] >= watermark["finalized_us"]),
          (54_000_000, 53_000_000, ["BranchClosed", "Resumed", "SessionClosed"], True))
    return {"act_us": resume.act_us, "expiry_us": expiry, "position": resume.position,
            "cuts": cuts, "g_seq": act["seq"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--arm", choices=(*RS03_STAGES, "withdrawal", "historical-reopen", "legacy-rollback", "late-resume",
                                          "force-k3", "force-k4"), required=True)
    args = parser.parse_args()
    archive = Originals(args.bundle)
    report = {"arm": args.arm, "layer": "component"}
    try:
        one_off = {"withdrawal": withdraw_before_send, "historical-reopen": historical_reopen,
                   "legacy-rollback": historical_rollback, "late-resume": historical_late_resume}
        if args.arm.startswith("force-"):
            result = historical_force(archive, args.arm)
        elif args.arm in one_off:
            result = one_off[args.arm](archive)
        else:
            result = cuts_and_deadline(archive, args.arm)
        report.update(status="VERIFIED", facts=result)
    except Difference as error:
        report.update(status="FAIL", first_difference=error.fields)
    except (OSError, KeyError, ValueError, TypeError) as error:
        report.update(status="INCONCLUSIVE", first_gap=str(error))
    report["input_files_sha256"] = archive.inventory
    report["input_sha256"] = digest(json.dumps(archive.inventory, sort_keys=True, separators=(",", ":")).encode())
    print(json.dumps(report, indent=2, sort_keys=True))
    return {"VERIFIED": 0, "FAIL": 1, "INCONCLUSIVE": 2}[report["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
