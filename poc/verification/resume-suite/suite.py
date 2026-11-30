"""Case and wall-pause verdicts from independently verified evidence."""

from itertools import zip_longest
from pathlib import Path
from subprocess import CalledProcessError, check_output

from archive import Archive, NEXT_REGULAR_STOP, REPO, decode, digest, l1_position, order, position, uint
from pair_evidence import STREAMS, verify_pause, verify_streams
from p1_evidence import force_window, publisher_path
from prefixes import hex_value
from release_entry import installed_anchor
from rules import DRIVER_READER, SECOND, SIGNERS, issue, recovery_reason

SHORT_NO_CONTROL = {
    "E1": 2, "E1-freeze-theta": 2, "E3a": 4, "B1-batcher-b30": 3, "B1-batcher-b31": 3,
    "B1-certifier-b30": 3, "B1-certifier-b31": 3, "DA-reader-wait": 2, "E2-one-signer": 1,
}
STOP_ONLY = {"E2-quorum-after-expire"}
DIRECTED_T11 = {
    "E2-t11-late-expired": (68, 41, 92_000_000),
    "E2-t11-expire-equality": (67, 40, 90_000_000),
}
POSITIVES = {
    "E2": 68, "E2-freeze-theta": 68, "E3b": 74, "E3b-reconcile": 74, "P1": 68, "P1-path-late": 70,
    "B1": 70, "B1-certifier-b32": 70, "E2-E-first": 70, "E2-B-first": 70, "E2-late-control": 68,
    "B1-late-control": 70, "B1-recovery-b60": 70, "B1-recovery-b61": 70, "B1-recovery-b62": 70,
    "B1-cut-reader-delay": 70, "B1-l1-reader-delay": 70, "B1-espresso-reader-delay": 70,
    "E2-one-offline": 68, "lost-governance-reply": 68, "lost-batch-reply": 70, "E2-l1_mining-wait": 68,
    "E2-l1_finality-wait": 68, "E2-fourth-enter": 68, "E2-quorum-after-expire": 68, "E2-first-slot-miss": 68,
}
FIRST_OBSERVATION = {
    "E2": 63_511_000, "E2-freeze-theta": 63_511_000, "P1": 63_511_000, "P1-path-late": 65_610_000,
    "E3b": 68_511_000, "E3b-reconcile": 68_511_000, "B1": 65_511_000,
    "E2-E-first": 65_610_000, "E2-B-first": 64_261_000,
}
COUNTS_END = {"E1": 16_000_000, "E1-freeze-theta": 16_000_000, "E3a": 19_510_000}
FAULT_START_US = (50, 325, 600, 875, 1150, 1425)
FREEZE_US = 1_800_000_000
DRAIN_US = 1_860_000_000
G_COMMITS = {"g_append", "g_commit", "gfr_resume", "g_replace", "gfr_expire", "g_expire"}
POSITIONED_RECOVERY = {
    "B1-t14-fill-wait", "B1-t14-first-child-wait",
    "B1-x05-before-cut", "B1-x05-after-apply", "B1-x05-after-first-batch",
    "B1-x02-da-bytes-without-receipt", "B1-x02-included-before-reconcile",
}


def recovery_stop_case(scenario):
    name = scenario["case_id"]
    full_observation = STOP_ONLY | {"B1-recovery-b62"}
    return ((name in POSITIVES or name in POSITIONED_RECOVERY) and name not in full_observation
            and scenario["end"]["freeze"]["kind"] == "none")


class Case:
    def __init__(self, results, manifest):
        self.results = results
        self.manifest = manifest

    def check(self, condition, key, stream, rule, expected, actual, original=None, tick=None):
        if condition:
            self.results.passed.add(key)
        else:
            value = issue(key, stream, rule, expected, actual,
                          [original or {"artifact": "manifest.json", "record": key}],
                          {"hub_tick_us": tick} if tick is not None else None)
            (self.results.gaps if condition is None else self.results.differences).append(value)
        return condition


def capture(archive, manifest, scenario, case):
    """Use original committed stops and fault receipts, not runner verdict fields."""
    original = manifest.get("runtime_capture")
    if original is None:
        case.check(None, "suite/capture", "schedule", "committed native capture",
                   "runtime/capture.json", None, tick=manifest.get("last_tick_us"))
        return False
    source = archive.ref(original)
    payload = decode(source.raw)
    valid = (manifest.get("execution") == "EXECUTED" and manifest.get("synthetic") is False
             and (manifest["layer"] == "end_to_end" or scenario["case_id"] in DIRECTED_T11 and
                  manifest["layer"] == "component") and manifest.get("checkout_before", {}).get("dirty") is False
             and manifest.get("runtime", {}).get("exit_code") == 0
             and payload.get("termination") == "complete" and payload.get("schema_version") == 1
             and payload.get("run_id") == scenario["run_id"]
             and payload.get("last_tick_us") == manifest.get("last_tick_us")
             and payload.get("events") == manifest.get("events") and bool(payload.get("stop_reason"))
             and (scenario["end"]["stop"] != NEXT_REGULAR_STOP or payload.get("stop_reason") == manifest.get("stop_reason"))
             and payload.get("last_public_positions") == manifest.get("positions"))
    complete = manifest["termination"] == "complete"
    case.check(valid if complete else None, "suite/capture", "schedule",
               "bounded execution stops at a committed position", "complete bound capture",
               manifest["termination"], source.loc(), manifest.get("last_tick_us"))
    byte_cap = (manifest["termination"] == "truncated"
                and "evidence volume exceeds profile cap" in manifest.get("pending", ())
                and manifest.get("indexed_payload_bytes", 0) > manifest.get("limits", {}).get("max_evidence_bytes", 0))
    if not valid or not (complete or byte_cap):
        return False
    corpus = REPO / "poc/scenarios/resume-suite"
    catalog = decode((corpus / "catalog.json").read_bytes())
    entry = catalog["cases"].get(scenario["case_id"])
    if entry is not None:
        scenario_path = corpus / entry["scenario"]
        if manifest.get("candidate_commit") is not None:
            try:
                frozen = check_output(["git","-C",str(REPO),"show",
                                       f"{manifest['candidate_commit']}:{scenario_path.relative_to(REPO)}"])
            except CalledProcessError as error:
                raise FileNotFoundError("committed scenario for the evaluated candidate") from error
        else:
            frozen = scenario_path.read_bytes()
        expected = digest(frozen)
        case.check(archive.ref(manifest["scenario"]).sha256 == expected, "suite/corpus", "schedule",
                   "exact frozen RS06 scenario bytes", expected, manifest["scenario"]["sha256"], source.loc())
    end = scenario["end"]
    last = manifest["last_tick_us"]
    expected_end = end["hard_end_us"]
    case.check(uint(last) and (last == expected_end if end["stop"] == "at_hard_end" else last <= expected_end),
               "suite/stop", "schedule", "scenario stop rule", expected_end, last, source.loc())
    return True


