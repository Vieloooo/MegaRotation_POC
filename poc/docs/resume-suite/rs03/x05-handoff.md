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
