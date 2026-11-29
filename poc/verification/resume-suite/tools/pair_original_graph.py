"""Compare a sealed E2 pair after proving its one typed host diagnostic."""

import argparse
from collections import Counter, deque
import hashlib
from itertools import zip_longest
import json
from pathlib import Path, PurePosixPath
import re
import sys

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from archive import Archive, decode, digest
from pair_evidence import EVENT_REFS, STREAMS, verify_pause, verify_streams
from rules import Results
from suite import Case

HASH = re.compile(r"[0-9a-f]{64}")
PROBE_FIELDS = {"child_pid","command_id","cursor","journal_sha256","kind","nonce",
                "position","reader","request_id","terminal","tx_hash"}


def file_refs(value):
    if isinstance(value,dict):
        if "path" in value and "sha256" in value and isinstance(value["path"],str) and isinstance(value["sha256"],str):
            yield value
        for child in value.values():
            yield from file_refs(child)
    elif isinstance(value,list):
        for child in value:
            yield from file_refs(child)


def read_json_lines(path):
    with path.open("rb") as stream:
        for number,raw in enumerate(stream,1):
            if not raw.endswith(b"\n"):
                raise ValueError(f"incomplete sealed JSONL: {path}:{number}")
            try:
                yield number,raw,decode(raw)
            except ValueError as error:
                raise ValueError(f"invalid sealed JSONL: {path}:{number}: {error}") from error