def faults(archive, manifest, scenario, case):
    expected = {batch["id"]: batch for batch in scenario["fault_batches"]}
    ref = manifest.get("fault_receipts")
    if not expected and ref is None:
        return {}
    if ref is None:
        case.check(None, "suite/faults", "schedule", "actual scheduled fault receipts", list(expected), None)
        return {}
    blob = archive.ref(ref)
    committed = {}
    for lineno, line in enumerate(blob.raw.splitlines(), 1):
        row = decode(line)
        key, tick = row["batch_id"], row["resolved_tick_us"]
        loc = blob.loc(f"line {lineno}")
        batch = expected.get(key)
        if not case.check(batch is not None and row["run_id"] == scenario["run_id"]
                          and row["trigger"] == batch["trigger"] and uint(tick),
                          "suite/fault-identity", "schedule", "native fault receipt identity",
                          batch, row, loc, tick if uint(tick) else None):
            continue
        if row["status"] == "replay":
            case.check(key in committed, "suite/fault-replay", "schedule", "replay after original",
                       True, key in committed, loc, tick)
            continue
        if row["status"] != "committed":
            case.check(None, "suite/fault-not-hit", "schedule", "scheduled arm actually takes effect",
                       "committed", row["status"], loc, tick)
            continue
        operations = decode(archive.ref(row["operations_ref"]).raw)
        if isinstance(operations, dict):
            operations = operations["operations"]
        if not case.check(operations == batch["operations"] and key not in committed,
                          "suite/fault-operations", "schedule", "exactly one actual fault operation group",
                          batch["operations"], operations, loc, tick):
            continue
        trigger = batch["trigger"]
        hit = row["hit_ref"]
        if trigger["kind"] == "tick":
            hit_correct = tick == trigger["tick_us"]
        else:
            hit_correct = None if hit is None else trigger["armed_tick_us"] <= tick <= trigger["deadline_tick_us"]
            if hit:
                hit_blob = archive.ref(hit)
                queued = decode(hit_blob.raw)
                detail = queued.get("detail", queued)
                detail = detail.get("regional", detail)
                hit_correct &= detail.get("height") == trigger["height"]
        if row["before_after_ref"]:
            archive.ref(row["before_after_ref"])
        if case.check(hit_correct, "suite/fault-timing", "schedule", "actual trigger is in the scheduled interval",
                      trigger, tick, loc, tick):
            committed[key] = tick
    case.check(True if set(committed) == set(expected) else None, "suite/faults", "schedule",
               "all injected arms have raw hit receipts", list(expected), sorted(committed), blob.loc())
    return committed


def pair_rows(archive, ref):
    blob = archive.ref(ref)
    for i, line in enumerate(blob.raw.splitlines(), 1):
        row = decode(line)
        for key in ("raw_ref", "committed_ack_ref", "outcome_ref"):
            if row[key] is not None:
                row[key] = archive.ref(row[key]).sha256
        yield i, row


def wall_pair(archive, paused, case):
    if paused.get("case_id") not in {"E2", "resume-long-v2"}:
        if paused.get("pair_streams") and paused.get("events"):
            verify_streams(archive,paused,case,"baseline",required=False)
        return
    if paused.get("wall_pause") is None:
        if paused.get("events"):
            verify_streams(archive,paused,case,"baseline")
        return
    reference = paused.get("paired_baseline")
    receipt = paused.get("wall_pause_receipt")
    if not reference or not receipt:
        case.check(None, "pair/witness", "pair", "pause pair", "baseline pin and observed pause receipt", None)
        return
    baseline = Path(reference["path"])
    other = Archive(baseline.parent)
    original = other.ref({"path": baseline.name, "sha256": reference["sha256"]})
    normal = decode(original.raw)
    fields = ("candidate_commit", "binary_sha256", "scenario", "profile", "materials", "run_id", "seeds")
    expected = {key: paused.get(key) for key in fields}
    compatible = {key: normal.get(key) for key in fields} == expected and normal.get("wall_pause") is None
    if not case.check(compatible, "pair/identity", "pair",
                      "same run inputs and binary", expected, {key: normal.get(key) for key in fields},
                      original.loc()):
        return
    if any(run.get("execution") != "EXECUTED" or run.get("termination") != "complete" for run in (normal,paused)):
        case.check(None, "pair/complete-inputs", "pair", "both full sealed runs",
                   "complete execution", [normal.get("termination"),paused.get("termination")], original.loc())
        return
    observed = archive.ref(receipt)
    row = decode(observed.raw)
    pause = paused["wall_pause"]
    if not case.check(row.get("run_id") == paused["run_id"] and pause.get("duration_us") == 650_000
                      and uint(row.get("elapsed_us")) and row["elapsed_us"] >= 650_000
                      and all(row.get(key) == value for key, value in pause.items()), "pair/pause", "pair",
                      "actual 650ms wall pause at named grant boundary", pause, row, observed.loc()):
        return
    events = paused.get("events")
    if events is None or normal.get("events") is None:
        case.check(None, "pair/events", "pair", "normalized event pair", "both committed event prefixes", None)
        return
    verify_pause(archive,paused,observed,archive.ref(events),case)
    verify_streams(other,normal,case,"baseline")
    verify_streams(archive,paused,case,"paused")
    for left, right in zip_longest(pair_rows(other, normal["events"]), pair_rows(archive, events)):
        if left != right:
            case.check(False, "pair/events", "pair", "first differing virtual event", left, right,
                       {"artifact": events["path"], "record": f"line {(right or left)[0]}"})
            break
    else:
        case.check(True, "pair/events", "pair", "", None, None)
    names = STREAMS
    if paused["end"]["freeze"]["kind"] != "none":
        names += ("frozen_prefix",)
    for name in names:
        left = normal.get(name) if name == "frozen_prefix" else normal.get("pair_streams", {}).get(name)
        right = paused.get(name) if name == "frozen_prefix" else paused.get("pair_streams", {}).get(name)
        if left is None or right is None:
            case.check(None, f"pair/{name}", "pair", "normalized original stream", "both paired inputs", None)
            continue
        a, b = other.ref(left), archive.ref(right)
        case.check(a.sha256 == b.sha256, f"pair/{name}", "pair", "identical normalized protocol bytes",
                   a.sha256, b.sha256, b.loc())


def long_schedule(scenario, case):
    starts = []
    for i, start in enumerate(FAULT_START_US):
        tag = f"resume-long-v2/20261130/{i}/jitter".encode()
        starts.append(start * 1_000_000 + int(digest(tag)[:16], 16) % 4_000_001)
    a, b, c, d, e, f = starts
    planned = [a, a+160_000_000, b, b+160_000_000, c, c+1_000_000,
               d, d+1_000_000, d+1_500_000, d+2_500_000, d+3_000_000, d+4_500_000,
               e, e+1_000_000, f, f+160_000_000, f+160_500_000]
    times = [batch["trigger"].get("tick_us") for batch in scenario["fault_batches"]]
    case.check(times == planned and scenario["seeds"]["fault"] == 20261130,
               "long/schedule", "schedule", "frozen SHA-256 seed and six-round schedule", planned, times)
    return starts


