# FS02 rule batch v1 补充合同 · fixture_order

基线 `c1430b862efb386715dc68660f7a30933d8645a9`，生产规则固定于 `adf96aa687f737ba36135dd5aecf24de2c13fdc2`。本补充仅扩展 v1 的 case 输入，沿用 P3 提案 `802764f01706aef7c9746502ab274c5e061bca72:poc/verification/force-suite/independent/p3/fs02-batch-port.md` 的实际 Step 边界。[v1 合同](rule-batch-contract.md) · [现有 API](rule-batch-api.md)

**来源与输入。** C2 §6 规定，停滞 NEXT 从 incumbent 在历史 order 中的后一项起循环扫描，选第一个具备行政授权、合法 proposer、fresh ONLINE 的其他区，mask 收录全部候选，提案保留原 order。授权库的 `RegionalPolicy::{from_parts,select}` 校验排列并执行循环扫描。载体仅在 case 顶层接受可选 `fixture_order`，整行共用。省略取 `[0,1,2]`。显式值须为三个 JSON 整数组成的完整 0、1、2 排列。重复、越界、错误长度、类型或层级（含显式 null）均按 v1 报错，进程失败，无成功 summary。[C2 §6](../../milestones/多签委员会轮换状态机规范.md) · [授权历史](../../../crates/authorization/src/history.rs)

**输入接线。** 每个 observation 的 test-only 公共历史夹具提供 `Observed.history` 的 `PolicyBasis.order`，经原 `Event::observation(shared, observed)`、`State::step` 返回实际 Step。非默认顺序用确定性、按排列区分的历史夹具引用，令 `shared.history_policy_ref` 与解析后的 history hash 指向对应夹具。省略和显式 012 均保留旧引用与原观测事件字节。case_id 只关联输出。载体不计算 selector、不改写输出中的 order、mask、target、reason 或 actions。探测、公共 G 进展、区域 Final 与连续块交付各沿用 v1 证据边界。

**有限验收。** 使用 v1 单 signer 停滞正例，incumbent 0，候选 1、2 均合格。

| 输入 | 检查 |
| --- | --- |
| 循环 `[1,2,0]`、反向 `[2,1,0]`；复制反向行并换标签 | 实际 signer decision 的 order 与输入一致，mask 均为 6，target 依次为 1、2、2；读取真实 Propose。不同排列的 history 引用可区分，换标签后除 case_id 外各行一致。 |
| 地区反向重标号 π(0,1,2)=(2,1,0)。基例 A=R0（incumbent，3 份回复）、B=R1（4 份）、C=R2（5 份），order 为 012。将地区及其回复身份一并映射为 A=R2、B=R1、C=R0，incumbent=2，order 为 `[2,1,0]`。 | 实际 signer decision 从基例的 mask 6、target R1 变为 mask 3、target R1。B 仍在 C 之前被选中。 |
| 原 17 例，另一次仅在 case 级显式加 012，保留事件字节 | 两次完整输出（171 Step 与 summary）均逐字节匹配旧工件 SHA-256 `0ed9c42b4655362c0f2c7ae5403e73cacfa4d70ab394cc6d80bd6990cba61393`。[旧报告](rule-batch-test-report.md) |
| 非法 order 与旧三份 `expected_target`、`expected_reason`、`candidate_mask` 输入 | 每份独立失败，无成功 summary，保留 v1 错误位置与已完成前缀。 |

**交付范围。** 单一 Builder 仅写 `poc/prototypes/i1b-runtime/tests/fs02_rule_batch.rs`，必要时可改同目录 `common/fs02_fixture.rs` 的夹具 helper。四个生产模块、共享 mod/types、Core、Cargo/lock、proto/schema 均在写集外；任意 duty/policy/context、框架扩展、Authority/port/Plan 实跑均在范围外。Verifier 独立审查新候选后，Tester 在同一 revision 做上述小跑；完整矩阵归 FS04。工件写入 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/rule-batch/order/`，短时使用 `flock -n /tmp/megaroation-poc-heavy.lock`、Cargo jobs ≤2，G1 优先。当前无待决规则；若这些路径无法实现输入绑定，提交 lead 裁定。
