"""Project the sealed 41d3ff2 short gate and original traces into one offline FS06 viewer."""

import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import re
from tempfile import NamedTemporaryFile

from actual_companion import strict_json, need
from generate import WEB, compact, pretty

PRODUCER = "41d3ff20e098189b9aac6ee1aa8c92a225f441e4"
ROOT_SHA = "02db29772c0ab773c2732dbb45b18384de71bc30cea0799ab51d720a8fd7ac04"
DEFAULT_DATA = Path(
    "/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128"
)
CASES = ("K1", "K2", "K2-pause", "K2-pair", "K3", "K4")


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def read(ref, root):
    path = Path(ref["path"])
    need(
        path.is_absolute() and path.resolve() == path and path.is_relative_to(root),
        f"invalid input path {path}",
    )
    raw = path.read_bytes()
    need(
        sha(raw) == ref["sha256"] and len(raw) == ref.get("bytes", len(raw)),
        f"input digest or size: {path}",
    )
    return raw


def packed(value):
    compressed = gzip.compress(compact(value).encode(), compresslevel=2, mtime=0)
    return base64.b64encode(compressed).decode()


class Evidence:
    """Bind displayed bytes to one archive. Only trace metadata is decoded for every row."""

    def __init__(self, root, bundle):
        self.root = root
        self.cache = {}
        self.refs = {}
        stream = bundle["streams"]["trace"]
        self.path = stream["path"]
        self.digest = stream["sha256"]
        raw = self.file(self.path, self.digest)
        self.trace = []
        self.index = []
        self.mark_rows = []
        self.state_rows = []
        start = 0
        run = bundle["manifest"]["run_id"]
        last_tick = -1
        for seq, line in enumerate(raw.splitlines(keepends=True), 1):
            row = json.loads(line)
            need(
                line.isascii()
                and line.endswith(b"\n")
                and row["seq"] == seq
                and row["run_id"] == run
                and last_tick <= row["delivered_us"]
                and row["produced_us"] <= row["delivered_us"],
                f"trace order at {seq}",
            )
            last_tick = row["delivered_us"]
            need(
                all(
                    type(row[k]) is int and 0 <= row[k] <= 2**53 - 1
                    for k in (
                        "seq",
                        "source_seq",
                        "event_id",
                        "produced_us",
                        "delivered_us",
                    )
                ),
                "trace outside exact browser integer range",
            )
            rel = Path(row["raw_ref"]["path"])
            need(
                not rel.is_absolute() and ".." not in rel.parts,
                "invalid raw event reference",
            )
            end = start + len(line)
            self.trace.append((line[:-1].decode("utf-8"), sha(line)))
            self.index.append((start, end, last_tick, row["raw_ref"]))
            if row["kind"] in {
                "GovernanceActionReleased",
                "ForceIncluded",
                "ForceFinalized",
                "ForceResolution",
                "GAccepted",
                "IndependentDDelivered",
                "FrozenPrefix",
                "PublicHalt",
                "ForceRuntimeStopped",
            }:
                self.mark_rows.append((row["kind"], seq))
            if row["kind"] in (
                "GfrReplayRecord",
                "DeliveryEvent",
                "ProbeRoundDelivered",
                "Create",
                "PublicHalt",
            ):
                self.state_rows.append((row["kind"], row["recipient"], seq))
            start = end
        for pos, n in (
            (bundle["manifest"]["start"], 0),
            (bundle["manifest"]["last"], -1),
        ):
            need(
                self.trace[n][1] == pos["event_sha256"]
                and self.index[n][2] == pos["tick_us"]
                and pos["seq"] == (1 if n == 0 else len(self.trace)),
                "trace endpoint binding",
            )

    def file(self, path, digest):
        if path not in self.cache:
            self.cache[path] = (
                digest,
                read({"path": str(self.root / path), "sha256": digest}, self.root),
            )
        saved, raw = self.cache[path]
        need(saved == digest, f"conflicting digest for {path}")
        return raw

    def ref(self, loc):
        if not loc:
            return None
        path = Path(loc["absolute_original_path"])
        need(path.is_relative_to(self.root), f"evidence escapes archive: {path}")
        rel = path.relative_to(self.root).as_posix()
        raw = self.file(rel, loc["sha256"])
        off, size = loc["byte_offset"], loc["byte_length"]
        need(
            type(off) is type(size) is int and 0 <= off <= off + size <= len(raw),
            "invalid evidence range",
        )
        ref = {
            "artifact": rel,
            "sha256": loc["sha256"],
            "locator": f"bytes:{off}:{off + size}",
        }
        seq = loc.get("trace_seq")
        if seq is not None:
            need(
                type(seq) is int and 1 <= seq <= len(self.trace), "invalid evidence seq"
            )
            start, end, _, payload = self.index[seq - 1]
            if rel == self.path:
                need(
                    (start, end) == (off, off + size),
                    "trace byte span disagrees with sequence",
                )
            elif payload != {"path": rel, "sha256": loc["sha256"]}:
                ref["traceAssociation"] = "FS04 report locator"
            ref["trace_seq"] = str(seq)
        self.refs[(rel, off, size)] = {
            **ref,
            "format": "UTF-8",
            "preview": raw[off : off + min(size, 1900)].decode(errors="replace"),
            "truncated": size > 1900,
        }
        return ref

    def trace_ref(self, seq):
        start, end, _, _ = self.index[seq - 1]
        return {
            "artifact": self.path,
            "locator": f"bytes:{start}:{end}",
            "sha256": self.digest,
            "trace_seq": str(seq),
        }

    def payload(self, seq):
        ref = self.index[seq - 1][3]
        return json.loads(self.file(ref["path"], ref["sha256"]))