def zero_signatures(case, name):
    results = case.results
    if name in {"E1", "E1-freeze-theta"}:
        end = COUNTS_END[name]
        first = min((proof for proof in results.control_signatures.values() if proof["tick_us"] <= end),
                    key=lambda proof: (proof["tick_us"], proof["request_id"], proof["signer"]), default=None)
        if first:
            case.check(False, "case/zero-signatures", "governance", "E1 zero durable signatures through 16s",
                       0, first, first["original"], first["tick_us"])
        else:
            case.check(True if results.signing_frontier == end else None,
                       "case/zero-signatures", "governance", "all three signers' durable history through 16s",
                       end, results.signing_frontier)


def terminal(case, scenario):
    """Apply case bounds to replay facts. An absent fact holds its own gate open."""
    name, results = scenario["case_id"], case.results
    zero_signatures(case, name)
    complete = case.manifest["termination"] == "complete"
    frontiers = results.d_frontiers
    prefix_ready = all(reader in frontiers for reader in ("d_a", "d_b"))
    through = max((block for block, tick in results.l1_finalized.items()
                   if tick <= case.manifest["last_tick_us"]), default=None)
    for reader in ("d_a", "d_b"):
        facts = frontiers.get(reader)
        case.check(True if facts else None, f"D/{reader}/frontier", "d", "independent named reader replay",
                   "original L1 and opened DA through actual endpoint", facts and facts.block)
        if facts:
            case.check(True if through is not None and facts.block >= through else None,
                       f"L1/{reader}/endpoint", "l1", "complete L1 receipt scope at terminal boundary",
                       through, facts.block, facts.source)
    facts = frontiers.get("d_a")
    if facts is None:
        return
    controls = facts.controls
    full_history = through is not None and facts.block >= through
    a, b = (frontiers.get(reader) for reader in ("d_a", "d_b"))
    if b is not None:
        both = [(r.position, r.tx_hash) for r in a.resumes] == [(r.position, r.tx_hash) for r in b.resumes]
        case.check(both, "D/paired-control-receipts", "d", "same original L1 control history at case end",
                   [(r.position, r.tx_hash) for r in a.resumes], [(r.position, r.tx_hash) for r in b.resumes])
    if name in SHORT_NO_CONTROL:
        case.check(len(controls) == 0, "case/zero-controls", "l1", "zero valid Force/RESUME",
                   0, len(controls), facts.source)
        last = results.release_frontier
        end = COUNTS_END.get(name, scenario["end"]["hard_end_us"])
        sent = [row for row in results.control_releases.values() if row["tick_us"] <= end]
        case.check(False if sent else True if last is not None and last >= end else None,
                   "case/no-release", "governance",
            "complete controlled outbox covers interval without a transaction", "zero released control", last)
        if prefix_ready and name != "E2-one-signer":
            window(case, SHORT_NO_CONTROL[name], SHORT_NO_CONTROL[name], None)
        if name == "E2-one-signer":
            halt = [r for r in results.g_history["gfr_a"] if r[3] == 1]
            case.check(True if halt and max(facts.by_height, default=0) > 1 else None,
                       "case/one-signer-precondition", "governance", "a recovery reason exists with only one actual signer",
                       "HALT h1 and D>A", (bool(halt), max(facts.by_height, default=0)), facts.source)
        return
    if name not in POSITIVES and name != "resume-long-v2":
        case.check(None, "case/unregistered", "schedule", "case has an RS05 source rule", "registered case ID", name)
        return
    if name != "resume-long-v2":
        observed = (len(facts.resumes), len(controls))
        unobserved = scenario["end"].get("stop") == NEXT_REGULAR_STOP and observed == (0,0)
        case.check(None if unobserved else (observed == (1, 1)) if full_history or observed[1] > 1 else None,
                   "case/one-resume", "l1",
                   "one successful RESUME and no Force", 1, len(controls), facts.source)
        for resume in facts.resumes:
            if name not in STOP_ONLY | {"B1-recovery-b62"} and prefix_ready:
                window(case, resume.target + 1, resume.target + 11, resume)
        if len(results.l1_control_sends) > 1:
            sends = sorted(results.l1_control_sends.values(), key=lambda row: row["command_id"])
            second = sends[1]
            case.check(False, "case/one-original-control-send", "l1", "one original driver governance write",
                       1, sends, {"artifact":f"runtime/l1/{second['command_id']:08}-rpc.json",
                                  "record":"eth_sendRawTransaction"}, second["tick_us"])
    for resume in facts.resumes:
        release = results.releases.get(resume.tx_hash)
        case.check(True if release else None, "governance/eligible-release", "governance",
                   "each accepted RESUME has a verified original same-reader authorization",
                   resume.tx_hash, release, facts.source)
        if release:
            earliest = FIRST_OBSERVATION.get(name)
            if earliest is not None:
                case.check(release["tick_us"] >= earliest, "governance/reference-floor", "governance",
                           "eligible reference arm lower bound", earliest, release["tick_us"], facts.source)
    case.check(True if results.release_frontier is not None
               and results.release_frontier >= case.manifest["last_tick_us"] else None,
               "case/release-prefix", "governance", "original durable outbox covers terminal interval",
               case.manifest["last_tick_us"], results.release_frontier)
    if complete and full_history and not controls and scenario["end"].get("stop") != NEXT_REGULAR_STOP:
        case.check(False, "case/control-count", "l1", "recovery case sees successful controls", ">0", 0, facts.source)


