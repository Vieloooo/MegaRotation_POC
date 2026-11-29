"""Project the accepted Force suite and its operator-stopped long-run prefix."""
import hashlib
import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
DATA = ROOT / ".build/commander-jobs/force-suite-20261128"
CASES = ("K1", "K2", "K2-pause", "K3", "K4", "long")


def read(path):
    return json.loads(path.read_bytes())


def verify(path, digest):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError(f"Evidence hash mismatch: {path}")


def source_ref(ref):
    path = Path(ref["path"])
    verify(path, ref["sha256"])
    return path


def project(name, archive, gates, candidate, binary):
    folder = archive / (name.lower() + "-001")
    manifest = folder / "manifest.json"
    verify(manifest, (folder / "manifest.sha256").read_text().split()[0])
    meta = read(manifest)
    if meta["requested_candidate"] != candidate or meta["binary"]["actual_sha256"] != binary:
        raise ValueError(f"Candidate or binary mismatch: {folder}")
    paused = name == "long"
    trace_path = folder / "runtime/controlled-trace.jsonl"
    if paused:
        record = DATA / "fs05/final-suite-prep/tester/41d3ff2-long-001"
        paused_seal = record / "user-paused-seal.json"
        verify(paused_seal, "c45837864e455ee0c1ce14183e7e8dda6c40c349842f736e0dbeca512de5e022")
        seal = read(paused_seal)
        if (seal["status"] != "USER_PAUSED" or seal["run_id"] != meta["run_id"]
                or read(source_ref(seal["process_result"]))["runner_exit_code"] != 130
                or source_ref(seal["partial_runtime"]["runtime/controlled-trace.jsonl"]) != trace_path):
            raise ValueError("Missing operator interruption evidence")
        verdict = "USER_PAUSED"
    else:
        gate = read(gates / (name + ".json"))
        if (gate["producer_candidate"] != candidate or gate["run_id"] != meta["run_id"]
                or source_ref(gate["seal"]["outer"]) != manifest):
            raise ValueError(f"Gate does not bind {folder}")
        source_ref(gate["seal"]["bundle"])
        source_ref(gate["report"])
        verify(trace_path, meta["streams"]["trace"]["sha256"])
        verdict = gate["bounded_verdict"]

    return dict(name=name, verdict=verdict, **trace_projection(folder, meta["run_id"]),
                source=str(folder.relative_to(ROOT)),
                gate=None if paused else str((gates / (name+".json")).relative_to(ROOT)))


def trace_projection(folder, run_id, partial=False):
    trace_path = folder / "runtime/controlled-trace.jsonl"
    selected = {"GAccepted", "DeliveryEvent", "FaultBatchCommitted",
                "GfrReplayRecord", "PublicHalt", "FrozenPrefix"}
    series = {"G": [], "d-a": [], "d-b": []}
    events = []
    last = None
    with trace_path.open("rb") as trace:
        for line in trace:
            if partial and not line.endswith(b"\n"):
                break
            row = json.loads(line)
            if row["run_id"] != run_id:
                raise ValueError("Unexpected trace run ID")
            last = row
            kind = row["kind"]
            if kind not in selected:
                continue
            ref = row["raw_ref"]
            raw = (folder / ref["path"]).read_bytes()
            if hashlib.sha256(raw).hexdigest() != ref["sha256"]:
                raise ValueError(f"Raw reference mismatch: {ref}")
            payload = json.loads(raw)
            detail = payload.get("detail", payload)
            tick, seq = row["delivered_us"], row["seq"]
            if kind == "GAccepted":
                series["G"].append([tick, detail["height"], seq])
            elif kind == "DeliveryEvent":
                if detail["stage"] == "D_EXECUTED":
                    series[detail["reader"]].append([tick, detail["last"], seq])
            elif kind == "GfrReplayRecord":
                for event in detail["events"]:
                    if "SessionAssigned" in event["body"]:
                        desc = event["body"]["SessionAssigned"]["descriptor"]
                        plan = desc["plan"]
                        events.append([tick, seq, "duty", plan["cause"], plan["source_region"],
                                       plan["region"], desc["anchor"]["block"]["height"], plan["session"],
                                       plan["window"], event["position"]["key_us"]])
            elif kind == "FaultBatchCommitted":
                batch = read(folder / f"runtime/fault-receipts/{detail['receipt_seq']:08}.json")
                if batch["run_id"] != run_id or batch["batch"]["batch_id"] != detail["batch_id"]:
                    raise ValueError(f"Wrong fault receipt: {seq}")
                events.append([tick, seq, "fault", batch["batch"]["operations"]])
            elif kind == "FrozenPrefix":
                events.append([tick, seq, "freeze", payload["height"]])
            else:
                events.append([tick, seq, "halt"])
    if not last:
        raise ValueError("Missing trace")
    return dict(events=events, series=series, end=last["delivered_us"], seq=last["seq"])


def render_timed_run(folder, result):
    meta = read(folder / "manifest.json")
    verify(folder / "manifest.json", (folder / "manifest.sha256").read_text().split()[0])
    if meta["requested_candidate"] != result["candidate"] or meta["binary"]["actual_sha256"] != result["binary_sha256"]:
        raise ValueError("Timed run binding mismatch")
    case = dict(name="timed", verdict=result["outcome"], gate=None,
                source=str(folder.relative_to(ROOT)), **trace_projection(folder, meta["run_id"], partial=True))
    data = dict(candidate=result["candidate"], cases=[case], elapsed=result["elapsed_s"],
                evidenceBase=os.path.relpath(ROOT, folder) + "/")
    js = "const forceOverview = " + json.dumps(data, ensure_ascii=True).replace("<", "\\u003c") + ";\n"
    page = (HERE / "index.html").read_text().replace(
        '<link rel="stylesheet" href="overview.css">', "<style>" + (HERE/"overview.css").read_text() + "</style>"
    ).replace('<script src="data.js" defer></script><script src="overview.js" defer></script>', "").replace(
        'href="../index.html"', 'href="' + os.path.relpath(HERE.parent / "index.html", folder) + '"'
    ).replace("</body>", "<script>" + js + (HERE / "overview.js").read_text() + "</script></body>")
    output = folder / "replay.html"
    staging = output.with_suffix(".html.tmp")
    staging.write_text(page)
    staging.replace(output)
    return case


def main():
    handoff = read(DATA / "fs01/final-capacity/handoff.json")
    candidate = handoff["candidate"]
    archive = DATA / ("fs05/live-" + candidate[:7])
    gates = DATA / "fs04/final-suite/gates" / candidate
    checkpoint = archive / "short-suite-checkpoint.json"
    verify(checkpoint, "02db29772c0ab773c2732dbb45b18384de71bc30cea0799ab51d720a8fd7ac04")
    for slot, ref in read(checkpoint)["gates"].items():
        if source_ref(ref) != gates / (slot + ".json"):
            raise ValueError(f"Unexpected gate for {slot}")
    pair = read(gates / "K2-pair.json")
    source_ref(pair["report"])
    for name, ref in [("K2", pair["baseline"]), ("K2-pause", pair["pause"])]:
        if source_ref(ref) != gates / (name + ".json"):
            raise ValueError("Pair input mismatch")
    data = dict(candidate=candidate, pair=pair["bounded_verdict"],
                cases=[project(n, archive, gates, candidate, handoff["binary"]["sha256"]) for n in CASES])
    (HERE / "data.js").write_text("const forceOverview = " + json.dumps(data, separators=(",", ":")) + ";\n")


if __name__ == "__main__":
    main()
