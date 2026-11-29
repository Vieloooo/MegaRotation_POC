"""Verify an E2 original pair whose process diagnostics are separate by design."""

import argparse
from collections import deque
from itertools import zip_longest
import json
from pathlib import Path
import sys

from pair_original_graph import Graph, HASH, PROBE_FIELDS, decode, digest, file_refs, read_json_lines
from archive import l1_position, uint
from native_probe import load_old_oracles
from pair_evidence import STREAMS, verify_pause, verify_streams
from rules import Results
from suite import Case

DIAGNOSTICS = Path("rs03/live-service-probe-diagnostics")
HOST_OPEN = Path("rs03/live-service-host-open")
OPENED = Path("rs03/batcher-process")
PROBE = Path("rs03/live-service-probe")
SAMPLE = Path("rs03/live-capability-sample")
PENDING = Path("rs03/live-pending-bound")
DIAG_FIELDS = {"delivery","prefix","canonical_probe_ref","service_identity","incarnation","journal_sha256",
               "job_id","tx_hash","nonce","position","command_id","child_pid","open_receipt_ref"}
CANON_FIELDS = (PROBE_FIELDS-{"child_pid"})|{"service_identity","incarnation"}
ARM_CHECKS = {
    "Final/crypto", "Final/durable-ack", "Final/effects", "governance/eligible-release", "governance/original-reconcile",
    "governance/shared-slot", "case/one-resume", "batch/signed-original", "batch/included-original",
    "batch/finalized-original", "D/paired-control-receipts", "D/d_a/frontier", "D/d_b/frontier",
    "G/resume-original", "case/R2-enter-stagger", "case/R2-one-native-state", "case/independent-window",
    "L1/d_a/endpoint", "L1/d_b/endpoint", "stop/terminal-shared-slot", "stop/same-tick-reader-closure",
    "stop/last-committed", "stop/signer0/terminal", "stop/signer1/terminal", "stop/signer2/terminal",
}