class Graph:
    """Hash every reference before any semantic projection or cross-arm comparison."""

    def __init__(self, root, manifest_pin, allowed_external, card_pin):
        self.archive = Archive(root)
        self.root = self.archive.root
        raw = self.archive.read("manifest.json")
        if raw.sha256 != manifest_pin or (self.root/"manifest.sha256").read_text().split()[0] != manifest_pin:
            raise ValueError(f"manifest digest differs at {root}")
        self.manifest = decode(raw.raw)
        self.manifest_pin = manifest_pin
        card = self.archive.read("inputs/review-card.json")
        if card.sha256 != card_pin:
            raise ValueError(f"review card does not match approval at {root}")
        external = {(ref["path"],ref["sha256"]) for ref in file_refs(decode(card.raw))
                    if Path(ref["path"]).is_absolute()}
        self.allowed = external | allowed_external
        self.files = {}
        self.locations = {}
        self.inventory = {}
        self.reference_count = 0
        self.probes = {}
        self.copied_baseline = None

    def locate(self, reference):
        name, expected = reference["path"],reference["sha256"]
        if not HASH.fullmatch(expected):
            raise ValueError(f"invalid linked SHA-256: {name}")
        p = PurePosixPath(name)
        if p.is_absolute():
            local = Path(name)
            if local.is_relative_to(self.root):
                if name not in self.locations:
                    if local.resolve() != local:
                        raise ValueError(f"symlink in sealed package: {name}")
                    self.locations[name] = local
                return self.locations[name]
            if (name,expected) not in self.allowed:
                raise ValueError(f"unregistered external FileRef: {name}")
            return Path(name).resolve(strict=True)
        if p.as_posix()!=name or ".." in p.parts or name==".":
            raise ValueError(f"noncanonical FileRef: {name}")
        if name not in self.locations:
            original = self.root/name
            if original.resolve() != original:
                raise ValueError(f"symlink in sealed package: {name}")
            self.locations[name] = original
        return self.locations[name]

    def record(self, ref):
        self.reference_count += 1
        original = self.locate(ref)
        if original not in self.files:
            if not original.is_file():
                raise ValueError(f"FileRef not a regular file: {original}")
            with original.open("rb") as stream:
                actual = hashlib.file_digest(stream,"sha256").hexdigest()
            self.files[original] = actual,original.stat().st_size
            new = True
        else:
            new = False
        actual,size = self.files[original]
        if ref["sha256"] != actual or "size_bytes" in ref and ref["size_bytes"] != size:
            raise ValueError(f"FileRef differs from original bytes: {ref['path']} ({actual}, {size} bytes)")
        return original,new

    def walk(self):
        inventory_path,_ = self.record(self.manifest["runtime_files"])
        for _,_,row in read_json_lines(inventory_path):
            if row["path"] in self.inventory:
                raise ValueError(f"duplicate original inventory path: {row['path']}")
            self.inventory[row["path"]] = row
        queue = deque([*file_refs(self.manifest), *self.inventory.values()])
        if self.manifest["termination"] != "complete" or self.manifest["execution"] != "EXECUTED":
            raise ValueError("both original archives must be complete actual runs")
        while queue:
            reference = queue.popleft()
            path,new = self.record(reference)
            if not new or not path.is_relative_to(self.root):
                continue
            if path == self.root/"inputs/baseline-manifest.json":
                original = self.manifest["paired_baseline"]
                external,_ = self.record(original)
                if path.read_bytes() != external.read_bytes():
                    raise ValueError("archived baseline manifest differs from the bound baseline original")
                # Its relative references were already opened under the verified baseline root.
                self.copied_baseline = {"copy":reference,"rooted_at":str(external.parent),"original":original}
                continue
            if path.suffix == ".jsonl":
                for _,_,row in read_json_lines(path):
                    queue.extend(file_refs(row))
            else:
                with path.open("rb") as source:
                    head = source.read(64).lstrip()
                if path.suffix == ".json" or head.startswith((b"{",b"[")):
                    try:
                        document = decode(path.read_bytes())
                    except (ValueError,UnicodeError) as error:
                        if path.suffix == ".json":
                            raise ValueError(f"invalid sealed JSON: {path}: {error}") from error
                    else:
                        queue.extend(file_refs(document))
        self.process = self.batcher_identity()
        for path in self.files:
            if path.parent != self.root/"rs03/live-service-probe" or path.suffix != ".json":
                continue
            document = decode(path.read_bytes())
            if document.get("service") == "batcher" and "probe" in document:
                self.validate_probe(path,document["probe"])

    def indexed(self, name):
        reference = self.inventory[name]
        path,_ = self.record(reference)
        return decode(path.read_bytes()),reference

    def batcher_identity(self):
        trace,_ = self.record(self.inventory["runtime/trace.jsonl"])
        opens = [(line,row) for line,_,row in read_json_lines(trace) if row["kind"] == "ResumeBatcherOpened"]
        if len(opens) != 1:
            raise ValueError(f"expected one original E2 Batcher open at {self.root}")
        line,row = opens[0]
        reference = row["detail"]["raw_ref"]
        if self.inventory[reference["path"]]["sha256"] != reference["sha256"]:
            raise ValueError("Batcher opening receipt differs from the sealed inventory")
        opened,_ = self.record(reference)
        event = decode(opened.read_bytes())
        process = event["process"]
        identity,identity_ref = self.indexed("delivery/batcher/identity.json")
        state,state_ref = self.indexed("delivery/batcher/state.json")
        pid = process["pid"]
        if (set(event) != {"delivery","process"} or set(process) != {
                "config","event","identity","jobs","journal","journal_hash","pid"}
                or process["event"] != "opened" or process["identity"] != "batcher"
                or identity["role"] != "batcher:batcher"
                or type(pid) is not int or pid <= 0 or pid == self.manifest["runtime"]["pid"]
                or process["journal"] != str(self.root/"delivery/batcher")
                or row["tick_us"] != event["delivery"]["delivered_tick_us"]):
            raise ValueError("Batcher opened receipt, PID, identity or original journal does not bind this arm")
        original,_ = self.record(self.manifest["derivation_inputs"]["l1_bundle"])
        self.canonical = decode(original.read_bytes())
        self.batcher_state = state
        return {"pid":pid,"hub_pid":self.manifest["runtime"]["pid"],"journal":process["journal"],
                "opened":reference,"trace_row":line,"opening_delivery":event["delivery"],
                "opening_state":{key:value for key,value in process.items() if key not in {"pid","journal"}},
                "identity":identity_ref,"state":state_ref}

    def validate_probe(self, path, probe):
        relative = path.relative_to(self.root)
        if str(relative) in self.probes:
            return
        document = decode(path.read_bytes())
        if (relative.parent != Path("rs03/live-service-probe") or self.files[path][0] != relative.stem
                or relative.suffix != ".json" or set(document) != {"delivery","prefix","probe","service"}
                or document["service"] != "batcher" or set(probe) != PROBE_FIELDS
                or probe["kind"] != "batcher_reconciled_probe" or probe["reader"] != "batcher"
                or type(probe["child_pid"]) is not int or probe["child_pid"] != self.process["pid"]):
            raise ValueError(f"not the documented Batcher host PID field: {relative}")
        command_id = probe["command_id"]
        request = probe["request_id"]
        request_hex = bytes(request).hex()
        command = self.batcher_state["commands"][str(command_id)]
        job = self.batcher_state["jobs"]["0x"+request_hex]
        terminal, terminal_ref = self.indexed(f"delivery/jobs/{request_hex}/terminal.json")
        job_raw = self.inventory[f"delivery/jobs/{request_hex}/raw.bin"]
        height = document["prefix"]["height"]
        headers = [b["hash"] for b in self.canonical["blocks"][:height+1]]
        if (len(headers) != height+1 or bytes(document["prefix"]["hash"]).hex() != headers[-1].removeprefix("0x")
                or command != ["reconcile",request,headers]
                or terminal != job["terminal"] or terminal != probe["terminal"]
                or type(command_id) is not int or not HASH.fullmatch(probe["journal_sha256"])):
            raise ValueError(f"owner reconcile command or persisted terminal differs at {relative}")
        tx_hash = probe["tx_hash"]
        matches = [tx for block in self.canonical["blocks"] for tx in block["transactions"] if tx["hash"] == tx_hash]
        if len(matches) != 1 or int(matches[0]["nonce"],16) != probe["nonce"]:
            raise ValueError(f"owner probe original tx or nonce differs at {relative}")
        self.probes[str(relative)] = {"raw_sha256":self.files[path][0],"probe_child_pid":probe["child_pid"],
            "command_id":command_id,"request_id":request_hex,"nonce":probe["nonce"],"tx_hash":tx_hash,
            "prefix":document["prefix"],"journal_sha256":probe["journal_sha256"],"terminal":terminal_ref,"raw_tx":job_raw}


