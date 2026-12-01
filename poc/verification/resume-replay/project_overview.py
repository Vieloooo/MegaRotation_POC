"""Project a compact RESUME overview from the pinned detailed replay."""

import argparse
import base64
import gzip
import hashlib
import json
import re
from pathlib import Path

from archive import require
from export_replay import DEFAULT_SOURCE, HERE, ROOT, bind_report, bind_supplement, pair_report, read_json

REPLAY = ROOT / ".build/commander-jobs/resume-replay-20261130"
OUTPUT = ROOT / "poc/web/resume-overview/data.js"
HTML_PIN = (24435830, "2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1")
INDEX_PIN = (41219133, "d59956f0fa59725ca512cc5546188b918f95c387ff5b7c965e4f51354df4a58c")
PAYLOAD = re.compile(rb'id="data-([\w-]+)" data-sha256="([0-9a-f]{64})">([A-Za-z0-9+/=]+)</script>')
TRACKS = {"gfr_a": "G-A", "gfr_b": "G-B", "d_a": "D-A", "d_b": "D-B"}
WAIT = {
    "VERIFIED_PREFIX_INCOMPLETE": "已验证前缀未齐",
    "NO_RESUME_REASON": "尚无 RESUME 理由",
    "DELIVERY_PATH_NOT_READY": "交付路径未就绪",
    "ANCHOR_PATH_NOT_READY": "锚路径未就绪",
    "SUBMISSION_BUDGET_MISSING": "缺提交时间预算",
    "CONTROL_IN_FLIGHT": "控制在途",
    "HALTED_D_ADVANCED": "HALT 后 D 推进",
}
ROUTE = {
    "original_tx_held": "暂扣原交易",
    "same_object_reoffered": "原件重新放行",
    "ordering_offer_kept_queued": "排序请求仍在队列",
    "one_finalized_empty_heartbeat": "空心跳最终确定",
}


def pinned_bytes(path, expected):
    data = path.read_bytes()
    require((len(data), hashlib.sha256(data).hexdigest()) == expected, f"sealed input differs: {path}")
    return data


def coord(tick, seq, group, text, kind):
    return [tick, str(seq), group, text, kind]


def position_text(pos):
    position = pos or {}
    if "block" not in position:
        return ""
    return "b" + str(position["block"]) + "".join(f"/{key}{position[key]}" for key in ("tx", "log") if key in position)


def suffix(*parts):
    return " · ".join(str(part) for part in parts if part is not None and part != "")


def block_range(detail):
    first, last = detail.get("first"), detail.get("last")
    if first is None or last is None:
        return ""
    return f"h{first}" if first == last else f"h{first}–h{last}"


def describe_operation(op):
    name = op["op"]
    if name == "espresso":
        return "Espresso · " + str(op.get("mode", "状态未记录"))
    if name in ("reachability", "participation"):
        return f"R{op['region']} {'可达' if name == 'reachability' else '参与'} {op['mask'].bit_count()}/5"
    service = op.get("role") or op.get("service") or op.get("publisher_id")
    state = op.get("running", op.get("available", op.get("enabled")))
    return suffix(name, service, "开启" if state is True else "关闭" if state is False else op.get("mode"))