def directed_t11(archive, manifest, scenario, case, events, profile):
    """Directed authorized control is a state-machine endpoint, not an E2 auto-RESUME."""
    name = scenario["case_id"]
    target, block, act = DIRECTED_T11[name]
    equal_timer = name == "E2-t11-expire-equality"
    results = case.results
    d = results.d_frontiers.get("d_a")
    matches = [] if d is None else [r for r in d.resumes if (r.target, r.position[0]) == (target, block)]
    if not case.check(True if len(matches) == 1 else None, "T11/receipt", "l1",
                      "directed authorized transaction has actual paired successful Set/Resume",
                      {"target": target, "block": block}, [r.position for r in matches], d.source if d else None):
        return
    resume, = matches
    raw = results.l1_raw_tx.get(resume.tx_hash)
    if not case.check(True if raw is not None else None, "T11/original-transaction", "l1",
                      "original authorized transaction bytes from real driver", resume.tx_hash, raw, d.source):
        return
    if equal_timer:
        authorization = manifest.get("directed_authorization")
        references = []
        if authorization and authorization.get("request_ref"):
            references.append(authorization["request_ref"])
        for event in events:
            if event.row["kind"] in {"control_release", "governance_release"} and event.raw is not None:
                released = decode(event.raw.raw)
                if released.get("tx_hash") is not None and hex_value(released["tx_hash"]) == hex_value(resume.tx_hash):
                    if released.get("request_or_job_ref"):
                        references.append(released["request_or_job_ref"])
        if not case.check(None if not authorization or not references else
                          authorization.get("raw_tx_sha256") == raw and any(
                              archive.ref(ref).sha256 == authorization.get("request_sha256") for ref in references),
                          "T11/directed-proof", "governance", "directed h67 selection binds original request and transaction",
                          authorization, raw, d.source):
            return
    cut = results.d_cuts.get(("d_a", resume.position))
    apply = (act, "resume", resume.position)
    commits = [e for e in committed_g(events, "gfr_a", manifest["last_tick_us"]) if e.position == apply]
    if not case.check(True if cut and len(commits) == 1 else None, "T11/positioned-cut", "g",
                      "one real named application with exact independently derived cut", apply,
                      [e.row["seq"] for e in commits], d.source):
        return
    event, = commits
    verified = next((g for g in results.g_history["gfr_a"] if g.seq == event.row["seq"]), None)
    if not case.check(True if event.raw and verified else None, "T11/replayed-position", "g",
                      "independently verified original G position", apply, verified, event.location, event.tick):
        return
    body = decode(event.raw.raw)
    lifecycle = [kind for e in body["events"] for kind in e["body"]]
    outcomes = {kind: value for e in body["events"] for kind, value in e["body"].items()}
    reset = [effect for effect in body["effects"] if effect["kind"] == "reset"]
    expiry = (10+target+1)*1_000_000 + profile["expire_us"]
    cutoff_ok = expiry == act if equal_timer else expiry < act
    case.check(resume.act_us == act and cutoff_ok and len(reset) == 1
               and l1_position(reset[0]["resume_position"]) == resume.position and reset[0]["target_height"] == target
               and verified.hashes[-1] == cut[1]["native_hash"],
               "T11/applied-guard", "g", "actual receipt key and h' cut match the directed guard",
               {"act_us":act,"expiry_us":act if equal_timer else act-1_000_000,"target":target},
               {"act_us":resume.act_us,"expiry_us":expiry,"reset":reset}, event.location, event.tick)
    ordered = [e for e in committed_g(events, "gfr_a", manifest["last_tick_us"])
               if e.position is not None and e.position[0] == act]
    case.check([e.position for e in ordered] == sorted([e.position for e in ordered], key=order),
               "T11/same-key-order", "g", "all same-key L1 controls precede applicable timers and Espresso",
               [e.position for e in sorted(ordered, key=lambda e: order(e.position))],
               [e.position for e in ordered], event.location, event.tick)
    if equal_timer:
        timer = next((e for e in ordered if e.position == (act, "expire", (target+1,))), None)
        case.check(None if timer is None else lifecycle == ["BranchClosed", "Resumed", "SessionAssigned"]
                   and timer.row["seq"] > event.row["seq"]
                   and any(g.seq == timer.row["seq"] and g.halted_height == target
                           for g in results.g_history["gfr_a"]), "T11/equality", "g",
                   "assign on the actual Resume, then apply same-key Expire",
                   ["BranchClosed","Resumed","SessionAssigned","Expire"],
                   lifecycle + (["Expire"] if timer else []), event.location, event.tick)
    else:
        case.check(lifecycle == ["BranchClosed", "Resumed", "SessionClosed"]
                   and outcomes.get("SessionClosed", {}).get("reason") == "Expired",
                   "T11/expired", "g", "already expired cut aligns and HALTs without runnable Assign",
                   ["BranchClosed","Resumed","SessionClosed:Expired"], lifecycle, event.location, event.tick)


def window(case, start, end, resume):
    facts = case.results
    name = case.manifest.get("case_id")
    late_slot = name == "E2-first-slot-miss"
    fourth_enter = name == "E2-fourth-enter"
    first_physical = start + int(late_slot)
    if fourth_enter:
        first_physical = first_recovered_physical(facts, start, end)
        case.check(True if first_physical is not None else None, "case/fourth-enter-physical", "g",
                   "first original physical block in the restored window", (start,end), first_physical)
    for h in range(start, end + 1):
        rows = [facts.g_verified.get((reader, h)) for reader in ("gfr_a", "gfr_b")]
        if any(row is None for row in rows):
            case.check(None, "case/recovered-g-window", "g", "independently executed public prefix",
                       {"height": h, "readers": ["gfr_a", "gfr_b"]}, None)
            return
        if not all(row.get("state_observed", True) for row in rows):
            case.check(None, "case/G-observed-state", "g", "bind the named original executed G row",
                       {"height": h, "required": ["native_hash", "post_state_root"]},
                       [row["reader"] for row in rows if not row.get("state_observed", True)])
            return
        copies = [facts.d_frontiers[reader].by_height.get(h) for reader in ("d_a", "d_b")]
        if any(row is None for row in copies):
            case.check(None, "case/recovered-d-window", "d", "both original derivations reach height", h, None)
            return
        projection = [(row["native_hash"], row["post_state_root"], row["metadata"][2], row["kept"])
                      for row in rows + copies]
        if not case.check(len({(n, r, o, tuple(t)) for n, r, o, t in projection}) == 1,
                          "case/independent-window", "d", "same native execution from each original chain at height",
                          projection[0], projection[1:], tick=rows[0]["tick_us"]):
            return
        if h == start and late_slot:
            case.check(not rows[0]["physical"] and not rows[0]["kept"], "case/first-slot-padding", "g",
                       "intentionally missed first slot is deterministic padding", "padding", rows[0]["physical"])
        if fourth_enter and first_physical is not None and h <= first_physical:
            case.check(all(row["physical"] == (h == first_physical) for row in rows)
                       and (h == first_physical or all(not row["kept"] for row in rows)),
                       "case/fourth-enter-prefix", "g", "both public readers bind the same padding and physical start",
                       h == first_physical, [row["physical"] for row in rows], tick=rows[0]["tick_us"])
        if h == first_physical and resume is not None:
            successful = bool(rows[0]["kept"]) and all(row["cause"][0] == "batch" for row in copies)
            case.check(successful, "case/first-ordinary", "d", "first recovered block executes actual batch",
                       True, successful, tick=rows[0]["tick_us"])
            if not late_slot:
                slot = (10+h) * 1_000_000
                timed = all(slot <= row["tick_us"] <= slot + 2_000_000 for row in rows)
                case.check(timed, "case/first-G-budget", "g", "ordinary first block enters both G readers within 2s",
                           (slot, slot+2_000_000), [row["tick_us"] for row in rows])
                if successful and not (name or "").startswith("B1-recovery-b"):
                    included = copies[0]["cause"][1][0] * 2_000_000
                    case.check(rows[0]["tick_us"] <= included <= rows[0]["tick_us"] + 6_000_000,
                               "case/first-batch-budget", "l1", "actual first ordinary batch included within 6s",
                               (rows[0]["tick_us"], rows[0]["tick_us"]+6_000_000), included)
    if resume is not None:
        early, late = (facts.g_verified["gfr_a", h] for h in (start, end))
        case.check(early["cid"] != late["cid"] and early["session"][0] == late["session"][0]
                   and late["session"][1] == early["session"][1] + 1,
                   "case/regular", "g", "next regular session and parent after full window", "r+1", late["session"])


def first_batch(facts, height):
    return next((batch for batch in facts.batches if any(row["height"] == height for row in batch.records)), None)


def first_recovered_physical(facts, start, end):
    return next((h for h in range(start,end+1) if facts.g_verified.get(("gfr_a",h),{}).get("physical")),None)


