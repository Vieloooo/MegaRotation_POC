# FS02 批处理 fixture_order 验收

**PASS。** 在已独立复核的候选 `305661738c4c079f01cf5d7f09fe92b4e0095b89` 上，Tester 完成 3 份合法输入和 10 份拒绝输入，每份输入由一个独立进程执行。13 份输出和退出状态均与 Verifier 的回放逐字节一致。正式命令前后均记录了同一候选及 clean 工作树。补充合同 SHA-256 为 `51695c1b65cf0250ab57b0f58173c7796d26d371d081dfdd80d91f5da5c3463b`。[补充合同](rule-batch-order-contract.md) · [独立预期](../../../verification/force-suite/independent/fs02/rule-batch/order/source-first.md)

| 合法输入 | 完成用例 | 实际 Step | 计入的已认证探测回复 | 提案 | 本地墙钟 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 顺序小批次 | 7 | 63 | 164 | 7 | 2.416 s |
| v1 原语料，省略顺序 | 17 | 171 | 392 | 11 | 5.257 s |
| v1 语料，显式 `[0,1,2]` | 17 | 171 | 392 | 11 | 5.748 s |

三个合法批次的签名意图、实际治理签名、受控广播释放、EVM 回执、唯一有效控制各为 0。提案从实际 Step 的 `Propose` 计数，签名意图只计 `Effect::Sign`。每个批次的最后一行是实际 summary。

正例在第 9 次 Step 分别观察到 `[1,2,0]` 选 R1、`[2,1,0]` 选 R2，两个 mask 都为 6。反向用例只换 `case_id` 后，其余 Step 和 state 字段逐行相同。实际交换 R0、R2 及其回复身份后，incumbent 为 R2，mask 从 6 变为 3，R1 保持第一优先。另两例从 R0 后一项扫描，并覆盖跳过不合格地区后环回。不同排列的历史引用可区分，相同排列跨用例保持同一引用。7 例的 signer 0 决策为 `STALL_ELIGIBLE`，外层结果为 `NO_QUORUM`，且各有一次实际提案。

显式默认语料只在每行对象开头插入 `"fixture_order":[0,1,2],`，原事件字节完整保留。两份默认输出的 171 条 Step 和 summary 均逐字节等于 v1 工件。[v1 独立重放](rule-batch-test-report.md)

| 拒绝输入 | 已保留的 Step | 报错位置 | 退出 |
| --- | ---: | --- | ---: |
| 重复、越界、过短、过长、null、字符串元素 | 各 9 | 第 2 行 | 各 101 |
| 事件内放置 `fixture_order` | 15 | 第 2 行第 7 个事件 | 101 |
| v1 顶层 `expected_target` | 9 | 第 2 行 | 101 |
| v1 事件 `expected_reason`、`candidate_mask` | 各 17 | 第 2 行第 9 个事件 | 各 101 |

10 份拒绝输入均保留已完成前缀，没有 summary。本地墙钟单项为 0.336–0.723 s，独立检查器为 0.061 s。全部正式执行和检查的本地墙钟合计 18.198 s，锁忙、执行超时和未完成项均为 0。顺序小批次虚拟交付 tick 为 12,310,000–14,000,000 µs，公开 Espresso θ 为 13,500,000–14,000,000 µs。两份旧语料对应范围分别为 12,310,000–15,320,000 µs 和 13,500,000–15,000,000 µs。真实网络延迟没有测量。

## 复跑与工件

正式回放复用了 Builder 在独立 `order/builder/target` 目录构建的候选二进制。构建使用 Rust/Cargo 1.95.0、原绝对路径 `runtime-cargo`、`--locked --offline` 和两个 Cargo jobs，Cargo 报告本地构建用时 3.82 s。测试用 `flock -n -E 75 /tmp/megaroation-poc-heavy.lock` 逐项串行运行，单项执行限时 45 s。本轮 fixture 沿用 3 区各 5 个身份、1–10 高度窗口及身份种子 `303000 + pid`。交付序列来自 JSONL，无随机调度 seed。

对比冻结门 `c019d8245eb0eff638b6294c454b0e8fc0552844`，候选只改 `tests/fs02_rule_batch.rs`。四个生产文件的 Git blob 与 `adf96aa687f737ba36135dd5aecf24de2c13fdc2` 相同，共享 types/mod 与 `899e7698e3a99a86063fc08b51c139c2ffdf6946` 相同。证据覆盖原规则执行、真实 Ed25519 探测认证和确定性历史夹具。公共 G 事实与治理 Authority codec 来自测试夹具。完整掩码与转移矩阵归 FS04，真实 Authority、port、Plan 和端到端恢复沿用各自证据。

检出候选并保持 clean，选择未使用的输出名后执行。

```sh
cd /home/jy/.codex/worktrees/force-fs02/megaroation_poc
FS02_ORDER=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch/order
python3 -B "$FS02_ORDER/tester/run-order.py" \
  --candidate 305661738c4c079f01cf5d7f09fe92b4e0095b89 \
  --binary "$FS02_ORDER/builder/target/debug/deps/fs02_rule_batch-77c3f49e2460137b" \
  --binary-sha256 046eae9925fb8f1cea984abfdbb3089108d5ef98e073d3249f47b6e7bae4a86d \
  --frozen-sha256 0e95c7a933b80be6514b689b95d2cbec348098bbdde3dbfa77d9652890b32cc7 \
  --checker-sha256 27e6f25a67b7cb7c53f3a5ecce0b943c1592c7c9c15922b9b0c78b273006e80f \
  --out-name run-3056617-replay
```

路径相对于数据盘的 `rule-batch/order/`。正式 manifest 记有完整命令、进程 PID、时间、退出状态和源码绑定，所列 86 项工件均已复算哈希。

| 工件 | SHA-256 |
| --- | --- |
| `tester/run-3056617-01/manifest.json` | `c42b31f196480514fb17e70b0937ee80f4fbd8528ec32b592e8bc5767f1e5829` |
| `tester/comparison-3056617.json` | `f88e5b1954a4f721b13f83dcdd8057325dcba437a2a0bbf62f35a08be1c8dc12` |
| `tester/run-3056617-01/orders.input.jsonl` | `7765527892271e9d38a8ae180959b45ba6afcec689c0e5a8bb84afb1ef92a96c` |
| `tester/run-3056617-01/orders.out.jsonl` | `dc06684b542f4769aafb0c522429dd459a4a23c04a8506bb646044a2f8989497` |
| 两份默认输出 | `0ed9c42b4655362c0f2c7ae5403e73cacfa4d70ab394cc6d80bd6990cba61393` |
| `builder/build.jsonl` | `0cda712fedb21726cf3ce54a500712cad56f463a3f0d7fac03610a791c623274` |
| 测试二进制 | `046eae9925fb8f1cea984abfdbb3089108d5ef98e073d3249f47b6e7bae4a86d` |

Tester 线程 `01a22210-a4f7-7292-8342-45b999d39223` 的保存设置为 `gpt-6.2-sol/high`、`service_tier=default`，`turn_context` 也记录 `gpt-6.2-sol/high`。摘录见数据盘 `tester/tester-thread-settings.json`。
