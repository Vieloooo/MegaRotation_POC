# FS02 规则批处理验收

**PASS。** 在 `codex/fs02-force-governance` 的已独立复核候选 `341341fbff10c333180dd66184e9d9db148d131a` 上，一个 libtest 进程完成 17 个用例、171 次实际 `State::step`、392 条通过验签并计入的探测回复及 11 个治理提案。独立检查器通过，Tester 与 Verifier 的输入、输出均经 `cmp` 确认逐字节一致。候选 SHA 与 clean 工作树在每条正式命令前后均已核对。验收依据为 [rule-batch v1](rule-batch-contract.md)，SHA-256 `56d975822d1c46bd833f83063d105808f83b02f48b060317c7035309920028fa`。

## 结果

| 检查 | 观察 | 本地墙钟 |
| --- | --- | ---: |
| 合法批次及独立检查器 | 17 个用例，171 条 Step 加一条 summary。覆盖新状态隔离、同输入换标签、认证截止等号及 +1µs、重复身份、错误签名、错误 challenge、跨区身份、跨轮可达性和同 tick 顺序、公共进度与三项缺失守卫。 | 5.358 s + 0.064 s |
| 顶层 `expected_target` | 第 2 行拒绝，退出 101，保留第一行的 9 条 Step，无 summary。 | 0.336 s |
| 事件 `expected_reason` | 第 2 行第 9 个事件拒绝，退出 101，保留 17 条 Step，无 summary。 | 0.662 s |
| 事件 `candidate_mask` | 第 2 行第 9 个事件拒绝，退出 101，保留 17 条 Step，无 summary。 | 0.666 s |
| `fs02_component` 夹具抽取回归 | 12/12 通过。 | 2.164 s |

合法批次的 libtest 在沙箱内的 PID 为 **58**。`independent.process.json` 由 Cargo 的 runner 在 `exec` 前记录 PID、参数与工作目录，随后同一 PID 执行批处理 test binary。三份拒绝输入分别用同一 binary 在 PID 79、90、101 运行。表中墙钟取各命令本地单调耗时，Cargo 项含锁等待和 Cargo 启动。合法批次的虚拟交付 tick 为 12,310,000–15,320,000 µs，公开 Espresso θ 为 13,500,000–15,000,000 µs。锁超时、执行超时及未完成约定检查均为 0。真实网络耗时未测量。

正例 summary 的 `sign_intents`、`actual_signatures`、`released_broadcasts`、`evm_receipts`、`unique_valid_controls` 各为 **0**。选中 signer 的 `Decision.intent` 是提案材料；`sign_intents` 只计实际返回的 `Effect::Sign`。这里的覆盖为实跑规则及 Ed25519 探测，公共 G 扩展与治理 Authority codec 使用确定性夹具。完整 32,768 静态掩码、64 个有向转移及排列归 FS04。真实 Authority、port、Plan 与端到端恢复沿用各自已有证据。

## 源码和复跑

载体沿用组件测试的路径导入，直接加载四个原 FS02 Rust 模块。清洁检出中的 `governance.rs`、`probe.rs`、`policy.rs`、`request.rs` 的未过滤 Git blob 与候选及 FS02 pin `adf96aa687f737ba36135dd5aecf24de2c13fdc2` 逐一相同。`types.rs` 和 `mod.rs` 与 FS01 R1 `899e7698e3a99a86063fc08b51c139c2ffdf6946` 的 blob 相同。与冻结合同提交相比，候选差异仅含 `fs02_rule_batch.rs`、`common/fs02_fixture.rs` 和 `fs02_component.rs`。Cargo、lock、proto、schema 和 Regional BFT gitlink 由此保持原有绑定。旧 FS02 组件 binary 的 SHA-256 仍为 `14708bcfce21dd16e3f6fa8ff7d0045733291c6e464c491967f037fe7b0dbcf2`。

Rust/Cargo 1.95.0 按 `--locked` 离线运行，复用原 registry 源路径及本轮专用的 `rule-batch/builder/target`。Cargo 命令通过 `flock` 持有 `/tmp/megaroation-poc-heavy.lock`，最多等待 10 秒，`CARGO_BUILD_JOBS=2`。用例事件及其顺序由 JSONL 显式给出，固定使用 `force-f1-n64-v1` 组件参数、3 区各 5 个身份、1–10 高度窗口与身份种子 `303000 + pid`，没有随机调度 seed。组件回归编译保留一条抽取后的未用 `CID` 导入告警。

检出精确候选并保持 clean，选择一个尚不存在的输出名。下列入口记录文档约定的 `cargo test --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --test fs02_rule_batch --locked -- --ignored --exact run_rule_batch`、拒绝输入和组件回归的完整命令。

```sh
cd /home/jy/.codex/worktrees/force-fs02/megaroation_poc
FS02_RUN=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02
python3 -B "$FS02_RUN/rule-batch/tester/run-candidate.py" \
  --candidate 341341fbff10c333180dd66184e9d9db148d131a \
  --out-name run-341341f-replay \
  --cargo-home "$FS02_RUN/runtime-cargo" \
  --verified-output "$FS02_RUN/rule-batch/verifier/run-341341f-01/independent.out.jsonl" \
  --verified-binary-sha256 bab02f5affd0cba2434b1bf99344594115f9cc89fd4cfa993cef8e67575045d1
```

证据根为 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch/`。正式运行完成后复算了 manifest 引用的 28 项工件哈希。

| 工件 | SHA-256 |
| --- | --- |
| `tester/run-341341f-01/manifest.json`（命令、源码证明、环境、PID、时间与工件索引） | `250c6408f38484122d7a899c785e8fe564b5340fda7092b2b091b38d783dedd8` |
| `tester/run-341341f-01/independent.input.jsonl` | `51da31c8a73b56d388ee9e63d52d49e87ab66706a3bb3926812a4b8fb53acaf7` |
| `tester/run-341341f-01/independent.output.jsonl` | `0ed9c42b4655362c0f2c7ae5403e73cacfa4d70ab394cc6d80bd6990cba61393` |
| `builder/target/debug/deps/fs02_rule_batch-77c3f49e2460137b` | `bab02f5affd0cba2434b1bf99344594115f9cc89fd4cfa993cef8e67575045d1` |
| `builder/target/debug/deps/fs02_component-f90a14a5c3b74879` | `64ab0625d36ab5fd4e246cf7d48c22d4abc0add347aa3b721fc665010a2bf24c` |
| `verifier/run-341341f-01/review-341341f.md` | `867399101285d2c8df8de42e15935a5d8974047315be3bc1d3f8728a49a19778` |

Tester 线程 `01a221f1-df56-7c00-8863-a9b3fa9d84d9` 的 `thread_settings_applied` 记录为 `gpt-6.2-sol/high`、`service_tier=default`（标准档），`turn_context` 同样记录 `gpt-6.2-sol/high`。摘录见 `tester/tester-thread-settings.json`。