def runtime_events(data):
    duty = {}
    duty_cid = None
    recovery_cid = None
    first = set()
    milestones = []
    raw_heads = {"d_a": [], "d_b": []}
    endpoint = None

    for seq, tick, kind, _, pid, *rest in data["runtime"]:
        detail = rest[-1]
        if not detail:
            continue
        group, label = "state", None
        if kind == "ResumeDerivationView" and detail.get("d"):
            reader, height = detail["reader"], detail["d"]["height"]
            raw_heads[reader].append([tick, height, str(seq)])
        elif kind == "ResumeFaultCommitted":
            group, label = "fault", suffix("提交故障", "；".join(map(describe_operation, detail["operations"])))
        elif kind == "ResumePublicHalt":
            label = f"公共 HALT · h{detail['height']}"
        elif kind == "ResumeActivated":
            group, label = "cut", suffix(f"RESUME 激活 · h{detail['height']}", position_text(detail.get("resume_position")))
            first.clear()
        elif kind == "SessionAssigned":
            descriptor = detail["descriptor"]
            duty = descriptor["plan"]
            duty_cid = descriptor.get("cid")
            if duty.get("cause") == "Resume":
                recovery_cid = duty_cid
        elif kind == "Enter" and recovery_cid and detail.get("cid") == recovery_cid:
            label = f"恢复会话 Enter · pid{pid}"
        elif kind in ("GAccepted", "GPadding") and recovery_cid and detail.get("cid") in (None, duty_cid):
            if duty.get("cause") == "Resume":
                key = kind
                label = "恢复首个实体" if key == "GAccepted" else "恢复首个补位"
            elif duty.get("cause") in ("Handoff", "Regular") and kind == "GAccepted":
                key, label = "regular", "下一 regular 首块"
            if label is not None:
                if key in first:
                    label = None
                else:
                    first.add(key)
                    label += f" · h{detail['height']}"
        elif kind == "ResumeRecoveryEndpoint":
            group, label = "endpoint", f"封存恢复终点 · h{detail['height']}"
            endpoint = {"tick": tick, "height": detail["height"], "seq": str(seq)}
        elif detail.get("wall_pause"):
            group, label = "fault", f"首个 Grant 前墙钟暂停 · 实测 {detail['wall_pause']['elapsed_us']} µs"
        if label:
            milestones.append(coord(tick, seq, group, label, kind))
    return milestones, raw_heads, endpoint


def positioned_events(data):
    chains = {key: [] for key in TRACKS}
    milestones = []
    seen_decisions, seen_transactions = {}, set()
    for row in data["positioned"]:
        seq, tick, kind = row[:3]
        recipient, detail = row[5], row[12]
        reader = TRACKS.get(recipient, recipient)
        suggested = detail.get("target_height", (detail.get("request") or {}).get("target_height"))
        target = f"h{suggested}" if suggested is not None else ""
        label, group = None, "control"
        if chain := detail.get("chain"):
            chains[chain["reader"]].append([tick, chain["rows"][-1]["height"], f"e{seq}"])
        name = detail.get("name")
        if name == "signer_decision":
            signer = detail["signer"]
            phase = (detail.get("wait"), detail.get("reason"), suggested)
            if seen_decisions.get(signer) == phase:
                continue
            seen_decisions[signer] = phase
            words = [WAIT.get(code, code) for code in phase[:2] if code]
            group, label = "governance", suffix(f"S{signer} 观察", *words, target)
        elif name == "signature":
            group, label = "governance", suffix(f"S{detail['signer']} 签署", target)
        elif name == "signer_before_control_floor":
            group, label = "governance", "签署人观察控制前沿"
        elif kind == "control_release":
            group, label = "governance", "控制广播" if detail.get("rpc_result") else "控制交付至 L1 驱动"
        elif kind in ("GovernanceIncluded", "GovernanceFinalized"):
            label = "控制收录" if kind == "GovernanceIncluded" else "控制最终确定"
            if detail.get("blockNumber") is not None:
                label = suffix(label, f"b{int(detail['blockNumber'], 16)}/tx{int(detail['transactionIndex'], 16)}")
        elif name == "transaction_observed":
            label = suffix("观察 L1 控制位置", position_text(detail.get("position")), target)
        elif kind == "d_cut":
            group, label = "cut", suffix(f"{reader} 历史切面", target, position_text(detail.get("resume_position")),
                                         "Set " + position_text(detail["cursor_set_position"]) if detail.get("cursor_set_position") else "")
        elif kind in ("g_replace", "gfr_resume"):
            group, label = "cut", suffix(f"{reader} 应用切面", target, position_text(detail.get("position")))
        elif kind == "l1_transaction" and detail.get("fact") == "transaction-batch" and block_range(detail):
            pos = position_text(detail.get("position"))
            key = (detail.get("tx_hash"), pos, detail["first"], detail["last"])
            if key in seen_transactions:
                continue
            seen_transactions.add(key)
            group, label = "delivery", suffix("L1 批次交易", pos, block_range(detail))
        if label:
            milestones.append(coord(tick, f"e{seq}", group, label, kind))
    return milestones, chains