class SeparatedGraph(Graph):
    def batcher_identity(self):
        identity = super().batcher_identity()
        original,_ = self.record(identity["opened"])
        self.original_process = decode(original.read_bytes())["process"]
        self.logical_identity = self.indexed("delivery/batcher/identity.json")[0]
        self.diagnostics = {}
        self.samples = {}
        for name,source in self.inventory.items():
            family = Path(name).parent
            if family == SAMPLE:
                sample,_ = self.indexed(name)
                key = sample["batcher_ref"]["path"]
                if key in self.samples:
                    raise ValueError(f"multiple capability samples for the canonical probe {key}")
                self.samples[key] = sample,source
            if family != DIAGNOSTICS:
                continue
            path,_ = self.record(source)
            body = decode(path.read_bytes())
            if (path.stem != source["sha256"] or path.suffix != ".json" or set(body) != DIAG_FIELDS
                    or Path(body["canonical_probe_ref"]["path"]).parent != PROBE
                    or Path(body["open_receipt_ref"]["path"]).parent != HOST_OPEN):
                raise ValueError(f"wrong separated diagnostic structure at {path}")
            key = body["canonical_probe_ref"]["path"]
            if key in self.diagnostics:
                raise ValueError(f"multiple diagnostics for the canonical probe {key}")
            self.diagnostics[key] = body,source
        return identity

    def validate_probe(self, path, probe):
        relative = path.relative_to(self.root)
        name = str(relative)
        document = decode(path.read_bytes())
        body,source = self.diagnostics[name]
        canonical,_ = self.record(body["canonical_probe_ref"])
        opened,_ = self.record(body["open_receipt_ref"])
        config = self.logical_identity["config"]
        stable = {"reader":"batcher","inbox":config["inbox"],
                  "submitter":config["submitter"],"source_fixture":config["source_fixture"]}
        exact = (relative.parent == PROBE and path.stem == self.files[path][0] and relative.suffix == ".json"
                 and set(document) == {"delivery","prefix","probe","service"} and document["service"] == "batcher"
                 and set(probe) == CANON_FIELDS and probe["kind"] == "batcher_reconciled_probe"
                 and probe["reader"] == "batcher" and probe["service_identity"] == stable
                 and type(probe["incarnation"]) is int and probe["incarnation"] == 1
                 and canonical == path and opened.stem == body["open_receipt_ref"]["sha256"]
                 and decode(opened.read_bytes()) == self.original_process
                 and self.original_process["config"] == config
                 and body["delivery"] == document["delivery"] and body["prefix"] == document["prefix"]
                 and type(body["child_pid"]) is int and body["child_pid"] == self.process["pid"]
                 and body["job_id"] == probe["request_id"]
                 and HASH.fullmatch(probe["journal_sha256"])
                 and type(probe["command_id"]) is int and probe["command_id"] > 0
                 and all(type(body[key]) is type(probe[key]) and body[key] == probe[key] for key in (
                     "service_identity","incarnation","journal_sha256","tx_hash","nonce","position","command_id")))
        if not exact:
            raise ValueError(f"diagnostic reverse link or stable Batcher identity differs at {path}")
        request = bytes(probe["request_id"]).hex()
        prefix = document["prefix"]
        delivery = document["delivery"]
        headers = [block["hash"] for block in self.canonical["blocks"][:prefix["height"]+1]]
        command = self.batcher_state["commands"][str(probe["command_id"])]
        job = self.batcher_state["jobs"]["0x"+request]
        terminal,terminal_ref = self.indexed(f"delivery/jobs/{request}/terminal.json")
        original_tx = self.inventory[f"delivery/jobs/{request}/raw.bin"]
        original_tx_path,_ = self.record(original_tx)
        tx_hash = probe["tx_hash"]
        height,tx_index,local_log = l1_position(probe["position"])
        original_block = self.canonical["blocks"][height]
        original_transaction = original_block["transactions"][tx_index]
        inclusion = terminal["evidence"]
        observed = inclusion["evidence"]
        receipts = [receipt for receipt in self.canonical["receipts"] if receipt["transactionHash"] == tx_hash]
        load_old_oracles()
        from independent_codec import keccak256
        if (command != ["reconcile",probe["request_id"],headers]
                or probe["command_id"] != 16*delivery["event_id"]+1
                or len(headers)!=prefix["height"]+1 or headers[-1].removeprefix("0x")!=bytes(prefix["hash"]).hex()
                or terminal!=job["terminal"] or terminal!=probe["terminal"] or terminal["outcome"]!="accepted"
                or tx_hash != "0x"+keccak256(original_tx_path.read_bytes()).hex()
                or not uint(probe["nonce"]) or int(original_transaction["nonce"],16)!=probe["nonce"]
                or original_transaction["hash"]!=tx_hash or observed["transaction"]!=original_transaction
                or observed["header"]!=original_block or observed["reader"]!="batcher"
                or inclusion["position"]!=probe["position"] or inclusion["request_id"]!=probe["request_id"]
                or receipts!=[observed["receipt"]] or receipts[0]["status"]!="0x1"
                or int(receipts[0]["logs"][local_log]["logIndex"],16)!=inclusion["rpc_log_index"]):
            raise ValueError(f"canonical probe lacks original reconciled job, receipt or driver prefix at {path}")
        sample,sample_ref = self.samples[name]
        pending_ref = sample["pending_jobs_ref"]
        pending_path,_ = self.record(pending_ref)
        pending = decode(pending_path.read_bytes())
        state = pending["durable_batch_state"]
        snapshot = [entry for entry in state["jobs"] if entry["id"]==probe["request_id"]]
        cursor = probe["cursor"]
        cursor_proof = cursor["evidence"]["read_evidence"]
        historical = {"height":prefix["height"],"returnData":cursor_proof["return_data"],
                      "writtenAt":list(l1_position(cursor["written_at"]))}
        if (sample["batcher_ref"]!=body["canonical_probe_ref"] or sample["delivery"]!=delivery
                or sample["driver"]["l1_prefix"]!=prefix or Path(pending_ref["path"]).parent!=PENDING
                or pending["delivery"]!=delivery or pending["prefix"]!=prefix
                or state["journal_sha256"]!=probe["journal_sha256"] or state["all_accounted"] is not True
                or len(snapshot)!=1 or snapshot[0]["terminal"]!=terminal or snapshot[0]["nonce"]!=probe["nonce"]
                or "0x"+bytes(snapshot[0]["tx_hash"]).hex()!=tx_hash or snapshot[0]["journal_mirror_matches"] is not True
                or pending["named_accepted"]!=inclusion or pending["named_cursor"]!=cursor
                or cursor["reader"]!="batcher" or cursor["as_of"]!=prefix["height"]
                or cursor["domain"]!=config["inbox"]
                or cursor_proof["block_hash"]!=headers[-1] or historical not in self.canonical["historicalCursorReads"]):
            raise ValueError(f"probe does not bind contemporaneous named cursor and durable snapshot at {path}")
        self.probes[name] = {"canonical_probe":body["canonical_probe_ref"],"diagnostic":source,
                            "original_open":body["open_receipt_ref"],"child_pid":body["child_pid"],
                            "service_identity":stable,"incarnation":probe["incarnation"],
                            "journal_sha256":probe["journal_sha256"],"command_id":probe["command_id"],
                            "nonce":probe["nonce"],"tx_hash":tx_hash,"position":probe["position"],
                            "terminal":terminal_ref,"raw_tx":original_tx,"sample":sample_ref,"pending":pending_ref}

    def protocol_graph(self):
        """Prove no raw protocol root reaches an OS process diagnostic."""
        queue = deque(self.manifest[key] for key in ("events","fault_receipts"))
        queue.extend(file_refs(self.manifest["derivation_inputs"]))
        host_families = {DIAGNOSTICS,HOST_OPEN,OPENED}
        host_hashes = {ref["sha256"] for name,ref in self.inventory.items() if Path(name).parent in host_families}
        seen = set()
        reachable_probes = set()
        while queue:
            reference = queue.popleft()
            path,_ = self.record(reference)
            if path in seen:
                continue
            seen.add(path)
            if (reference["sha256"] in host_hashes
                    or path.is_relative_to(self.root) and path.relative_to(self.root).parent in host_families):
                raise ValueError(f"host diagnostic is reachable from protocol: {reference['path']}")
            if path.is_relative_to(self.root):
                relative = path.relative_to(self.root).as_posix()
                if relative in self.probes:
                    reachable_probes.add(relative)
            if path.suffix == ".jsonl":
                for _,_,row in read_json_lines(path):
                    queue.extend(file_refs(row))
            else:
                with path.open("rb") as reader:
                    first = reader.read(64).lstrip()
                if path.suffix == ".json" or first.startswith((b"{",b"[")):
                    try:
                        node = decode(path.read_bytes())
                    except (ValueError,UnicodeError):
                        if path.suffix == ".json":
                            raise
                    else:
                        queue.extend(file_refs(node))
        if not reachable_probes or reachable_probes!=self.probes.keys() or reachable_probes!=self.diagnostics.keys():
            raise ValueError(f"protocol reaches {len(reachable_probes)} canonical probes with "
                             f"{len(self.probes)} raw probes and {len(self.diagnostics)} host diagnostics at {self.root}")
        if any(self.root/probe["sample"]["path"] not in seen for probe in self.probes.values()):
            raise ValueError(f"original capability sample is not reachable from protocol at {self.root}")
        return len(seen)


