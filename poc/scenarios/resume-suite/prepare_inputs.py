"""Materialize the RS06 corpus from the frozen v1 interface and test schedule."""

import argparse
import json
from pathlib import Path

from force_tools import runner as force
from schedule import END_US, FREEZE_US, SCHEDULE, SEEDS, espresso, long_schedule, numbered, service, tick

HERE = Path(__file__).resolve().parent
OLD_BATCH_DRAIN_ADAPTER = "RS06 旧游标首段授权及 RS01/RS03 原始放行与清账"
NEXT_REGULAR_SUCCESS_CASES = {
    "B1-x02-da-bytes-without-receipt",
    "B1-x02-included-before-reconcile",
    "E2",
    "E2-freeze-theta",
    "E3b",
    "E3b-reconcile",
    "P1",
    "P1-path-late",
    "B1",
    "B1-certifier-b32",
    "E2-E-first",
    "E2-B-first",
    "E2-late-control",
    "B1-late-control",
    "B1-recovery-b60",
    "B1-recovery-b61",
    "B1-cut-reader-delay",
    "B1-l1-reader-delay",
    "B1-espresso-reader-delay",
    "E2-one-offline",
    "lost-governance-reply",
    "lost-batch-reply",
    "E2-l1_mining-wait",
    "E2-l1_finality-wait",
    "E2-fourth-enter",
    "E2-first-slot-miss",
    "B1-x05-before-cut",
    "B1-x05-after-apply",
    "B1-x05-after-first-batch",
    "B1-t14-fill-wait",
    "B1-t14-first-child-wait",
}
STATE_MACHINE_CASES = ("E2-t11-late-expired", "E2-t11-expire-equality")
POSITIONED_END_TO_END = (
    "B1-x05-before-cut", "B1-x05-after-apply", "B1-x05-after-first-batch",
    "B1-t14-fill-wait", "B1-t14-first-child-wait",
)
ROLES = {
    "registry": "registry.bin", "public_config": "config.bin", "policy_history": "policy-history.json",
    "l1_headers": "l1.bin", "dep": "dep.bin", "workload": "workload.json", "clock_and_links": "clock-and-links.json",
}


def reference(path):
    return {"path": path, "sha256": force.hash_file(HERE / path)}


def json_bytes(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + "\n").encode()


