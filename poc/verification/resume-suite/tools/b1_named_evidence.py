"""Recheck sealed B1 drain order and the named reader originals alongside RS05 case replay."""

import argparse
import json
from pathlib import Path
from subprocess import check_output
import sys
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from archive import Archive, REPO, decode, digest, l1_position, scenario_files
from live_evidence import l1_delivery
from native_probe import load_old_oracles
from prefixes import d_rows, hex_value
from replay import PROTO
from rules import DRIVER_READER


class Finding(ValueError):
    def __init__(self, status, rule, source):
        self.item = {"status": status, "rule": rule, "source": source}
        super().__init__(rule)


def require(condition, rule, source):
    if not condition:
        raise Finding("INCONCLUSIVE" if condition is None else "FAIL", rule, source)


def audit(args):
    archive = Archive(args.bundle)
    raw = archive.read("manifest.json")
    manifest = decode(raw.raw)
    require(raw.sha256 == args.manifest_sha256 == archive.read("manifest.sha256").raw.decode().split()[0],
            "same sealed manifest", raw.loc())
    candidate = manifest["candidate_commit"]
    scenario, _, _, scenario_digest = scenario_files(archive, manifest["scenario"])
    checkout = {"head": candidate, "dirty": False}
    require(manifest["case_id"] == "B1" and manifest["checkout_before"] == manifest["checkout_after"] == checkout,
            "clean same-revision B1", raw.loc())
    source_files = [manifest["scenario"], scenario["profile"]]
    for ref in source_files:
        blob = archive.ref(ref)
        source = check_output(["git", "-C", str(REPO), "show",
                               f"{candidate}:poc/scenarios/resume-suite/{blob.relative}"])
        require(source == blob.raw, "candidate Git bytes and actual input agree", blob.loc())
    binary = archive.read("inputs/bin/m1-smoke")
    require(binary.sha256 == manifest["binary_sha256"]["m1-smoke"] == args.binary_sha256,
            "actual archived executable equals pinned Release", binary.loc())
    formal = manifest["mode"] == "execute"
    review = None
    if formal:
        require(True if args.review_card_sha256 else None, "independent formal review-card pin", raw.loc())
        review_ref = manifest["files"]["review_card"]
        review = archive.ref(review_ref)
        card = decode(review.raw)
        require(review.sha256 == args.review_card_sha256 and card["status"] == "VERIFIED"
                and card["candidate_commit"] == candidate and "B1" in card["case_ids"]
                and card["m1_smoke_sha256"] == binary.sha256
                and card["final_helper"]["sha256"] == manifest["binary_sha256"]["final_helper"],
                "actual formal card binds B1, candidate, Release and Final helper", review.loc())
    elif args.review_card_sha256:
        raise Finding("FAIL", "review-card verification requires a formal runner attempt", raw.loc())

    report_raw = args.case_report.read_bytes()
    report = decode(report_raw)
    proof = report["provenance"]
    require(digest(report_raw) == args.case_report_sha256 and report["case_id"] == "B1"
            and proof["candidate_commit"] == candidate and proof["evidence_manifest_sha256"] == raw.sha256
            and proof["input_sha256"] == scenario_digest and proof["binary_sha256"] == manifest["binary_sha256"],
            "RS05 case report binds the same original manifest, candidate and inputs", str(args.case_report))
    load_old_oracles()
    from frame_vectors import decode as decode_batch
    from independent_codec import keccak256
    from receipt_checker import decode_call, decode_event

    def lookup(ref):
        return decode(archive.ref(ref).raw)

    evidence = manifest["old_batch_drain_evidence"]
    plan = lookup(evidence["authorization"])
    authorization = plan["old_batch_drain"]
    arm = lookup(evidence["arm"]["receipt_ref"])
    restore = decode(archive.ref(evidence["restore"]["original"]).raw.splitlines()[evidence["restore"]["line"]-1])
    release = lookup(evidence["release"]["event_ref"])
    batch_hash = "0x" + hex_value(release["tx_hash"])
    require(plan["scenario_sha256"] == manifest["scenario"]["sha256"]
            and authorization == {"kind":"first_committed_fifo_range", "reopen_batch_id":2, "service":"batcher"}
            and arm["authorization"] == authorization and arm["authorization_ref"] == evidence["authorization"]
            and arm["old_cursor"]["cursor"]["height"] == 1 and restore["status"] == "committed"
            and restore["batch_id"] == 2 and restore["resolved_tick_us"] == 63_600_000
            and 63_600_000 <= release["delivery"]["delivered_tick_us"] <= 63_800_000,
            "actual one-range Batcher restore and release before the frozen deadline", evidence["arm"])
    signed_batch = archive.ref(release["raw_tx_ref"])
    l1 = lookup(manifest["derivation_inputs"]["l1_bundle"])
    block32, block33 = l1["blocks"][32:34]
    tx32, tx33 = block32["transactions"][0], block33["transactions"][0]
    canonical = {item["transactionHash"]: item for item in l1["receipts"]}
    receipt32, receipt33 = canonical[tx32["hash"]], canonical[tx33["hash"]]
    batch_call = decode_call(tx32)
    (_, batch_args) = batch_call[1]
    resume_call = decode_call(tx33)
    require(batch_call[0] == "submitBatch" and tx32["hash"] == batch_hash == "0x"+keccak256(signed_batch.raw).hex()
            and release["nonce"] == int(tx32["nonce"],16) and release["range"]["first"] == batch_args[4] == 2
            and release["range"]["last"] == batch_args[5] == 3 and receipt32["status"] == "0x1"
            and decode_event(receipt32["logs"][0])[0] == "CursorAdvanced"
            and resume_call[0] == "submitResume" and resume_call[1][3:5] == [70,33]
            and receipt33["status"] == "0x1"
            and [decode_event(row)[0] for row in receipt33["logs"]] == ["CursorSet","ResumeRecorded"],
            "original b32 late batch and b33 successful h70 control", manifest["derivation_inputs"]["l1_bundle"])
    batch_report = report["batch_release_evidence"][batch_hash]
    require(batch_report["raw_tx_sha256"] == signed_batch.sha256 and batch_report["nonce"] == release["nonce"]
            and batch_report["stages"]["included"]["position"] == [32,0,0]
            and batch_report["stages"]["finalized"]["position"] == [32,0,0],
            "independent batch replay verifies the actual driver submit and named receipt stages", evidence["release"])

    release_report = report["control_release_evidence"][tx33["hash"]]
    relevant = {evidence["arm"]["seq"], evidence["release"]["seq"], release_report["seq"]}
    source_events, old_g, reset, snapshots, capabilities, signatures = {}, {}, {}, {}, {}, {}
    l1_events, enter, resumed_g = {}, {}, {}
    event_raw = archive.ref(manifest["events"])
    for line, data in enumerate(event_raw.raw.splitlines(), 1):
        row = decode(data)
        if row["outcome"] != "COMMITTED":
            continue
        seq, reader, kind = row["seq"], row["recipient"], row["kind"]
        tick = row["delivery"]["delivered_tick_us"]
        if seq in relevant:
            source_events[seq] = row
        if kind == "d_snapshot" and reader in {"d_a","d_b"}:
            snapshots[reader, "endpoint"] = row
            if lookup(row["raw_ref"])["block"]["height"] <= 31:
                snapshots[reader, "b31"] = row
        elif kind == "g_append" and reader in {"gfr_a","gfr_b"}:
            if tick < 13_520_000:
                g = lookup(row["outcome_ref"])
                if g["height"] == 2:
                    old_g[reader] = {"seq":seq, "tick_us":tick, "source":row["outcome_ref"], "hash":hex_value(g["native_hash"])}
            elif 81_000_000 <= tick <= 83_000_000:
                g = lookup(row["outcome_ref"])
                if g["height"] == 71:
                    resumed_g[reader] = hex_value(g["cid"])
        elif kind == "g_replace" and reader in {"gfr_a","gfr_b"}:
            reset[reader] = row
        elif kind == "native_ack" and 76_000_000 <= tick <= 76_500_000:
            ack = PROTO.decode("Ack", archive.ref(row["raw_ref"]).raw)
            pid = ack["binding"]["worker_id"]
            for item in ack["effects"]:
                effect = item["kind"].get("Lifecycle")
                if 10 <= pid <= 14 and effect and effect["event"] == "started" and ack["status"] == 1:
                    key = hex_value(effect["cid"]), pid
                    enter.setdefault(key, {"pid":pid,"seq":seq,"tick_us":tick,"ack":row["raw_ref"]})
        elif kind == "service_capability" and reader in DRIVER_READER and 65_500_000 <= tick <= release_report["tick_us"]:
            capabilities[reader, row["delivery"]["event_id"]] = row
        elif kind == "d_l1_block" and reader in DRIVER_READER and 65_500_000 <= tick <= release_report["tick_us"]:
            l1_events[reader, row["raw_ref"]["sha256"]] = row
        elif kind == "governance_evidence" and 63_500_000 <= tick <= release_report["tick_us"]:
            signed = lookup(row["raw_ref"])
            if signed.get("kind") == "signature":
                signatures[row["raw_ref"]["sha256"]] = signed, row, line
    for phase in ("arm", "release"):
        named = evidence[phase]
        actual = source_events.get(named["seq"])
        require(None if actual is None else actual["raw_ref"] == named["event_ref"]
                and actual["kind"] == f"old_batch_drain_{'armed' if phase == 'arm' else 'released'}",
                "manifest index must name original controlled arm and release", named)

    signed_release = lookup(source_events[release_report["seq"]]["raw_ref"])
    intent = lookup(signed_release["request_or_job_ref"])
    require(intent["inclusion_interval_us"] == [66_000_000,68_000_000]
            and release_report["position"] == [33,0,1] and release_report["target"] == 70
            and release_report["act_us"] == 76_000_000 and len(release_report["signers"]) == 2,
            "signed [66,68] unique h70 and normalized actual acceptance", source_events[release_report["seq"]]["raw_ref"])
    selected_signatures = {sig["sha256"] for sig in intent["signatures"] if sig is not None}
    original_rechecks = {item["signer"]: item for item in map(lookup,intent["rechecks"])}
    named_trace = archive.ref(evidence["trace"]).raw.splitlines()
    lifecycle = {}
    for line, row in enumerate(map(decode,named_trace), 1):
        ref = row["detail"].get("raw_ref") if isinstance(row["detail"],dict) else None
        if ref and Path(ref["path"]).parent == Path("rs03/batcher-process"):
            original = lookup(ref)
            if original["process"]["identity"] == "batcher":
                lifecycle[row["tick_us"]] = original["process"],ref,line
    require(True if {0,13_520_000,63_600_000} <= lifecycle.keys() else None,
            "actual Batcher start, exit and reopen", evidence["trace"])
    opened, stopped, reopened = [lifecycle[t][0] for t in (0,13_520_000,63_600_000)]
    require((opened["event"],stopped["event"],reopened["event"]) == ("opened","exited","opened")
            and opened["pid"] == stopped["pid"] != reopened["pid"] and stopped["stopped_by_request"] is True
            and opened["journal"] == stopped["journal"] == reopened["journal"] and stopped["config"] == reopened["config"]
            and stopped["journal_hash"] == reopened["journal_hash"],
            "restored Batcher PID changes while durable name, journal and state are retained", lifecycle[63_600_000][1])
    signer_views = {}
    for signer in range(3):
        reader = f"signer{signer}"
        refs = evidence["named_deliveries"].get(reader)
        require(True if refs else None, f"{reader} named b32 reconciliation", raw.loc())
        trace = decode(named_trace[refs["trace_line"]-1])
        deliver = lookup(refs["delivery_ref"])
        local = lookup(refs["reader_evidence_ref"])
        l1_blob = archive.ref(local["l1_source_ref"])
        named = decode(l1_blob.raw)
        closure = lookup(refs["closure_ref"])
        selection = lookup(refs["selection_ref"])
        terminal = lookup(refs["terminal_ref"])
        da = lookup(local["da_delivery_ref"])
        body = archive.ref(local["da_body_ref"])
        frame = decode_batch(body.raw)
        pending = lookup(local["pending_bound_ref"])
        capability = capabilities.get((reader,deliver["delivery"]["event_id"]))
        require(True if capability else None, f"{reader} actual controlled capability original", refs["delivery_ref"])
        observed_l1 = l1_events.get((reader,l1_blob.sha256))
        require(True if observed_l1 else None, f"{reader} actual named b32 delivery", local["l1_source_ref"])
        seen_tick = observed_l1["delivery"]["delivered_tick_us"]
        _,_,commands,_ = l1_delivery(archive,SimpleNamespace(raw=l1_blob,reader=reader,tick=seen_tick))
        local_block = named["verified_block"]
        for owner in ("batcher","certifier"):
            acceptance = closure[f"{owner}_acceptance"]
            cursor = closure[f"{owner}_current_cursor"]
            received = acceptance["evidence"]
            require(received["reader"] == cursor["reader"] == owner and received["receipt"] == receipt32
                    and received["transaction"] == tx32 and received["header"] == block32
                    and l1_position(cursor["written_at"]) == l1_position(acceptance["position"]) == (32,0,0)
                    and cursor["cursor"]["height"] == 3,
                    f"old batch closure preserves {owner}'s original receipt and cursor", refs["closure_ref"])
        require(trace["kind"] == "ResumeBatchEvidence" and trace["detail"]["raw_ref"] == refs["delivery_ref"]
                and capability["raw_ref"] == deliver["sample_ref"] and local["reader"] == deliver["reader"] == reader
                and deliver["evidence"]["pending_jobs_ref"] == refs["reader_evidence_ref"]
                and local["scope_ref"] == refs["closure_ref"] and closure["selection_ref"] == refs["selection_ref"]
                and closure["arm_ref"] == evidence["arm"]["receipt_ref"] and closure["release_ref"] == evidence["release"]["event_ref"]
                and closure["terminal_ref"] == refs["terminal_ref"] and terminal["terminal"]["outcome"] == "accepted"
                and terminal["tx_hash"] == selection["tx_hash"] == release["tx_hash"]
                and selection["raw_tx_ref"] == release["raw_tx_ref"] and selection["job_ref"] == release["request_or_job_ref"]
                and named["gateway_reader"] == DRIVER_READER[reader] and named["height"] == local["prefix"]["height"] == 32
                and local_block["header_and_transactions"] == block32 and receipt32 in local_block["receipts"]
                and observed_l1["seq"] < capability["seq"] and seen_tick <= deliver["delivery"]["delivered_tick_us"]
                and l1_position(local["position"]) == (32,0,0) and da["raw_body_ref"] == local["da_body_ref"]
                and keccak256(body.raw).hex() == hex_value(release["range"]["commitment"])
                and [record["height"] for record in frame] == [2,3] and frame[0]["transactions"]
                and pending["named_cursor"]["cursor"]["height"] == 3,
                f"{reader} original DA, L1 receipt, terminal and named cursor bound to same old job", refs["reader_evidence_ref"])
        signed_here = [(sig, row, line) for sig, row, line in signatures.values()
                       if sig["proof"]["signer"] == signer and sig["request"] == intent["request"]]
        matching = [item for item in signed_here if item[1]["raw_ref"]["sha256"] in selected_signatures]
        if signer in release_report["signers"]:
            require(True if len(matching) == 1 else None, f"{reader} original contribution", refs["delivery_ref"])
            sig, sign_event, line = matching[0]
            services = sig["decision"]["services"]
            recheck = original_rechecks[signer]
            require(capability["seq"] < sign_event["seq"] and len(signed_here) == 1
                    and hex_value(sig["proof"]["digest"]) == hex_value(intent["signed"]["digest"])
                    and services["jobs_ref"] == refs["reader_evidence_ref"]
                    and recheck["decision"]["services"]["jobs_ref"] == refs["reader_evidence_ref"]
                    and l1_position(services["cursor_written_at"]) == (32,0,0) and services["inbox_cursor"] == 3,
                    f"{reader} reconciled before signing, retained same evidence on recheck", event_raw.loc(f"line {line}"))
        signer_views[reader] = {"source":refs, "capability_seq":capability["seq"], "tick_us":deliver["delivery"]["delivered_tick_us"],
                               "l1_seq":observed_l1["seq"],"l1_commands":commands,
                               "signed": [row["seq"] for _,row,_ in matching]}

    readers = {}
    for reader, g in (("d_a","gfr_a"),("d_b","gfr_b")):
        through = snapshots.get((reader,"endpoint"))
        before = snapshots.get((reader,"b31"))
        require(True if before and through and g in reset and g in old_g else None,
                f"{reader} through h81 and actual old/new G", event_raw.loc())
        _, early = d_rows(archive,before["outcome_ref"],reader)
        _, rows = d_rows(archive,through["outcome_ref"],reader)
        by_height = {row["native_block"]["metadata"]["height"]: row for row in rows}
        fallback = next((row for row in early if row["native_block"]["metadata"]["height"] == 2),None)
        require(True if fallback and all(h in by_height for h in range(70,82)) else None,
                f"{reader} original b31 h2 or named D row through h81", through["outcome_ref"])
        applied = lookup(reset[g]["outcome_ref"])
        g_raw = lookup(reset[g]["raw_ref"])
        require(fallback == by_height[2] and not fallback["native_block"]["kept"]
                and hex_value(fallback["native_hash"]) != old_g[g]["hash"]
                and old_g[g]["hash"] == hex_value(release["range"]["first_native_hash"])
                and applied["applied"] == reset[g]["delivery"] and applied["target_height"] == 70
                and l1_position(applied["l1_position"]) == (33,0,1)
                and g_raw["branch_before"] == 0 and g_raw["branch_after"] == 1
                and hex_value(applied["native_hash"]) == hex_value(by_height[70]["native_hash"]),
                f"{reader} old h2 kept after late acceptance and exact h70 replaces G", reset[g]["raw_ref"])
        rows_out = []
        for h in [1,2,3,*range(70,82)]:
            item = by_height[h]
            block = item["native_block"]
            rows_out.append({"height":h,"origin":block["metadata"]["origin"],"native_hash":hex_value(item["native_hash"]),
                             "parent":hex_value(block["parent"]),"post_state_root":hex_value(block["post_state_root"]),
                             "kept":block["kept"],"cause":item["cause"]})
        readers[reader] = {"b31":before["outcome_ref"],"at_h81":through["outcome_ref"],"seq":through["seq"],
                           "g_old_h2":old_g[g],"g_reset":reset[g]["outcome_ref"],"reset_tick_us":reset[g]["delivery"]["delivered_tick_us"],
                           "rows":rows_out}
    require(readers["d_a"]["rows"] == readers["d_b"]["rows"], "independently bound D rows agree", event_raw.loc())
    cid = resumed_g.get("gfr_a")
    entries = [entry for (entered,_),entry in enter.items() if entered == cid]
    coverage = {item["check_id"]:item["status"] for item in report["coverage"]}
    require(True if cid and cid == resumed_g.get("gfr_b") and len(entries) >= 4
            and coverage.get("Final/durable-ack") == "PASS" else None,
            "four original R2 Start/Ack entries by 76.500 bound to first h71", event_raw.loc())
    return {"status":report["status"], "candidate":candidate,"manifest_sha256":raw.sha256,
            "case_report":{"path":str(args.case_report),"sha256":args.case_report_sha256,"checker_sha256":proof["checker_sha256"]},
            "execution_class":"formal" if formal else manifest["execution_class"], "formal_review":formal,
            "review_card_sha256":review.sha256 if review else None,
            "source_inputs":source_files+[evidence["authorization"]], "capture_argv":manifest["capture_argv"],
            "m1_smoke_sha256":binary.sha256,"batch":{"hash":batch_hash,"nonce":release["nonce"],"source":evidence["release"],
                "driver":batch_report,"process_lifecycle":{tick:{"source":ref,"trace_line":line} for tick,(_,ref,line) in lifecycle.items()}},
            "control":{"hash":tx33["hash"],**release_report}, "named_signers":signer_views,"d_readers":readers,
            "recovery_enter":{"cid":cid,"entries":entries},
            "regular_stop":report.get("regular_stop_evidence"),
            "first":report["first_difference"] or report["first_gap"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for opt in ("bundle","report","case-report"):
        parser.add_argument("--"+opt,type=Path,required=True)
    for opt in ("manifest-sha256","binary-sha256","case-report-sha256"):
        parser.add_argument("--"+opt,required=True)
    parser.add_argument("--review-card-sha256")
    args = parser.parse_args()
    try:
        evidence = audit(args)
    except Finding as finding:
        evidence = {"status":finding.item["status"],"first":finding.item}
    except (OSError,KeyError,ValueError,TypeError,StopIteration,IndexError) as error:
        evidence = {"status":"INCONCLUSIVE", "first":str(error)}
    evidence["argv"] = sys.argv
    evidence["tool_sha256"] = digest(Path(__file__).read_bytes())
    with args.report.open("x",encoding="utf-8") as handle:
        json.dump(evidence,handle,ensure_ascii=False,indent=2)
        handle.write("\n")
    print(evidence["status"],evidence["first"],args.report)
    return 0 if evidence["status"] == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
