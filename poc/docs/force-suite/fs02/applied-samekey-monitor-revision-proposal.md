# FS02 / F15 同键 Force 恢复监视位置修订建议

**PROPOSED v1，待协调者确认。** 现行冻结合同只授权 APPLIED guard 修复及监视实测。下列新增断言与生产修改须另行批准。原候选 `b500678742aedde471a260374326dcb88d4a4369` 的独立复核和同 SHA 测试可继续。[原合同](applied-samekey-contract.md)

**来源。** v10 09 §3.3 按键、类别、index 排序，同键 L1 控制先于 Expire。§4.4–4.5 规定有效 Force 保留 G 并开新分支，随后仍适用的下一缺高 Expire 关闭该分支并保留 G。治理监视属于 C2 策略。C2 第 149、162–167、177、192 行要求按公共顺序记录截止位置，已生效请求释放槽位，目标 cid 的首个及时合格实体块入 G 才记 RECOVERED。F1 第 63 行将该顺序列为 F15 组件向量。[v10 GFR](../../../../formalization_v10/09_finality_rules_zh_v0_1.md) · [C2](../../milestones/多签委员会轮换状态机规范.md) · [F1](../../milestones/Force专项测试规范.md)

**实测与建议新增断言。** 沿用 `finalized_force_resolution_at_expire_boundary` 的等键分支。实际 Force 位置 F = `(42000000, Force, L1(16,0,1))`，下一缺高截止 E = `(42000000, Expire, Height(2))`，单位 µs。新 SessionEnd 更晚，无中间控制。下表中的 NEXT/HALT 与相同 G head 均由公共读者夹具提供。[Builder 原始日志](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/builder/finalized_force_resolution_at_expire_boundary.log)

| 依次输入 | 主 guard 候选实测 | 修订验收 |
| --- | --- | --- |
| 已 FINALIZED 的原请求在 F 收到有效 Resolution | APPLIED(F)，槽空，Waiting | 同左 |
| 同一 F 的 branch 1、匹配 cid 的 NEXT，零实体追加 | BudgetExceeded(F) | 仍为 WAIT_FIRST_G |
| 同一 branch 在 E 的有效 Expire，HALT，零实体追加 | 仍为 BudgetExceeded(F) | 当步记 BUDGET_EXCEEDED(E)，比对含 Height(2) 的完整位置 |

两次观察均要求请求仍为 APPLIED(F)、槽空、无 RECOVERED。首块守卫仍要求接纳键严格早于截止；发送预算和原 ±1 µs 断言沿用冻结合同。若只将时间比较改成 `>`，E 当步断言会失败。

**候选允许路径。** 若批准，仅建议 FS02 Builder 修改 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs` 的 `progress_recovery`，以及 `poc/prototypes/i1b-runtime/tests/fs02_component.rs` 的上述用例。现有 `Activation.deadline_us` 只给键；本向量逐步交付完整 `replay_pc`、branch 和 duty，足以识别同键控制仍在截止前，并在适用 Expire 的 HALT 观察记下 E。

**待决范围。** 协调者可单独批准上述逐事件 F15 修订。SessionEnd 先到、定时器失效或读者跳过截止位置的情形另议。若须统一定位，需与公共读者接口 owner 确认如何交付该职责实际生效的截止位置（键、Expire 高度或 SessionEnd 标识），以及跨过它的观察如何取回该位置。本提议未规定 Activation API 变更。