def fourth_enter_coverage(case, resume, hits, archive, events, scenario):
    """The delayed quorum arm uses the actual first legal physical height."""
    from late_fourth import proposal_slot

    facts = case.results
    start = resume.target+1 if resume is not None else None
    height = first_recovered_physical(facts,start,start+9) if start is not None else None
    if height is None:
        return
    selected = facts.g_verified["gfr_a",height]
    cid = selected["cid"]
    entries = facts.native_enter.get(cid,{})
    participants = sorted((dict(pid=pid,**row) for pid,row in entries.items()),key=lambda row:row["seq"])
    final = facts.native_finals.get((cid,selected["physical_hash"]))
    release = facts.releases.get(resume.tx_hash)
    restriction, restore = hits.get(3),hits.get(4)
    if (final is None or release is None or restriction is None or restore is None
            or len(participants) < 4 or any(k not in row for row in participants
                                            for k in ("genesis_digest","native_config_hash","epoch"))):
        case.check(None,"case/fourth-enter-quorum","regional","actual restricted quorum and original Final",
                   "four distinct Starts, verified Final, and committed restriction/restore",participants)
        return
    fourth = participants[3]
    signer_pids = {x["pid"] for x in final["signers"]}
    states = {(row["genesis_digest"],row["native_config_hash"],row["epoch"]) for row in participants}
    applied = next((row for row in facts.g_history["gfr_a"]
                    if row.position==(resume.act_us,"resume",resume.position)),None)
    causal = (len(participants)==4 and {p["pid"] for p in participants}==signer_pids=={10,11,12,13}
              and fourth["pid"]==13 and len(states)==1 and selected["region"]==2
              and release["tick_us"] < restriction < participants[0]["tick_us"]
              and all(row["tick_us"] < restore for row in participants[:3]) and restore<=fourth["tick_us"]
              and all(entries[x["pid"]]["seq"] < x["sign_seq"] < final["seq"] for x in final["signers"])
              and all(other["seq"] >= final["seq"] for (engine,_),other in facts.native_finals.items() if engine==cid))
    case.check(None if applied is None else causal and applied.seq < participants[0]["seq"],
               "case/fourth-enter-quorum","regional","three Starts then fourth same-CID participant before first Final",
               "only four named R2 participants and no earlier Final",participants,final["source"],final["tick_us"])
    proof = proposal_slot(events,final,height,participants[0])
    slot = (10+height)*SECOND
    profile = decode(archive.ref(scenario["profile"]).raw)
    expire = (10+start)*SECOND+profile["expire_us"]
    case.check((proof["cid"]==cid and slot <= proof["local_time_us"] < slot+SECOND and selected["position"][0] < expire)
               if proof is not None else None,"case/fourth-enter-slot","regional",
               "first original proposal in its local slot, public append before first uncovered Expire",
               {"slot":[slot,slot+SECOND],"expire_us":expire},proof,final["source"],final["tick_us"])
    ticks = [p["tick_us"] for p in participants]
    case.results.recovery_enter = {"cid":cid,"act_us":resume.act_us,"applied_tick_us":applied and applied.tick_us,
        "entries":participants,"native_active_counts":[(t,sum(x<=t for x in ticks)) for t in sorted(set(ticks))],
        "hub_tick_deltas_us":[b-a for a,b in zip(ticks,ticks[1:])],"first_final":final,
        "first_physical_height":height,"first_slot_padding_heights":list(range(start,height)),
        "first_uncovered_expire_us":expire,"public_first_complete_us":selected["position"][0],"proposal":proof}


def recovered_enter_coverage(case, resume):
    selected = case.results.g_verified.get(("gfr_a", resume.target + 1)) if resume else None
    entries = case.results.native_enter.get(selected["cid"], {}) if selected else {}
    participants = [dict(pid=pid, **row) for pid,row in entries.items() if 10 <= pid <= 14]
    actual = sorted(participants, key=lambda row: (row["tick_us"], row.get("seq", -1)))
    ticks = [row["tick_us"] for row in actual]
    groups = [(t, sum(p <= t for p in ticks)) for t in sorted(set(ticks))]
    strides = [right-left for left,right in zip(ticks,ticks[1:])]
    first_off = next((row for row, delta in zip(actual[1:],strides) if delta != 3_000), None)
    applied = next((g for g in case.results.g_history["gfr_a"]
                    if resume is not None and g.position == (resume.act_us,"resume",resume.position)), None)
    final = (case.results.native_finals.get((selected["cid"],selected.get("physical_hash")))
             if selected is not None else None)
    case.results.recovery_enter = {"cid":selected and selected["cid"],"act_us":resume and resume.act_us,
                                   "applied_tick_us":applied and applied.tick_us, "entries":actual,
                                   "native_active_counts":groups, "hub_tick_deltas_us":strides,
                                   "first_final":final}
    if len(actual) >= 4 and resume is not None:
        fourth = actual[3]
        deadline = min(resume.act_us+500_000, (11+resume.target)*1_000_000-1_000)
        case.check(fourth["tick_us"] <= deadline, "case/R2-fourth-enter", "regional",
                   "four original ready participants before the health and earliest local slot bounds",
                   deadline, fourth, fourth.get("event"), fourth["tick_us"])
    else:
        case.check(None, "case/R2-fourth-enter", "regional", "four original ready participants", 4, actual)
    staggered = len(groups) == 5 and [count for _,count in groups[-3:]] == [3,4,5]
    case.check(True if staggered else None, "case/R2-enter-stagger", "regional", "observed Hub-tick 3→4→5",
               "five separate native Enter ticks", groups,
               first_off and first_off.get("event"), first_off and first_off["tick_us"])
    if staggered:
        case.check(True if strides == [3_000]*4 else None, "case/R2-enter-interval", "regional",
                   "release stagger reference achieved", [3_000]*4, strides,
                   first_off and first_off.get("event"), first_off and first_off["tick_us"])
    for row in actual:
        if applied is not None and row["tick_us"] < applied.tick_us:
            case.check(False, "case/R2-enter-before-assignment", "regional",
                       "Start follows the authoritative RESUME application",
                       applied.tick_us, row, row.get("event"), row["tick_us"])
            break
    starts = [(row.get("genesis_digest"),row.get("native_config_hash"),row.get("epoch")) for row in actual]
    common = len(starts) >= 4 and all(all(value is not None for value in state) for state in starts)
    other = next((row for row,state in zip(actual[1:],starts[1:]) if state != starts[0]), None)
    case.check(len(set(starts)) == 1 if common else None, "case/R2-one-native-state", "regional",
               "same original genesis, native engine configuration and epoch", 1, starts,
               other and other.get("event"), other and other["tick_us"])
    signer_rows = [] if final is None else final["signers"]
    causal = final is not None and all(s["pid"] in entries for s in signer_rows)
    case.check(
        len({s["pid"] for s in signer_rows}) >= 4 and all(
            10 <= s["pid"] <= 14 and entries[s["pid"]]["seq"] < s["sign_seq"] < final["seq"] for s in signer_rows)
        if causal else None, "case/R2-final-after-enter", "regional",
        "at least four distinct R2 contributors created the Final vote after committed Start",
        "four members of the restored CID", final, final and final["source"], final and final["tick_us"])