class Comparator:
    def __init__(self, baseline, paused):
        self.baseline = baseline
        self.paused = paused
        self.cached = {}

    def compare(self, a, b, loc=(), files=None):
        if type(a) is not type(b):
            return (loc, "different value types", a, b),False
        if isinstance(a,dict):
            if a.keys()!=b.keys():
                return (loc, "different object fields", sorted(a), sorted(b)),False
            if set(a)=={"path","sha256"}:
                return self.references(a,b,loc)
            host = False
            for key in sorted(a):
                at = (*loc,key)
                if key=="child_pid" and files is not None and loc==("probe",) and a[key]!=b[key]:
                    self.baseline.validate_probe(files[0],a)
                    self.paused.validate_probe(files[1],b)
                    host = True
                    continue
                difference,allowed = self.compare(a[key],b[key],at,files)
                if difference:
                    return difference,False
                host |= allowed
            return None,host
        if isinstance(a,list):
            if len(a)!=len(b):
                return (loc, "different ordered lengths", len(a),len(b)),False
            host = False
            for i,(left,right) in enumerate(zip(a,b,strict=True)):
                difference,allowed = self.compare(left,right,(*loc,i),files)
                if difference:
                    return difference,False
                host |= allowed
            return None,host
        return ((loc,"different values",a,b),False) if a!=b else (None,False)

    def references(self, a, b, loc):
        ap,_ = self.baseline.record(a)
        bp,_ = self.paused.record(b)
        if a == b:
            return None,False
        key = ap,bp
        if key not in self.cached:
            self.cached[key] = self.contents(a,b,ap,bp)
        difference,host = self.cached[key]
        if difference:
            return ((*loc,f"{a['path']} ↔ {b['path']}",*difference[0]),*difference[1:]),False
        return None,host

    def contents(self, a, b, ap, bp):
        try:
            left = decode(ap.read_bytes())
            right = decode(bp.read_bytes())
        except (ValueError,UnicodeError):
            return ((),"different opaque original files",a,b),False
        if a["path"] != b["path"]:
            address_a = address_family(ap,self.baseline.root,a["sha256"],left)
            address_b = address_family(bp,self.paused.root,b["sha256"],right)
            if address_a is None or address_a != address_b:
                return ((),"different FileRef locations outside verified content addressing",a,b),False
        difference,host = self.compare(left,right,(),(ap,bp))
        if difference is None and not host:
            return ((),"different bytes without a validated host difference",a,b),False
        return difference,host


