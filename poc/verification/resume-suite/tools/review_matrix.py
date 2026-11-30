"""Review named, sealed Release attempts without starting the runtime."""

import argparse
import datetime
import fcntl
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import time

REPO = Path(__file__).resolve().parents[4]
CHECKER = REPO / "poc/verification/resume-suite/check.py"
PRIMARY = ("E2", "E2-pause", "P1", "B1")
T11 = {"E2-t11-late-expired":"late", "E2-t11-expire-equality":"equality"}
FINAL_HELPER_SHA = "aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read(path):
    data = path.read_bytes()
    return json.loads(data), digest(data)


def write(path, data):
    path.parent.mkdir(parents=True,exist_ok=True)
    draft = path.with_suffix(path.suffix+".tmp")
    draft.write_text(json.dumps(data,ensure_ascii=False,indent=2)+"\n",encoding="utf-8")
    draft.replace(path)


def timestamp():
    return datetime.datetime.now(datetime.timezone.utc).isoformat()


def fingerprint(checker=CHECKER):
    files = {p.name:digest(p.read_bytes()) for p in checker.parent.glob("*.py") if not p.name.startswith("test_")}
    return digest(json.dumps(files,sort_keys=True,separators=(",",":")).encode())


def load_card(job, args):
    card = job / "coordinator/b813a51-short-matrix-review-card.json"
    value, sha = read(card)
    catalog = json.loads(subprocess.check_output(
        ["git","-C",str(REPO),"show",f"{args.candidate}:poc/scenarios/resume-suite/catalog.json"]))
    expected = set(catalog["cases"]) - {*PRIMARY,*T11,"resume-long-v2"}
    order = value["ordered_remaining_cases"]
    if (sha != args.matrix_card_sha256 or value["candidate_commit"] != args.candidate
            or value["m1_smoke_sha256"] != args.binary_sha256
            or len(order) != 39 or len(set(order)) != 39 or set(order) != expected):
        raise ValueError("pinned short matrix card does not match the 39 frozen case IDs")
    return order


def phase(manifest):
    return "E2-pause" if manifest["case_id"] == "E2" and manifest.get("wall_pause") else manifest["case_id"]


def sealed_attempts(rs06, queue):
    found = set(rs06.glob("formal-b813a51-*"))
    if queue.is_dir():
        found.update(p.parent for p in queue.rglob("manifest.sha256"))
        found.update(p.parent for p in queue.rglob("live.json"))
    return sorted(p for p in found if p.is_dir() and not p.is_symlink())


def receipt(attempt):
    seal = attempt / "manifest.sha256"
    if not seal.is_file():
        return None
    try:
        expected = seal.read_text().split()[0]
        manifest, actual = read(attempt/"manifest.json")
    except (OSError,IndexError,json.JSONDecodeError):
        return None
    if expected != actual:
        raise ValueError(f"sha256 mismatch: {attempt}/manifest.json")
    return manifest,actual


def first_finding(report):
    return report.get("first_difference") or report.get("first_gap")


def bind_report(path, manifest, pin, checker=None):
    if not path.is_file():
        return None
    try:
        body, sha = read(path)
    except (OSError,json.JSONDecodeError):
        return None
    meta = body["provenance"]
    if (meta["candidate_commit"] != manifest["candidate_commit"] or meta["binary_sha256"] != manifest["binary_sha256"]
            or meta["evidence_manifest_sha256"] != pin or body["case_id"] != manifest["case_id"]
            or body["run_id"] != manifest["run_id"] or checker is not None and meta["checker_sha256"] != checker):
        return None
    return {"file":str(path),"sha256":sha,"checker_commit":meta["checker_commit"],
            "checker_sha256":meta["checker_sha256"],"status":body["status"],"layer":body["layer"],
            "reason":body["reason"],"first_difference":body["first_difference"],"first_gap":body["first_gap"],
            "first":first_finding(body),"argv":meta["checker_argv"]}


