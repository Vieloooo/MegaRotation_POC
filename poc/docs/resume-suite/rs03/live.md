# RS03 实时交付适配器

`m1_smoke::resume_suite::downstream::live::LiveDelivery` 接收同一个 Hub 提交的公共位置和唯一 L1 driver 返回的具名输入。模块在 `downstream/mod.rs` 注册，RS01 负责外层模块和 Hub 事件接线。当前适配器从 `d04b6c551559c39c84044b75562d11ccbcd3843d` 起步，按 RS01 的 `af6d777b757613eea9be957c25ebb4c3c5608033` 核对端口。

## RS01 最小接线

1. 用现有 `DownstreamConfig` 和共享配置创建 `LiveDelivery::configure(config)`。六个验证流包含 D_A、D_B、三个 signer 和 Certifier 的独立 D 切面。沿用 `l1_reader_name`，Batcher 另用自己的 `batcher` 封存流。Batcher 消费 GfrA，Certifier 消费自己的 GFR。已提交的子进程启动事件调用 `start_batcher(at, BatcherProcess { program, submitter_key })`，保存返回的 PID 回执。
2. 每个实际 GFR 提交调用 `committed_record(at, reader, &before, &after, &RecordDelivery, coverage, &provenance)`。用当前 GFR reader 的已验证 L1 coverage。按 Append effect 的完整 `ResultKey`，从已交付的公开完整性和 native ancestry 档案提供真实两个引用。同一次 Append 的祖先行、padding 使用同一个覆盖 key。结尾触发 regular 时 `after.tail` 的 CID 可以与该段来源 CID 不同。
3. 同一 driver 的 `deliver_with_commands(name, b)` 返回 `(block, ids)` 后，调用 `finalized(at, block, ids)`。保存 `source_ref` 对应实际读者、命令、头、原始收据和已解析事件。每个返回的 `DaRequest` 独立进入该 reader 的 Hub 事件队列。该事件用 `da(at, &request)` 读取已验证存量，或用 `deliver_da(at, &request, body_ref)` 送达已封存的原始 body。扣留该事件即可测试某一位 reader 的 DA 等待。切面输出按同读者绑定转送 DA→GfrA、DB→GfrB、Certifier→自身，signer 切面保留各自来源。
4. Batcher 与 Certifier 各以自己的输入调用 `cursor(at, BatchService, l1.cursor(name, b)?)`。Hub 在实际 lane 可提供 nonce 时传给 `poll(at, Some(terms))`，其余时机用 `None` 仍可对账。将 `BatchPoll.reserved_terms` 同步到现有 `l1.batch_reservation`。仅在既有受控 Grant/Ack 提交后，为 `intent` 分配 release_seq 并调用唯一 `l1.enqueue`。用 `feedback` 喂真实 enqueue、包含/最终化及独立角色停启。分配 nonce 仍在现有 L1 driver。
5. `GStep.commit=None` 表示必须先等待指定材料并重试同一 GFR 位置。Append 逐行核对实际 effect 长度、位置和来源，Lifecycle 保留全前缀，Replace 精确绑定 ResumeRecorded、同交易 CursorSet、真实目标和本 reader 的切面，复用公共前缀原 `RowAcceptance`。计入固定 `producer_seq` 和 `produced_tick_us`，原位重投保留档案。出现其他 reader 的数据、错误摘要或矛盾历史时拒绝。
6. 调整 RS01 草稿中的 `BatchRelay` 时，保留 Hub 调度、Certifier 自己的公共 reader、原始归档源、Grant/Ack 与 nonce 仲裁。其 G 投影、具名 finalized/DA 管道、对账和 poll 可委托以上入口。`LiveDelivery` 对外给 `view`、`historical_cut`、`native_hash_at`、`observe_capabilities`，供 RS04 的逐 signer 消费。

`committed_g` 是接受 `ChainView`、`ReplayRecord` 和实际归档引用的较低层入口，用于已有原始提交档案的适配。原生调用优先 `committed_record`，绑定真实 RecordDelivery id、event ids、input/effect。受控组件夹具从实际切面构造 GFR 提交，完整 15 worker 与治理触发由命名集成候选验收。