def generate():
    output, catalog = {}, {}
    drains = json.loads((HERE / "port-plan.json").read_bytes()).get("old_batch_drain", {})
    config = (HERE / "materials/config.bin").read_bytes()
    domain = b"PoC/PublicConfig/v1"
    config_ref = force.digest(len(domain).to_bytes(8, "big") + domain + len(config).to_bytes(8, "big") + config)
    for name, window, expiry, events, evidence in (
        ("n28-upstream", 28, 12_000_000, 1_000_000, 1 << 30),
        ("n28-batches", 28, 30_000_000, 1_000_000, 1 << 30),
        ("n64-long", 64, 30_000_000, 10_000_000, 16 << 30),
    ):
        output[f"profiles/{name}.json"] = json_bytes({
            "profile_version": 1, "profile_id": name, "config_ref": config_ref,
            "sequence_window_blocks": window, "expire_us": expiry, "session_end_grace_us": 3_000_000,
            "reader_delays_us": {"gfr": [0, 5_000], "d": [0, 10_000],
                                 "signer": [0, 10_000, 20_000], "certifier": 0},
            "materials": {role: reference(f"materials/{leaf}") for role, leaf in ROLES.items()},
            "limits": {"max_events": events, "max_evidence_bytes": evidence,
                       "dep_through_height": 2048, "l1_through_block": 1024},
        })

    def case(name, batches, check, *, profile="n28-upstream", stop=160_000_000,
             schedule="explicit-v1", adapters=None):
        path = f"cases/{name}.json"
        profile_path = f"profiles/{profile}.json"
        freeze = {"kind": "tick", "tick_us": FREEZE_US} if schedule == SCHEDULE else {"kind": "none"}
        output[path] = json_bytes({
            "schema_version": 1, "case_id": name, "run_id": force.digest(f"poc/resume-rs06/v1/{name}".encode()),
            "schedule_id": schedule, "profile": {"path": profile_path, "sha256": force.digest(output[profile_path])},
            "seeds": SEEDS, "fault_batches": numbered(sorted(batches, key=lambda b: (
                b["trigger"].get("tick_us", b["trigger"].get("armed_tick_us"))))),
            "end": {
                "freeze": freeze,
                "stop": "both_d_verify_next_regular" if name in NEXT_REGULAR_SUCCESS_CASES else "at_hard_end",
                "hard_end_us": stop,
            },
        })
        layer = "component" if name in STATE_MACHINE_CASES else "end_to_end"
        required = list(adapters or ())
        if name in drains:
            required.append(OLD_BATCH_DRAIN_ADAPTER)
        catalog[name] = {"scenario": path, "input_status": "PREPARED", "execution": "NOT_RUN",
                         "layer": layer, "required_adapters": required, "check": check}
        if name in STATE_MACHINE_CASES:
            catalog[name]["verification_scope"] = "state_machine"
        elif name in POSITIONED_END_TO_END:
            catalog[name]["verification_scope"] = "case"

    def sorted_outage(start, end, mode="stop_finalized"):
        return [tick(start, espresso(mode)), tick(end, espresso("running"))]

    def held(reader, stream, key, start, end):
        return [tick(t, {"op": "withhold", "reader": reader, "stream": stream,
                         "object_key": key, "withheld": state}) for t, state in ((start, True), (end, False))]

    def outage(role, start, end):
        return [tick(start, service(role, False)), tick(end, service(role, True))]

    e1 = sorted_outage(11_250_000, 13_000_000)
    e2 = sorted_outage(11_250_000, 24_500_000)
    b1 = outage("batcher", 13_520_000, 63_600_000)
    case("E1", e1, "h1 已进 G。及时补齐 h2，追至 16 秒，普通 h2 只执行一次，零控制。", stop=16_000_000)
    case("E1-freeze-theta", sorted_outage(11_250_000, 13_000_000, "freeze_theta"),
         "q 的空心跳不得提前公开 h2。", stop=16_000_000)
    case("E2", e2, "h1 已公开且无可在过期前补齐的 h2。须先见 HALT 和 D 越过再控制，参考 b32/h68，双 D 验至 h′+11。")
    case("E2-freeze-theta", sorted_outage(11_250_000, 24_500_000, "freeze_theta"),
         "空心跳仅推进 q，真实 GFR 及治理结果同 E2。")
    e3a = [*e1, *sorted_outage(13_100_000, 14_500_000), *sorted_outage(14_600_000, 16_000_000)]
    case("E3a", e3a, "三次上线分别完整交付 h2/h3/h4，独立双 D 核对，零控制。", stop=20_000_000)
    reopen = (13_000_000, 16_000_000, 24_500_000, 63_500_000, 65_000_000, 66_500_000)
    e3b = [tick(11_250_000, espresso("stop_finalized"))]
    for start in reopen:
        e3b.extend([tick(start, espresso("running")), tick(start + 100_000, espresso("stop_finalized"))])
    e3b.append(tick(68_000_000, espresso("running")))
    case("E3b", e3b, "每个短窗口只 finalized 一条空心跳。持续恢复前三次新鲜观察须齐备，参考 b35/h74，验证 h′+11。",
         adapters=["确认短窗口只输出一条空 PELG，完整旧 h2 未公开"])
    case("E3b-reconcile", e3b,
         "第二次中断必须晚于实测原请求释放。缺 act 水位时在原位等，再只应用原交易一次。",
         adapters=["将第二次停机与原请求实际释放关联"])
    p1 = [{"trigger": {"kind": "publisher_before_submit", "height": 2,
                       "armed_tick_us": 11_250_000, "deadline_tick_us": 13_000_000},
           "operations": [service("publisher", False)]}, tick(30_000_000, service("publisher", True))]
    case("P1", p1, "Queued 必须持久且未 Submitted。Espresso 心跳继续，约 24.001 秒 HALT，后验恢复发布路径及双 D。")
    case("P1-path-late", [*p1, *(item for member in ("signer1", "signer2")
                                for region in range(3)
                                for item in held(member, "publisher_path", f"region/{region}", 29_500_000, 65_610_000))],
         "D 越过时仅一人读到修复后的目标区发布路径，直到 65.610 秒零广播。路径实收后重新求解，旧签不并入新摘要。")
    case("B1", b1, "h1 已收录、h2 已公开但尚未组包。查同目录重开、晚批和真实同高分歧，参考 b33/h70，双 D 验至 h′+11。",
         profile="n28-batches")
    for role, armed in (("batcher", 13_520_000), ("certifier", 13_600_000)):
        for block, release in ((30, 59_600_000), (31, 61_600_000), (32, 63_600_000)):
            if role == "batcher" and block == 32:
                continue
            case(f"B1-{role}-b{block}", outage(role, armed, release),
                 f"核对第一份有效 h2 批次实收录 b{block}。b30/31 普通 h2 且零控制，b32 观察已确定 D[h2] 与真实分歧。",
                 profile="n28-batches", stop=68_000_000 if block < 32 else 160_000_000,
                 adapters=[f"验证 h2 所在批次及实际 b{block} 收录端点"])
    case("E2-E-first", [*e2, *outage("batcher", 13_520_000, 65_600_000)],
         "上游先恢复。已证 HALT+D 越过但仍缺交付能力；待各成员实收就绪以后才签。")
    case("E2-B-first", [*sorted_outage(11_250_000, 63_600_000), *outage("batcher", 13_520_000, 30_000_000)],
         "下游先恢复。G 等真实公开水位宣布 HALT，随后观察三次连续推进。")
    for label, base, profile, early, late, tick_us in (
        ("E2", e2, "n28-upstream", 32, 33, 63_541_000),
        ("B1", b1, "n28-batches", 33, 34, 65_541_000),
    ):
        case(f"{label}-late-control", base,
             f"配对控制从 b{early} 推迟到 b{late}。两臂绑定同一已签请求，切面和 origin 按实际收录重算。",
             profile=profile, adapters=[f"原请求释放后仅扣 governance 原交易，从 b{early} 改为 b{late}；参考释放后 {tick_us} µs"])
    for block in (60, 61, 62):
        case(f"B1-recovery-b{block}", b1,
             f"首个恢复普通块 h71 已入 G，只延迟指定恢复首批至 b{block}；按 b61 等号及晚一块规则检查 D。",
             profile="n28-batches",
             adapters=[f"按实际新 cid 和首批对象单独控制 b{block} 收录，维持 L1 出块"])
    case("B1-cut-reader-delay", b1,
         "A 先应用，B 在同一个公开位置 WAIT，补真实 cut 后原位原子重放。",
         profile="n28-batches", adapters=["RS06 具名实际 RESUME cut 等待选择器"])
    case("B1-l1-reader-delay", b1,
         "B 缺 finalized L1 前缀；补齐后才承担同一职责。", profile="n28-batches",
         adapters=["RS06 具名实际 RESUME L1 等待选择器"])
    case("B1-espresso-reader-delay", b1,
         "B 缺持续公开水位，不能越过原 act 键。", profile="n28-batches",
         adapters=["RS06 具名实际 RESUME 水位等待选择器"])
    case("DA-reader-wait", [],
         "已接纳 h2 的 DA 过 b31 仍缺。读者原位 WAIT，匹配承诺的 DA 补齐后正常执行，零控制。",
         adapters=["RS06 具名已接纳批次 DA 等待选择器"])
    case("E2-one-signer", [*e2, *(tick(time, *({"op": "signer", "signer": i, "running": running}
                                              for i in (1, 2))) for time, running in (
                                                  (63_490_000, False), (67_000_000, True)))],
         "暂停两位治理读者的实际步骤，复查只有一票时零广播。")
    case("E2-one-offline", [*e2, tick(63_490_000, {"op": "signer", "signer": 2, "running": False})],
         "另两位有独立合格依据时只发一笔。")
    for lane, base, profile, arm in (
        ("governance", e2, "n28-upstream", 63_500_000), ("batch", b1, "n28-batches", 63_599_000),
    ):
        case(f"lost-{lane}-reply", [*base, tick(arm, {"op": "lose_broadcast_reply", "lane": lane})],
             "下一次真实已释放广播丢回复，对账同一原交易、nonce 和回执，不重复应用。",
             profile=profile)
    for service_role, start in (("l1_mining", 63_541_000), ("l1_finality", 64_001_000)):
        case(f"E2-{service_role}-wait", [*e2, *outage(service_role, start, 70_000_000)],
             "核对实际命中释放后或收录后边界，保留在途请求，不借墙钟应用切面。")
    for name, release in (("E2-fourth-enter", 79_400_000), ("E2-quorum-after-expire", 93_000_000)):
        case(name, [*e2, tick(63_541_000, {"op": "reachability", "region": 2, "mask": 7},
                              {"op": "participation", "region": 2, "mask": 7}),
                    tick(release, {"op": "reachability", "region": 2, "mask": 15},
                         {"op": "participation", "region": 2, "mask": 15})],
             "仅三人时没有 Final；第 4 人在有效槽内或公开 HALT 后加入，各自核对合法续接。",
             adapters=["核对停人确实晚于原请求释放、早于新区参与"])
    case("E2-first-slot-miss", [*e2, *[tick(t, *({"op": "worker_material", "pid": pid,
                                           "object_key": "resume_anchor/h68", "withheld": on}
                                          for pid in range(10, 15))) for t, on in (
                                              (65_000_000, True), (80_001_000, False))]],
         "恢复锚材料晚至首槽整槽错过。核对旧身份终态、本地有效槽和原生 padding。",
         adapters=["匹配实际 RESUME 锚，验证首槽确实错过"])
    for label, supplied in (
        ("before-cut", "D B 在生成真实历史切面前，按同一持久状态和已证 L1/DA 重开"),
        ("after-apply", "GFR B 在持久应用真实 RESUME 后重开"),
        ("after-first-batch", "D B 在首个恢复批次真实收录后重开并重放该原始前缀"),
    ):
        case(f"B1-x05-{label}", b1, supplied + "。核对 checkpoint、CID、原位重放与从 genesis 逐高复算。",
             profile="n28-batches", adapters=["RS02 实际具名重开、RS01 原生调度及 RS05 X05 分段检查"])
    case("E2-t11-late-expired", e2,
         "只延迟实际已授权的 h68 原交易至 b41。若成功，act=92 秒大于 Expire(h69)=91 秒，对齐后 HALT 且无可运行分配。",
         adapters=["RS01 定向状态机接线及 RS05 T11 过期终点"])
    case("E2-t11-expire-equality", e2,
         "只消费独立授权的原始 h67，实际 b40 收录时 act=Expire(h68)=90 秒。比较同键先分配、再处理 Expire。缺实际原请求则未命中。",
         adapters=["RS01 定向状态机接线及 RS05 T11 同键阶段判定"])
    case("B1-t14-fill-wait", b1,
         "只扣 GFR B 的真实历史切面 h′ 必需依赖。A 可继续，B 在原位 WAIT，补齐后原子应用一次。",
         profile="n28-batches", adapters=["RS01 具名逐高切面输入及 RS05 T14 整步 WAIT 检查"])
    case("B1-t14-first-child-wait", b1,
         "GFR B 已应用 h′ 后，只扣自身验证 h′+1 的真实依赖。原 h′ 分配依然提交，B 在首子块等待。",
         profile="n28-batches", adapters=["RS01 具名逐高首子块输入及 RS05 T14 首子块 WAIT 检查"])
    case("B1-x02-da-bytes-without-receipt", b1,
         "在 B1 实际重开后匹配原 h2 job 已持久正文、DA 回执尚未发布的边界，观察真实退出和重开。",
         profile="n28-batches", adapters=["RS03 原始 DA 未发布边界及 RS01 具名 Batcher 重开"])
    case("B1-x02-included-before-reconcile", b1,
         "在 B1 实际重开后匹配原 h2 job 成功收录但未本地记账，退出重开后按原 raw 交易对账。",
         profile="n28-batches", adapters=["RS03 原始收录未记账边界及 RS01 具名 Batcher 重开"])
    case(SCHEDULE, long_schedule(), "六轮真实 seed 日程；1800 秒冻结 p*，1860 秒检查双 D 与命中覆盖。",
         profile="n64-long", stop=END_US, schedule=SCHEDULE)

    if unknown := set(drains) - catalog.keys():
        raise ValueError(f"old-batch drain references unknown cases: {', '.join(sorted(unknown))}")
    output["catalog.json"] = json_bytes({
        "version": 1, "genesis": reference("materials/genesis.bin"),
        "public_config_projection": reference("materials/public-config.projection.json"),
        "budgets_us": {"n28_first_slot_to_g": 2_000_000, "n28_g_to_inbox": 6_000_000,
                       "n64_g_to_inbox": 40_000_000, "enter_stagger": 3_000,
                       "resume_prepare": 12_000_000, "resume_activation_offset": 10_000_000,
                       "resume_margin": 1_000_000, "signing": 10_000, "broadcast": 10_000},
        "cases": catalog,
    })
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare stored inputs with generated bytes")
    args = parser.parse_args()
    files = generate()
    for path, data in files.items():
        target = HERE / path
        if args.check:
            if target.read_bytes() != data:
                parser.exit(2, f"generated input differs: {path}\n")
        else:
            target.write_bytes(data)
    print(f"{len(files)} corpus files {'match' if args.check else 'written'}")


if __name__ == "__main__":
    main()
