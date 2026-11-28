# FS01-R v1 · 共享 Rust 接口与同身份第二次安装

冻结基线 `a0ce12ba328a6a83c39b447d8e84b627b5088609`。协调决定见 `82fc03a2fd3140dcc7605204319bce8827a3fd89:poc/docs/commander/force-suite-20261128/interface-freeze.md`。字段、版本、角色可见性和错误语义以 [A0 §§2–6](../../contracts/force-suite-v1.md) 为准，SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。

v10 Session §§3.4–3.6、4 与 Manager §§3–4 规定每个 cid 的 Create、Enter、Close、签名门禁和上下文隔离。Regional BFT `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` DESIGN §3.1、Commonware 2026.10.0 `simplex/{mod,types}.rs` 与 N3f1 定义区域证书规则。本 profile 每区 n=5、f=1、quorum=4。v2 §§4–6 定义时钟和受控输出；端口、受控帧持久边界与证据引用是本项目的适配约定。

## R1 · 供 FS02、FS03、FS05 使用的编译接口

源码路径相对 `poc/prototypes/i1b-runtime/src/`。R1 只写 `m1_smoke/mod.rs` 的 `pub mod force_suite;`、`m1_smoke/force_suite/mod.rs` 的 `pub mod types;` 及 `m1_smoke/force_suite/types.rs`。复用已依赖的 crate，不修改 proto、公共 crate、manifest、lock 或 ABI。以下 Rust 名称映射 A0；传输和归档字段仍取原名。

| 入口 / 消费者 | 所需类型、guard 和输出 |
| --- | --- |
| FS05 组装输入 | `ScenarioInput {version,provenance,case_id,run_id,profile,seeds,grace_us,fault_batches,schedule,end}` 及 `FileRef`、`Seeds`、`SuiteProfile`、`Limits`、`FaultBatch`、带 op 标签的 `FaultOperation`、`FrozenSchedule`、`EndCondition` 和带 kind 标签的 freeze。字段、枚举值、必需/可空与整数范围对应 [schema.json 的全部 $defs](../../../scenarios/force-suite/schema.json)。覆盖两种 backend、全部七种故障 op 和三种 freeze。归档 run_id/sha256 为小写 hex 字符串；完整 profile 和组装输入保持各自原始字节。正式输入校验、文件加载、批冲突检查由 FS05/Hub 相应阶段实现。 |
| RegionPort.probe | `ProbeRequest` 含 region、pid、round、nonce、run_id、config_hash、start_us、close_us、challenge_bytes；`ProbeReply` 含 challenge_bytes、pid、signature、received_us。原样保留挑战及签名，允许无回包。FS02 在闭轮前处理恰好于 close_us 到达的回复。 |
| RegionPort.step | `RegionStep` 含 pid、cid 和原 `native_wire::Grant`；Create 的 descriptor、anchor、history、状态沿用现有 Install 或其实际材料引用。`RegionStep` 输出绑定原 Ack 及该 Ack 的 0…多条 `RegionEvent {pid,cid,branch,r,stage,tick_us,subject,raw_ref}`；stage 包含 Ready、Entered、ProofObserved、RegionalDelivered、Closed。保存可分辨的原证书种类。probe/step 为两种定向调用；在线数不触发 stage。 |
| signer.step 输入 | `SignerObservation` 逐项保留 A0 §3 的 signer_id、delivered_event、clock_sample_and_lease_ref、L1/Espresso 各自 advertised/verified、replay_pc、tail_ref、branch、可空 cid、G/G′/D 三 head_ref、q、theta_us、可空 x_begin_us/x_progress_us、probe_round_refs、history_policy_ref、可空 submission_budget_ref、missing。交付事件含可解析 A0 trace 的身份、位置和原始字节；tips 含高度、hash/前缀依据。该 signer 的 q/θ 历史、授权及 floor 依据应可由其实际材料核对。归档引用用 FileRef，本地钟采样复用原 ClockSample。 |
| signer.step 输出 | `GovernanceAction` 四种 kind 为 propose/sign/submit/reconcile，共用 request_id、control_seq、payload_ref、digest、signer_or_sender、proof_ref。submit/reconcile 另携必填 raw_tx_ref、tx_hash、nonce。输出容纳 FS02 自有 new_state、decision_log 与有序 pending_actions；共享层不规定治理私有状态编码。待释放动作经 Ack。 |
| 统一 L1 | `SubmissionBudget` 对应 signer 的只读查询或 WAIT，含 as_of_tick_us、broadcast_by_us、inclusion_min_s、inclusion_max_s、valid_until_us、commitment_ref。`L1Enqueue` 含 lane、action_id、raw_tx_ref、tx_hash、nonce、request_or_job_ref、release_seq；回执含 queue_seq、原 tx_hash 与 queued/unknown/included 状态。单一 driver 分配顺序；同一原动作对账，冲突拒绝。收录位置保留真实 block_hash、number、timestamp、tx_index、tx 内 log_index、receipt_ref。 |
| FS03 交付 | `DeliveryEvent {event_id,stage,tick_us,reader?,first,last,raw_ref}` 分别承载 G_COMMITTED、INCLUDED、FINALIZED、READER_VISIBLE、DA_READ、D_EXECUTED。每阶段指向 A0 §4 的实物依据。 |
| 已提交 G | 直接复用或公开重导出 `batch_services::source::{BatchSource,SourceQuery,FixtureSnapshot}`。按精确 gpos、连续区间、cursor_written_at、required_resume 读取；`poc_viewer_gfr::{encode_position,decode_position,compare_positions}` 与 `poc_types::domain` 提供原位置、Pid/RegionId/MemberId/Cid、区块、父状态等。FS03 在具体 source 提供 A0 §4 行级证据和子区间，避免另造域对象或帧格式。 |
| 离线快照 | `Snapshot` 与 `EventPoint` 对应 [evidence-schema.json](../../../scenarios/force-suite/evidence-schema.json) 的同名定义。scope=governance-replay，必含 governance、region_journals、public_readers 的 FileRef，hub/l1/delivery_readers 可省。through 指已持久 COMMITTED 行，hash 包括行末单个 LF；只读既有证据。 |

