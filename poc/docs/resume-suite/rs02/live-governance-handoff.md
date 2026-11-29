# 接入真实治理 Host

基线 `d04b6c551559c39c84044b75562d11ccbcd3843d`。RS01 注册 `pub mod live_governance;`。同一个现存 `SuiteL1` 提供 Authority 命令、nonce 和交易驱动。签署、预备和 Force/RESUME 仲裁均使用 RS04 的既有持久请求槽。

## 调用顺序

1. `LiveGovernance::open(root, LiveConfig { ... }, &l1)` 打开 Host 和 RS04 Committee。用实际 profile 的 `PublicConfig`、注册表、run ID、排序源及已绑定的政策资料。借用的注册表和公共配置由运行入口持有。若 evidence root 为 attempt 的 `runtime` 子目录，将已绑定的 `policy_history` 原字节归档到该目录并提供相应引用。
2. `receive(at, reader, SignerInput)` 接收该 signer 的实际 Clock 材料、原始 PELG、具名 finalized L1、RS03 DeliveryView、RS02 PublisherPath、闭轮探测或锚路径观测。若仅送达排序公告，使用 `EspressoAnnounced`。同一个 L1 原始引用须同时喂给该 signer 的 RS03 读者。Host 验证其链式 L1/D 引用和具名来源，最新已见 L1 超过 RS03 view 时保持 WAIT。Clock 使用 RS04 `ClockMaterial` 编码，节点 `100 + signer` 及实际 run/config 域。
3. `observe(at, reader, signer_public_state, replay_ref, wait, &l1)` 消费同一 signer 的已提交 `PublicReplayState` 和当前位置的 GCommit 引用。RS01 暴露只读 follower getter。在已收 PELG 所对应的 GFR 波排空、具名 L1/D 更新与能力交付完成后观察。真实缺项传原位置 WAIT。中间波的暂时未齐应先留在调度器。
4. `needs_observation(now)` 给出已收变更待复核或锚能力到期的读者。每次 `poll(at, &l1)` 前为这些读者重新观察。实体源可选择在同 tick 安排复核。仍未齐时 Host 输出 WAIT 证据并禁止该次新的 Committee Poll。已恢复持久 checkpoint 的 Host 同样先重建三个读者的实际观测。已收到的交易及 GFR 回执仍可直接送达。
5. Committee 的 `Submit` 和 `Reconcile` 都返回原 `TxIntent`。Hub 分配 `release_seq`，调用 `SuiteL1::enqueue`，向 `enqueue_receipt(at, receipt, &l1)` 回送实际结果。用 `transaction(at, tx, DriverReceipt::Included(&verified_block), &l1)` 接入 Mine 的规范块。最终化用 `DriverReceipt::Finalized(&named_finalized_block)`。tx.receipt_ref 归档同交易实际 RPC receipt。对账沿用原 hash、nonce 和字节。
6. 在真正的权威 GFR commit 调用 `control_applied(at, &commit, &record_delivery, &l1)`。Force/RESUME 各自使用准确公开位置，NOOP 也有实际 record。Host 只让旧 Force reducer 吃已释放的实际观测和已认证闭轮，禁止它另开请求。GFR 应用后推进 Force 的分支下界。

每条原始输入、RS03 view 和后续观测各分配独立 Hub 逻辑事件 ID。重投保留原事件身份。一个 signer 的 RS03 view 使用同一 producer 序列，相同生产 tick 以序列区分。Force 被动 reducer 使用独立的实际处理顺序，原始 Hub 事件 ID 保留在证据中。

## E2 的一项新增现场证据

`SignerInput::AnchorPath(FileRef)` 指向 `AnchorPath` JSON。由能实际执行和检验状态准备路径的服务给出目标区、签署读者、已验证分支及 L1 基础、就绪或撤回、观测时刻、有效期、原始探针引用。这个观测可以在控制前验证。缺少时 RS04 保持 `ANCHOR_PATH_NOT_READY`。现有 Publisher 能力和在线心跳分别按各自入口交付。

E2 预算由驱动的实际下一可用槽和允许的一槽上界计算。b31 后是 `[64,66]`，RS03 的实际在途上界须覆盖 b33。P1 的 Publisher 就绪或撤回应先对当前 signer 完成真实投递再复核。B1 透传 RS03 自有 D、初始化/推进 cursor 及能力证明，由 RS04 比较对应 G/D 的同高原生哈希。

## 验证范围

在临时基线覆盖中只登记一行父模块，使用锁内离线 Cargo 校验。维护工作树的共享 mod.rs、Hub、L1 和 RS04 叶文件由各自作者管理。完整 E2/P1/B1 运行需要 RS01 接线及真实的锚路径输入。本交付保留对应读者每次到达的原始引用和位置，供集成报告核实。
