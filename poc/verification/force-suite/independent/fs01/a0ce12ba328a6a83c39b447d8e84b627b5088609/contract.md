# Force 专项公共接口 FS01-I v1

2026-11-28，P1 协调修订 r2，待协调者冻结。基线 `64cf3edb88275b9bb62c617c7b5c427471b807b1`，在 FS01-I `e9ecc486263df3ffa029baebfc8227409d1f893a` 上依次消费协调依赖 `6a701b2a1ec5229ccca173b4b3b1ffa08300a859`、`7684f210873117617683c22d6e1dc408c4076ecf`。本合同供 FS02–06 审查和接线；FS04 来源检查点 `d8f3745f1d0e1f72cb36bf75501c1bc5589730bf` 已只读查阅，不代表其接受本接口。FS02/03 组件提交及同候选运行结果仍待后续交付。

## 1. 依据与所有权

| 来源 | 本接口采用的规则 |
| --- | --- |
| [F1 §§1–4](../milestones/Force专项测试规范.md)、[C2 §§2–9、11](../milestones/多签委员会轮换状态机规范.md) | F1 固定 N64、四条轨迹和长跑服务条件。C2 定义可达性、公共进展、逐 signer 守卫、请求持久性与同流重放。窗口以 F1 为准。 |
| [v10 Session §§3–4](../../../formalization_v10/02_session_program_zh_v0_1.md)、[Manager §§3–4](../../../formalization_v10/03_session_manager_zh_v0_1.md)、[GFR §§3–5](../../../formalization_v10/09_finality_rules_zh_v0_1.md)、[Authority §§3.9、3.11–12](../../../formalization_v10/01_l1_authority_zh_v0_1.md) | 各 cid 独立 Enter/Close；有序重放、实际 Tail/锚、历史 Plan、逐高过期检查、连续 G 接纳及独立 D。 |
| Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` 的 DESIGN §3.1；Commonware `2026.10.0` 的 `consensus/src/simplex/mod.rs`、`utils/src/faults.rs` | Notarize/Nullify 观察、Finalization 与完整区块交付分别记录。每区五人取 N3f1 quorum=4，按该区真实有序 signer 注册表验域和 subject。 |
| [批次合同 §§2–7](task-contract-batch-services-v1.md)、[派生合同 §§3–9](task-contract-derivation-v1.md)、[I1b 合同](task-contract-i1b-v1.md) | 复用 BS-FRAME-v1、cursor、既有 native/DEP/执行、GFR position 编码及受控持久化。以下文件布局、故障投递和端口属于 adapter 约定。 |
| [P1 协调决议 §§1–3](../commander/force-suite-20261128/interface-decisions.md) | adapter 明确未广播提案 age<1s、广播前 payload 变化换号重提，以及治理持久快照加既有证据重放引用的最小范围；不修改 F1/v10。 |

输入指纹采用 SHA-256，均为原始文件字节。F1 `7ea69c1ccce973a7e76d342a46a8250104663eb2458403f12f2dc9a823a72246`，C2 `dcc4d9b4180df3aee21b4c43e3c05e085985fd6b258ed9395d37c48c692f9b77`，[时间规范](../milestones/仿真时间参数与恢复窗口规范.md) `7254372888f0c016652335e9b7dc78de813ea43595df30394b249e1fa519b1a7`，长跑日程见 §2。

| Owner | 分配路径（相对 poc/）与出口 |
| --- | --- |
| FS01-I（本次） | `docs/contracts/force-suite-v1.md`、`scenarios/force-suite/{schema.json,evidence-schema.json,examples/*.synthetic.json}`。 |
| FS01-R | `prototypes/i1b-runtime/src/m1_smoke/{hub,mod,profile,public,worker,l1}.rs`、同目录 `force_suite/{mod,config,events,region,evidence,runtime}.rs`、`src/bin/m1-smoke.rs`（相对该 crate）、`scenarios/force-suite/l1.py`。Hub/CLI/driver 由一个 writer 接线。 |
| FS02 / FS03 | 上述 `force_suite/{probe,governance,policy,request}.rs` 与 `scenarios/force-suite/governance_port.py` 属 FS02；`force_suite/{delivery,delivery_source}.rs` 与 `scenarios/force-suite/delivery_port.py` 属 FS03。复用现有组件，需要额外源码路径由协调者另定。 |
| FS04 / FS05 / FS06 | `verification/force-suite/` 的 oracle、独立夹具和 CheckReport 属 FS04；`scenarios/force-suite/{run.py,README.md,profiles/,cases/,validate_inputs.py}` 与 `verification/force-suite/tester/` 属 FS05；`verification/force-suite/replay/` 与专项页面属 FS06。 |

## 2. 配置、时钟与运行身份

[schema.json](../../scenarios/force-suite/schema.json) 的根为组装后的 ScenarioInput。`$defs/SuiteProfile` 是 FS05 的 profile 文件形状。FS05 可以分文件提供 profile 与其余 case 字段，在校验、启动前归档组装输入原文。案例 ID 仅供归档；生产入口不接受预期锚、目标、Force 次数或 oracle 结果。两份 [synthetic 示例](../../scenarios/force-suite/examples/) 只演示形状，零摘要是占位，正式 loader 须拒绝。

所有 `FileRef={path,sha256}` 引用已命名根内的不可变原始字节，读前校验路径、内容和角色。输入相对输入包根，输出相对证据包根。检查重复 JSON 键、未知字段、身份范围和整数溢出。协议计数/非负时间使用 u64，局部钟差/本地读数按原有有符号类型。跨语言以精确整数读写。协议字节沿用原 codec；JSON 和 SHA-256 归档索引不参与 EIP-712、native proof 或 Ethereum tx hash 的计算。

- `run_id` 是开跑前指定的 32 字节逻辑身份。重放同一输入复用原 run_id；归档写 `attempt_id`、文件路径、命令及命名 Grant 边界的 650000 µs 宿主暂停。不得把这些归档字段放进 challenge、签名域、受控帧或排序。同一 run_id 的输入绑定发生冲突则拒绝对照。
- `config_hash` 是归档的 SuiteProfile 原始文件 SHA-256。manifest 还绑定完整 ScenarioInput 字节、registry、public config、policy/history、DEP、workload 与 clock/link 输入。保留底层本有的 configRef、cid、native config hash 和 proof 域；不以文件 hash 代换。
- profile `force-f1-n64-v1` 固定 R0–R2 每区 5 等权成员，`pid=5*region+member`，member=0…4。归档有序注册表与真实公钥、Simplex signer index 映射，治理为 3 名成员取 2。初始 mask 31/31/31，全区行政授权，默认次序 R0/R1/R2，具名历史 policy 可供边界向量使用。
- 时间采用整数微秒。Hub 虚拟 τ、节点 C、Clock sample/lease、RPC 传输、Espresso (q,θ)、公共 GFR key、L1 链 timestamp/position、读者送达、宿主诊断各有来源。L1 上的秒按原 ABI 保存并检查换算。不得以墙钟或晚读时间倒填收录键。Clock 误差 ≤1000，单向 RPC 250；独立 Enter，不设全员屏障。
- L2 槽 `ts(h)=10000000+h*1000000`，L1 槽 2000000，职责 10 高；Expire 30000000、公告 10000000、准备 3000000、stall 3000000、grace 8000000（在途 regular 向量 3000000）。探测轮间隔 1000000、含端点截止 300000、TTL 2300000、poll 100000，Espresso heartbeat 250000。N64、每槽 1 笔治理及 1 笔 1–2 高批次，交付预算 40000000，输入/cursor 齐备后下一笔准备 ≤250000。F1 §3 其他服务上界、C2 freshness/排序守卫沿用原文，对应时间必须从事件测量。
- F1 长跑预检冻结的 [force-long-v1 文件](../../scenarios/force-long-run/seed-20261128.jsonl)，SHA-256 `952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2`，61 行，fault/scheduler/workload 三 seed 分别为 20261128/42/42。其输入头、60 行、固定物理身份全部核对。长跑 DEP≥h2048、L1≥b1024、付款初始余额≥10000，max_events 和证据限额由短跑校准。预留结尾索引/停机记录空间。
- 冻结条件是指定 tick 完成当 tick 因果事件后，或首次某次已提交 G 连续覆盖指定高度后的**整次提交位置**；捕获位置与当时 H。长跑 1800000000 冻结 p*/H*，同一运行排空至 1860000000。两名 D 读者均完成目标前缀可用于短例停止；硬终点不可延长。K4 固定 46000000 结束。期望完成时刻和输出只送 FS04。

## 3. 已交付事件、故障与 RegionPort

`FaultBatch={batch_id,tick_us,operations[]}` 仅交 Hub。初始参与/可达 mask 均为 31；`reachability` 绝对设置探测可达成员，`participation` 独立设置共识传输可参与成员，`production` 与 `publication` 开关分别扣留或开放指定区的生产和发布。开放后仍须验证当期 descriptor/时钟/签名门禁，按当前公共截止判断迟到材料。上述开关都是接口故障；声称进程退出须另有 PID/退出/持久 reload 证据。

`reader_material` 对指定读者和预登记的 (stream,object_key) 暂扣/补齐实际材料；例如 `(l1_control,b8)` 为该块真实控制记录。`service` 只改指定服务可用性（含首批延迟）；`lose_broadcast_reply` 消耗该 lane 下一次已释放广播的应答，交易仍可能收录。同 tick 的所有输入预先合为一批，先完整校验、全量落盘，然后在后续 causal wave 才能送达探测或生产。一个批内两次写同一目标属性则拒绝整批。恢复不重置既有 cid 或日志。

长跑文件每行的物理 mask 同时设置该区可达和共识参与位，按 tick 分组，`batch_id` 为组中最小的 1-based 数据行号（头不计）。原始 60 行各回执一次，双区行绑定同一原子提交。显式 fault_batches 与文件若冲突须在启动前拒绝。逐区排列由独立输入分次投递。稳定去重键 `(run_id,batch_id)`，回执含 tick、原子操作、来源行号、变更前后与提交序号；同键同有序内容返回原回执，异内容 REJECT，均无新效果。

表中调用为固定语义 DTO；其中 Grant/Ack、position、区块、签名与 tx/receipt 沿用原 codec。新增流统一用 UTF-8 JSONL，键名采用下文小写字段名；以 ref 代大对象时落 FileRef，独立读取的位置以 position 原字节 hex 表示。ref 指可解析到指定原始类型和字节的只读引用，持有某条引用不赋予读取其他角色数据的权限。Hub 以现有 Grant 的 tick、causal_wave、tie_rank、event_id 排序并归档实交付顺序。trace 每条为 `{seq,run_id,event_id,source,source_seq,produced_us,delivered_us,recipient,kind,raw_ref,outcome}`。每次交付尝试分配连续的 trace.seq（从 1 起），包括 COMMITTED、WAIT、REJECT、REPLAY。kind 为端口事件名。每个来源仅在产生新的唯一事件时递增 source_seq；重投沿用原 event_id、source_seq 与原内容，本次 trace.seq 另增。接收者按 `(run_id,recipient,event_id)` 幂等，同键异内容拒绝。

| 端口 | 输入、guard 与输出 |
| --- | --- |
| RegionPort.probe | 入 `(region,pid,round,nonce,run_id,config_hash,start_us,close_us,challenge_bytes)`。仅指定身份可回 `(challenge_bytes,pid,signature,received_us)`；无回包等待截止。原样保留认证字节与截止内到达顺序，FS02 验证后计数。先处理 ≤close 的回复再闭轮。 |
| RegionPort.step | 入 `(pid,cid,Grant)`，Create 带 descriptor/anchor/history/状态引用，Ready/Enter/Close 用真实材料。Ack 的分阶段输出保留 `(pid,cid,branch,r,stage,tick_us,subject,raw_ref)`；stage 包含 Ready、Entered、ProofObserved、RegionalDelivered、Closed。Final 先到可观察；完整正文、连续 ancestry、正确执行就绪才可交付。Notarize/Nullify 不作 Final。 |
| 公共读者 | 两名或更多独立 GFR 读者按自己的 L1/Espresso 公布与验证前缀重放。PublicComplete 记录 q_avail、原结果键；GAccepted 记录实际获选 cid、公共键、提交 τ 和完整追加段。仅当前职责首次合格的实体扩展刷新进展。GFR 在同键按控制(tx/log)→Expire→SessionEnd→Espresso 顺序处理。缺已公布材料原位 WAIT，补齐只应用一次。 |
| signer.step | FS02 每次消费 `SignerObservation=(signer_id,delivered_event,clock_sample_and_lease_ref,l1_advertised,l1_verified,espresso_advertised,espresso_verified,replay_pc,tail_ref,branch,cid?,g_head_ref,gprime_head_ref,d_head_ref,q,theta_us,x_begin_us?,x_progress_us?,probe_round_refs,history_policy_ref,submission_budget_ref,missing[])`。tips 带高度、块 hash/前缀引用；观察记录 C2 §5 三次完整 q/θ 历史，行政授权、分支 enabledMask 与实际 floor 的精确历史依据分别可读。probe_round_refs 解出本轮 challenge/响应/收讫/关闭记录。submission_budget_ref 指本人已交付的 §4 预算，缺失为 null 并列入 missing。时间与已知缺口按该 signer 自己的到达流形成，隔离 Hub 真值、其他 signer 私有输入及将来日程。 |
| signer.step 出口 | 返回 `(new_state,decision_log,pending_actions[])`。日志含 observation 引用、reason、候选/order/mask 与签名依据。提案、本人签署及广播前复核各自保存所核的 submission_budget_ref，未知、过期或承诺无法赶上则禁止签署/首次广播。`GovernanceAction=(kind,request_id,control_seq,payload_ref,digest,signer_or_sender,proof_ref)`，kind 为 propose/sign/submit/reconcile；sign 的 proof_ref 为个人签名；仅 submit/reconcile 另有三个必填键 `raw_tx_ref,tx_hash,nonce`，绑定原交易，submit 须 2 名不同成员同 digest。无动作保留 reason 和输入位置；不能由动作直接写 GFR。 |

未广播提案自首次持久化起仅在 `age_us<1000000` 有效，等号及以后到期；重放、续租或重试不重置其原起点。能确认尚未广播时，期限到达或复查失去守卫即持久销记旧提案及其未释放动作，保留签名、原字节和全部预留 requestId/controlSeq；再次满足守卫的提案使用高于此前全部已预留及链上已接纳相应序号的新 requestId/controlSeq。广播前候选变化若使规范 payload 的任何字段改变（包括候选纯扩张导致完整 mask 改变），同样弃旧并用新号重提，不原位修改已签字节，不混入旧签名。仅当 payload 未变且全部守卫仍成立时才可沿用。已经广播或不能证明尚未广播时，不因 age、候选变化或恢复而释放槽位、改名单或换 hash；保持原 raw tx/hash 对账或原样重发，激活仍按实际 Tail/history/Ref 处理。

native-15 使用 15 个固定身份的常驻原生进程。region-model 用相同端口及下游验证，单独封存标记；模型签名 fixture 与原生 Final 原始帧必须可辨。四份 ping 不生成 Ready/Enter/Final。Force 须有覆盖 act 的 Espresso watermark 及完整 finalized L1 前缀，按实际 Tail/锚及历史 policy 安装（同 branch 跨 regular 可有效，stale branch 或 HALT 为 NOOP），以新职责首个合格实体块进 G 记录生产恢复。

## 4. 已提交 G、统一 L1 与独立 D

| 调用 | 返回/可核验的原始证据 |
| --- | --- |
| CommittedGSource.read(gpos,first,last,cursor_written_at,required_resume?) | 复用 `batch-services::source::SourceQuery`。gpos 为 `poc_viewer_gfr::encode_position` 原字节，JSON 用小写无前缀 hex；用对应 decode/compare 校验，拒绝自造键。返回同一不可变已提交位置的配置、控制覆盖及已处理的具体恢复位置、真实父 ExecutionState/native parent、DEP、[first,last] 连续行。`(height,physical或padding,实体来源/物理祖先引用,VirtualBlock原文,metadata/origin,dep_ref,native_parent_hash,native_hash,pre_root,post_root,state_ref,Kept,accept_seq,key_us,accepted_us)`。padding 无普通交易，照常 Apply DEP。支持同一 gpos 逐次取不同子区间。不可读/缺数据 WAIT，已知矛盾、乱序/越界 REJECT，不偷读未来 head。 |
| l1.submission_budget(signer_id) | 唯一 driver 只读返回并由 Hub 分别交付 `(as_of_tick_us,broadcast_by_us,inclusion_min_s,inclusion_max_s,valid_until_us,commitment_ref)` 或 WAIT。commitment_ref 解析为该治理 lane 的服务/队列收录承诺及适用条件，无私队列或故障真值。须在有效区间 `[as_of_tick_us,valid_until_us)` 内、能于 broadcast_by_us 前或当刻广播，且已核 inclusion_min_s≤inclusion_max_s。按 L1 timestamp 的整数秒 checked 换算 `a_max_us=(inclusion_max_s+10)*1000000`，检验 F1 §3 严格期限。 |
| governance_port / delivery_port → l1.enqueue | FS01 的唯一 Anvil 手动出块 driver 接收 `(lane,action_id,raw_tx_ref,tx_hash,nonce,request_or_job_ref,release_seq)`，返回持久单调 queue_seq 及原 hash 的排队/未知/已收录状态。相同动作或原 tx 幂等；冲突拒绝。治理/批次端口各自准备领域字节。driver 按 release_seq 和 Ack 内 effect 次序分配 queue_seq，按 queue_seq 及 nonce 有效性排队，每 2s 槽独立保留两 lane 容量；同块允许两笔。只由 driver 出块并分发实际 `(block_hash,number,timestamp,tx_index,log_index,receipt_ref)`。log_index 是过滤前枚举该 tx 整份 receipt 的序号，RPC 全块 logIndex 另记。header、完整覆盖及扫描位置分列，普通收录、规范 finalized、每名读者可读分开交付。 |
| DeliveryEvent → 证据/监测 | `(event_id,stage,tick_us,reader?,first,last,raw_ref)`。G_COMMITTED 关联精确 gpos、key 和各行；INCLUDED/FINALIZED/READER_VISIBLE 各自关联真实 block/tx/log 与收据；DA_READ 关联 commitment/原始帧；D_EXECUTED 关联读者、父块、DEP、Kept、post_root/native_hash。每阶段单独发，不从一个成功计数补写。G′ 是已接纳 Inbox 记录的投影。 |
| D.step(reader,finalized_l1_prefix,inbox_records,da_objects,config,dep) | 两名读者各自保持 cursor、父 native 状态和持久历史，由完整 L1/Inbox/DA 输入重执行。执行端无 G/G′ 快照、期望块、G head 或 checker 访问能力。比较器事后比对 G 与两份 D。已接纳但缺 DA 原位 WAIT；确无合格批次且窗口完整才按父 origin+64 回退，末块先处理有效收录，再处理块末。 |

Batcher/Certifier 各验自己的 finalized cursor、真实父状态与连续区间，FIFO 积压≥2 发两高，仅一高发一高。原始事件足以复算 A(t)/S(t)、G→inclusion→finalized→reader→D 及批次自身 origin 界。N64 的 126s 充分预算和 40s 服务承诺均不改逐高原生截止。广播应答丢失、restart 或普通 inclusion 不能跳过 finalized cursor 或重签新控制。

## 5. 快照、EvidenceBundle 与错误

所有协议输出先将新状态、签名门禁、待释放动作及其稳定 ID 一起持久化，再由 Hub 校验对应 Ack 的 run/identity/incarnation、step/event、grant/ack hash、journal seq/state hash 后释放。丢 Ack 只对账原动作。Close 终止指定本地 cid；GFR BranchClosed 才关闭该旧分支全部准备/运行/暂停 cid。检测 ClockUnsafe（含 tick_us≥lease_end_tick_us）须先持久终止该副本的当前 cid，禁止其新 BFT 签名及不安全 Enter。其他副本独立检查自己的钟。该治理 signer 的 lease 失效时停止新治理签名；安全 driver 可对账已持久的原交易。时钟恢复后仅可参加后续合法 cid。已有签名仍可后续组装，已提交输出可幂等对账。新 cid 须基于实际 descriptor/anchor 重新 Ready/Enter。reload 须恢复所有旧 terminal、已签 subject/历史及输出去重索引，不得为新职责删除旧 journal。

[evidence-schema.json](../../scenarios/force-suite/evidence-schema.json) 的根为 EvidenceBundle。manifest 绑定精确候选/dirty、实际 binary 集/工具链/lock、合同与 FS04 独立预期、两 schema、profile/case 原字节、三个 seed、backend、命令、资源上限、首末交付尝试的 EventPoint、归档 attempt 与命名暂停。原始流缺失以 null 保留缺口，禁止推定零事件。完成的空流须封存可读的空记录文件；正式候选须 clean 且 hash 全部可解析并验证。

- streams 各指向原文件或归档索引（UTF-8 JSON 的 FileRef 数组，顺序固定）。trace 含全部实交付事件及 outcome；frames 为 Grant/Ack 原字节；fault_receipts 供诊断。identity_journals 按 15 身份/cid 保存 Clock、Ready、签名、terminal；probe_rounds、signer_decisions、public_bytes、L1 原交易/收据、DA/frames、G/G′/D 行保留完整来源。输入和对照的 binary、工具链集也用同一索引语义。每行依 seq/原始位置回到对应原文。
- Snapshot v1 明确 `scope=governance-replay`：仅要求完整治理持久快照，绑定 run_id、config_hash 和治理已持久处理到的 through（EventPoint.seq 指定 COMMITTED trace 行，tick_us 等于该行 delivered_us，event_sha256 是含末尾单个 LF 的整行原始 UTF-8 字节 SHA-256）。components.governance 记录 codec 版本、轮次/探测、各 signer 自己的前缀/pc/进度/历史 policy、日志序号、全部预留号/签名/在途原交易、逐高 G′ 及恢复跟踪。必需的 region_journals、public_readers 是既有逐身份 journal 和公共日志/读者重放位置的证据引用；可选 hub、l1、delivery_readers 仅引用实际已有证据或重放位置，各自保留类型/版本/覆盖范围，不承诺它们具有在线快照或 restore。另由 streams.trace 提供同一已交付事件流。治理快照错 run/config/seq/hash、状态不完整或必需引用缺失时拒绝采用。无需其他组件在同一切面原子封存，不把新增 Hub/native engine/Anvil/DA/D 在线 snapshot/restore 设为本 PoC 前置；已有 terminal/签名/journal 状态仍须保留，必测实际触达的持久边界仍须验证。
- 治理离线重放从创世或完整治理快照的 through.seq+1，按原顺序消费各 signer 实际收到的同一事件流，保留相关 WAIT/REJECT/REPLAY 和其原位置；比较 C2 §11 的轮次/可达、最后合格进展键、逐高 G′、request/digest/raw tx、历史 policy 和恢复首块。使用既有 journal、公共日志、交付证据及其位置核对输入，输出只与记录的决定/动作比对，不重新向网络或 L1 释放，不据此声称整个运行系统已恢复。冻结目标仍另存 EventPoint、gpos、H*、完整前缀记录引用。输入 bundle 首先以 check_report=null 封存；FS04 核验该原件，最终索引链接其未改字节和不透明报告的 FileRef。报告的语义、schema 与判定归 FS04。
- 无效版本、重复键异内容、域/签名/对象矛盾、synthetic 混入正式输入或后端混标为 REJECT；尚缺合法前缀、初始时钟样本或其他必需输入时原位 WAIT；已检测到 ClockUnsafe 必须执行上文 terminal 守卫。资源触界持久记录最后提交位置、未完成工作与 RESOURCE_LIMIT，保全既有证据。明确违例或服务承诺超界优先 FAIL；否则必要证据/前提/覆盖缺失及资源中断为 INCONCLUSIVE，列明范围。生产进程不作 PASS 判定。

## 6. 接口验收用例

| 输入 / 前置 | 可观测结果 |
| --- | --- |
| 同 tick 两区变更，重放同键同内容/异内容 | 一次原子提交，逐行可对账；同内容返回原回执，异内容零效果。各 signer 首次得知变化来自各自的实际探测/公共交付。 |
| 4 份及时 ping 但停产；3 份及时 ping 仍有完整新实体 | 同一入口分别形成 ONLINE 与生产停滞、探测不足与生产进展。第 4 份恰在截止计入，迟 1 µs 不计；3/4 distinct Final signer、错域/重复、proof 先到再补 body/祖先分辨验证、完整交付和 G 接纳。 |
| 关闭有 pending work 的 cid 后 reload、重投旧 Grant，再安装另一合法 cid | 旧身份/签名/terminal 可审计，旧实例无新签名，新 cid 独立 Ready/Enter。四名同 cid 须独立在首槽前至少 1000 µs Enter；按共同参与区间实测 view 同步的 399000 µs 余量。 |
| 一名公共读者缺控制，随后补齐；两签者前缀错开 | 慢读者原位 WAIT，补齐后相同位置两读者一致；仅一人具备材料不广播。对 h2 的 42s 截止，仅将预算最迟收录从 24s 换成 26s，完成上界从 40.75s 变为 42.75s，后者不得签。两人同合法 payload、广播前守卫仍满足才可受控释放。 |
| 未广播提案 age=999999/1000000/1000001 µs；广播前 mask 纯扩张或其他 payload 变化；广播后/结果未知时同样变化 | 有效/到期/到期；已知未广播的旧提案和动作作废，审计保留，新号重新通过守卫；仅 payload 未变且守卫成立可沿用。已广播/未知始终对账原交易，不生成第二条控制。 |
| 治理快照加既有 journal/公共/事件引用；不提供 Hub/native/Anvil/DA/D 在线状态 | 可做 C2 §11 的治理创世/快照离线重放比较；不要求跨组件原子快照，不声称已验证在线恢复。缺真实治理状态或必需重放输入仍拒绝采用/等待材料，不清旧 terminal/签名。 |
| 同块控制和批次，含 padding；DA 迟于原生末块 | 保留实际 tx/log 顺序和三个收据时刻；按精确 gpos 读真实父状态，已接纳缺 DA 时两名 D 各自等待，补齐后连续重执行。 |
| 小上限或 hash/身份错误，及相同输入 650ms 对照 | 区分 RESOURCE_LIMIT、WAIT 和 REJECT；失败目录保留。暂停不改 run_id、任何协议字节或虚拟顺序。两种后端分别报告。 |

待决仅为协调者接受本稿与独立审查后登记合同 SHA/hash。FS04 来源检查点仅只读消费，字段映射/报告及本接口接受仍由 FS04 后续复核；FS02/03 后续交付组件 SHA。端口实现、R01–R08 执行、K1–K4 和长跑在对应候选另验，本次不进入 FS01-R。
