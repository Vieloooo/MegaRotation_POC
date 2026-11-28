# FS02 actual-step 批量测试端口

可消费源码候选：`341341fbff10c333180dd66184e9d9db148d131a`，前置小合同/独立期望提交 `4ba59c955eb2b52ec8e89330eef1bfef45abb7a2`。消费时需要既有 FS02 四生产模块 `adf96aa687f737ba36135dd5aecf24de2c13fdc2` 和 FS01 R1 共享 DTO `899e7698e3a99a86063fc08b51c139c2ffdf6946`。这两个 pin 的原字节未变。只新增 `tests/fs02_rule_batch.rs`、共享 `tests/common/fs02_fixture.rs`，并对原 `tests/fs02_component.rs` 抽取 fixture；未改 Cargo/lock/proto/schema 或共享模块登记。

## 启动与 I/O

[冻结合同](rule-batch-contract.md) 定义全部字段。一个显式 ignored integration test 长驻读取整个 `FS02_BATCH_INPUT` JSONL 文件，写入独立 `FS02_BATCH_OUTPUT` JSONL 文件；libtest/Cargo 诊断走其自身 stdout/stderr，不混入协议文件。每一输入行只有 `case_id` 与有序 `events`。case_id 是关联标签，不进入协议域。每行 fresh State；转移路径的全部事件放在一行，保留 State 到末事件。config、十五份注册 Ed25519 identity key 与 registry 在进程内初始化一次。

只有 `probe` 和 `observation` 两种 event。每个独立 mask 的两轮具体身份回复，以及公共 q/θ、时钟租约、预算、incumbent 和已接纳 physical 事实，均由输入明确提供。NEXT branch 0、窗口 [1,10]、下一缺高 2、历史 order 012 和授权/proposer mask 7 固定取自本版 fixture；当前地区由 incumbent 指定。本版不提供任意 policy/duty 配置。probe 不自动产生公共进展。所有事件走原 `probe_event`/`Event::observation` 和 `State::step`；未知/预期结果字段拒绝，不产生成功摘要。输入错误保留已完成前缀和行/事件错误上下文。

所有输出 step 行包含 `case_id,step_index,round,step,state`。`step` 为原 Step 的完整 Serde 数据，保留 probe_log、三名 signer 的 decisions 与 actions；state 的 active、last_request_id、last_control_seq 来自实际 Requests。必须分别读取 `step.decisions[signer].reason` 和 `step.reason`：单人具备 STALL_ELIGIBLE 可以同时产生 Propose 和外层 NO_QUORUM。EOF 只有一个全局 summary。

本工作树的复现构建示例（只取空闲锁，依赖已锁定）：

```sh
FS02_ROOT=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02
FS02_RUST=/mnt/reth/jy/regional_BFT_sim/.tooling/rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin
env PATH="$FS02_RUST:$PATH" RUSTC="$FS02_RUST/rustc" RUSTDOC="$FS02_RUST/rustdoc" \
  CARGO_HOME="$FS02_ROOT/runtime-cargo" CARGO_TARGET_DIR="$FS02_ROOT/rule-batch/builder/target" CARGO_BUILD_JOBS=2 \
  flock -n -E 75 /tmp/megaroation-poc-heavy.lock "$FS02_RUST/cargo" test --no-run --locked --offline \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --test fs02_rule_batch
```

本次二进制路径与调用如下。FS04 可以替换输入/输出路径并一次喂入其完整语料，输出应选新文件，不能将每个 mask 启动为独立进程。

```sh
FS02_BATCH_INPUT=/absolute/path/cases.jsonl FS02_BATCH_OUTPUT=/absolute/path/observed.jsonl \
  flock -n -E 75 /tmp/megaroation-poc-heavy.lock \
  /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch/builder/target/debug/deps/fs02_rule_batch-77c3f49e2460137b \
  --ignored --exact run_rule_batch
```

本次 executable SHA-256：`bab02f5affd0cba2434b1bf99344594115f9cc89fd4cfa993cef8e67575045d1`。完整小语料在数据盘 `rule-batch/verifier/independent.jsonl`，SHA-256 `51da31c8a73b56d388ee9e63d52d49e87ab66706a3bb3926812a4b8fb53acaf7`。构建目录因工具链/配置而改变的消费者应从 Cargo artifact 输出取得 executable，不能猜旧 hash。

## 计数与证据边界

正式一次进程得到 17 cases_completed、171 step_calls、392 authenticated_replies、11 proposals；sign_intents、actual_signatures、released_broadcasts、evm_receipts、unique_valid_controls 均为 0。authenticated_replies 逐已交付 signer/report 累计原 probe_log 的 COUNTED disposition；它不是全批次唯一身份数。Decision.intent 非空不计为 Effect::Sign。提案不称有效 Force。

共享注册表的 Ed25519 identity 与回复认证真实；vote key/PoP、public reader/G 事实和 governance codec 保持原 test fixture 的边界，不是 native Final、真实公共读者或 EVM 执行。此 test crate 按 path 编译原四生产文件，library 只导入现有共享 types；没有 cfg(test) 分支替换算法。FS01 的 shared mod.rs 登记/导出仍归其 owner，本端口不要求改该文件。

独立复核和正式 Tester 对同输入得到逐字节相同输出；三份非法预期字段输入各 exit 101、没有 summary；共享 fixture 抽取后的组件回归 12/12。详见[独立报告](../../../verification/force-suite/independent/fs02/rule-batch/review-341341f.md)和[测试报告](rule-batch-test-report.md)。构建留有一个抽取后未使用 CID import warning，不影响用例结果。完整 32768 掩码、64 转移/排列与端到端案例均未在本阶段运行，由 FS04 独立 oracle 后续驱动；本端口不是 G1/K4 前置。
