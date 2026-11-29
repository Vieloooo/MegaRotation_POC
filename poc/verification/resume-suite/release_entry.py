"""Join the selected recovery anchor to all five durable worker installs."""

from archive import decode
from prefixes import hex_value


def installed_anchor(archive, manifest, case, resume):
    from check_cut import anchor

    facts = case.results
    restored = facts.recovery_enter
    cid, entries = restored["cid"], restored["entries"]
    cut = facts.d_cuts.get(("d_a",resume.position))
    if not cid or len(entries) != 5 or cut is None or restored["applied_tick_us"] is None:
        raise FileNotFoundError("complete R2 Start prefix, authoritative apply and independent D cut")
    expected = anchor(cut[1])
    state_root = cut[1]["post_state_root"]
    installs = {row["pid"]:f"runtime/worker-{row['pid']}/install-grant-{cid}.json" for row in entries}
    needed = {b'"'+path.encode()+b'"' for path in (*installs.values(),"runtime/trace.jsonl")}
    inventory = archive.ref(manifest["runtime_files"])
    refs = {}
    for line in inventory.raw.splitlines():
        if any(path in line for path in needed):
            row = decode(line)
            refs[row["path"]] = {"path":row["path"],"sha256":row["sha256"]}
    trace = archive.ref(refs["runtime/trace.jsonl"])
    records = {}
    limit = entries[-1]["tick_us"]
    first = restored["applied_tick_us"]
    for lineno,line in enumerate(trace.raw.splitlines(), 1):
        if b'"Ready"' not in line and b'"Enter"' not in line:
            continue
        raw = decode(line)
        if raw["tick_us"] > limit:
            break
        if (raw["kind"] in {"Ready","Enter"} and raw["tick_us"] >= first
                and raw["pid"] in installs and hex_value(raw["detail"]["cid"]) == cid):
            records.setdefault((raw["pid"],raw["kind"]),[]).append((raw,trace.loc(f"line {lineno}")))

    restored["prepared"] = []
    for entered in entries:
        pid = entered["pid"]
        if any(len(records.get((pid,kind),())) != 1 for kind in ("Ready","Enter")):
            raise FileNotFoundError(f"unique R2 worker {pid} Ready and Enter trace")
        (ready,ready_source), (start,start_source) = (records[pid,kind][0] for kind in ("Ready","Enter"))
        prepared = facts.native_prepared.get((cid,pid))
        if prepared is None:
            raise FileNotFoundError(f"worker {pid} original prepared Ack and durable step")
        blob = archive.ref(refs[installs[pid]])
        frame = decode(blob.raw)
        install = frame.get("install",frame)
        ready_detail, enter_detail = ready["detail"], start["detail"]
        bound = first + 1_000 + (pid-10)*3_000
        ownership = (ready["tick_us"] == prepared["tick_us"] and ready_detail["logical_step_id"] == prepared["logical_step"]
                     and hex_value(ready_detail["ack"]) == prepared["durable_hash"]
                     and start["tick_us"] == entered["tick_us"] and enter_detail["logical_step_id"] == entered["logical_step"]
                     and hex_value(enter_detail["ack"]) == entered["durable_hash"]
                     and prepared["seq"] < entered["seq"] and ready["seq"] < start["seq"])
        case.check(ownership, "case/R2-ready-start-binding", "regional", "same committed Ready and Start on this worker/CID",
                   entered, {"prepared":prepared,"enter_trace":start_source}, ready_source, ready["tick_us"])
        stable = (install["execution"] == expected and ready_detail["anchor"] == expected["anchor"]
                  and hex_value(ready_detail["state_root"]) == state_root
                  and hex_value(install["descriptor"]["cid"]) == cid
                  and entered["genesis_digest"] == hex_value(expected["anchor"]["block"]["block_id"]))
        case.check(stable, "case/R2-installed-cut", "regional", "frozen D cut and execution state installed across R2 workers",
                   {"height":resume.target,"state_root":state_root}, {"pid":pid,"install":blob.loc()},
                   ready_source, ready["tick_us"])
        scheduled = (ready_detail["join_not_before_us"] == enter_detail["join_not_before_us"] == bound
                     and ready["tick_us"] >= bound and start["tick_us"] >= bound)
        case.check(True if scheduled else None, "case/R2-join-bound", "regional", "release's member-local schedule covered",
                   bound, {"ready":ready_detail["join_not_before_us"],"enter":enter_detail["join_not_before_us"]},
                   start_source, start["tick_us"])
        restored["prepared"].append({"pid":pid,"ready":ready_source,"enter":start_source,
                                      "install":blob.loc(),"state_root":state_root,"bound_us":bound})