def report_pin(path, expected, graph, checker):
    data = path.read_bytes()
    actual = digest(data)
    if actual != expected:
        raise ValueError(f"independent arm report digest differs at {path}: {actual}")
    report = decode(data)
    proof = report["provenance"]
    if (proof["checker_sha256"] != checker or proof["evidence_manifest_sha256"] != graph.manifest_pin
            or proof["binary_sha256"] != graph.manifest["binary_sha256"] or report["run_id"] != graph.manifest["run_id"]
            or proof["candidate_commit"] != graph.manifest["candidate_commit"] or report["case_id"] != "E2"
            or proof["capture_argv"] != graph.manifest["capture_argv"]
            or report["layer"]!="end_to_end" or report["report_version"]!="rs05-report-v1"):
        raise ValueError(f"needs independent E2 report with same checker and manifest: {path}")
    checks = {item["check_id"]:item["status"] for item in report["coverage"]}
    if report["status"]=="PASS" and (report["first_difference"] is not None or report["first_gap"] is not None
            or len(checks)!=len(report["coverage"]) or set(checks.values())!={"PASS"} or not ARM_CHECKS <= checks.keys()):
        raise ValueError(f"PASS report does not cover the independent signature, receipt and stop checks at {path}")
    return {"path":str(path.resolve()),"sha256":actual,"checker_sha256":checker,"status":report["status"],
            "first":report["first_difference"] or report["first_gap"]}


