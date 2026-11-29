# RESUME 专项公共接口 v1 候选

状态为待协调者冻结。共同文档基线 `c8a923427f7778fef7885f4af2cc53f73ab308aa` 的直接父提交为代码基线 `3fbf7a672271068d2e2a4cd7f8af465f521a6abc`。Regional BFT gitlink 为 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware 为 `2026.10.0`。本次交付覆盖端口、输入校验和样本。协调者登记冻结 SHA 后，再接运行时。

| 规范 | 本合同承接的约束 |
| --- | --- |
| [RESUME 专项 §§1–7](../milestones/RESUME专项测试规范.md) | N28/N64、五类故障、真实收录与切面、双 D、独立读者、十高度窗口及下一次 regular。 |
| [委员会 §§7–9、12](../milestones/多签委员会轮换状态机规范.md#resume-broadcast) | 逐 signer 证据、三次新鲜排序观察、两签和广播前复查、Force/RESUME 共用在途槽。 |
| [v10 GFR §§3、4、5.5](../../../formalization_v10/09_finality_rules_zh_v0_1.md) · [Session §§3–4](../../../formalization_v10/02_session_program_zh_v0_1.md) · [Manager §§3–4](../../../formalization_v10/03_session_manager_zh_v0_1.md) | 公共总序、原子 WAIT、实际 cut/锚、旧实例终止、各节点本地时间和首槽。 |
| [I1b](task-contract-i1b-v1.md) · [原生签名与恢复](task-contract-native-recovery-v1.md) · [派生](task-contract-derivation-v1.md) · [Force 接口](force-suite-v1.md) | 复用既有 Grant/Ack、4/5 Simplex BLS Final、签名持久化、同一 L1 driver 和原始位置编码。 |

## 1. 所有权与调用入口

`R` 表示 `poc/prototypes/i1b-runtime/src/m1_smoke`。叶模块独立接收通过 Hub 分派的事件。一个文件仅由表中责任人写入。

| Owner | 可写路径与出口 |
| --- | --- |
| RS01 | 本合同、`poc/docs/resume-suite/rs01/`、`R/{hub,mod,worker,public,profile,l1}.rs`、`R/resume_suite/{mod,api,config,runtime}.rs`、`poc/scenarios/resume-suite/{schema.json,l1.py}`。负责父模块注册、发放输入、确认 Ack、L1 唯一提交和出块。 |
| RS02 | `R/resume_suite/upstream/`，以及协调登记的 Publisher/SimEspresso 叶文件。实现 `UpstreamPort`。 |
| RS03 | `R/resume_suite/downstream/`、`poc/scenarios/resume-suite/ports/delivery.py` 与登记的 M4/Force delivery 叶文件。实现 `DownstreamPort`。 |
| RS04 | `R/resume_suite/governance/`、`poc/scenarios/resume-suite/ports/governance.py` 与登记的 M5/Force governance 叶文件。实现 `GovernancePort`。 |
| RS05 / RS06 | RS05 持有 `poc/verification/resume-suite/`。RS06 持有 runner、配置、cases、日程和封包。两者通过此合同交换输入、证据包和报告。 |
| 协调者 | 冻结接口和依赖 SHA，持有共享 crates/types、Cargo/lock、proto 的路径分配及最终候选判定。 |

Rust 对外入口为 `poc_native_runtime::m1_smoke::resume_suite::{api,config}`。端口方法接收一个 `Delivery` 和一个输入，返回有序输出。输入只在指定角色或 reader 被调用。可重试缺项用 `Wait` 或独立审计行返回，`Err` 用于本步无法正常提交的输入或基础设施错误。需要再调度时返回 `WakeAt(tick_us)`，Hub 在该 tick 安排一次 Poll，同 tick 进入下一因果波。端口通过 `DeliveredBytes` 读取本角色已交付的引用。角色状态、持久化输出和证据由各实现提供，Hub 是唯一对外释放点。

当前 CLI 为 `m1-smoke --resume-suite-check --scenario FILE --input-root DIR --output NEW_FILE`，输出 `INTERFACE_INPUT_BOUND`。冻结后拟以相同参数启用 `--resume-suite`，此时 `--output` 为新 attempt 目录。现有 M1、Force、M4、M5 仍用原入口。

## 2. 输入、身份和时钟

[schema.json](../../scenarios/resume-suite/schema.json) 的根是 Scenario，`$defs/Profile` 可单独校验 profile。JSON UTF-8，字段采用 snake_case，schema/profile 版本均为整数 1。计数、虚拟时间和公开时间为精确 u64，节点本地钟读数为 i64。哈希输入和归档索引用小写无前缀十六进制。原始 Ethereum/ABI、BLS、protobuf、PELG、BS-FRAME 与 position 各保留原有编码。RPC 原有 `0x` 字段按实保存，L1 原始 timestamp 秒值和派生微秒值各有来源。SHA-256 索引绑定原字节。

| 对象 | 字段与规则 |
| --- | --- |
| Scenario | `schema_version,run_id,case_id,schedule_id,profile,seeds,fault_batches,end`。run_id 为非零 32 字节逻辑身份，重放和墙钟对照复用它。case_id 仅用于归档，schedule_id 标示日程来源，如 `explicit-v1` 或 `resume-long-v2`。三 seed 分别为 scheduler、workload、fault，整数逐项归档。 |
| Profile | `profile_version,profile_id,config_ref,sequence_window_blocks,expire_us,session_end_grace_us,reader_delays_us,materials,limits`。N28 上游及 P1 的 expire=12,000,000 µs，B1=30,000,000 µs。N64=30,000,000 µs。SessionEnd grace=3,000,000 µs。config_ref 保留 Authority 和公共注册使用的域引用，profile 原文件 SHA-256 另存。 |
| 输入材料 | `registry,public_config,policy_history,l1_headers,dep,workload,clock_and_links` 分别是 `FileRef{path,sha256}`。相对根文件路径使用字母、数字、点、下划线、连字符与目录分隔符，拒绝穿越、缺文件、占位散列和异内容。一次运行绑定 scenario/profile 原字节及各角色文件。当前预检校验角色文件路径和摘要。角色格式、声明覆盖及跨文件 config_ref 一致性在运行加载时经对应 codec 验证。 |
| 观察与时钟 | `reader_delays_us` 的 gfr=[A,B]、d=[A,B]、signer=[0,1,2]、certifier 为相对可交付时刻的附加延迟。独立保存各角色的 L1/Espresso/DA/cut/就绪材料到达记录。时钟 RPC 单向 250 µs、绝对钟差 ≤1,000 µs、租约 180,000 µs、刷新 80,000 µs，节点参与参考错开 3,000 µs。墙钟暂停是 attempt 元数据，只有宿主耗时变化。 |
| 终点和限额 | `end.freeze` 为 tick、first_g_covering 或 none，`end.stop` 为 at_hard_end 或 both_d_cover_frozen_prefix。tick 冻结取本 tick 因果波排空后已提交的 G 位置和前缀。按高度冻结取首次覆盖该高度的整个提交。双 D 追齐需核对冻结分支和哈希。硬上限保存最后已提交位置、未决和命中原因。limits 包含事件数、证据字节、DEP/L1 覆盖。N28 至少 h160/b100，硬限制 160,000,000 µs 和 1,000,000 事件。N64 至少 h2048/b1024，正式长跑在 1,800,000,000 冻结、1,860,000,000 排空。 |

P0 固定 `pid=5*region+member`，每区 5 个独立 worker，初始 R0，BLS 4/5 与治理 2/3 分别取证。L1 chain ID 31337，时间戳 `2*b` 秒，默认最终化延迟 1,500,000 µs。L2 创世 h0/t10/b3，`ts(h)=10+h` 秒，窗口为十高度，origin 读取余量 5 秒。act 为实收录块时间戳加 10 秒，治理按 12 秒准备、15 秒 drift、1 秒余量求目标。Espresso 心跳 250,000 µs、参考 finalized 延迟 1,000 µs。h2 和恢复首个普通块的工作负载应在实际父状态有一笔有效普通转账。

## 3. 故障、受控输出和同 tick 顺序

`FaultBatch{id,trigger,operations}` 只由 Hub 使用。tick trigger 锁定绝对虚拟时刻。publisher_before_submit 先在 `armed_tick_us` 安装，首次遇到指定高度的真实 `Queued` 持久回执且尚未有 `Submitted` 时匹配，`deadline_tick_us` 含端点。过窗存 `unhit` 回执。输入 id 正数且唯一，按触发或布防 tick 非降序。相同实际 tick 的冲突写入同一目标属性时整批拒绝。同一 `(run_id,batch_id)` 与相同操作重复时保留原效果和回执，异内容拒绝。回执保存目标与实际 tick、操作前后、命中证据，来自 `FaultReceipt`。

| 操作 | 受控效果 |
| --- | --- |
| `espresso` | `stop_finalized` 暂停新 finalized 交付源，保留未完成记录；`freeze_theta` 允许独立空心跳、q 前进且 θ 固定；`running` 继续。保留真实原始位置，解除后才齐的材料以实际首完整位置计。 |
| `service` | 分别控制共享 Publisher 队列服务、真实 Batcher 退出/同目录重开、Certifier 签前停启、DA 写、L1 出块、L1 最终化。已持久发布任务/交易/承诺按原身份对账。真实退出要有 PID、退出、原目录和加载证据。 |
| `withhold`、`worker_material` | 暂扣或放行指定读者/worker 的实际材料，已交付的既决历史继续保留。服务就绪撤销另以新观察送达。object_key 由实际已产出对象解析，例如 `b33`、`q265`、`resume/b33/tx1/log1`、`region/2`、`resume_anchor/h70`。触发条件中的高度只用于匹配现场事件。 |
| `reachability`、`participation`、`signer`、`lose_broadcast_reply` | 探测可达和参与 mask 分别设置，signer 停启只控制该成员的交付/步骤。应答丢失消费同 lane 下一次已释放广播的返回，原交易可能收录。 |

同 tick 先校验该 tick 全部已知的定时故障，按 id 提交无冲突的原子批，再分派作用后的输入。Hub 每条计划事件以 `(tick,causal_wave,tie_rank,event_id)` 排序，tie_rank 复用 seeded Hub 排序。提交后的派生输出最早进下一因果波，role step 返回的顺序确立分派输入编号。P1 必须先提交并记录 Queued，随后匹配布防故障，在下一次提交尝试前持久应用停服。探测闭轮先消费时间 ≤close 的响应。普通工作遵守 worker Grant→持久 Ack→Hub 验证并登记提交→发布已获准输出。持久化、Ack 校验或 Hub 提交失败时本步没有可释放输出，重投保持原事件及原签名/原交易。角色停启只在执行端消费故障真值，独立检查器可读回执，治理依据实际探测、收据和材料前缀。

**GFR 公共顺序**由公共键决定。同键 L1 控制按真实 `(block,tx,log)` 依次处理，随后按高度 Expire、按会话顺序 SessionEnd、按 q 的 Espresso。Hub 的 tie_rank 和读者晚收时间均保留为独立坐标。缺项 WAIT 的公共位置仍为原键，补齐后原位重放。

## 4. 跨模块端口与角色隔离

[api.rs](../../prototypes/i1b-runtime/src/m1_smoke/resume_suite/api.rs) 是 Rust 类型名及字段的候选源。大对象的 ref 必须能解析到原始字节。Hub 分派前验证角色、位置、字节等式和释放记录，接收端继续验证自己的前缀。

| 方向 | 数据、状态和完成证据 |
| --- | --- |
| 原生 worker → RS02 | `RegionalResult` 带 (cid,块哈希)、h、实际交付者、Final/正文/物理祖先/原始 Ack 引用。3 个不同 signer 不能形成 4/5 Final。保留证明先到、祖先及执行齐全后的交付两个事件。 |
| RS02 → GFR/RS04/RS05 | `PublisherProgress` 记队列阶段、尝试、结果键与实际位置。`Finalized` 交真实 q/θ、原始 PELG，按具名读者独立形成前缀。`PublicComplete` 带首次完整 q/index、θ 与证明/正文/祖先定位。G 接纳由 GFR 输出。`PublisherPath` 带目标区、共享服务身份、同一提交出口、探针/已恢复队列证据、观察时间及明确撤回。实际送达时间来自事件，独立 Espresso 心跳仅作为排序证据。 |
| GFR → RS03 | 每个 `GCommit(reader,previous,position,before_branch,after_branch,cid,change,replay_ref)` 是一笔已提交事务。Append 仅连续添加并索引原始 G 行。Replace 必须给实际 RESUME 位置、旧/新前缀与 cut 引用，在一笔提交切换选择。旧前缀保留可按历史位置读取，D 独立既决前缀保留。Certifier 只在自己的 GFR 已应用写入 prev cursor 的 Set 所配对的 RESUME 后认证新区首批。 |
| L1/DA → RS03 | `DeliveryInput` 驱动 Batcher/Certifier， L1 reader 收到 `FinalizedL1` 及原始前缀引用。A/B 和三名 signer 的派生状态分别消费具名 `DerivationInput`，只有已收到的 finalized L1、可验证 DA 与各自固定创世/DEP/配置。D 在已接纳而 DA 尚不可读的位置 WAIT。截止块先完整处理实际交易再允许缺批回退。 |
| RS03 → GFR/RS04 | `HistoricalCut` 由对应 reader 的原始历史生成，包含 `ResumePair,ResumeCut,ResumeBasis` 与原始 cut 引用。`DeliveryView` 带自己的 verified L1、D 的实际高度/原生哈希/origin/执行后根、Inbox cursor 与精确写入位置、已对账工作、上界和覆盖到的未来块高、批次/L1/DA 就绪及缺项。未知上界以 absent + missing 传递。治理用当前 N 及区间独立算 H_guard。 |
| RS01/02/03 → RS04 | `GovernanceInput::Signer` 仅含该 signer 当前可证的快照和该次交付坐标，复用 `SignerObservation` 的 sample/lease、L1/Espresso announced/verified、GFR pc、tail/cid、G/G′/D、探测、历史 policy、预算。排序稳定性逐成员保留三次不同观察，由 RS04 查 q/θ 两段推进与 1 秒鲜度。Probe 使用原有认证字节和闭轮。 |
| RS03/04 → 唯一 L1 driver | `TxIntent` 带 lane、action_id、原始已签交易和摘要引用、tx_hash、nonce、请求或任务证据。经持久确认后 Hub 分配 release_seq，转现有 `L1Enqueue`，提供队列/未知/收录回执，并用 `L1Transaction` 单列实际收录/最终化、成功或回滚。RS04 Submit 首次须两名不同成员同 digest 且发送前复查；Reconcile 对账同一交易，必要时重发同一原字节。Force/RESUME 共用唯一未决控制槽，GFR 已应用或确定失败后才释放。 |

RS01 统一 `l1.py` 提供 Anvil 部署及签名端口注册，复用现有 ABI/EIP-712 编码和批次 ServiceConfig。RS03/04 的 Python 端口产持久化的任务/签名/原交易，并返回 Rust 端口需要的引用。串行命令的实际 submit/mine/finalize/read 由同一个 Rust `l1_adapter::Driver` 网关调用。允许同一块含批次和控制，根据实际 tx_index/交易内 log 顺序识别。归档原始 Anvil 区块、交易、收据、RPC logIndex 和规范化位置。持久 outbox 防止丢应答后换 nonce 或换交易。

## 5. RESUME 原子切面和同身份接续

1. 成功收录需同区块哈希、同交易哈希与 tx_index、真实 Authority/Inbox、Set 在 Resume 之前，核对 request/seq、prev cursor、target 和 policy。索引同时保留交易内 log 序号和 RPC 区块级 logIndex。按每个配对 Set 的历史位置执行此前输入，目标低于当前 D 时取已验证的历史目标块与执行后状态。低于等于当前 Inbox cursor 的新控制回滚，记录原交易及失败收据。
2. 每个读者取得覆盖 act 的 Espresso 水位、至少 act−10 秒的 finalized L1 完整控制前缀、该位置的 cut 与历史 Plan 材料，才可提交本次重放。原子提交顺序是 BranchClosed、Resumed、SessionAssigned。缺材料返回 `Wait{reader,next_gfr_position,l1_position,missing}`，本事务的 G、职责、cid 和 pc 保持原值，同键先前已提交的控制保留。无合格 Plan 进入 PENDING。若下一高缺失截止严格早于 act，先对齐再 HALT，无可运行会话；等号在本键 L1 控制全部处理后检测。
3. 允许各 worker 提前预取。Create/Ready/Enter 以该 worker 实收激活和目标 descriptor、cid、历史锚证明及可验证的执行后完整状态为门槛。保留原 pid、公钥、signer index、journal/终态。旧分支所有 cid 关闭，迟到的旧 Prepare/Enter 或消息只按其原效果处理。节点独立 Enter，正式 Build 读取本地有效样本和租约，通过 NotBefore、实际槽和 stop 边界。整首槽错过后从当前合法槽出块并验证 padding。记录签名持久状态及 Grant/Ack。
4. 恢复窗口为 [h′+1,h′+10]。接受合法 h′+10 后走 regular，同一批身份接次一窗口，以实际 h′+10 的完整连接标识及状态为锚；历史选区输入使用前会话初始锚与来源区。观察 h′+1 的普通交易及 4/5 Final、首完整公开、G、Inbox、双 D，并连续核对到下一 regular 首块 h′+11。

## 6. 证据、样本和复现

- 原始流使用 UTF-8 JSONL。公共行 `EventRecord` 有 schema_version、run_id、递增的 seq、producer/recipient、kind、delivery、tie_rank、公共键和位置、本地 sample/lease、原始引用、确认为持久提交的 Ack 引用、outcome 和可选 outcome_ref。原始引用在重投中保持，结果引用按本次交付变化。每次交付记录其因果波。对同一来源的逻辑重投保留 event_id/producer_seq，每次尝试另记 seq。收件人按 `(run_id,recipient,event_id)` 幂等；WAIT 保留未解决位置，补齐的实际输入另记一行。GFR position 序列化使用现有 codec 的 hex。
- 证据包至少保存输入/profile 和角色绑定、命令、candidate/dirty/binary/contract SHA-256、逻辑 run_id、attempt ID、成败/限额、标准输出及墙钟诊断、events/faults、native 帧/Ack、逐读者原始定位、Anvil/DA、切面/旧新 G、批次及签署生命周期、最后可核位置。墙钟单列在 attempt 元数据/诊断，规范化对照仍比较虚拟帧、原始轮次、交易位置和逐高 G/D。封包和报告格式由 RS06/05 按冻结字段定稿。
- [输入样本](../resume-suite/rs01/interface-samples/scenario.synthetic.json) 覆盖 P1 的中途布防与绝对 tick 恢复，材料用独立的真实 SHA-256 绑定形状样本。[顺序样本](../resume-suite/rs01/interface-samples/resume-order.synthetic.json) 展示同块两次切面与一批次、B 读者缺材料和收录/最终化/到达/公共键各列。所有样本仅供接口检查。

从 RS01 工作树运行，`CARGO_HOME` 指向有离线缓存的任务目录，`CARGO_TARGET_DIR` 指向当前任务目录，使用 Rust 1.95.0。构建持宿主单重任务锁。

```sh
flock /tmp/megaroation-poc-heavy.lock cargo build --locked --offline \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --bin m1-smoke
RS01_SAMPLES=poc/docs/resume-suite/rs01/interface-samples
RS01_OUTPUT="$(mktemp -d /tmp/resume-rs01-check.XXXXXX)"
"${CARGO_TARGET_DIR:-poc/prototypes/i1b-runtime/target}/debug/m1-smoke" \
  --resume-suite-check --scenario "$RS01_SAMPLES/scenario.synthetic.json" \
  --input-root "$RS01_SAMPLES" --output "$RS01_OUTPUT/check.json"
cat "$RS01_OUTPUT/check.json"
```

运行阶段的独立验收从同位置 WAIT、同键控制、3→4 个 Enter、过期 lease、整槽遗漏和后继 regular 开始。E2 参考 h68/b32→R2 h69–h78→R0 h79/b42。B1 参考 h70/b33→R2 h71–h80→R0 h81/b43，旧 G 自 h2 起换后缀，两个 D 各自到 h81。同一签名请求分别在早、晚两块收录的对照保留原 signed_origin，并按各自收据计算 act、锚 origin 和首块 origin。所有参考值只用于样本、独立复核及偏差说明。
