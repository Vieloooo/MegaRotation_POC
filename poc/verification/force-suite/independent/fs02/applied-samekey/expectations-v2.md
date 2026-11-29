# FS02 F15 恢复监视 · v2 独立预期

基线 `b500678742aedde471a260374326dcb88d4a4369`。在检查新候选前，依据冻结合同 v2、获准的逐事件提议和下列来源确定预期。原 APPLIED 复核及其合同、结果哈希单独保留。

| 来源 | SHA-256 | 规则 |
| --- | --- | --- |
| 源 checkout `poc/docs/commander/force-suite-20261128/fs02-applied-samekey.md` | `07473b98781ed29e5f6934c54d04c5652f2f8afd8d3bb0129f78c9718b5220f5` | 逐事件合同 v2 |
| v10 `09_finality_rules_zh_v0_1.md` | `6922b77e1de0c8eaddde9f08d08d6734ae63844d406f0e6e32438e33ba0dabcc` | 82–88、115–117、231–232、248–250、269–272、282、290、319–324 |
| C2 `多签委员会轮换状态机规范.md` | `dcc4d9b4180df3aee21b4c43e3c05e085985fd6b258ed9395d37c48c692f9b77` | 145、149、162–167、171–177、187、192 |
| F1 `Force专项测试规范.md` | `7ea69c1ccce973a7e76d342a46a8250104663eb2458403f12f2dc9a823a72246` | 63、89 |

设 FINALIZED 请求匹配实际 Force 完整位置 `F=(d, Force, L1(p))`，目标分支开放，公共覆盖与材料齐。新 Plan 适用，SessionEnd 晚于 `d`。`h` 是持续缺失的下一高度，两切面同为新分支且 G head 不变，无中间控制、无合格新实体。`E=(d, Expire, Height(h))`。

| 输入 | 预期 |
| --- | --- |
| `F` 的有效 APPLIED 裁决 | 请求 `Applied(F)`，槽空。可运行 cid 进入 Waiting。 |
| 读者交付 `F` / 新分支 NEXT / 匹配 cid | 由完整全序 `F<E`，仍 Waiting。请求 `Applied(F)`、槽空、无 Recovered。 |
| 读者交付适用 `E` / 同分支 HALT / 下一缺高仍为 `h` | 该步 `BudgetExceeded(E)`，位置精确包括 Expire、Height(h)。请求仍 `Applied(F)`、槽空、无 Recovered。 |

保留 `a=d−1µs` 的 APPLIED 与 Force 切面 Waiting，保留 `a=d+1µs` 的既有 HALT/真实 NOOP 与伪 APPLIED 拒绝。合法 SessionEnd 的预算推进保持。只有正确分支/cid 的合格首实体在严格早于截止的键实际入 G 才可 Recovered，发送预算也保持严格。仅把 `>=` 改成 `>` 会漏掉 `E` 当步。

同键控制、错高度 Expire、NEXT 中未生效的 Expire、错分支切面均不能充当此向量的 `E`。对合法 SessionEnd 应以当前职责的适用事件为准，现有材料不能确认身份时记录能力边界。读者跳到 `d` 之后时继续预算推进，保存的是实际过键观察位置，无法由该 pc 单独定位并虚构已生效定时器。此向量将公共位置和职责状态作为夹具输入，验治理监视与请求对账，GFR 生成、失效定时器的历史因果和真实提交链路需要读者原件另验。