R1 验收：同 crate 下游能导入上述接口；合成输入在 serde 中保留 A0 JSON 形状（含 schedule=null、两类后端、有标签的变体及大 u64）；端口值可表达无探测回包、proof 先到、缺预算、原交易对账、分阶段交付和缺可选快照组件。原 Grant/Ack 保持原 codec。R1 不实现 loader、探测计票、选区、签名、出块、批处理、重放算法或通用框架。

## R2 · 一个物理 Pid 连续参与两个合法 cid

R2 的最短真实路径为 `m1_smoke/{worker,hub,profile}.rs` 现有 Launch、Install、ReadyMaterial 与调度入口；按需使用协调者已批准的 `native_config.rs`、`native_replica.rs`、`native_step_journal.rs`，lead 登记实际改动清单。现有 worker 读取首份 Launch 后只消费 Grant；现有 StepJournal::create 独占创建 root-step。第二次安装须显式保留首个实例的已提交历史及重投索引。

| 输入 / 持久边界 | 可独立核对的结果 |
| --- | --- |
| 同一常驻 OS 进程、固定物理 Pid 和密钥，A 已 Enter 且有签名/待处理工作，随后受控 Close(A) | 真实 Grant/Ack、journal、原签名与 terminal reason 可追溯。Close 后迟到 timer/work/消息不得使 A 新签；原已持久输出仅可幂等对账。关闭只作用于所指 cid，BranchClosed 沿用 GFR 语义。 |
| A 已关闭，再投原 Grant／同键异内容；覆盖已持久而 Ack 未释放的 reload 边界 | 原请求返回可核对的原 Ack，同键异内容拒绝且零新效果；恢复既有 terminal、已签 subject、去重、待释放动作，Hub 仅在验证 run/身份/incarnation、step/event、hash、journal seq/state 后释放一次。记录 reload 与常驻进程第二次安装两类证据。 |
| 同一 Pid 接受实际历史授权的第二份 descriptor B，随后独立校验 anchor/state/时钟并 Ready/Enter | B 的 cid、证据及 journal 与 A 可区分；旧签名不能转用，B 有真实受控步；缺合法材料 WAIT，错 anchor/非成员拒绝。若检测 ClockUnsafe（含 tick≥lease_end），先持久终止当前本地 cid；安全时钟恢复后只允许后续合法 cid 重新进入。保留两次安装的原 Grant/Ack、身份和余留历史。 |
| 3 份与 4 份不同且域、subject 正确的 Final 签名；先给证书，后给完整正文和连续祖先 | 门槛为 4，重复/错域无效；Notarize/Nullify 只记进展，合格 Final 单记 proof，完整验证和执行后才记 RegionalDelivered，G 接纳另查读者重放。R2 无须为第二个 cid 伪造 Final 或等待整套 F1 成功。 |

待 lead 按候选确定持久文件布局、现有帧的安装承载及可复现短命令/seed。现有 `driver.rs::configure_witness` 只允许首次 Grant 前、无 witness 时配置；若同一 driver 在旧 cid 完全静止后仍须切换 witness，先由 lead 核定是否需要额外路径授权，此项不阻塞 R1。验收时固定候选 SHA、命令、证据和覆盖边界。FS01 总验收、FS02/03/05 组件行为和新的跨组件在线快照恢复均在本切片范围外。
