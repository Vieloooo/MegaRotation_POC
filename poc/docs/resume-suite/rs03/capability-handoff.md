# RS03 逐 signer 恢复能力接线

能力观察复用 `LiveDelivery` 和 RS01 的真实服务探针
`6a301c96740e492074c9c79e57c27bc9d8fc2eea`（含
`ef326eacfaa0b83373e20335b8e6d880a6da5d09`）。该底层提交提供子进程对账、
Certifier 当前具名 cursor 下的持久认证复核，以及 DA 独立写入与回读。
RS03 层复核并分送原始证据、绑定 L1 时间窗和推算绝对推进上界。

## 在受控事件里调用

1. 用既有 `LiveDelivery::finalized`、`da`、`cursor` 提交各自实际读入的材料。
   Batcher、Certifier 两个服务 cursor 必须与本轮司机观测的 finalized block hash、
   高度和区块末 cursor 对齐。已有过写入的 RESUME 时还要核对各自 GFR 已应用该 Set。
   真实 h1 要先由本机 Batcher/Certifier/DA 交付并完成 finalized 对账。
2. 唯一 driver 在取证事件归档自己的已验证写能力、caller nonce、预算和释放队列，
   调用 `sample_capabilities(at, DriverCapabilities)`。同一次采样只调用一次；
   用独立调度给三个 signer 的实收事件送同一个 `CapabilitySample`。
3. RS01 旧草稿的 `capabilities_for(at, signer, through_block, write_ref)` 改为
   `capabilities_for(at, signer, &sample) -> PortResult<Option<DeliveryView>>`。
   需要显式 WAIT 和文件引用时，使用
   `deliver_capabilities(at, signer, &sample) -> PortResult<Vec<DownstreamOutput>>`。
   将 `sample.evidence_ref()`、`Evidence` 和结果中的 `View` 封存到该具名路径。
4. Batcher/Certifier 的实际输入、GFR 进展、DA 写门、对账和批次回执变化随既有事件撤回
   先前样本。唯一 driver 有自己的 nonce/释放/预算变化时调用 `invalidate_capabilities()`。
   签署和广播前以本事件虚拟时间调用 `expire_capabilities(now_us)` 再把该 signer 刷新的 view 送给 RS04。
   旧样本实收保留 WAIT，且保留该 signer 已接收的更新样本。

## driver 输入和原始绑定

`DriverCapabilities { l1_prefix, budget, write_ref, queue_ref }` 属于唯一 driver
的已验证观测。 `budget` 仍用已有 `SubmissionBudget`，预算时间按 profile 接到 L1
槽。采样 tick 与 `budget.as_of_tick_us` 相同。`queue_ref` 指向
`capability::DriverQueueSnapshot { l1_prefix, observed_tick_us, next_nonce,
through_block, source_ref, releases }`。 `releases: Vec<ReleasedBatch>` 每条是
`{action: L1Enqueue, receipt: L1EnqueueReceipt}`，提供 finalized caller nonce
之后的完整后缀。正常空队列照样落盘 `releases: []`。未来覆盖由该 driver 的可执行
预算及现行单 batch lane 每块至多一笔的规则给出，E2 正常签署需要覆盖 b33。

- `source_ref` 保留 driver 原始观测投影。字段为 `finalized_prefix, observed_tick_us,
  next_nonce, through_block, releases, actual_canonical_header, named_cursor_reads,
  owned_submit_replies`。最后两个字段分别是两角色实际 cursor `(Command, Reply)`
  序列，及已释放原始交易的 `{command, reply}`。原命令在同一 driver 的证据流封存。
- `budget.commitment_ref` 绑定 `{source_ref,l1_prefix,as_of_tick_us,broadcast_by_us,valid_until_us,first_slot,last_slot}`。
  `write_ref` 绑定 `{source_ref,l1_prefix,observed_tick_us,next_nonce,first_writable_slot}`，
  来自该 driver 验证的写路由与 nonce 观察。写路由由现有 owner 证明，RS03 复核原始绑定
  和范围，并不从服务故障状态生成写能力。
- RS03 从实际 finalized 收据重建 caller nonce；持久 terminal 要有本前缀中的原交易结果。
  在途需匹配持久 plan、journal job、真实 release、原始 RLP 和 BS-FRAME 首末高度。
  未释放或未知结果、缺原始范围、截短的 horizon、过时/不同 hash 的 reader 都 WAIT。
  `pending_advance_bound` 是绝对 Inbox 高度上界，正常活跃分支按槽位和每批容量保守
  推导。已公开 HALT 用实际 G 高度和所有已知工作约束，E2 清账时 b31 的空后缀对 b33
  仍证明 h1 上界。

DA 能力以新 bytes 的实际写入/回读以及注册 DA 密钥签名为依据。历史 h1 的正文及认证
继续用于真实 retained-sample 复核。旧包仍可读且写入停止时，新采样让 signer 的写就绪
守卫等待。