def scenario_boundary(archive, manifest, scenario, events, public, case, hits):
    name, facts = scenario["case_id"], case.results
    da = facts.d_frontiers.get("d_a")
    receipts = None if da is None else da.resumes
    eq = case.check
    if name == "E2-fourth-enter":
        fourth_enter_coverage(case,receipts[0] if receipts and len(receipts)==1 else None,hits,archive,events,scenario)
    if name in {"E2", "P1"}:
        resume = receipts[0] if receipts and len(receipts) == 1 else None
        recovered_enter_coverage(case, resume)
        if resume is not None:
            try:
                installed_anchor(archive, manifest, case, resume)
            except (OSError, KeyError) as error:
                eq(None, "case/R2-installed-cut", "regional", "original worker Ready, Start and install at the frozen cut",
                   "five sealed worker proofs", str(error))
        release = facts.release_details.get(resume.tx_hash) if resume is not None else None
        reconcile = release and release["reconciliations"]
        eq(True if reconcile else None, "case/control-release-reconcile", "governance",
           "original driver submit and subsequent same-hash/nonce/command reconciliation", True, release,
           release and release["source"], release and release["tick_us"])
        if name == "P1" and set(hits) == {1, 2}:
            profile = decode(archive.ref(scenario["profile"]).raw)
            try:
                publisher_path(archive, manifest, scenario, case, public, events, profile)
            except (OSError, KeyError) as error:
                eq(None, "P1/publisher-originals", "publisher", "sealed Publisher queue and endpoint originals",
                   "actual h2 held/reopened and independently verified h69 recorded", str(error))
            try:
                force_window(archive, events, case, public, profile)
            except (OSError, KeyError) as error:
                eq(None, "P1/force-window-budget", "governance", "actual early per-signer observations and budget",
                   "two verified earliest Force activation bounds", str(error))
    if name in {"E2", "E2-freeze-theta", "E3b", "P1"}:
        cover = min((p["finalized_us"] for p in public.values() if p["key_us"] >= 24_000_000), default=None)
        if cover is not None:
            wanted = 24_001_000 if name == "P1" else 24_501_000
            eq(cover == wanted, "case/public-watermark-24", "espresso",
               "first original key-24 coverage in the selected fault arm", wanted, cover, tick=cover)
        else:
            eq(None, "case/public-watermark-24", "espresso", "first original coverage", 24_000_000, None)
        halts = [row for row in facts.g_history["gfr_a"] if row[3] == 1]
        eq(True if halts else None, "case/halt", "g", "selected G HALT after original key 24 watermark",
           "HALTED h1", halts[0][1] if halts else None)
    if name == "E3b":
        isolated = sorted({(p["key_us"], p["finalized_us"], len(p["objects"])) for p in public.values()
                           if 11_250_000 <= p["finalized_us"] < 68_000_000})
        keys = (13_000_000, 16_000_000, 24_500_000, 63_500_000, 65_000_000, 66_500_000)
        expected = [(k, k + 1000, 0) for k in keys]
        eq(isolated == expected, "case/isolated-heartbeats", "espresso", "six isolated empty windows",
           expected, isolated)
    if name.startswith(("B1-batcher-b", "B1-certifier-b", "B1-recovery-b")) and da:
        wanted = int(name.rsplit("b", 1)[1])
        height = receipts[0].target + 1 if name.startswith("B1-recovery") and receipts else 2
        got = first_batch(da, height)
        eq(None if got is None else got.position[0] == wanted, "case/batch-slot", "l1",
           f"actual successful batch carrying h{height}", wanted, None if got is None else got.position[0], da.source)
        if wanted == 62:
            a, b = (facts.d_frontiers.get(reader) for reader in ("d_a", "d_b"))
            g = facts.g_verified.get(("gfr_a", height))
            if b and g and height in a.by_height and height in b.by_height:
                first, second = (d.by_height[height] for d in (a, b))
                ok = (first["cause"][:2] == second["cause"][:2] == ("fallback", 61)
                      and first["native_hash"] == second["native_hash"] != g["native_hash"])
                eq(ok, "case/late-first-batch", "d", "fixed fallback survives b62 late delivery",
                   "earliest shared divergence at h" + str(height), [first["cause"], second["cause"]], a.source)
            else:
                eq(None, "case/late-first-batch", "d", "verified first divergence", height, None)
    if name in ("E2-late-control", "B1-late-control") and receipts:
        wanted = 33 if name.startswith("E2") else 34
        eq(receipts[0].position[0] == wanted and receipts[0].signed_origin == wanted - 1,
           "case/late-control-slot", "l1", "same signed request included one block later",
           (wanted, wanted-1), (receipts[0].position[0], receipts[0].signed_origin), da.source)
    if name in STOP_ONLY and receipts:
        target = receipts[0].target
        applied = [row for row in facts.g_history["gfr_a"] if row[3] == target and row[1] >= receipts[0].act_us]
        resumed = facts.g_verified.get(("gfr_a", target+1))
        eq(True if applied and not resumed else None, "case/late-quorum", "g",
           "new branch expires before fourth active replica, with no public extension",
           target, {"halt": bool(applied), "append": bool(resumed)})
    if name in {"B1-cut-reader-delay", "B1-l1-reader-delay", "B1-espresso-reader-delay",
                "E2-l1_mining-wait", "E2-l1_finality-wait", "E3b-reconcile", "DA-reader-wait"}:
        waits = [event for event in events if event.row["outcome"] == "WAIT"
                 and (event.position is not None or event.row["l1_position"] is not None)]
        success = {(event.reader, event.row["replay_position"], repr(event.row["l1_position"])): event.tick
                   for event in events if event.row["outcome"] == "COMMITTED"}
        resumed = any(success.get((event.reader, event.row["replay_position"], repr(event.row["l1_position"])),
                                  -1) > event.tick for event in waits)
        eq(True if resumed else None, "case/positioned-wait", "g",
           "same named reader waits and then replays same original position", True, resumed)
    if name in {"lost-governance-reply", "lost-batch-reply"}:
        reconciles = [event for event in events if event.row["kind"] == "l1_reconcile"
                      and event.raw is not None and event.row["outcome"] == "COMMITTED"]
        keys = {(decode(event.raw.raw)["tx_hash"], decode(event.raw.raw)["nonce"]) for event in reconciles}
        eq(True if len(keys) == 1 else None, "case/reconcile", "l1", "lost reply reconciles original hash and nonce",
           "one original transaction identity", list(keys))
    if name == "resume-long-v2":
        long_schedule(scenario, case)
        long_terminal(archive, manifest, case, hits, events, public)


def committed_g(events, reader, end):
    return [e for e in events if e.reader == reader and e.row["outcome"] == "COMMITTED"
            and e.row["kind"] in G_COMMITS and e.tick <= end]