def address_family(path, root, sha, document):
    if not path.is_relative_to(root):
        return None
    relative = path.relative_to(root)
    if path.stem == sha:
        return relative.parent,path.suffix,""
    # live_governance.rs:1131–1140 names these typed snapshots by signer and raw digest.
    named = re.fullmatch(r"signer-([012])-(observation|received)-([0-9a-f]{64})\.json", path.name)
    if relative.parent == Path("live-governance") and named and named[3] == sha and isinstance(document,dict):
        kind = "live_signer_observation" if named[2] == "observation" else "received"
        if document.get("kind")==kind and document.get("reader")==f"signer{named[1]}":
            return relative.parent,path.suffix,f"signer-{named[1]}-{named[2]}"
    return None


def events_compare(base, paused):
    compared = Comparator(base,paused)
    left = base.locate(base.manifest["events"])
    right = paused.locate(paused.manifest["events"])
    first_raw, first_remaining, count = None,None,0
    affected, raw_families = set(),Counter()
    for a,b in zip_longest(read_json_lines(left),read_json_lines(right)):
        count += 1
        if a is None or b is None:
            first_remaining = first_remaining or {"line":count,"kind":"different event count"}
            continue
        if a[1] == b[1]:
            continue
        raw_families[a[2]["kind"]] += 1
        if first_raw is None:
            first_raw = {"line":a[0],"seq":a[2]["seq"],"tick_us":a[2]["delivery"]["delivered_tick_us"],
                         "kind":a[2]["kind"],"baseline_line_sha256":digest(a[1]),"paused_line_sha256":digest(b[1]),
                         "baseline_raw_ref":a[2]["raw_ref"],"paused_raw_ref":b[2]["raw_ref"]}
        difference,host = compared.compare(a[2],b[2])
        if difference is not None or not host:
            if first_remaining is None:
                first_remaining = {"line":a[0],"seq":a[2]["seq"],"event":a[2]["kind"],
                                   "first_difference":difference or [[], "unexplained event bytes", None, None]}
        else:
            affected.add(a[2]["seq"])
    return {"count":count,"first_raw":first_raw,"first_remaining":first_remaining,
            "raw_differing_kinds":dict(raw_families),"host_affected_sequences":sorted(affected)},affected


def stream_compare(base, paused, affected):
    output = {}
    for name in STREAMS:
        ref_a = base.manifest["pair_streams"][name]
        ref_b = paused.manifest["pair_streams"][name]
        a,b = base.locate(ref_a),paused.locate(ref_b)
        item = {"baseline":ref_a,"paused":ref_b,"byte_equal":ref_a["sha256"]==ref_b["sha256"],
                "first_remaining":None,"host_affected_rows":[]}
        if not item["byte_equal"]:
            if name in {"frames","fault_receipts"}:
                item["first_remaining"] = "raw frame tape or raw fault projection differs"
            else:
                for left,right in zip_longest(read_json_lines(a),read_json_lines(b)):
                    if left is None or right is None:
                        item["first_remaining"] = item["first_remaining"] or "different projected row count"
                        continue
                    if left[1] == right[1]:
                        continue
                    x,y = left[2],right[2]
                    # Per-arm source projection is checked independently by verify_streams.
                    fields = {key for key in x.keys() & y.keys() if type(x[key]) is not type(y[key]) or x[key]!=y[key]}
                    if x.keys()==y.keys() and x["seq"]==y["seq"] and x["seq"] in affected and fields and fields <= set(EVENT_REFS):
                        item["host_affected_rows"].append({"line":left[0],"seq":x["seq"],"changed_refs":sorted(fields)})
                    elif item["first_remaining"] is None:
                        item["first_remaining"] = {"line":left[0],"baseline":x,"paused":y}
        output[name] = item
    return output


