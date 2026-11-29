# RS01 原生恢复探针与逐读者接线

冻结基线 `14ee0fd71fb82bf1bf6d256780cebb4b4e93e91a`。探针用 M4 的 N4 预设治理、真实 Anvil 与原生 15-worker Hub，将观察范围延至 h31。定向输入安排 b9 收录，预期在 key 28 秒使用 h20 切面，R2 先产 h21–h30，再由原进程身份的 R0 产 h31。探针记录真实位置、两份旧新血缘、逐节点创建与准备、错时 Enter、原始 Grant/Ack 和 G 接纳。它使用 M4 的独立派生取得切面。N28 的自动治理和首批、整窗双 D 联调依赖 RS02/03/04 的实际模块。

现行旧入口的历史错误已用原始 worker-5 安装输入重现，退出 1，stderr 为 `M1 anchor history proof/plan mismatch`。该 Launch SHA-256 为 `80a0f1a7ed1191377ea5e0ff0d73a7ed77c991345dda7f7d419cd46511b825cc`，冻结接口构建 SHA-256 为 `34f6de7e42dd1160d3478e9860d86dbc75cb623051caff44244f5a5b99557a09`。多 cid 路径从受验证的切面开始重建后继 lineage，再验证各段区域 Final、Plan 的真实 L1 引用和执行状态。

## 组件读者边界

- `resume_suite::runtime::PublicReplay` 使用原生 GFR。每条已提交位置产一个 `GCommit`，替换时归档前、后两份前缀并关联实际切面。L1 收录与迟到 cut 分开送达。cut 必须与该读者已验证的成功原始收据、同交易 log 对、链上位置和公开配置相符。
- `l1_reader_name` 映射公开、D、签署人与认证读者。Batcher 子进程的 gateway 读者名是 `batcher`。`archive_l1_delivery` 将同一 driver 给该名读者的已验证块和实际 Deliver/Read 命令 ID 原样归档，返回本 attempt 的 `FileRef`。子进程消费该引用，其进程生命周期与 RS03 对齐后接线。RS03 的 GReplay/GRow 还需加入公开覆盖、接纳时刻与原始出处，由组件接线生成。
- 上游 P1 在共享 Publisher 的持久 `Queued` 回执后评估命中，在下一次首次提交尝试前提交故障。Hub 将排序事实按每个读者实际收件时刻交付。RS02 候选引用 BridgeResult 存储字节、原始 Final、正文和 Ack。最终接线消费协调者登记的组件提交。

`PublicReplay::open` 的本切片物料编码为既有 `RegistryRecord`、`DepFixture` 与 `L1Fixture` 的版本化原始二进制，以及 `public_config` 角色的 UTF-8 JSON `{config,genesis}`。该入口验 P0 参数、注册身份、公开配置摘要和 DEP/L1 覆盖。冻结 schema 不改动。profile 的附加调度、完整 workload 和签署端物料随后在统一运行入口消费。

## 复现命令

从运行时工作树执行。以下环境由 RS01 数据盘产物目录提供。Forge 制品来自已封存 M4 的同一合约，重建也可沿用 M4 launcher 的 Forge 和 ABI 检查步骤。

```sh
export CARGO_HOME=/tmp/resume-rs01-interface.9Vh8OA/cargo-home
export RS01_DATA=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs01
export CARGO_TARGET_DIR="$RS01_DATA/target"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 PYTHONDONTWRITEBYTECODE=1
export PATH="/mnt/reth/jy/regional_BFT_sim/.tooling/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
export M1_CANDIDATE="$(git rev-parse HEAD)" M2_PYTHON=/home/jy/miniconda3/bin/python3
export M2_L1_PORT="$PWD/poc/scenarios/m4-resume/l1.py"
export M2_DRIVER="$CARGO_TARGET_DIR/debug/m4-driver"
export M2_ANVIL=/mnt/reth/jy/megaroation_poc/.build/tools/foundry-1.0.0/anvil
export M2_CONTRACTS=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/m4-resume/artifacts/tester-2ce2db0-seed42-run01/primary/forge-out
flock /tmp/megaroation-poc-heavy.lock cargo build --offline --locked -j 4 \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --bin m1-smoke --bin m4-driver
RS01_ATTEMPT="$(mktemp -d "$RS01_DATA/native-probe.XXXXXX")"
flock /tmp/megaroation-poc-heavy.lock "$CARGO_TARGET_DIR/debug/m1-smoke" \
  --resume-suite-native-probe --output "$RS01_ATTEMPT/runtime"
```