def frozen_g(archive, manifest, case, events):
    """Bind the immutable freeze to the last entire authoritative G commit."""
    facts = case.results
    reference = manifest.get("frozen_prefix")
    actual = committed_g(events, "gfr_a", FREEZE_US)
    if reference is None or not actual:
        case.check(None, "long/frozen", "g", "actual G selected at 1,800 virtual seconds",
                   "original freeze and authoritative G commits", None)
        return None
    verified = {row.seq: row for row in facts.g_history["gfr_a"]}
    missing_commit = next((e for e in actual if e.position is None or e.row["seq"] not in verified), None)
    if missing_commit is not None:
        case.check(None, "long/frozen-pc", "g", "the original committed G prefix is independently replayed",
                   missing_commit.row["seq"], None, missing_commit.location, missing_commit.tick)
        return None
    previous = max(actual, key=lambda e: (e.tick, e.row["seq"]))
    last = verified[previous.row["seq"]]
    original = archive.ref(reference)
    freeze = decode(original.raw)
    required = {"replay_position", "branch", "height", "native_hash", "tick_us", "g_event_seq"}
    missing = {key for key in required if freeze.get(key) is None}
    if missing:
        case.check(None, "long/frozen-pc", "g", "complete frozen G branch and position binding",
                   sorted(required), sorted(missing), original.loc(), FREEZE_US)
        return None
    hashes = last.hashes
    wanted = (last.position, last.branch, len(hashes)-1, hashes[-1], FREEZE_US, last.seq)
    try:
        seen = (position(freeze["replay_position"]), freeze["branch"], freeze["height"],
                hex_value(freeze["native_hash"]), freeze["tick_us"], freeze["g_event_seq"])
    except (TypeError, ValueError):
        seen = freeze
    if not case.check(seen == wanted and all(uint(freeze[key]) for key in ("branch", "height", "tick_us", "g_event_seq")),
                      "long/frozen-pc", "g", "actual p*, branch, height and hash at frozen Hub tick",
                      wanted, seen, original.loc(), FREEZE_US):
        return None
    markers = [e for e in events if e.row["kind"] == "g_freeze" and e.reader == "gfr_a"
               and e.row["outcome"] == "COMMITTED" and e.raw is not None and e.raw.sha256 == original.sha256]
    if not case.check(None if not markers else len(markers) == 1 and markers[0].tick == FREEZE_US
                      and markers[0].row["seq"] > last.seq, "long/freeze-drain", "g",
                      "original freeze marker is committed after the final G causal wave",
                      {"tick_us": FREEZE_US, "after_seq": last.seq},
                      [e.row["seq"] for e in markers], original.loc(), FREEZE_US):
        return None
    return last


def frozen_delivery(case, frozen):
    facts, hashes = case.results, frozen.hashes
    height = len(hashes)-1
    for reader in ("d_a", "d_b"):
        candidates = [d for d in facts.d_history[reader] if d.tick_us <= DRAIN_US
                      and all(h in d.by_height for h in range(1, height+1))]
        if not candidates:
            case.check(None, f"long/dual-d/{reader}", "d", "original derivation reaches frozen branch by 1860s",
                       {"reader": reader, "height": height, "branch": frozen.branch}, None, frozen.source)
            continue
        first = None
        for d in candidates:
            mismatch = next((h for h in range(1, height+1) if hashes[h] != d.by_height[h]["native_hash"]), None)
            if mismatch is None:
                case.check(True, f"long/dual-d/{reader}", "d", "", None, None)
                break
            if first is None:
                first = mismatch, d
        else:
            mismatch, d = first
            case.check(False, f"long/dual-d/{reader}", "d", "original D matches selected frozen prefix",
                       hashes[mismatch], {"height": mismatch, "hash": d.by_height[mismatch]["native_hash"]},
                       d.source, d.tick_us)


def long_terminal(archive, manifest, case, hits, events, public):
    frozen = frozen_g(archive, manifest, case, events)
    if frozen is not None:
        frozen_delivery(case, frozen)
    long_coverage(case, hits, events, public)


def espresso_progress(public, start, stop):
    blocks = sorted((b for b in public.values() if b["finalized_us"] < stop),
                    key=lambda b: (b["source"], b["q"]))
    for a, b in zip(blocks, blocks[1:]):
        if (b["finalized_us"] >= start and a["source"] == b["source"] and b["q"] == a["q"]+1
                and b["key_us"] > a["key_us"] and b["live"]):
            return {"tick_us": b["finalized_us"], "q": b["q"], "key_us": b["key_us"]}
    return None


def batcher_progress(facts, start, stop, minimum_height=0):
    frontier = facts.d_frontiers.get("d_a")
    if frontier is None:
        return None
    for batch in frontier.batches:
        sent = facts.l1_send_ticks.get(batch.tx_hash, -1)
        mined = facts.l1_mined.get(batch.position[0], -1)
        if not start <= sent <= mined < stop:
            continue
        original = next((source for tick, source in facts.batch_releases[batch.tx_hash]
                         if start <= tick <= sent), None)
        if original is None:
            continue
        for d in facts.d_history["d_a"]:
            if not mined <= d.tick_us < stop:
                continue
            for h, row in d.by_height.items():
                if h >= minimum_height and row["cause"][:2] == ("batch", batch.position):
                    return {"tick_us": mined, "tx_hash": batch.tx_hash, "position": batch.position,
                            "height": h, "native_hash": row["native_hash"], "original": original}
    return None


def observed_reasons(facts, reader, start, stop, d_reader=None):
    updates = sorted([(g.seq, g.tick_us, g, None) for g in facts.g_history[reader] if g.tick_us < stop]
                     + [(d.event_seq, d.tick_us, None, d) for d in facts.d_history[d_reader or reader]
                        if d.tick_us < stop], key=lambda row: row[0])
    g = d = None

    def witness():
        if g is None or d is None:
            return None
        d_hashes = [g.hashes[0], *(d.by_height[h]["native_hash"] for h in sorted(d.by_height))]
        reason = recovery_reason(g.hashes, d_hashes, g.halted_height)
        return ({"kind": reason[0], "height": reason[1], "g_seq": g.seq, "d_seq": d.event_seq,
                 "g_source": g.source, "d_source": d.source} if reason else None)

    first = 0
    while first < len(updates) and updates[first][1] < start:
        _, _, new_g, new_d = updates[first]
        g, d = new_g or g, new_d or d
        first += 1
    ready = g is not None and d is not None
    reasons = []
    if prior := witness():
        reasons.append({**prior, "tick_us": start})
    for _, at, new_g, new_d in updates[first:]:
        g, d = new_g or g, new_d or d
        if current := witness():
            if not reasons or (current["kind"], current["height"]) != (reasons[-1]["kind"], reasons[-1]["height"]):
                reasons.append({**current, "tick_us": at})
    return ready, reasons


def no_reason_through(facts, reader, start, stop, events):
    known, reasons = observed_reasons(facts, reader, start, stop)
    committed = [e for e in committed_g(events, reader, stop) if e.tick < stop]
    last_l1 = max((b for b, t in facts.l1_read.get(DRIVER_READER[reader], {}).items()
                   if t < stop), default=None)
    checked = {g.seq for g in facts.g_history[reader]}
    covered_g = bool(committed and committed[-1].row["seq"] in checked
                     and all(e.row["seq"] in checked for e in committed if e.tick >= start))
    covered_d = last_l1 is not None and any(d.tick_us < stop and d.block >= last_l1 for d in facts.d_history[reader])
    return known and not reasons and covered_g and covered_d


