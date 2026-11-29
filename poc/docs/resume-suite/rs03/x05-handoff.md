# X05 D_B 接线

RS03 保留 RS02 的 `LiveDelivery::reader_recovery_context(reader, closure)` 签名。
闭包借用真正的 `Option<Derivation>`，以及该名称的 config、genesis、DEP 和已验证输入。
RS02 保存并恢复，RS01 持有事件队列和实际暂停/重开时序。

## BeforeCut

1. D_B 收到实际的具名 finalized block 后，用原 driver 命令 ID 调
   `finalized_before_cut(at, block, commands, set)`。
   `set` 必须出现在该实际区块的已验证配对控制中。
2. 等待输出 `Wait.l1_position == Some(set)` 和 `named_d_before_cursor_set`。
   更早的实际 DA 缺项仍走正常的具名分送。在 native L1 cursor 已指向 Set 而旧批仍有可执行
   记录时，按同一 checkpoint、同一具名输入上的原生单步判定下一动作，再在当前实例做
   该旧批步骤。到实际 Set 边界才交出 checkpoint。
3. `reader_recovering(ReaderId::DB)` 此时提示外层保留后续输入。外层队列保留原
   event_id、producer_seq、生产时刻、具名 recipient 和原始输入/引用。RS02 通过
   `reader_recovery_context` 封存并取走该槽，再从原内容重开。重装必须匹配停机前的
   完整 checkpoint。
4. 实际重开成功后，在提交的继续事件调用
   `resume_reader_after_cut_boundary(at, ReaderId::DB)`。此时才能消耗原 Set 并
   生成历史切面，再按原始顺序投递排队输入。停止期间收到 WAIT 的调用保持原件供重投；
   其中原始到达档案可以存在，named D ledger 只追加实际消费的输入。
   `verify_d_continued` 放在排队输入实际消费、具名 ledger 已记录之后，
   以新增加的输入原件验证重开后的接续。

## AfterRecoveredBatch

首批原始具名 `DaRequest` 从该次成功收录的 `finalized` 输出取得。实际
`deliver_da` 或 `da` 交付并执行后，调用：

```text
reader_recovery_after_first_batch(at, reader, resume_position, &request,
    |proof, slot, config, genesis, dep, inputs| ...) -> PortResult<Option<T>>
```

`None` 保持等待，闭包不进入。可交出时，proof 在同一个具名 D 上绑定原
`CursorSet.next`、原始成功收据、实际打开的 DA body、首条非替代的 AcceptedBatch
以及它对实际 cut 锚 hash 的父链接。proof 提供 `receipt_ref`、`l1_source_ref`、
`da_body_ref`、交易 hash、实际范围和原生 hash。两个高度可以在同一实际 batch 中执行。
测试夹具的 B1 首块实际执行普通交易。重开使用普通 `reader_recovery_context`，
随后按该读者的队列恢复正常输入。

完整 T11 报告与复现保留在 [T11 交接](t11-handoff.md)。

## 已封存的组合实跑

工作树为 `/home/jy/.codex/worktrees/91e2/megaroation_poc`，分支 `codex/resume-rs03`。
实际 RS03 候选为 `de649b8170f593d9c93dee1b22afd875f4d288fc`，测试叠加了
RS02 的 `reader_recovery.rs` 在 main `69e07c16563d6b3ae9c2df9462a28fdfe43e5c32`
上的原始字节。专属 RS03 产物目录中，`x05-db-composition/fixture/README.md`
给出完整构建、单 Anvil 运行与审计命令。构建和运行都经过 `/tmp/megaroation-poc-heavy.lock`。
编译产物 SHA-256 为 `6f50ed6e774dfdce03c02a9ab1a975bce5e782f547ff385b5d6e5773d4982167`。

- `x05-db-composition/live-de649b8-r1/result.json` 记录 43 个区块、5 份成功收据。
  实际配对是 Set `(34,0,0)` 与 Resume `(34,0,1)`，h70 的签署 origin 为 b33，
  实际切面 origin 为 b34。D_B 收到 b34，停在 Set 前，complete frontier 为 b33。
  `x05-{stop,reopen,resume}-before-cut.json` 保存原 checkpoint、重开验证及唯一一次 D_B cut。
- b35 的原事件 ID 和序号均为 264，具名 Deliver/Read 命令为 362/363。虚拟时间
  71.500000 秒内，它从 wave 0 保留到重开并继续后的 wave 5。两次重投持同一原始来源。
  `x05-reoffer-after-continue.json` 引用 RS02 使用已扩展原始账本验证接续的凭据。
- 实际收录 `(42,0,0)` 包含 h71–h72。`x05-deny-after-batch-before-da.json`
  记录缺本读者 DA 时闭包未执行，并拒绝地址给另一读者的请求。D_B 于虚拟
  85.500001 秒交付 DA，实跑 h71 的普通交易，随后在 85.500002 秒于 h72 停机。
  `x05-{stop,reopen}-after-first-batch.json` 引用原始收据、DA、h70 父块和
  RS02 从磁盘重开并以创世重放验证的 checkpoint。

独立报告 `independent-verifier/x05-d-b/independent-live-de649b8-r1.json` 从原始
RPC、具名 L1/DA 账本和独立执行核对上述结果。该运行使用预设的有效 Authority 和 GFR
输入、独立调度器、真实 Batcher、Inbox 与 D。正式 Hub 的调度、GFR after-apply、
第二次重开后的延迟投递仍属整机覆盖范围。

同一 RS03 候选也通过 T11 两臂回归。`t11-de649b8-x05-regression/run/manifest.json`
记录实际状态机结果，`sealed-r4-comparison.json` 证明 16 份关键原件与 T11 封存版逐字节一致。