def attr_url(ref):
    return Path(ref["path"]).as_uri()


def case_view(
    name, gate, report, bundle, outer, archive, evidence, supplemental, sources
):
    e = evidence
    p = report["checked_prefix"]
    controls = p["controls"]
    prefix = p["frozen"] or p["terminal_g"]
    frozen = bool(p["frozen"])
    markers, groups, changes, tags = [], [], [], {}

    def update(seq, field, value):
        changes.append([seq, field, value])

    def mark(seq, lane, label):
        markers.append(
            {"seq": seq, "tick": e.index[seq - 1][2], "lane": lane, "label": label}
        )

    def fact(label, fields, locs=None):
        return {
            "label": label,
            "facts": fields,
            "refs": {k: e.ref(v) for k, v in (locs or {}).items() if v},
        }

    def group(label, entries):
        if entries:
            groups.append(
                {
                    **fact(label, {}),
                    "detailsLabel": f"展开记录（{len(entries)}）",
                    "details": entries,
                }
            )

    stop = e.payload(len(e.trace))["detail"]
    groups.append(
        fact(
            "运行终点",
            {
                "终态 G 高度": str(stop["height"]),
                "Inbox 高度": str(stop["inbox_height"]),
                "两路 D 终点": compact(
                    [v["anchor"]["block"]["height"] for v in stop["d_heads"]]
                ),
                "公共重放位置": compact(stop["replay_pc"]),
                "终点序号": str(len(e.trace)),
            },
            {"终点原件": report["runtime"]["original_terminal_detail"]},
        )
    )
    fault_entries = []
    for rec in p["faults"]["receipts"]:
        loc = rec["receipt"]
        ref = e.ref(loc)
        obj = json.loads(e.file(ref["artifact"], ref["sha256"]))
        ops = obj["batch"]["operations"]
        update(rec["trace"]["trace_seq"], "fault", {**obj["after"], "ops": ops})
        title = " · ".join(
            o["op"]
            + (f" R{o['region']}" if "region" in o else "")
            + (f"={o['mask']}" if "mask" in o else "")
            for o in ops
        )
        mark(rec["trace"]["trace_seq"], "故障真值", title)
        fault_entries.append(
            fact(
                title,
                {"虚拟 µs": str(rec["tick_us"]), "实际操作": compact(ops)},
                {"Hub 回执": loc, "交付": rec["trace"]},
            )
        )
    group("Hub 故障记录", fault_entries)
    genesis_seen = False
    for kind, recipient, seq in e.state_rows:
        if kind == "Create" and genesis_seen:
            continue
        data = e.payload(seq)
        if kind == "DeliveryEvent":
            stage = data["stage"]
            if stage == "D_EXECUTED":
                field = data["reader"]
                if field in ("d-a", "d-b"):
                    update(seq, field, data["last"])
                    mark(seq, "D 执行", f"{field} · h{data['last']}")
            elif stage == "INCLUDED":
                update(seq, "Inbox", data["last"])
                mark(seq, "Inbox", f"L1 收录 h{data['first']}–{data['last']}")
        elif kind == "ProbeRoundDelivered":
            # Count the original replies that were delivered to THIS signer. The
            # separate FS04 probe findings supply verified statuses and identities.
            update(
                seq,
                recipient + "/R" + str(data["region"]),
                {
                    "round": data["round"],
                    "pids": [reply["pid"] for reply in data["replies"]],
                },
            )
        elif kind == "PublicHalt":
            update(seq, "duty", {"cause": "HALT"})
        else:
            detail = data["detail"]
            if kind == "Create":
                descriptors = (
                    [detail["descriptor"]]
                    if detail["descriptor"]["plan"]["cause"] == "Genesis"
                    else []
                )
                genesis_seen = bool(descriptors)
            else:
                descriptors = [
                    ev["body"]["SessionAssigned"]["descriptor"]
                    for ev in detail["events"]
                    if "SessionAssigned" in ev["body"]
                ]
                for span in detail["append"]:
                    update(seq, "G", {"first": span["first"], "last": span["last"]})
            for desc in descriptors:
                plan = desc["plan"]
                anchor = desc["anchor"]["block"]["height"]
                tags[seq] = {
                    "region": str(plan["region"]),
                    "cid": bytes(desc["cid"]).hex(),
                }
                update(
                    seq,
                    "duty",
                    {
                        k: plan[k]
                        for k in (
                            "region",
                            "source_region",
                            "session",
                            "window",
                            "cause",
                        )
                    }
                    | {"anchor": anchor},
                )
                if plan["cause"] == "Handoff":
                    mark(
                        seq,
                        "职责切换",
                        f"Regular · R{plan['source_region']} → R{plan['region']} · 锚 h{anchor}",
                    )
    regular = []
    for row in controls.get("regular", []):
        label = f"Regular · R{row['from']} → R{row['to']} · h{row['height']}"
        regular.append(
            fact(
                label,
                {"公共位置": compact(row["position"])},
                {"原始记录": row["original"]},
            )
        )
    group("Regular 交接", regular)

    labels = {
        "GovernanceActionReleased": ("治理", "交易释放"),
        "ForceIncluded": ("治理", "收录"),
        "ForceFinalized": ("治理", "最终化"),
        "ForceResolution": ("职责切换", "Force 处理"),
        "GAccepted": ("G 接纳", "G"),
        "IndependentDDelivered": ("D 派生", "D"),
        "PublicHalt": ("终态", "HALT"),
        "FrozenPrefix": ("终态", "冻结前缀"),
        "ForceRuntimeStopped": ("终态", "运行结束"),
    }
    for kind, seq in e.mark_rows:
        if kind == "IndependentDDelivered":
            continue
        lane, label = labels[kind]
        obj = e.payload(seq)
        detail = obj.get("detail", obj)
        if kind in ("GAccepted", "IndependentDDelivered"):
            label += f" h{detail['height']}"
            if kind == "IndependentDDelivered":
                label += " · " + str(detail.get("stage", {}).get("reader", ""))
        elif kind == "ForceResolution":
            for ev in obj.get("events", []):
                desc = ev.get("body", {}).get("SessionAssigned", {}).get("descriptor")
                if desc:
                    plan = desc["plan"]
                    window = plan["window"]
                    session = plan["session"]
                    label = f"Force · R{plan['source_region']} → R{plan['region']} · 锚 h{desc['anchor']['block']['height']} · β{session['beta']}/r{session['r']} · h{window['h_min']}–{window['h_max']}"
        elif kind == "GovernanceActionReleased":
            label += (
                " · " + detail["tx"]["action_id"] + " · " + detail["receipt"]["status"]
            )
        info = tags.setdefault(seq, {})
        if detail.get("height") is not None:
            info["height"] = str(detail["height"])
        if isinstance(detail.get("cid"), list):
            info["cid"] = bytes(detail["cid"]).hex()
        if obj.get("pid") is not None:
            info["pid"] = str(obj["pid"])
        mark(seq, lane, label)
    signers = []
    for item in controls["governance"].get("signatures", []):
        loc = item["original"]
        seq = loc["trace_seq"]
        raw = json.loads(
            e.file(
                Path(loc["absolute_original_path"]).relative_to(archive).as_posix(),
                loc["sha256"],
            )
        )
        step = raw["step"]
        decisions = step.get("decisions", [])
        label = f"请求 {item['request_id']} · 签署 {item['address'][:12]}"
        mark(seq, "治理", label)
        tags.setdefault(seq, {})["request_id"] = str(item["request_id"])
        sign = step["actions"][loc["action_index"]]["Sign"]
        signer = sign["proof"]["signer"]
        need(
            "0x" + bytes(sign["proof"]["address"]).hex() == item["address"].lower(),
            "signature address join",
        )
        d = decisions[signer]
        obs = json.loads(e.file(d["observation"]["path"], d["observation"]["sha256"]))
        tail = json.loads(e.file(obs["tail"]["path"], obs["tail"]["sha256"]))
        observed_duty = tail.get("duty", {}).get("Next", {})
        update(
            seq,
            "sign",
            {
                "signer": signer,
                "reason": d["reason"],
                "mask": d["candidate_mask"],
                "request": item["request_id"],
            },
        )
        signers.append(
            fact(
                label,
                {
                    "签署地址": item["address"],
                    "此步决策者": str(signer),
                    "观察原因": str(d.get("reason")),
                    "签署时负责区": "R" + str(observed_duty["region"])
                    if "region" in observed_duty
                    else "未知",
                    "签署者公共位置": compact(tail.get("pc")),
                    "候选 mask / 顺序": compact(
                        [d.get("candidate_mask"), d.get("order")]
                    ),
                    "职责起键 / 进展键 µs": compact(
                        [d.get("begin_us"), d.get("progress_us")]
                    ),
                    "预算": compact(d.get("recovery_budget")),
                    "观察来源": compact(d.get("observation")),
                },
                {"签名者决策记录": loc},
            )
        )
    group("治理签署依据", signers)
    group(
        "Authority 控制",
        [
            fact(
                f"请求 {a['payload']['request_id']} · mask {a['payload']['enabled_mask']}",
                {
                    "实际位置": compact(a["position"]),
                    "公开激活键 µs": str(a["act_us"]),
                    "已应用记录": str(a["application_records"]),
                    "控制状态": a.get(
                        "activation_status",
                        "已应用" if a["application_records"] else "未知",
                    ),
                    "签署顺序": compact(a["payload"]["order"]),
                    "交易": a["tx_hash"],
                },
                {
                    "收据": a["originals"]["receipt"],
                    **{
                        stage: rec["original"]
                        for stage, rec in a["observed"].items()
                        if isinstance(rec, dict) and "original" in rec
                    },
                },
            )
            for a in controls["authority"]
        ],
    )
    slow = p.get("slow_reader")
    if slow:
        for label, loc in (
            ("WAIT", slow["waits"][0]),
            ("补齐原件", slow["restore"]),
            ("同公共位置", slow["comparison"]),
        ):
            mark(loc["trace_seq"], "读者", label)
        groups.append(
            fact(
                "慢读者 b8",
                {
                    "恢复时间 µs": str(slow["restore_tick_us"]),
                    "公共位置": compact(slow["position"]),
                },
                {
                    "首次等待": slow["waits"][0],
                    "补齐": slow["restore"],
                    "同位置比较": slow["comparison"],
                },
            )
        )
    for row in controls.get("later_window_budget", []):
        loc = row["originals"]["decision"]
        mark(loc["trace_seq"], "治理", f"signer {row['signer']} · WINDOW_BUDGET")
    if controls.get("initial_no_target_original"):
        mark(controls["initial_no_target_original"]["trace_seq"], "治理", "NO_TARGET")
    group(
        "逐次 Force 的首块与期限",
        [
            fact(
                v["status"],
                {
                    "首个实体高度": compact(v["first_height"]),
                    "实际应用 µs": str(v["application_us"]),
                    "公开截止 µs": str(v["deadline_us"]),
                },
                {
                    "应用": v["originals"]["application"],
                    "首块": v["originals"]["first_physical"],
                },
            )
            for v in controls.get("recovery_measurements", {}).get("per_force", [])
        ],
    )
    gentries = []
    for h, row in sorted(prefix["g"].items(), key=lambda kv: int(kv[0])):
        if "original" in row:
            gentries.append(
                fact(
                    "h" + h + " · " + str(row.get("kind", "Genesis")),
                    {"公共位置": compact(row.get("position"))},
                    {"G 原件": row["original"]},
                )
            )
    group(("冻结" if frozen else "终态") + " G 前缀", gentries)
    readers = p["readers"]["original_independent_readers"]
    for reader in readers:
        group(
            reader["reader"] + " 独立执行",
            [
                fact(
                    "h" + h,
                    {
                        "执行 µs": str(v["executed_us"]),
                        "L1 位置": compact(v["position"]),
                    },
                    {"执行原件": v["original"], "接纳": v["accepted"], "DA": v["da"]},
                )
                for h, v in sorted(reader["rows"].items(), key=lambda kv: int(kv[0]))
            ],
        )
    probe_entries = []
    for v in report["protocol_assertions"]:
        if v["id"] == "AUTHENTICATED_PROBE_TRANSITION":
            obs = v["observed"]
            probe_entries.append(
                fact(
                    Path(v["original"]["absolute_original_path"]).stem,
                    {
                        "有效回复 pid": compact(obs["pids"]),
                        "逐 signer（身份 / 份数 / 状态）": compact(obs["states"]),
                    },
                    {"该轮原件": v["original"]},
                )
            )
    group("签名者已知的探测结果", probe_entries)
    # Join by ID and occurrence: Final assertions repeat with distinct subjects.
    findings = {}
    for i, row in enumerate(report["protocol_assertions"]):
        findings.setdefault(row["id"], []).append(
            (f"companion /protocol_assertions/{i}", row)
        )
    for key, (pin, doc) in supplemental.items():
        if isinstance(doc.get("assertions"), list):
            for i, v in enumerate(doc["assertions"]):
                findings.setdefault(v["id"], []).append((f"{key} /assertions/{i}", v))
    assertions = []
    for i, g in enumerate(gate["assertions"]):
        matches = findings.get(g["id"], [])
        source, finding = matches.pop(0) if matches else (f"gate /assertions/{i}", g)
        need(
            finding["verdict"] == g["verdict"],
            "gate finding differs from bound finding",
        )
        if "subject" in g:
            need(g["subject"] == finding.get("subject"), "Final subject mismatch")
        refs = []
        if (
            isinstance(finding.get("original"), dict)
            and "absolute_original_path" in finding["original"]
        ):
            refs = [e.ref(finding["original"])]
        doc_key = source.split(" /")[0]
        doc_pin = sources.get(
            {"companion": "Companion report", "gate": "正式 gate"}.get(
                doc_key, doc_key
            ),
            sources["正式 gate"],
        )
        if g["id"] in supplemental:
            doc_pin = supplemental[g["id"]][0]
            source = g["id"] + " /verdict"
        assertions.append(
            {
                "sourceURL": attr_url(doc_pin),
                "sourcePointer": source,
                "id": g["id"],
                "verdict": g["verdict"],
                "refs": refs,
                "raw": pretty(
                    {
                        "gate_pointer": f"/assertions/{i}",
                        "source": source,
                        "gate": g,
                        "finding": finding,
                    }
                ),
            }
        )
    runtime = gate["runtime"]
    end = runtime["endpoint"]
    role = "冻结 G" if frozen else "终态 G"
    markers.sort(key=lambda m: m["seq"])
    return {
        "case": name,
        "sample": {"sample": False},
        "provenance": "recorded",
        "verdict": gate["bounded_verdict"],
        "actualCompanion": {
            "suiteVerdict": gate["whole_f1_verdict"],
            "evidenceIntegrity": report["evidence_integrity"],
            "runtime": {
                "状态": runtime["status"],
                "退出码": str(runtime["exit_code"]),
                "终点 µs": str(end["tick_us"]),
                role: "h" + str(gate["prefix"]["height"]),
                "核对至": ", ".join(
                    f"{v['reader']} h{v['matches_frozen_through']}" for v in readers
                ),
            },
            "controls": {
                k: str(controls[k])
                for k in [
                    "authorized_inclusions",
                    "finalized_inclusions",
                    "applied",
                    "future_at_stop",
                ]
            },
            "producerObservations": report["producer_observations"]["counts"],
            "reportFiles": {k: attr_url(ref) for k, ref in sources.items()},
            "boundedFacts": groups,
            "codeAttribution": gate["checker_revision"],
        },
        "binding": {
            "Producer candidate SHA": PRODUCER,
            "Checker SHA": gate["checker_revision"],
            "Archive backend": outer["backend_kind"],
            "Run ID": gate["run_id"],
            "Attempt ID": gate["attempt_id"],
            **{k + " SHA-256": v["sha256"] for k, v in sources.items()},
        },
        "reportBinding": pretty(report["binding"]["official_bundle"]),
        "archive": pretty(bundle),
        "summary": pretty(
            {
                "gate": gate["bounded_verdict"],
                "case": report["case_acceptance"],
                "first_difference": gate["first_difference"],
                "whole_f1": gate["whole_f1_verdict"],
            }
        ),
        "limits": pretty(bundle["manifest"]["limits"]),
        "wallPause": pretty(outer["wall_pause"]),
        "assertions": assertions,
        "refs": list(e.refs.values()),
        "missingIntervals": [],
        "firstDifference": [],
        "firstDifferenceValue": pretty(gate["first_difference"]),
        "cutConflict": None,
        "gaps": gate["limits"],
        "streams": [],
        "artifacts": {},
        "viewerSource": "FS06 sealed short-suite projector",
        "suite": {
            "reportVerdict": report["verdict"],
            "local": report["case_acceptance"]["local_verdict"],
            "archiveURL": archive.as_uri() + "/",
            "tags": tags,
            "markers": markers,
            "changes": sorted(changes, key=lambda c: c[0]),
            "trace": e.path,
            "digest": e.digest,
            "pause": outer["wall_pause"],
        },
        "tape": e.trace,
    }