def order(point):
    seq = str(point[1])
    source = 1 if seq.startswith("e") else 2 if seq.startswith("b") else 0
    number = seq[1:] if source else seq
    return point[0], source, int(number)


def recorded_phases(data):
    markers = []
    for row in data["positioned"]:
        seq, tick, kind = row[:3]
        reader, context, detail = row[5], row[11], row[12]
        position = detail.get("position") or context.get("l1_position")
        fields = {}
        if kind == "control_release" and detail.get("rpc") and detail.get("rpc_result"):
            phase = "broadcast"
            fields = {"tx_hash": detail["rpc_result"], "rpc": detail["rpc"]}
        elif kind in ("GovernanceIncluded", "GovernanceFinalized"):
            phase = "inclusion" if kind == "GovernanceIncluded" else "finalized"
            receipt_position = {
                key: int(detail[field], 16) for field, key in (("blockNumber", "block"), ("transactionIndex", "tx"))
                if detail.get(field) is not None
            }
            position = position or receipt_position
            fields = {"tx_hash": detail.get("transactionHash")}
        elif kind in ("g_replace", "gfr_resume") and reader in ("gfr_a", "gfr_b"):
            phase = "application"
            fields = {"reader": reader, "target_height": detail.get("target_height")}
        else:
            continue
        if position:
            fields["position"] = position
        markers.append({"phase": phase, "tick": tick, "seq": f"e{seq}", "kind": kind,
                        **{key: value for key, value in fields.items() if value is not None}})

    for row in data["runtime"]:
        seq, tick, kind = row[:3]
        if kind != "ResumeActivated" or not row[-1]:
            continue
        detail = row[-1]
        key = (detail.get("position") or {}).get("key_us")
        fields = {"position": detail.get("resume_position"), "target_height": detail.get("height"), "public_key_us": key}
        markers.append({"phase": "public_activation" if key is not None else "activation_record",
                        "tick": tick, "seq": str(seq), "kind": kind,
                        **{name: value for name, value in fields.items() if value is not None}})
    return sorted(markers, key=lambda marker: order([marker["tick"], marker["seq"]]))


def timeline(data):
    milestones, raw_heads, endpoint = runtime_events(data)
    positioned, chains = positioned_events(data)
    milestones.extend(positioned)
    for line, row in enumerate(data["boundary"], 1):
        detail = row[-1]
        route = detail.get("route") or {}
        reason = ROUTE.get(detail.get("reason"), detail.get("reason"))
        block = route.get("block") or detail.get("actual_next_block")
        milestones.append(coord(row[0], f"b{line}", "route",
                                suffix(reason, block_range(detail), f"b{block}" if block is not None else ""), "boundary_receipt"))
    output = {}
    for reader, chain in chains.items():
        if reader in raw_heads:
            # Prefer the named positioned source when both logs record the
            # same D height at the same tick. Raw named D can observe genesis.
            keyed = {(tick, h) for tick, h, _ in chain}
            chain.extend(r for r in raw_heads[reader] if tuple(r[:2]) not in keyed)
            chain.sort(key=lambda point: order([point[0], point[2]]))
        points = []
        for row in chain:
            if not points or points[-1][1] != row[1]:
                require(not (reader in raw_heads and points and row[1] < points[-1][1]), f"D head went backwards: {reader} {row}")
                points.append(row)
        output[reader] = points
    return sorted(milestones, key=order), output, endpoint