def audit(args):
    baseline_manifest = str((args.baseline.resolve(strict=True)/"manifest.json"))
    a = Graph(args.baseline,args.baseline_sha256,set(),args.review_card_sha256)
    b = Graph(args.paused,args.paused_sha256,{(baseline_manifest,args.baseline_sha256)},args.review_card_sha256)
    fields = ("candidate_commit","binary_sha256","scenario","profile","materials","case_id","run_id","seeds",
              "end","last_tick_us","event_count","positions")
    if (any(a.manifest[key]!=b.manifest[key] for key in fields) or a.manifest["case_id"]!="E2"
            or b.manifest["paired_baseline"] != {"path":baseline_manifest,"sha256":args.baseline_sha256}
            or a.manifest.get("wall_pause") is not None or b.manifest.get("wall_pause") is None):
        raise ValueError("pair identity differs at pinned candidate, input, stop or paused baseline")
    for graph in (a,b):
        graph.walk()
    results = Results()
    base_case, paused_case = Case(results,a.manifest),Case(results,b.manifest)
    verify_streams(a.archive,a.manifest,base_case,"baseline")
    verify_streams(b.archive,b.manifest,paused_case,"paused")
    witness = b.archive.ref(b.manifest["wall_pause_receipt"])
    verify_pause(b.archive,b.manifest,witness,b.archive.ref(b.manifest["events"]),paused_case)
    match, affected = events_compare(a,b)
    streams = stream_compare(a,b,affected)
    same_actor = (a.process["opening_state"]==b.process["opening_state"]
                  and a.process["opening_delivery"]==b.process["opening_delivery"]
                  and a.process["identity"]["sha256"]==b.process["identity"]["sha256"]
                  and a.process["state"]["sha256"]==b.process["state"]["sha256"])
    agree = (same_actor and not (results.differences or results.gaps) and match["first_remaining"] is None
             and match["count"]==a.manifest["event_count"]
             and all(lane["first_remaining"] is None for lane in streams.values()))
    difference = results.differences or [lane["first_remaining"] for lane in streams.values() if lane["first_remaining"]]
    verdict = "MATCH" if agree else "DIFFERENT" if (
        difference or match["first_remaining"] or not same_actor) else "INCONCLUSIVE"
    preserved = []
    for file in args.preserved_report:
        data = file.read_bytes()
        preserved.append({"path":str(file.resolve()),"sha256":digest(data)})
    return {"scope":"sealed E2 original pair with one verified Batcher host diagnostic field",
            "status":verdict,"raw_event_status":"DIFFERENT" if match["first_raw"] else "MATCH",
            "baseline_manifest_sha256":a.manifest_pin,"paused_manifest_sha256":b.manifest_pin,
            "review_card_sha256":args.review_card_sha256,"last_tick_us":a.manifest["last_tick_us"],
            "file_graphs":[{"root":str(g.root),"files_opened_and_sha256_verified":len(g.files),
                            "sealed_inventory_files":len(g.inventory),"file_ref_links_checked":g.reference_count,
                            "copied_baseline_manifest":g.copied_baseline}
                           for g in (a,b)],
            "process":{"same_actor_identity_opening_and_durable_behavior":same_actor,
                       "baseline":a.process,"paused":b.process,"baseline_probes":a.probes,"paused_probes":b.probes},
            "leaf_rule":{"object":"rs03/live-service-probe/<sha256>.json",
                         "type":"service=batcher, probe.kind=batcher_reconciled_probe, probe.reader=batcher",
                         "field":"probe.child_pid","original_process_pid_bound":True},
            "pause":decode(witness.raw),"events":match,"streams":streams,"coverage":sorted(results.passed),
            "differing_projections":results.differences,"missing":results.gaps,"preserved_reports":preserved,
            "checker_argv":sys.argv,"audit_tool_sha256":digest(Path(__file__).read_bytes())}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline",type=Path,required=True)
    parser.add_argument("--baseline-sha256",required=True)
    parser.add_argument("--paused",type=Path,required=True)
    parser.add_argument("--paused-sha256",required=True)
    parser.add_argument("--review-card-sha256",required=True)
    parser.add_argument("--preserved-report",type=Path,action="append",default=[])
    parser.add_argument("--report",type=Path,required=True)
    args = parser.parse_args()
    if any(args.report.resolve().is_relative_to(path.resolve()) for path in (args.baseline,args.paused)):
        parser.error("write only outside the original sealed roots")
    try:
        result = audit(args)
    except (OSError,ValueError,KeyError,TypeError,AssertionError) as error:
        result = {"status":"INCONCLUSIVE","first_unverifiable_original":str(error),
                  "checker_argv":sys.argv,"audit_tool_sha256":digest(Path(__file__).read_bytes())}
    with args.report.open("x",encoding="utf-8") as target:
        json.dump(result,target,ensure_ascii=False,indent=2)
        target.write("\n")
    print(result["status"],args.report,result.get("first_unverifiable_original",""),flush=True)
    return 0 if result["status"]=="MATCH" else 1


if __name__ == "__main__":
    sys.exit(main())