def generate(base, output, empty=False):
    source = base / "fs05/live-41d3ff2"
    cp = (
        None
        if empty
        else strict_json(
            read(
                {
                    "path": str(source / "short-suite-checkpoint.json"),
                    "sha256": ROOT_SHA,
                },
                base,
            )
        )
    )
    if cp:
        need(
            cp["producer"] == PRODUCER and set(cp["gates"]) == set(CASES),
            "invalid short-suite checkpoint",
        )
    blobs = []
    cases = () if empty else CASES
    for case in cases:
        pin = cp["gates"][case]
        gate_path = base / "fs04/final-suite/gates" / PRODUCER / (case + ".json")
        need(str(gate_path) == pin["path"], "unexpected gate path")
        gate = strict_json(read(pin, base))
        need(
            gate["producer_candidate"] == PRODUCER
            and pin["report"] == gate["report"]
            and pin["checker_revision"] == gate["checker_revision"]
            and pin["verdict"] == gate["bounded_verdict"]
            and gate["whole_f1_verdict"] == cp["F1_verdict"],
            "gate binding mismatch",
        )
        r = strict_json(read(gate["report"], base))
        if case == "K2-pair":
            for which, member in [("baseline", "K2"), ("pause", "K2-pause")]:
                need(
                    all(
                        gate[which][k] == cp["gates"][member][k]
                        for k in ("path", "sha256")
                    )
                    and r["inputs"]["paused" if which == "pause" else which][
                        "gate_sha256"
                    ]
                    == gate[which]["sha256"],
                    "pair member differs",
                )
            policy = strict_json(read(gate["projection_policy"], base))
            need(
                r["projection_policy_sha256"] == gate["projection_policy"]["sha256"]
                and r["projection_policy_version"] == policy["version"],
                "pair projection policy mismatch",
            )
            need(
                r["comparison_counts"] == gate["comparison_counts"]
                and r["verdict"] == gate["bounded_verdict"],
                "pair outcome mismatch",
            )
            model = {"pair": r, "gate": gate, "gatePin": pin}
        else:
            a = cp["attempts"][case]
            root = Path(a["root"])
            bundle = strict_json(read(a["bundle"], root))
            outer = strict_json(read(a["outer"], root))
            need(
                root.parent == source
                and root.name == gate["attempt_id"]
                and gate["attempt_root"] == str(root)
                and outer["attempt_id"] == r["binding"]["attempt_id"] == root.name
                and bundle["manifest"]["candidate"]
                == r["binding"]["producer_candidate"]
                == PRODUCER
                and outer["run_id"]
                == bundle["manifest"]["run_id"]
                == r["binding"]["run_id"]
                == gate["run_id"]
                and r["runtime"]["trace_endpoint"]
                == gate["runtime"]["endpoint"]
                == bundle["manifest"]["last"]
                and r["checker"]["revision"] == gate["checker_revision"],
                "attempt identity mismatch",
            )
            for field, role in [("bundle", "bundle"), ("outer_manifest", "outer")]:
                need(
                    r["binding"][field]["sha256"] == a[role]["sha256"]
                    and r["binding"][field]["absolute_original_path"]
                    == a[role]["path"],
                    "report original binding",
                )
            need(
                all(
                    gate["seal"][role][k] == a[role][k]
                    for role in ("bundle", "outer")
                    for k in ("sha256", "path")
                ),
                "gate seal differs",
            )
            supp = {
                k: (v, strict_json(read(v, base)))
                for k, v in gate["supplemental_reports"].items()
            }
            sources = {
                "正式 gate": pin,
                "Companion report": gate["report"],
                **gate["supplemental_reports"],
                "封存 bundle": a["bundle"],
                "外层 manifest": a["outer"],
            }
            model = case_view(
                case,
                gate,
                r,
                bundle,
                outer,
                root,
                Evidence(root, bundle),
                supp,
                sources,
            )
        blobs.append(
            '<script type="application/octet-stream" id="data-'
            + case
            + '">'
            + packed(model)
            + "</script>"
        )
        print(case, gate["bounded_verdict"], flush=True)
        del model, r
    template = (WEB / "template.html").read_text()
    nav = (
        '<nav id="suite-nav" aria-label="短运行选择">'
        + "".join(
            f'<a data-case="{c}" href="?case={c}">{("K2 暂停" if c == "K2-pause" else "K2 配对" if c == "K2-pair" else c)}</a>'
            for c in cases
        )
        + '<label class="open-trace">打开本地 trace<input type="file" id="open-trace" accept=".json,.jsonl,.ndjson,application/json"></label><span id="long-status">长测已暂停 · 尚未完成</span></nav>'
    )
    if empty:
        nav = nav.replace('<span id="long-status">长测已暂停 · 尚未完成</span>', "")
    template = template.replace(
        "<main>", nav + '<div id="import-status" role="status"></div><main>'
    ).replace(
        '<section class="surface" aria-labelledby="trace-heading">',
        '<section id="milestones" class="surface" hidden></section><section id="pair-view" class="surface" hidden></section><section id="trace-section" class="surface" aria-labelledby="trace-heading">',
    )
    template = template.replace(
        'aria-labelledby="checker-heading">',
        'aria-labelledby="checker-heading" id="judgments">',
    ).replace("<h1>Force evidence replay</h1>", "<h1>Force 事件回放</h1>")
    template = template.replace(
        '<script type="application/json" id="replay-data">@@DATA@@</script>', "@@DATA@@"
    )
    values = {
        "STYLE": (WEB / "replay.css").read_text() + (WEB / "suite.css").read_text(),
        "SCRIPT": (WEB / "replay.js").read_text()
        + (WEB / "trace_input.js").read_text()
        + (WEB / "suite.js").read_text(),
        "DATA": "\n".join(blobs),
    }
    page = re.sub(r"@@(STYLE|SCRIPT|DATA)@@", lambda m: values[m[1]], template)
    # Do not overwrite any previous export; link the completed file atomically.
    import os

    with NamedTemporaryFile(
        mode="w", encoding="utf-8", dir=output.parent, delete=False
    ) as temp:
        staging = Path(temp.name)
        try:
            temp.write(page)
            temp.flush()
            os.chmod(staging, 0o644)
            os.link(staging, output)
        finally:
            staging.unlink(missing_ok=True)
    print(output, output.stat().st_size, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="fresh HTML file in an existing directory",
    )
    parser.add_argument(
        "--empty",
        action="store_true",
        help="build the lightweight local-file player without the sealed cases",
    )
    args = parser.parse_args()
    generate(DEFAULT_DATA, args.output, args.empty)