def compare_files(left, right, name, baseline, paused):
    path_a,_ = baseline.record(left)
    path_b,_ = paused.record(right)
    difference = None
    if name=="frames":
        with path_a.open("rb") as a,path_b.open("rb") as b:
            offset = 0
            while True:
                chunk_a,chunk_b = a.read(1<<20),b.read(1<<20)
                if chunk_a!=chunk_b:
                    delta = next((i for i,(x,y) in enumerate(zip(chunk_a,chunk_b)) if x!=y),
                                 min(len(chunk_a),len(chunk_b)))
                    difference = {"byte_offset":offset+delta}
                    break
                if not chunk_a:
                    break
                offset += len(chunk_a)
    else:
        # Graph.walk already checks JSONL syntax for both pinned originals.
        with path_a.open("rb") as a,path_b.open("rb") as b:
            for line,(left_raw,right_raw) in enumerate(zip_longest(a,b),1):
                if left_raw!=right_raw:
                    difference = {"line":line,"baseline":None if left_raw is None else decode(left_raw),
                                  "paused":None if right_raw is None else decode(right_raw)}
                    break
    return {"baseline":left,"paused":right,"byte_equal":difference is None,"first_difference":difference}


def audit(args):
    original_path = str(args.baseline.resolve()/"manifest.json")
    a = SeparatedGraph(args.baseline,args.baseline_sha256,set(),args.review_card_sha256)
    b = SeparatedGraph(args.paused,args.paused_sha256,{(original_path,args.baseline_sha256)},args.review_card_sha256)
    fields = ("candidate_commit","binary_sha256","case_id","run_id","scenario","profile","materials","seeds","end")
    if (any(a.manifest[key]!=b.manifest[key] for key in fields)
            or a.manifest["candidate_commit"]!=args.candidate or a.manifest.get("wall_pause") is not None
            or b.manifest["paired_baseline"]!={"path":original_path,"sha256":args.baseline_sha256}):
        raise ValueError("pair candidate, inputs or baseline binding differ")
    source_cases = [report_pin(args.baseline_report,args.baseline_report_sha256,a,args.checker_sha256),
                    report_pin(args.paused_report,args.paused_report_sha256,b,args.checker_sha256)]
    results = Results()
    graphs = []
    for arm,graph in (("baseline",a),("paused",b)):
        card = decode(graph.archive.read("inputs/review-card.json").raw)
        if (card["candidate_commit"]!=args.candidate or card["m1_smoke_sha256"]!=graph.manifest["binary_sha256"]["m1-smoke"]
                or card["checker_sha256"]!=args.checker_sha256):
            raise ValueError(f"approval card candidate, executable or checker pin differs at {graph.root}")
        graph.walk()
        original_nodes = graph.protocol_graph()
        verify_streams(graph.archive,graph.manifest,Case(results,graph.manifest),arm)
        graphs.append({"root":str(graph.root),"manifest_sha256":graph.manifest_pin,
                       "file_count":len(graph.files),"verified_links":graph.reference_count,
                       "protocol_reachable_files":original_nodes,"host_probes":graph.probes,
                       "process":graph.process})
    witness = b.archive.ref(b.manifest["wall_pause_receipt"])
    verify_pause(b.archive,b.manifest,witness,b.archive.ref(b.manifest["events"]),Case(results,b.manifest))
    protocols = compare_files(a.manifest["events"],b.manifest["events"],"events",a,b)
    original_faults = compare_files(a.manifest["fault_receipts"],b.manifest["fault_receipts"],"original fault receipts",a,b)
    streams = {name:compare_files(a.manifest["pair_streams"][name],b.manifest["pair_streams"][name],name,a,b)
               for name in STREAMS}
    actor = all(a.process[key]==b.process[key] for key in ("opening_delivery","opening_state","identity","state"))
    comparisons = {"events":protocols,"original_faults":original_faults,**streams}
    differences = [{"stream":name,**part["first_difference"]}
                   for name,part in comparisons.items() if not part["byte_equal"]]
    for field in ("last_tick_us","event_count","last_committed_event","stop_reason","positions","native_roots","derivation_inputs"):
        if a.manifest[field]!=b.manifest[field]:
            differences.append({"manifest_field":field,"baseline":a.manifest[field],"paused":b.manifest[field]})
    if not actor:
        differences.append({"artifact":"delivery/batcher","rule":"stable identity and persisted logical state",
                            "baseline_identity":a.process["identity"],"paused_identity":b.process["identity"],
                            "baseline_state":a.process["state"],"paused_state":b.process["state"]})
    status = ("DIFFERENT" if differences or results.differences else
              "INCONCLUSIVE" if results.gaps or any(report["status"]!="PASS" for report in source_cases) else "MATCH")
    return {"scope":"sealed e461 E2 protocol byte comparison with separate original host diagnostics",
            "status":status,"candidate":args.candidate,"card_sha256":args.review_card_sha256,
            "checker_sha256":args.checker_sha256,"tool_sha256":digest(Path(__file__).read_bytes()),
            "graph_dependency_sha256":digest(Path(__file__).with_name("pair_original_graph.py").read_bytes()),
            "case_reports":source_cases,"last_tick_us":a.manifest["last_tick_us"],
            "pause":decode(witness.raw),"events":protocols,"original_fault_receipts":original_faults,"streams":streams,
            "same_persisted_batcher_identity_and_logical_state":actor,
            "graphs":graphs,"first_difference":(differences or results.differences or [None])[0],
            "missing":results.gaps,"checker_argv":sys.argv}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for option in ("baseline","paused","baseline-report","paused-report","report"):
        parser.add_argument("--"+option,type=Path,required=True)
    for option in ("baseline-sha256","paused-sha256","baseline-report-sha256","paused-report-sha256",
                   "review-card-sha256","checker-sha256","candidate"):
        parser.add_argument("--"+option,required=True)
    args=parser.parse_args()
    if any(args.report.resolve().is_relative_to(path.resolve()) for path in (args.baseline,args.paused)):
        parser.error("write only outside the original sealed roots")
    try:
        report=audit(args)
    except (OSError,ValueError,KeyError,IndexError,TypeError,AssertionError) as error:
        report={"status":"INCONCLUSIVE","first_unverifiable_original":str(error),"checker_argv":sys.argv,
                "tool_sha256":digest(Path(__file__).read_bytes())}
    with args.report.open("x",encoding="utf-8") as out:
        json.dump(report,out,ensure_ascii=False,indent=2);out.write("\n")
    print(report["status"],args.report,report.get("first_unverifiable_original",""),flush=True)
    return 0 if report["status"]=="MATCH" else 1


if __name__=="__main__":
    sys.exit(main())