def execute(attempt, manifest, pin, out, checker, component):
    target = out/"reports"/pin/checker
    state = target/"replay.json"
    report = target/"report.json"
    if state.is_file():
        saved,_ = read(state)
        saved["report"] = bind_report(report,manifest,pin,checker)
        return saved
    existing = bind_report(report,manifest,pin,checker)
    if existing:
        return {"exit_code":None,"report":existing}
    target.mkdir(parents=True,exist_ok=True)
    argv = [sys.executable,"-B",str(CHECKER),"--scope","case","--bundle",str(attempt),
            "--manifest-sha256",pin,"--report",str(report)]
    helper = attempt/"inputs/bin/final-helper"
    if not component and helper.is_file():
        argv.extend(("--final-helper",str(helper),"--final-helper-sha256",FINAL_HELPER_SHA))
    log = target/"checker.log"
    with log.open("w",encoding="utf-8") as output:
        status = subprocess.run(["nice","-n","17",*argv],cwd=REPO,stdout=output,stderr=subprocess.STDOUT,
                                check=False).returncode
    item = bind_report(report,manifest,pin,checker)
    lines = log.read_text(encoding="utf-8",errors="replace").splitlines()
    saved = {"exit_code":status,"report":item,"log":str(log),"argv":argv,
             "diagnostic":lines[-1] if lines and item is None else None}
    write(state,saved)
    if item is None or item["status"] != "PASS":
        print(json.dumps({"attempt":str(attempt),"manifest_sha256":pin,"replay":saved},ensure_ascii=False),flush=True)
    return saved


def summarize(attempt, manifest, pin, scope, context):
    args, job, out, checker = context
    item = {"attempt":str(attempt),"case":phase(manifest),"scope":scope,"manifest_sha256":pin,
            "execution":manifest["execution"],"termination":manifest["termination"],
            "last_tick_us":manifest.get("last_tick_us"),"stop_reason":manifest.get("stop_reason"),
            "pending":manifest.get("pending",[])}
    if manifest["execution"] == "NOT_RUN":
        item["status"] = "NOT_RUN"
        return item
    if scope != "component":
        expected_card = args.primary_card_sha256 if scope == "primary" else args.matrix_card_sha256
        if (manifest["candidate_commit"] != args.candidate
                or manifest["binary_sha256"].get("m1-smoke") != args.binary_sha256
                or digest((attempt/"inputs/review-card.json").read_bytes()) != expected_card):
            raise ValueError(f"release, binary or review card binding differs: {attempt}")
    elif (manifest["layer"] != "component" or manifest["verification_scope"] != "state_machine"
          or manifest["case_id"] not in T11):
        raise ValueError("T11 archive is not the original directed component")
    old = bind_report(attempt/"rs05-report.json",manifest,pin)
    if scope == "primary":
        existing = job/"rs05/release-b813a51"
        prior = next((bound for path in sorted(existing.glob(attempt.name+".independent-*.json"))
                      if (bound := bind_report(path,manifest,pin,checker)) is not None),None)
        replay = {"report":prior} if prior else execute(attempt,manifest,pin,out,checker,False)
    else:
        replay = execute(attempt,manifest,pin,out,checker,scope=="component")
    current = replay["report"]
    item.update(runner=old,independent=current,status=current["status"] if current else "INCONCLUSIVE")
    if current is None:
        item["offline_gap"] = replay.get("diagnostic") or "independent case report still pending"
    if old is not None and current is not None:
        item["report_comparison"] = {
            "same_status":old["status"]==current["status"],
            "same_first_difference":old["first_difference"]==current["first_difference"],
            "runner_first":old["first"],"independent_first":current["first"],
        }
    return item