def select_data():
    export = pinned_bytes(REPLAY / "index.html", HTML_PIN)
    provenance = json.loads(pinned_bytes(REPLAY / "provenance.json", INDEX_PIN))
    catalog = json.loads((HERE / "sources.json").read_bytes())
    cases = [record["id"] for record in catalog["runs"]]
    payloads = list(PAYLOAD.finditer(export))
    require([x["id"] for x in provenance["runs"]] == cases == [m[1].decode() for m in payloads],
            "catalog and export differ")
    pair = pair_report(DEFAULT_SOURCE, catalog)
    require(pair == provenance["pair"], "sealed pair source binding differs")
    runs = []
    for spec, index, match in zip(catalog["runs"], provenance["runs"], payloads, strict=True):
        compressed = base64.b64decode(match[3], validate=True)
        digest = hashlib.sha256(compressed).hexdigest()
        require(digest == match[2].decode() == index["compressed_sha256"] and len(compressed) == index["compressed_bytes"],
                f"packed case differs: {spec['id']}")
        data = json.loads(gzip.decompress(compressed))
        meta = data["provenance"]
        require(data["version"] == "resume-replay-v1" and all(index.get(key) == value for key, value in meta.items()),
                f"case metadata differs: {spec['id']}")
        manifest, manifest_pin = read_json(DEFAULT_SOURCE, spec["manifest"])
        require(meta["manifest"] == manifest_pin and meta["id"] == spec["id"]
                and (meta["run_id"], meta["case_id"], meta["endpoint_us"]) ==
                (manifest["run_id"], manifest["case_id"], manifest["last_tick_us"]), "manifest identity differs")
        require(len(meta["reports"]) == len(spec["reports"]), "report count differs")
        for i, (pin, listed) in enumerate(zip(spec["reports"], meta["reports"], strict=True)):
            report, verified = read_json(DEFAULT_SOURCE, pin)
            require(all(listed.get(key) == value for key, value in verified.items()), "report pin differs")
            if i == 0:
                bind_report(report, manifest, manifest_pin)
                require(data["verdict"] == listed["status"] == report["status"] and data["assertions"] == report["coverage"],
                        "report conclusions differ")
                zero = next((entry["status"] for entry in report["coverage"] if entry["check_id"] == "case/zero-controls"), None)
            elif report.get("report_version") == "rs05-report-v1":
                bind_report(report, manifest, manifest_pin)
            else:
                bind_supplement(report, manifest, manifest_pin)
        events, tracks, endpoint = timeline(data)
        runs.append({"id": spec["id"], "end": meta["endpoint_us"], "endpoint": endpoint,
                     "candidate": meta["candidate"], "tracks": tracks, "events": events,
                     "manifest": meta["manifest"], "reports": meta["reports"], "missing": meta["missing"],
                     "zero_control": zero, "paired": meta["paired"],
                     "wall_pause_us": (data.get("pause") or {}).get("value", {}).get("elapsed_us"),
                     "milestones": recorded_phases(data)})
    return {"version": "resume-overview-v1", "frozen_html_sha256": HTML_PIN[1], "frozen_index_sha256": INDEX_PIN[1],
            "pair": {"status": pair["status"], "source": pair["source"], "pause_us": pair["pause"]["value"]["elapsed_us"]},
            "runs": runs}


def render_index():
    return "const resumeOverview = " + json.dumps(select_data(), ensure_ascii=False, separators=(",", ":")) + ";\n"


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--check", action="store_true")
    parsed = args.parse_args()
    result = render_index()
    if parsed.check:
        require(OUTPUT.read_bytes() == result.encode(), "checked-in index differs")
    else:
        OUTPUT.write_text(result)
    print(OUTPUT.relative_to(ROOT), len(result.encode()), "bytes")
