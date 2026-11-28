# FS02 F15 同键 Force 独立复核

候选 `b500678742aedde471a260374326dcb88d4a4369`，运行前后 HEAD 与候选相同，工作树 clean。冻结合同及来源哈希复查通过。独立预期在候选前已归档于 `34e5dcee710a254cee5d46362a6d4f42171e9074`。

## APPLIED 最小修复通过

`poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs:1168` 将误拒同键 APPLIED 的 `deadline_us <= at.key_us` 改为 `<`。此处是冻结基线后唯一生产差异。`governance.rs:1167` 仍要求 `target_beta+1`。`request.rs:344–358` 仍核对 FINALIZED、活动请求 id、消息种类 Force、实际 L1 激活键及完整 L1 位置，再终结请求并释放槽位。`policy.rs:54–57` 发送前的首块完成预算以及 `governance.rs:1080–1083` 实际首块接纳条件仍是严格比较。来源为 v10 GFR 116–117、269–272、282、290、319–324 和 C2 113、133–135、162–187、192，F1 63、89。

`fs02_component.rs:344` 以 `State::step` 驱动固定夹具，无随机种子。收录时戳为整秒 32，激活 `a=42000000µs`，位置为 `F=(42000000, Force, L1(16,0,1))`。三条子轨迹共同使用该 Force。

| `d` (µs) | 请求与公共观察 | 运行证据 |
| --- | --- | --- |
| 42000001 | `APPLIED(F)`，槽位空，Force 切面分支 1 NEXT，监视为 Waiting。轨迹在该切面结束。 | `b500678-boundary.log` 3–4 |
| 42000000 | `APPLIED(F)`，槽位空，初始 Waiting。读者依次交付 `F` 分支 1 NEXT 和 `E=(42000000, Expire, Height(2))` 分支 1 HALT，G 引用相同。 | 5–7 |
| 41999999 | 先收到 Expire 高度 2、分支 0 HALT。伪 APPLIED 得 `WRONG_APPLIED_DUTY`，仍 FINALIZED 并保留活动请求。匹配真实位置的 NOOP 成功释放，监视为空。 | 8–9，配合夹具 458–476 的断言 |

三条轨迹均无 `RECOVERED`。公开 Tail、G、NEXT 描述符以及 APPLIED/NOOP 裁决由读者夹具提供，测试对账和恢复监视对这些输入的响应。真实 viewer-GFR 的控制裁决、β+1 开出及过期时 G 保留未在此执行。实际 Authority/Anvil、完整 F15/F1、案例矩阵、长跑、15 workers 与跨组件安全和活性也在本次复核范围之外。

## 开放发现：恢复监视将截止记在过早的公共位置

v10 GFR 116–117、319–324 定义 `(key, kind, index)` 顺序，同键 Force 位早于 Expire。v10 GFR 290 和 C2 165、167、177 将有效 Expire 与其位置关联，C2 165 在截止位置记 `BUDGET_EXCEEDED`。同键轨迹 `d=42000000µs` 的 Force/NEXT 切面预期继续 Waiting。实际 `governance.rs:1340` 只比较 `pc.key_us >= deadline_us`，在该切面记 `BudgetExceeded(F)`。同键 Expire/HALT 切面仍保留 `BudgetExceeded(F)`，因为 `governance.rs:1324–1333` 仅推进 Waiting/Preparing。日志 6–7 为直接证据。影响是恢复预算审计位置被提前并持久保留。三个受测子轨迹的对账结果、槽位和首块成功状态符合预期。

建议由协调者冻结独立监视合同。定义仍适用的最早恢复截止的完整 `ReplayPosition`，同键以其事件类别和索引比较。只看到 Force 位时保持 Waiting，观察到适用的 Expire 位后记录截止。SessionEnd、失效定时器和读者只交付更晚切面的行为需在该合同中明确。当前候选的对账修复可单独判定，监视发现已提交协调者。

## 重放

从 `/home/jy/.codex/worktrees/force-fs02/megaroation_poc` 运行。复用已构建的候选测试二进制，复核未编译。二进制 SHA-256 `894b26045367e863f1f7612f1c7d4249d25b1b7261c69c53fc6fd9631d4718c5`。运行退出 0，1 passed，12 filtered。日志 SHA-256 `38a11b0e98c9b744236ba047a4f2227831cda5d0cbfc18176d3fec462ea9aaa3`。

```sh
set -o pipefail
verifier_root=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/verifier
builder_binary=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/builder/target/debug/deps/fs02_component-f90a14a5c3b74879
mkdir -p "$verifier_root/tmp"
TMPDIR="$verifier_root/tmp" CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=1 flock -n -E 75 /tmp/megaroation-poc-heavy.lock timeout 20s "$builder_binary" --exact finalized_force_resolution_at_expire_boundary --nocapture | tee "$verifier_root/b500678-boundary.log"
```

线程 `01a22232-76e9-77e3-a53e-d7ec4756be31` 的 `turn_context` 与 `thread_settings_applied.thread_settings` 记录 `gpt-6.2-sol` / `xhigh`，保存的 `service_tier=default`，Fast 关闭。
