"""Case and wall-pause verdicts from independently verified evidence."""

from itertools import zip_longest
from pathlib import Path

from archive import Archive, REPO, decode, digest, position, uint
from rules import issue

STREAMS = ("frames", "controls", "batches", "g_rows", "d_rows", "fault_receipts")
SHORT_NO_CONTROL = {
    "E1": 2, "E1-freeze-theta": 2, "E3a": 4, "B1-batcher-b30": 3, "B1-batcher-b31": 3,
    "B1-certifier-b30": 3, "B1-certifier-b31": 3, "DA-reader-wait": 2, "E2-one-signer": 1,
}
STOP_ONLY = {"E2-quorum-after-expire"}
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
             and manifest["layer"] == "end_to_end" and manifest.get("checkout_before", {}).get("dirty") is False
             and manifest.get("runtime", {}).get("exit_code") == 0 and manifest["termination"] == "complete"
             and payload.get("termination") == "complete" and payload.get("schema_version") == 1
             and payload.get("run_id") == scenario["run_id"]
             and payload.get("last_tick_us") == manifest.get("last_tick_us")
             and payload.get("events") == manifest.get("events") and bool(payload.get("stop_reason"))
             and payload.get("last_public_positions") == manifest.get("positions"))
    if not case.check(valid if manifest["termination"] == "complete" else None, "suite/capture", "schedule",
                      "bounded execution stops at a committed position", "complete bound capture",
                      manifest["termination"], source.loc(), manifest.get("last_tick_us")):
        return False
    corpus = REPO / "poc/scenarios/resume-suite"
    catalog = decode((corpus / "catalog.json").read_bytes())
    entry = catalog["cases"].get(scenario["case_id"])
    if entry is not None:
        expected = digest((corpus / entry["scenario"]).read_bytes())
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
    if paused.get("wall_pause") is None:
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
    if not case.check(compatible and normal.get("execution") == "EXECUTED"
                      and normal.get("termination") == "complete", "pair/identity", "pair",
                      "same run inputs and binary", expected, {key: normal.get(key) for key in fields},
                      original.loc()):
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


def terminal(case, scenario):
    """Apply case bounds to replay facts. An absent fact holds its own gate open."""
    name, results = scenario["case_id"], case.results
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
        case.check(None if last is None else not results.releases and last >= COUNTS_END.get(
            name, scenario["end"]["hard_end_us"]), "case/no-release", "governance",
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
        case.check((observed == (1, 1)) if full_history or observed[1] > 1 else None, "case/one-resume", "l1",
                   "one successful RESUME and no Force", 1, len(controls), facts.source)
        for resume in facts.resumes:
            if name not in STOP_ONLY | {"B1-recovery-b62"} and prefix_ready:
                window(case, resume.target + 1, resume.target + 11, resume)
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
    if complete and full_history and not controls:
        case.check(False, "case/control-count", "l1", "recovery case sees successful controls", ">0", 0, facts.source)


def window(case, start, end, resume):
    facts = case.results
    late_slot = case.manifest.get("case_id") == "E2-first-slot-miss"
    first_physical = start + int(late_slot)
    for h in range(start, end + 1):
        rows = [facts.g_verified.get((reader, h)) for reader in ("gfr_a", "gfr_b")]
        if any(row is None for row in rows):
            case.check(None, "case/recovered-g-window", "g", "independently executed public prefix",
                       {"height": h, "readers": ["gfr_a", "gfr_b"]}, None)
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
        if h == first_physical and resume is not None:
            successful = bool(rows[0]["kept"]) and all(row["cause"][0] == "batch" for row in copies)
            case.check(successful, "case/first-ordinary", "d", "first recovered block executes actual batch",
                       True, successful, tick=rows[0]["tick_us"])
            if not late_slot:
                slot = (10+h) * 1_000_000
                name = case.manifest.get("case_id", "")
                timed = all(slot <= row["tick_us"] <= slot + 2_000_000 for row in rows)
                case.check(timed, "case/first-G-budget", "g", "ordinary first block enters both G readers within 2s",
                           (slot, slot+2_000_000), [row["tick_us"] for row in rows])
                if successful and not name.startswith("B1-recovery-b"):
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


def scenario_boundary(archive, manifest, scenario, events, public, case, hits):
    name, facts = scenario["case_id"], case.results
    da = facts.d_frontiers.get("d_a")
    receipts = None if da is None else da.resumes
    eq = case.check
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
        starts = long_schedule(scenario, case)
        if len(hits) == len(scenario["fault_batches"]):
            long_terminal(archive, manifest, case, starts)


def long_terminal(archive, manifest, case, starts):
    facts = case.results
    last = next((row for row in reversed(facts.g_history["gfr_a"]) if row[1] <= 1_800_000_000), None)
    reference = manifest.get("frozen_prefix")
    if reference is None or last is None:
        case.check(None, "long/frozen", "g", "actual G selected at 1,800 virtual seconds", "positioned original", None)
        return
    original = archive.ref(reference)
    freeze = decode(original.raw)
    hashes = last[2]
    keys = (freeze.get("height"), freeze.get("native_hash"), freeze.get("tick_us"))
    case.check(keys == (len(hashes)-1, hashes[-1], 1_800_000_000), "long/frozen", "g",
               "actual G prefix digest and endpoint", (len(hashes)-1, hashes[-1], 1_800_000_000),
               keys, original.loc())
    if last[4] and freeze.get("replay_position") is not None:
        case.check(position(freeze["replay_position"]) == last[4]["position"], "long/frozen-pc", "g",
                   "last independently executed G position", last[4]["position"], freeze["replay_position"],
                   original.loc())
    for reader in ("d_a", "d_b"):
        d = facts.d_frontiers.get(reader)
        if d is None or len(hashes) - 1 not in d.by_height:
            case.check(None, "long/dual-d", "d", "each original derivation reaches frozen fork at 1860s",
                       {"reader": reader, "height": len(hashes)-1}, None, original.loc())
            continue
        seen = [d.by_height[h]["native_hash"] for h in range(1, len(hashes))]
        mismatch = next((h for h, (a, b) in enumerate(zip(hashes[1:], seen), 1) if a != b), None)
        case.check(mismatch is None and d.tick_us <= 1_860_000_000, "long/dual-d", "d",
                   "dual D preserves same selected G prefix", None, mismatch, d.source)
    kinds = {value["reason"] for value in facts.releases.values()}
    chosen = [value["tick_us"] for value in facts.releases.values()]
    any_short_zero = any(not any(start <= tick < start + 1_000_000 for tick in chosen) for start in (starts[2], starts[4]))
    any_cross = any(starts[5] <= tick <= 1_800_000_000 for tick in chosen)
    any_regular = False
    for resume in (r for d in facts.d_frontiers.values() for r in d.resumes):
        start, following = (facts.g_verified.get(("gfr_a", h)) for h in (resume.target + 1, resume.target + 11))
        any_regular |= bool(start and following and start["session"][0] == following["session"][0]
                            and start["session"][1] + 1 == following["session"][1])
    required = {"HALTED_D_ADVANCED", "HASH_DIVERGENCE"}
    needed = required <= kinds and any_short_zero and any_cross and any_regular
    case.check(True if needed else None, "long/quota", "schedule", "required observations across six actual rounds",
               ["HALTED_D_ADVANCED", "HASH_DIVERGENCE", "zero-control short", "cross-layer recovery", "regular"],
               dict(reasons=sorted(kinds), short_zero=any_short_zero, cross_layer=any_cross, regular=any_regular))
