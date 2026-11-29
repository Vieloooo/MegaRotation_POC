# FS02 同键 APPLIED 守卫通过，恢复监视缺陷已复现

**APPLIED 守卫通过。** 在独立复核后的 `b500678742aedde471a260374326dcb88d4a4369` 上，早于截止和同键 Force 均进入 APPLIED 并释放请求槽。过期后的伪 APPLIED 被拒绝，已 FINALIZED 请求保留至 NOOP 对账释放。四条精确筛选各执行一次，均退出 0。**恢复监视仍有缺陷。** 同键 Force 观察提前记录 `BudgetExceeded(Force)`，随后同键 Expire 观察保留了错误位置。F15 完整验收仍开放。[冻结合同](applied-samekey-contract.md) · [独立预期](../../../verification/force-suite/independent/fs02/applied-samekey/expectations.md)

## 边界结果

固定 L1 收录时间戳 `32 s`、位置 `p=(16,0,1)` 和公告间隔 `10 s`，故 `a=42,000,000 µs`。夹具改变持续缺失高度 `h=2` 的截止 `d`。每条各自从原分支 β=0 的匹配 FINALIZED 请求开始。APPLIED 向量向治理传入 β+1、R1、窗口 `[36,45]` 的读者职责。[边界测试](../../../prototypes/i1b-runtime/tests/fs02_component.rs#L344)

| 截止与完整公共位置 | 对账及读者职责 | 恢复监视实测 |
| --- | --- | --- |
| `d=42,000,001`，`(42,000,000, Force, L1(p))` | APPLIED，槽释放，读者 β=1、NEXT | 对账和 Force 观察后均为 `Waiting` |
| `d=42,000,000`，`(42,000,000, Force, L1(p))` | APPLIED，槽释放，读者 β=1、NEXT | 对账先建 `Waiting`。Force 观察后提前变为 `BudgetExceeded`，位置为 `Force, L1(p)` |
| `d=42,000,000`，`(42,000,000, Expire, Height(2))` | 同键 Force 之后，读者 β=1、HALT | 仍为 `BudgetExceeded`，保存的仍是 `Force, L1(p)` |
| `d=41,999,999`，先 `(41,999,999, Expire, Height(2))` 再 `(42,000,000, Force, L1(p))` | 原分支 β=0 已 HALT。伪 APPLIED 返回 `WRONG_APPLIED_DUTY` 并保留请求槽及 FINALIZED。随后对夹具提供的 NOOP 裁决完成对账并释放槽 | 无恢复记录 |

本轮的 APPLIED/NOOP 裁决、公共职责、G head、L1 收据和 HALT 均来自公共读者夹具。各个读者切面使用同一个 G head，零 G 追加，零 `Recovered`。组件执行使用生产 `State::step`、`Event::observation`、`Input::Resolution` 和 `request::resolve`，Authority codec 由夹具实现，探测身份使用确定性 Ed25519 密钥。范围涵盖治理对账和监视消费，完整 GFR、真实 L1/Authority、恢复出块与端到端 F15 各自仍需相应证据。[组件 API](api.md) · [状态机入口](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs#L1156)

同键 Force 切面预期保持 `WAIT_FIRST_G`，轮到 `(d, Expire, Height(2))` 才记 `BUDGET_EXCEEDED`。当前 `progress_recovery` 以 `pc.key_us >= deadline_us` 判断，因而在同键 Force 提前终结，并让后续 Expire 无法纠正已记位置。Tester 的七条对账与读者诊断输出和 Verifier 独立回放逐行一致。该目标退出 0 对应对账和零 `Recovered` 断言，监视位置通过诊断输出判定。[GFR 公共全序](../../../../formalization_v10/09_finality_rules_zh_v0_1.md#L111) · [C2 恢复监视](../../milestones/多签委员会轮换状态机规范.md#L162) · [监视实现](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs#L1322)

## 命令与证据

| 精确筛选 | libtest 退出 | 本地进程墙钟 |
| --- | ---: | ---: |
| `finalized_force_resolution_at_expire_boundary` | 0 | 0.375 s |
| `strict_budget_and_administration_checks` | 0 | 0.009 s |
| `prepared_transaction_is_stable_across_unknown_and_reorg` | 0 | 0.130 s |
| `pending_recovery_and_halt_use_public_duty` | 0 | 0.261 s |

四个进程墙钟合计 0.775 s，锁忙、超时和未完成项均为 0，stderr 全为空。逐项使用非阻塞重任务锁、45 s 上限和单测试线程。交付 tick 为组件夹具数据，范围 `12,300,000–44,000,000 µs`，其中边界观察在 `44,000,000 µs` 交付。表中的 Force/Expire 时间是公共重放键。本轮使用固定源码序列和探测身份种子 `303000 + pid`，没有随机调度 seed、虚拟调度器运行或真实网络测量。

Tester 复用 Builder 独立 target 的候选二进制。Builder 以 Rust/Cargo 1.95.0、`--locked --offline --jobs 2 --no-run` 构建，Cargo 记录本地构建用时 2.29 s。正式回放前后均核验 clean HEAD、合同和独立预期的字节、候选 tree `d9f4c43e44569a92b0e2d86fa264a1be20749923` 以及同一二进制 SHA-256。冻结合同提交为 `34e5dcee710a254cee5d46362a6d4f42171e9074`，合同 SHA-256 为 `d312c54c370fb96a8241c813cd248b3e37d47eb4574117aa520b3a81a9f820cd`，独立预期为 `4a71cf84ea8e12a7361ba7cf03b4cd306b8d5bb0a43c639dccd21b04c8b92f96`。

在干净检出的候选上选用未使用的输出目录名复跑。

```sh
cd /home/jy/.codex/worktrees/force-fs02/megaroation_poc
FS02_SAMEKEY=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey
python3 -B "$FS02_SAMEKEY/tester/run-samekey.py" \
  --candidate b500678742aedde471a260374326dcb88d4a4369 \
  --binary "$FS02_SAMEKEY/builder/target/debug/deps/fs02_component-f90a14a5c3b74879" \
  --binary-sha256 894b26045367e863f1f7612f1c7d4249d25b1b7261c69c53fc6fd9631d4718c5 \
  --out-name run-b500678-replay
```

工件路径相对于数据盘的 `applied-samekey/`。正式 manifest 保存逐项命令、时间、退出、源码绑定和全部 stdout/stderr 的 SHA-256，八份输出均已复算。

| 工件 | SHA-256 |
| --- | --- |
| `tester/run-b500678-01/manifest.json` | `c0ab8812ee9d4a438a5a309cfe0f09776d0940540913abe414b8340a0cc3fd10` |
| `tester/run-b500678-01/finalized_force_resolution_at_expire_boundary.stdout` | `38a11b0e98c9b744236ba047a4f2227831cda5d0cbfc18176d3fec462ea9aaa3` |
| `tester/run-samekey.py` | `238a273e98592257e126eb3cdf121c30b761fcb0a2b5716580d0c96d3d33d226` |
| `builder/build.jsonl` | `e573e5fb946ce0e7d3bdd5b7e5fcf6123833a5931f7bdbc7ecdbc552a90242c6` |
| 候选测试二进制 | `894b26045367e863f1f7612f1c7d4249d25b1b7261c69c53fc6fd9631d4718c5` |

Tester 线程 `01a22236-eb5d-77a0-81ad-ab7455b3e94a` 的保存设置为 `gpt-6.2-sol/high`、`service_tier=default`，即标准速度。`turn_context` 同样记录 `gpt-6.2-sol/high`。摘录在 `tester/tester-thread-settings.json`。
