# FS02 F15 同键恢复监视 v2 独立复核

**组件 v2 通过。** 同键 Force/NEXT 保持 Waiting，适用 Expire/HALT 当步按完整 Expire 位置记 BudgetExceeded。独立执行两个直接用例，各 1 项通过。

具名候选 `20ade159a857ce78eda30e481ea6923f04b7b8d4`，冻结基线 `85d4c256e07a0de1d6bfacaf30fdbbef7ffd7317`。冻结合同 SHA-256 `07473b98781ed29e5f6934c54d04c5652f2f8afd8d3bb0129f78c9718b5220f5`，独立来源预期 SHA-256 `3ba1ee43df93d7855957fa3caac291cb53d1bd0802b7f7786761b81875a6d5f3`。原候选 `b500678742aedde471a260374326dcb88d4a4369` 的 APPLIED 结论与监视问题维持原记录。

## 静态复核

候选相对冻结基线仅修改 `governance.rs::progress_recovery` 和两个直接测试的所在文件。`git diff --check` 通过。治理源码 Git blob `91102c31bc633df5e1e8b9560fd21d0232a1e7bd`，测试 Git blob `5072e72527c655b804b4811d52f89aa6ad233bc0`。Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware 固定 `2026.10.0`。

v10 GFR 115–117、248–250、269–272、282、290、319–324 将控制、适用的 Expire 和 SessionEnd 依完整重放位置排序。C2 162–167、177、187、192 将请求、恢复阶段和首块成功分别记账。旧缺陷的上一版本在 Force/NEXT 切面即写 `BudgetExceeded(F)`。候选在 `governance.rs:1338–1360` 按同分支的观察选择证据。同键控制保留 Waiting，同键 Expire 需要输入的 HALT 和 `Height(next_height)`，并保存实际完整 `pc`。同键 SessionEnd 需要正确的 `Session` 类型、分支及非 HALT，按照已验证 frontier 的事件保持旧行为。过键及同键后序 Espresso 保存实际看到的位置。`governance.rs:1080–1083` 首块严格 `<deadline`、`governance.rs:1167–1175` APPLIED 对账和 `policy.rs:54–57` 发送预算保持原行为。

## 证据边界

逐事件用例从读者夹具取得真实形状的公共位置、NEXT/HALT、G 引用与裁决。相同 G、分支开出及 HALT 是输入，验的是治理接收这些事件后的对账与监视。补充用例注入已经解析的 SessionEnd、过键读者和实体接纳事实。`poc/crates/viewer-gfr/src/frontier.rs:209–237` 在真实 GFR 中从 G head+1 取得适用 Expire，并从当前 NEXT descriptor 取得适用 SessionEnd。治理观察未携带已关 session 与受监视 cid 的完整对应，故合法 SessionEnd 依赖已验证 frontier。合并切面仅能记录实见 pc，无法还原确切定时器及失效原因，也不推断缺失记录。两用例均不执行 Authority、真实公共读者、完整 F15/F1、进程链或大规模安全/活性实验。

## 独立重放结果

从 `/home/jy/.codex/worktrees/force-fs02/megaroation_poc` 仅复用同候选二进制。运行前后 `HEAD` 都是具名候选，工作树均 clean。二进制 SHA-256 `d60a2608626e05512934baaeb2e59c15c69baf26e5e091edc432eaed2030e43b`。无编译，两个用例均为固定输入，无随机种子。短锁命令退出 0。

| 用例 | 确认结果 | 原始日志 SHA-256 |
| --- | --- | --- |
| `finalized_force_resolution_at_expire_boundary`，`fs02_component.rs:346` | `a=42000000µs`，实际 L1 形状 `(16,0,1)`，`d∈{42000001,42000000,41999999}µs`。同键日志第 6 行是 `F=(42000000,Force,L1(16,0,1))`、分支 1 NEXT、Waiting。第 7 行是 `E=(42000000,Expire,Height(2))`、分支 1 HALT、`BudgetExceeded(E)`。两步都断言 `Applied(F)`、槽空、无 Recovered。提前和滞后对照维持 APPLIED/Waiting、伪 APPLIED 拒绝与有效 NOOP。 | `be0720256247e1b82021c317cf8c89dff07761c717e8112bbc90c208ac635a4d` |
| `recovery_monitor_preserves_session_end_later_pc_and_timely_first_g`，`fs02_component.rs:522` | 错高度、NEXT 中的 Expire、错分支的 Expire 均保持 Waiting。合法 SessionEnd 保存完整 `SessionId`。同键和再晚 1µs 的 Espresso 切面保存实见 pc。注入首实体结果在 `d−1µs` 记 Recovered，在 `d` 不记 Recovered。结果由测试断言核验。 | `a222a8c4e830f5b95b249264cfe11248cb6d56b8f6eabf053ec506cb4bedeaad` |

```sh
verifier_root=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/v2/verifier
builder_binary=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/v2/builder/target/debug/deps/fs02_component-f90a14a5c3b74879
mkdir -p "$verifier_root/tmp"
TMPDIR="$verifier_root/tmp" CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=1 flock -n -E 75 /tmp/megaroation-poc-heavy.lock timeout 20s sh -c '
  set -eu
  binary=$1
  evidence=$2
  for target in finalized_force_resolution_at_expire_boundary recovery_monitor_preserves_session_end_later_pc_and_timely_first_g; do
    "$binary" --exact "$target" --nocapture > "$evidence/$target.log" 2>&1
  done
' sh "$builder_binary" "$verifier_root"
```

同一 verifier 线程 `01a22232-76e9-77e3-a53e-d7ec4756be31` 保存的 `thread_settings_applied.thread_settings` 为 `gpt-6.2-sol` / `xhigh` / `service_tier=default`。本轮 `turn_context` 同为 `gpt-6.2-sol` / `xhigh`。
