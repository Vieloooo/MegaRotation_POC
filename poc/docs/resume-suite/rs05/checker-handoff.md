# RS05 正式验收的 Hub 证据交接

本页细化既有 v1 `EventRecord` 和 `FileRef` 的归档。路径均相对同一次尝试的根目录，SHA-256 绑定原始字节。`seq`、`delivery.event_id`、`delivery.producer_seq`、`delivery.produced_tick_us`、`delivery.delivered_tick_us`、`delivery.causal_wave` 和读者身份保留原值。输出事件须能回到受控提交，`WAIT`、重投和部分前缀按原状态留存。

## E1 / E1-freeze-theta 的零签署

- 以 `signer_observation` 行归档 `signer0`、`signer1`、`signer2` 各自实际收到且提交的观察。保留各自的 `raw_ref`、run ID、event ID 和送达 tick。三条成员 `signer_decision` 可以来自同一笔输入，完整覆盖取各成员的真实交付。
- 每次已提交签署单独留 `governance_signature`（或 `governance_evidence`）行，`raw_ref` 指 RS04 原始 `kind="signature"` 记录。保留 `request`、`proof.{signer,address,digest,bytes}` 和原始 `delivery`。`delivery.delivered_tick_us` 是签署提交的 Hub tick，绑定外层 `produced_tick_us`。单签、两签、已废弃、已发送和未发送都保留，原样重投沿用证明身份。
- 终点 tick 16,000,000 的因果波排空后，为 `governance_frontier` 提供同次运行的原始持久 RS04 checkpoint。保留 `binding.{run_id,config_hash}`、`state.last_tick`、`state.signers[i].observation.{signer_id,delivered_event}` 和 `state.requests.history[request_id].{payload,digest,stage,released,signatures,prepared}`，以及 `active` 和 `outbox`。`delivered_event` 至少含 `run_id,recipient,raw_ref,event_id,delivered_us`，引用该成员截至终点的最后一条原始观察。中途的 `control_slot_checkpoint` 也可作为已签的证据，后续 checkpoint 保留已提交历史。零签署、零释放和零成功链上控制分别核对。

## N64 冻结 p*

- `gfr_a` 的所有实际 GFR 提交都要有具名 `COMMITTED` 行。行带原始 `replay_position` hex 和 `public_key_us`，其 `raw_ref` 或关联输入保留 RS01 `GCommit.replay_ref` 的原件及 reader、position、branch_before/after、record_id、input、effects。Append/Replace 提供相应的正文或位置化切面引用，Expire 保留实际事件，`g_commit` 提供未改链的原始 Lifecycle 记录，含同 tick 已提交的空 Espresso 或 SessionEnd。保留前一提交位置及旧/新分支材料，签署人同样保持各自的提交记录。
- 在 1,800,000,000 tick 的最后一条 G 提交及全部同 tick 因果波之后发 `g_freeze`，`recipient="gfr_a"`、`outcome="COMMITTED"`、`delivered_tick_us=1800000000`。该行的 `raw_ref` 与 capture 的 `frozen_prefix` 是同一原件。原件含 `tick_us`、`g_event_seq`（最后一个 G 提交的 EventRecord `seq`）、`replay_position`（其 p* 的小写 hex）、`branch`（该提交后选中的数值分支）、`height`、`native_hash`。最后一条是 Lifecycle 或 HALT 时也保持其实际位置。冻结原件后续按原引用使用。
- 同次尝试保留两名具名 D 读者截至 1,860,000,000 的已验证 D 前缀、真实 L1 读位置和历史切面。比较依据是 p* 所选分支的连续前缀与原始 D 记录，结尾显示高度单独留作诊断。

## N64 六轮、短停和跨层恢复

| 原件 | 用途 |
|---|---|
| 全部 `fault_receipts` 及其 `operations_ref` | 按原始 `batch_id`、`resolved_tick_us`、`status`、作用角色和开关绑定实际停放。保留 `before_after_ref` 与存在的命中证明。断续轮须有六条对应三次停放的实际提交，分别保留恢复窗内的原始水位。 |
| finalized 原始 PELG 与每名 reader 的实际送达 | 核对 Espresso 恢复后的 q/θ 增长、公开 HALT 与签署人各自的证据。`g_append` 和原始 G commit 保留 G 的实际进展与恢复分支。 |
| `batch_release` 或 `batch_tx_intent` | 原始 Batcher 受控输出，含 `tx_hash`、`raw_tx_ref` 和批次任务引用。归档产生、释放和 Hub 提交坐标，以及对应原交易的 driver submit、mine、收据和 DA。实际 D 消费须能按 commitment、交易位置和 DerivedItem 的 `cause` 追溯。 |
| `control_release`、共享请求槽 checkpoint、完整 L1 driver/RPC | 保留所有 Force/RESUME 释放，含未满足资格的实际尝试。保留实际收录与成功效果。`governance_frontier` 的持久历史和 `derivation_inputs.{l1_bundle,driver_trace}` 关闭各轮零控制观测区间。 |
| 五个 D 读者历史及具名 G 位置 | 包含每轮前可比较的 G/D 基线，轮内各自沿原始交付推进。对每笔 RESUME，留两名签署人的实际观察及重新核验所用的同读者 G/D、钟样本、排序和服务路径引用。复合轮零控制且独立证明至少两名成员在路径恢复后全段无恢复理由时，仍可凭两条路径的实际进展计入跨层恢复。 |

每轮从实际停机开始观察，至下一轮实际停机前结束，末轮包含 1,800 秒的冻结 tick。短停的零控制包含恢复后的观测区间。跨层有控制时按原始理由、两条路径实际恢复、该控制的收录和 G 切面、随后同一分支的 G 与批次进展串联。各轮缺失和未命中的事实保存在报告 `long_rounds`。

[RS05 检查器与复现](../../../verification/resume-suite/checker.md) · [v1 公共接口](../../contracts/resume-suite-v1.md) · [专项规范](../../milestones/RESUME专项测试规范.md)