def matrix_snapshot(args, job, queue, out, order, checker):
    records, problems, running = [], [], {}
    context = args,job,out,checker
    queue_source = queue/"queue.json"
    if queue_source.is_file():
        queue_input, queue_sha = read(queue_source)
        if (queue_input["candidate_commit"] != args.candidate
                or queue_input["review_card"]["sha256"] != args.matrix_card_sha256
                or [row["case_id"] for row in queue_input["ordered_cases"]] != order):
            raise ValueError("actual queue differs from the pinned case order")
    else:
        queue_sha = None
    queue_state = None
    if (queue/"state.json").is_file():
        queue_state,_ = read(queue/"state.json")
    for path in sealed_attempts(job/"rs06",queue):
        try:
            sealed = receipt(path)
            if sealed is None:
                live_path = path/"live.json"
                if live_path.is_file():
                    live,_ = read(live_path)
                    if live.get("candidate_commit")==args.candidate:
                        invoke,_ = read(path/"inputs/runtime-invocation.json")
                        live["case"] = phase(invoke)
                        running[str(path)] = live
                continue
            manifest,pin = sealed
            tag = phase(manifest)
            if tag not in {*PRIMARY,*order} or manifest["candidate_commit"] != args.candidate:
                continue
            scope = "primary" if tag in PRIMARY else "matrix"
            records.append(summarize(path,manifest,pin,scope,context))
        except (OSError,ValueError,KeyError,subprocess.SubprocessError) as error:
            problems.append({"attempt":str(path),"detail":str(error)})
    for key,arm in T11.items():
        path = job/"rs05/t11-66b6edc-r4"/arm
        try:
            manifest,pin = receipt(path)
            if manifest["case_id"] != key:
                raise ValueError(f"T11 arm identity differs at {path}")
            records.append(summarize(path,manifest,pin,"component",context))
        except (OSError,ValueError,KeyError,TypeError,subprocess.SubprocessError) as error:
            problems.append({"attempt":str(path),"detail":str(error)})
    case_rows = {}
    for key in (*PRIMARY,*order,*T11):
        attempts = [row for row in records if row["case"]==key]
        executed = [row for row in attempts if row["execution"]!="NOT_RUN"]
        latest = (executed or attempts or [None])[-1]
        active = next((item for item in running.values() if item["case"]==key),None)
        status = "RUNNING" if active else "NOT_RUN" if latest is None else latest["status"]
        case_rows[key] = {"status":status,"active":active,
                          "latest_observed":latest,"attempt_count":len(attempts)}
    boundary = REPO/"poc/verification/resume-suite/boundary-coverage.json"
    paired_audit = None
    supplement = out/"E2-pair-original-graph.json"
    pair_pins = [(case_rows[case]["latest_observed"] or {}).get("manifest_sha256") for case in ("E2","E2-pause")]
    if supplement.is_file() and all(pair_pins):
        body,sha = read(supplement)
        if [body["baseline_manifest_sha256"],body["paused_manifest_sha256"]] == pair_pins:
            paired_audit = {"path":str(supplement),"sha256":sha,"scope":body["scope"],
                            "raw_event_status":body["raw_event_status"],"status":body["status"]}
    return {"candidate":args.candidate,"checker_sha256":checker,"queue":str(queue),
            "queue_sha256":queue_sha,"queue_state":queue_state,"planned_remaining":order,
            "cases":case_rows,"attempts":records,"supplemental_pair_audit":paired_audit,
            "active_original_progress":running,"intake_problems":problems,
            "component_coverage_index":{"path":str(boundary),"sha256":digest(boundary.read_bytes()),
                                        "scope":"published boundary evidence, layer as declared per arm"}}


def publish_alerts(out, data, announced):
    for item in data["attempts"]:
        comparison = item.get("report_comparison") or {}
        independent = item.get("independent") or {}
        runner = item.get("runner") or {}
        first = independent.get("first") or (runner.get("first") if not comparison.get("same_status",True) else None)
        if first is None and not item.get("offline_gap"):
            continue
        key = (item["manifest_sha256"],data["checker_sha256"],independent.get("sha256"),runner.get("sha256"))
        if key in announced:
            continue
        announced.add(key)
        alert = {"utc":timestamp(),"key":key,"case":item["case"],"attempt":item["attempt"],
                 "first":first,"diagnostic":item.get("offline_gap"),"runner":runner,"independent":independent}
        serialized = json.dumps(alert,ensure_ascii=False)
        with (out/"alerts.jsonl").open("a",encoding="utf-8") as sink:
            sink.write(serialized+"\n")
        print(serialized,flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--job",type=Path,required=True)
    parser.add_argument("--candidate",required=True)
    parser.add_argument("--binary-sha256",required=True)
    parser.add_argument("--primary-card-sha256",required=True)
    parser.add_argument("--matrix-card-sha256",required=True)
    parser.add_argument("--checker-sha256",required=True)
    parser.add_argument("--watch",action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}",args.candidate):
        raise ValueError("candidate must be an exact Git SHA")
    job = args.job.resolve(strict=True)
    out = job/"rs05/b813a51-matrix"
    queue = job/"rs06/b813a51-short-matrix"
    order = load_card(job,args)
    out.mkdir(parents=True,exist_ok=True)
    alerts = out/"alerts.jsonl"
    announced = {tuple(json.loads(line)["key"]) for line in alerts.read_text().splitlines()} if alerts.is_file() else set()
    published, previous = 0.0, None
    with (out/"offline.lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX | fcntl.LOCK_NB)
        while True:
            if fingerprint() != args.checker_sha256:
                raise ValueError("checker fingerprint changed; start an explicitly pinned replay")
            data = matrix_snapshot(args,job,queue,out,order,args.checker_sha256)
            publish_alerts(out,data,announced)
            if data != previous:
                write(out/"index.json",{"updated_utc":timestamp(),**data})
                previous = data
            if time.monotonic()-published >= 1_200:
                write(out/"coordinator-merge.json",{"updated_utc":timestamp(),**data})
                published = time.monotonic()
            if not args.watch:
                break
            if all((data["cases"][case]["latest_observed"] or {}).get("independent")
                   for case in (*PRIMARY,*order,*T11)):
                write(out/"coordinator-merge.json",{"updated_utc":timestamp(),**data})
                break
            time.sleep(15)


if __name__ == "__main__":
    main()
