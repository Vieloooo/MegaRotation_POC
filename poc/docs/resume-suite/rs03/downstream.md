# RS03 下游端口

实现起点 `14ee0fd71fb82bf1bf6d256780cebb4b4e93e91a`，冻结公共合同来自
`6078652e6f44a7442894497990311e7d4aa5e33e`。依赖 RS01 在
`m1_smoke/resume_suite/mod.rs` 注册 `pub mod downstream;`。测试 overlay 只加该注册行，
集成时由 RS01 提交正式注册。

## RS01 接线

1. `Downstream::open(DownstreamConfig { artifacts, driver, l1_genesis, config,
   genesis, dep, sequence_window_blocks, readers, batching })`。总共五个必需命名读者
   `DA`、`DB`、`Signer0..2`。需要独立 Certifier GFR 时再为 `Certifier` 配一个不同名称。
   `reader` 名须登记在唯一 driver 的 Config。N 使用统一 profile，传 N28 或 N64。
2. 使用已交付的封存 `InboxGateway::read_finalized_block` 结果和其 raw ref 调用
   `DownstreamPort::derive(at, reader, FinalizedL1{..})`。DA 从同一 DA 服务取 BS-FRAME，
   按每个 reader 的交付事件调用 `derive(at, reader, DaBody{commitment,body_ref})`。
   接受前后都可交 DA。不同 reader 的输入缓存和派生状态独立。
3. 从 `DownstreamOutput::Cut` 转送 DA → GfrA、DB → GfrB、Certifier → 自己。
   去重键为 reader + `pair.resume_recorded`，切面 bytes 为现有原生 `ResumeCut` codec。
   `historical_cut(reader,position)` 可取旧切面。目标 origin 从
   `cut.target_anchor.anchor.block.origin` 读取，请勿使用 `pair.signed_origin` 代替。
4. GFR 用 `ArtifactStore::record` 归档 `GReplay { raw_replay_ref, control_coverage }`，
   其 ref 放在 `GCommit.replay_ref`。Append 的 rows ref 是 `Vec<GRow>`，
   每行由 `GRow::new(&ChainEntry, RowAcceptance)` 构造。Replace 的 old/new refs
   是同一格式的完整旧/新前缀，cut ref 指向该读者已派生的原始切面。保留共同原生前缀
   上的行来源及接纳 provenance。由 cut 新安装的行使用本次 RESUME 的 position，
   source/ancestry refs 绑定实际派生材料。仅把真实提交交 `delivery(GCommitted)`。
5. `BatchingConfig` 用 `SOURCE` 作为 ServiceConfig 的源标识，分别配置 Batcher 和
   Certifier 消费的 GFR reader，以及它们在 driver 的独立 L1 名称。在交给服务
   `delivery(FinalizedL1)` 后交同一 reader 的封存 `observe_current_cursor`。
   `set_transaction_terms` 提供真实 submitter nonce 和费用。每次终结原任务后刷新。
   `delivery(Poll)` 产 `Batch(TxIntent)`，Hub 负责持久 Ack、release_seq 和唯一 L1
   提交。逐条送回 `EnqueueReceipt`、`Transaction`，把实际 finalized prefix 送进各自读者。
   `retrieve_da(at,commitment)` 取 Hub 可派送的 raw DA。实现中没有创建 Anvil 的入口。
6. B1 启动时调用 `enable_batcher_process(at, m4_driver_path, submitter_key_bytes)`，
   在同一目录启动现有 `m4-driver --rs03-batcher`。把返回开机回执放入事件流。之后
   `BatcherRunning(false/true)` 结束并 reap 该 PID，再从原目录启动同身份进程。
   角色只通过私有 stdin/stdout 工作。Hub 继续持有现有 driver、发出交易与最终化。
   `process.event=opened/exited` 带 PID、持久目录、journal hash 和加载的任务。
   只有本地模式会发 `local_gate`，可作延迟对照。 `DaWritable` 仅控制新写入。

## RS04 接线

每个 signer 只获取自己的 `DeliveryView`。其中 `verified_l1.prefix_ref` 为链接的
`rs03/l1-prefix` 记录。 `d.prefix_ref` 是 `DerivedPrefix`，包含追加行和
`previous`，起始记录带 genesis。查任意共同高度可调用
`Downstream::native_hash_at(ReaderId,height)`。尾部的 origin 为其真实 L1 block ref。
能力、缺项和未决上界来自该 signer 已工件化的观测，调用
`observe_capabilities(at, Capabilities { reader, l1_prefix, ... })` 刷新并重评。
切面之前存在已接纳缺 DA 时，原位置 WAIT，未决上界为空。正常等下一个尚未到达的
L1 块不阻断已经证实的同前缀上界。单个 Batcher 重启回执不构成服务就绪证明。

## 当前候选的边界

Rust 端口连接 Batcher、Certifier、DA、现有 Inbox 与独立 D。G Replace 的追加守卫、
归档范围和恢复父状态有组件向量。子进程侧只在私有管道恢复父端由唯一 driver 验证的
cursor/receipt，并对接纳记录再次核验。Python 端可用相同 child 协议封装组件试验。
命名集成候选需要 RS01 的控制调度与公共同序、RS04 实际能力探测，以及 B1 治理、
4/5 区域 Final 和 h71–h81 的完整实跑。
