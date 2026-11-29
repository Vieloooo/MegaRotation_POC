# G1 leaf 最小消费接口

冻结基线与方法参数沿 [FS01 合同](../fs01/g1-delivery-handoff.md)，实现位于
`poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/g1_delivery.rs`。
FS01 唯一 writer 在 shared `force_suite/mod.rs` 登记以下接点即可被同 crate 使用；
FS03 不写该文件：

```rust
pub(crate) mod g1_delivery;
```

调用方从 `force_suite::g1_delivery::{G1Delivery, BatchSourceSide, DReaderSide}` 导入。

| API | 实际转发与边界 |
| --- | --- |
| `G1Delivery::open(...)` | 原合同完整参数；创建两个来源、一个 Delivery、固定 d-a/d-b 两个 D。batcher/certifier/d-a/d-b 均须在真实 driver 配置中独立注册。 |
| `capture(BatchSourceSide::{Batcher,Certifier}, ...)` | 实际停止的 ChainView/pc/coverage/resumes/rows；只有 Batcher 侧调用 record_g。缺 pc 或 prepare 选中的精确来源位置 WAIT，不读较新 head 代替。 |
| `prepare(event_seq,tick,batch_cursor,cert_cursor,terms)` | 补两个私有来源引用，原样回 `Option<PreparedBatch>`。不 enqueue、submit 或制造 release_seq。 |
| `reserved_terms()` | 只读返回原 active plan 的 `Option<LegacyTerms>`；选定后的 WAIT/重复/重开仍为原 terms。None 不等于全局 nonce 报价。 |
| `observe_inclusion` / `observe_finality` | 分别接原真实 `l1_adapter::Reply`，返回原阶段事件。无 cursor 推进权。 |
| `reconcile(event_seq,prefix)` | FS01 提供含 genesis 的完整 Batcher sealed 前缀；原方法在对账终态时检查。不要用其他角色的前缀试探来替代此 caller 前提。 |
| `retrieve_da` / 三个 availability setter | 仅原方法转发；Hub 控制服务和各 reader 的材料到达。 |
| `receive_block` / `offer_da` / `step` / `head` | 加显式 `DReaderSide::{A,B}`；原 d-a/d-b reader 检查 seal 身份，D 推进参数没有 G、预期块或 case_id。 |

`PreparedBatch::released(actual_release_seq)` 仍由 FS01 在持久化、核对 Grant/Ack 后调用。
返回类型仍是已有 PreparedBatch、DeliveryEvent、ReaderProgress、VerifiedDaObject 等。
每个事件 ID、service command sequence、nonce、释放顺序和总证据出口归 Hub。
L1/DA 到达必须持续调度两个 reader，不能依赖新的生产心跳。

**nonce 接点已获明确授权：** WAIT 可能已经保留 terms；不要当成 idle 或释放 nonce。
`Delivery::reserved_terms` 是对原路径限制的唯一只读例外，leaf 同名转发，命名与范围
固定于 [g1-nonce-contract.md](g1-nonce-contract.md)。实现仅给原 delivery.rs 增加
5 行 getter/doc/空行；不改原算法或存储。生产 leaf 不解析私有 active.json。

原 source capture 后的阶段持久化若报基础设施错误，leaf 直接传播，不能假设同实例
再次 capture 会重发已经消费的行；依照现有 Hub journal/reopen/源重放边界处理。
这不是新增全系统恢复能力。真实 K4 h1 Inbox/双 D h1 和完整服务/持久性验收仍由
FS01 在同 binary 集成，本接口 checkpoint 不代表这些结果通过。