def round_control(facts, start, stop):
    receipts = facts.d_frontiers.get("d_a")
    horizon = max((b for b, t in facts.l1_finalized.items() if t < stop), default=None)
    releases = [h for h, row in facts.control_releases.items() if start <= row["tick_us"] < stop]
    controls, unknown = [], False
    if receipts:
        for row in receipts.controls:
            block = row["position"][0]
            tick = facts.l1_mined.get(block)
            if tick is None:
                unknown = True
            elif start <= tick < stop:
                controls.append({"position": row["position"], "kind": row["kind"], "tick_us": tick})
    closed = (not unknown and facts.release_frontier is not None and facts.release_frontier >= stop-1
              and horizon is not None and receipts is not None and receipts.block >= horizon)
    return closed, releases, controls


def cross_progress(facts, start, stop, espresso, batcher, restored, release_hashes, controls, closed, events):
    """Credit the round only when the two actual restorations lead to relevant progress."""
    if espresso is None or batcher is None or not closed:
        return "original-restoration-or-control-prefix-missing"
    d = facts.d_frontiers["d_a"]
    for resume in d.resumes:
        release = facts.releases.get(resume.tx_hash)
        if (resume.tx_hash not in release_hashes or release is None
                or not max(restored, espresso["tick_us"]) <= release["tick_us"] < stop
                or facts.l1_mined.get(resume.position[0], stop) >= stop):
            continue
        witnesses = release.get("reason_witnesses", [])
        # Earlier unrelated reasons do not count merely because a tx followed the joint stop.
        fresh = False
        for witness in witnesses:
            reader = witness["reader"]
            known, old = observed_reasons(facts, reader, start-1, start)
            if not known:
                continue
            same = [reason for reason in old if (reason["kind"], reason["height"]) ==
                    (witness["kind"], witness["height"])]
            new_source = any(g.seq == witness["g_seq"] and g.tick_us >= start for g in facts.g_history[reader]) or any(
                state.event_seq == witness["d_seq"] and state.tick_us >= start for state in facts.d_history[reader])
            fresh |= not same and new_source
        applied = next((g for g in facts.g_history["gfr_a"] if g.position[1:] == ("resume", resume.position)
                        and release["tick_us"] <= g.tick_us < stop), None)
        if fresh and applied:
            adopted = batcher_progress(facts, applied.tick_us, stop, resume.target+1)
            if adopted and any(g.row and g.branch == applied.branch and g.seq > applied.seq
                               and applied.tick_us <= g.tick_us <= adopted["tick_us"]
                               and adopted["height"] < len(g.hashes)
                               and g.hashes[adopted["height"]] == adopted["native_hash"]
                               for g in facts.g_history["gfr_a"]):
                return "recovered-with-verified-control"
    if not release_hashes and not controls:
        readers = [reader for reader in SIGNERS if no_reason_through(facts, reader, restored, stop, events)]
        if len(readers) >= 2 and any(g.row and restored <= g.tick_us < stop for g in facts.g_history["gfr_a"]):
            return "recovered-without-eligible-control"
        return "no-control-eligibility-unproven"
    return "no-causally-linked-recovery-control"


def long_coverage(case, hits, events, public):
    facts = case.results
    windows = ((1, 2), (3, 4), (5, 6), (7, 8, 9, 10, 11, 12), (13, 14), (15, 16, 17))
    rows = []
    facts.long_rounds = rows
    for i, ids in enumerate(windows):
        start, end = hits.get(ids[0]), hits.get(windows[i+1][0]) if i+1 < len(windows) else FREEZE_US+1
        row = {"round": i, "start_us": start, "end_exclusive_us": end,
               "actual_faults": {str(k): hits[k] for k in ids if k in hits}}
        rows.append(row)
        if start is None or end is None or any(k not in hits for k in ids):
            row["status"] = "fault-or-observation-boundary-unavailable"
            continue
        times = [hits[k] for k in ids]
        if any(a >= b for a, b in zip(times, times[1:])) or times[-1] >= end:
            row["status"] = "fault-order-contradiction"
            case.check(False, f"long/round-{i}-order", "schedule", "causal native stop and restore receipt order",
                       "strictly ordered within round", times, tick=start)
            continue
        closed, release_hashes, controls = round_control(facts, start, end)
        row.update(control_prefix_complete=closed, releases=release_hashes, accepted_controls=controls)
        _, reasons = observed_reasons(facts, "gfr_a", start, end, d_reader="d_a")
        row["reasons"] = reasons
        if i in (0, 2, 3, 5):
            row["espresso_progress"] = espresso_progress(public, times[1], end)
        if i in (1, 4, 5):
            key = "certifier_delivery_progress" if i == 4 else "batcher_progress"
            row[key] = batcher_progress(facts, times[-1], end)
        if i in (2, 4):
            g = next((g for g in facts.g_history["gfr_a"] if g.row and times[-1] <= g.tick_us < end), None)
            row["post_restore_g"] = g and {"seq": g.seq, "tick_us": g.tick_us, "original": g.source}
            progress = (row.get("espresso_progress") and g) if i == 2 else row.get("certifier_delivery_progress")
            row["zero_control_short"] = bool(closed and not release_hashes and not controls and progress)
        if i == 3:
            stops = [(a, b) for a, b in zip(times[::2], times[1::2])]
            row["intermittent_pairs"] = [
                {"stop_us": a, "restore_us": b, "progress": espresso_progress(
                    public, b, times[2*j+2] if j < 2 else end)}
                for j, (a, b) in enumerate(stops)]
            row["intermittent_complete"] = len(stops) == 3
        if i == 5:
            row["cross_layer"] = cross_progress(
                facts, start, end, row["espresso_progress"], row["batcher_progress"], times[-1],
                release_hashes, controls, closed, events)
    kinds = {r["kind"] for row in rows for r in row.get("reasons", [])}
    kinds.update(w["kind"] for r in facts.releases.values() if r["tick_us"] <= FREEZE_US
                 for w in r.get("reason_witnesses", []))
    history = facts.g_history["gfr_a"]
    first = {(g.branch, g.row["metadata"][0]): g for g in history
             if g.row and g.tick_us <= FREEZE_US and g.row.get("session") == (g.branch, 0)}
    regular = any((started := first.get((applied.branch, len(applied.hashes))))
                  and following.row and following.tick_us <= FREEZE_US
                  and applied.seq < started.seq < following.seq and following.branch == applied.branch
                  and following.row.get("session") == (applied.branch, 1)
                  and following.row["metadata"][0] == len(applied.hashes) + 10
                  for applied in history if applied.position[1] == "resume" for following in history)
    coverage = dict(halt_d="HALTED_D_ADVANCED" in kinds, divergence="HASH_DIVERGENCE" in kinds,
                    short_zero=any(row.get("zero_control_short") for row in rows),
                    intermittent=bool(rows[3].get("intermittent_complete")),
                    cross_layer=rows[5].get("cross_layer", "").startswith("recovered-"),
                    regular=regular)
    case.check(True if all(coverage.values()) else None, "long/quota", "schedule",
               "required observations over actual round boundaries",
               {name: True for name in coverage}, coverage, tick=FREEZE_US)
