# FS02 v2 同键 APPLIED 对账与恢复监视

**组件回放通过。** 独立复核后的候选 `20ade159a857ce78eda30e481ea6923f04b7b8d4` 在同键 Force/NEXT 切面保持 `Waiting`，到有效同键 Expire/HALT 切面才记录 `BudgetExceeded`，保存完整的 Expire 位置。请求在两步均为 `Applied(Force)`，槽空，无 `Recovered`。五条精确筛选各执行一次，均退出 0。[冻结合同 v2](applied-samekey-contract-v2.md) · [独立预期 v2](../../../verification/force-suite/independent/fs02/applied-samekey/expectations-v2.md) · [b500 原始发现](applied-samekey-test-report.md)

## 公共位置回放

夹具将 L1 收录时戳固定为 32 s，公告间隔为 10 s。于是 `a=42,000,000 µs`，`F=(42,000,000, Force, L1(16,0,1))`。`d` 是始终缺失的下一高度 2 的截止键，`E=(d, Expire, Height(2))`。每个子轨迹从与 F 匹配的 FINALIZED 请求开始。[边界测试](../../../prototypes/i1b-runtime/tests/fs02_component.rs#L346)

| 夹具输入 | 实际对账与监视 |
| --- | --- |
| `d=42,000,001`，F 的 APPLIED 裁决和 β=1 NEXT 观察 | `Applied(F)`、槽空，监视始终 `Waiting` |
| `d=42,000,000`，F 的 APPLIED 裁决 | `Applied(F)`、槽空，创建 β=1、匹配 cid 的 `Waiting` |
| 同键 F，β=1、匹配 cid、NEXT | `Applied(F)`、槽空，仍为 `Waiting` |
| 同键 E，β=1、HALT、下一缺高仍为 2 | `Applied(F)`、槽空，该步变为 `BudgetExceeded(E)`，完整位置为 `(42,000,000, Expire, Height(2))` |
| `d=41,999,999`，E 先于 F，β=0 HALT | 伪 APPLIED 返回 `WRONG_APPLIED_DUTY`，保留 FINALIZED 和活动槽。夹具随后提供 NOOP 裁决，记录 `Noop(F)` 并释放槽，无恢复记录 |

边界子轨迹均使用同一个夹具 G head，零 G 追加，零 `Recovered`。七条对账与切面诊断输出与 Verifier 独立回放逐行相同。历史 b500 在 F/NEXT 就记录了 `BudgetExceeded(F)`，此处的有效 Expire 步现已得到正确位置。[v10 公共全序](../../../../formalization_v10/09_finality_rules_zh_v0_1.md#L111) · [C2 对账与恢复监视](../../milestones/多签委员会轮换状态机规范.md#L162) · [监视实现](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs#L1322)

独立于上述请求轨迹，补充目标在 `29,000,000 µs` 截止检查三个 Expire 拒绝向量。错高度的 HALT、同高度但 NEXT、同高度 HALT 但错分支均保持 `Waiting`。合法 SessionEnd 对应 `BudgetExceeded(SessionEnd)`。观察跳过定时器落在同键或过键 Espresso 时，`BudgetExceeded` 保存实际 Espresso 观察位置。同一首实体的公共接纳键分别为截止前 1 µs 和截止键，前者记 `Recovered`，后者由预算终结。过键观察可以证明预算到期，实际起效定时器的历史位置仍需要公共读者提供。[补充测试](../../../prototypes/i1b-runtime/tests/fs02_component.rs#L522) · [C2 首实体接纳](../../milestones/多签委员会轮换状态机规范.md#L192)

组件通过生产 `State::step`、`Event::observation`、`Input::Resolution` 和请求对账入口执行。L1 收据、裁决、G head、实体接纳、公共位置和职责均来自夹具，Authority 使用夹具 codec。实际 GFR 事件产生、真实 L1/Authority、读者缺材料历史以及完整 F15/F1 端到端验收仍需对应证据。[组件 API](api.md) · [F1 的 F15 覆盖要求](../../milestones/Force专项测试规范.md#L63)

## 运行与复放

| 精确筛选 | libtest 退出 | 本地进程墙钟 |
| --- | ---: | ---: |
| `finalized_force_resolution_at_expire_boundary` | 0 | 0.377 s |
| `recovery_monitor_preserves_session_end_later_pc_and_timely_first_g` | 0 | 0.010 s |
| `strict_budget_and_administration_checks` | 0 | 0.007 s |
| `prepared_transaction_is_stable_across_unknown_and_reorg` | 0 | 0.135 s |
| `pending_recovery_and_halt_use_public_duty` | 0 | 0.261 s |

进程本地墙钟合计 0.790 s，Tester 锁忙、超时和未完成项各为 0，stderr 均为空。每项用非阻塞共享锁及 45 s 上限，单测试线程。交付 tick 是固定夹具输入，边界观察在 `44,000,000 µs` 交付，补充目标用 `pc.key_us + 1` 作为交付 tick。Force、Expire 与接纳键均是公共重放输入。探测身份种子为 `303000 + pid`，无随机调度 seed、虚拟调度器运行或真实网络测量。

Tester 复用 Builder 独立 target 的候选二进制。Builder 用 Rust/Cargo 1.95.0、`--locked --offline --jobs 2 --no-run`，Cargo 报告本地构建 4.00 s。正式回放前后均确认 clean HEAD、源码 tree `0427624e3e3f3f2896cd43ee88e159d13c766bf6`、合同与独立预期字节及同一候选二进制。b500 原报告保留 SHA-256 `4c7ebda567047ba5aa8c960b5a24942ca1a767c38c75a6a295febd4bf3f4d9a5`。

在干净检出的候选上选用新输出目录名复放。

```sh
cd /home/jy/.codex/worktrees/force-fs02/megaroation_poc
FS02_SAMEKEY_V2=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/v2
python3 -B "$FS02_SAMEKEY_V2/tester/run-samekey-v2.py" \
  --candidate 20ade159a857ce78eda30e481ea6923f04b7b8d4 \
  --frozen 85d4c256e07a0de1d6bfacaf30fdbbef7ffd7317 \
  --pin poc/docs/force-suite/fs02/applied-samekey-contract-v2.md=07473b98781ed29e5f6934c54d04c5652f2f8afd8d3bb0129f78c9718b5220f5 \
  --pin poc/verification/force-suite/independent/fs02/applied-samekey/expectations-v2.md=3ba1ee43df93d7855957fa3caac291cb53d1bd0802b7f7786761b81875a6d5f3 \
  --binary "$FS02_SAMEKEY_V2/builder/target/debug/deps/fs02_component-f90a14a5c3b74879" \
  --binary-sha256 d60a2608626e05512934baaeb2e59c15c69baf26e5e091edc432eaed2030e43b \
  --test finalized_force_resolution_at_expire_boundary \
  --test recovery_monitor_preserves_session_end_later_pc_and_timely_first_g \
  --test strict_budget_and_administration_checks \
  --test prepared_transaction_is_stable_across_unknown_and_reorg \
  --test pending_recovery_and_halt_use_public_duty \
  --out-name run-20ade159-replay
```

工件路径相对于数据盘的 `applied-samekey/v2/`。正式 manifest 保存逐项命令、时间、退出状态、源码绑定和各输出 SHA-256。十份 stdout/stderr 均已复算。

| 工件 | SHA-256 |
| --- | --- |
| `tester/run-20ade159-01/manifest.json` | `34aa1e736d00a9733c75e188431e9b09dffcbf0f5dea581017203f4ddc08d0bd` |
| `tester/run-20ade159-01/finalized_force_resolution_at_expire_boundary.stdout` | `d9f7a47d0a6fbaa1d2bf9e619ca90705ed03ba2d225959b7f10d74edc6254566` |
| `tester/run-20ade159-01/recovery_monitor_preserves_session_end_later_pc_and_timely_first_g.stdout` | `a222a8c4e830f5b95b249264cfe11248cb6d56b8f6eabf053ec506cb4bedeaad` |
| `tester/run-samekey-v2.py` | `ed06c7980ca08833986c85e6ff84390708dbbc8fb195cee7c36baf70236e7e1f` |
| `builder/build.jsonl` | `8be24169d7b8373279e12d9ebe60c65c77cb6a23671844d82d0516a0de84e043` |
| 候选测试二进制 | `d60a2608626e05512934baaeb2e59c15c69baf26e5e091edc432eaed2030e43b` |

Tester 线程 `01a22236-eb5d-77a0-81ad-ab7455b3e94a` 保存设置为 `gpt-6.2-sol/high`、`service_tier=default`，两个 `turn_context` 均记录 `gpt-6.2-sol/high`。摘录在 `tester/tester-thread-settings.json`。
