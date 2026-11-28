# G1 v1 · 从 ScenarioInput 运行统一入口并封存首份 K4 证据

2026-11-28。接线起点 `a17c70a66aaa67babf687ee60f948645dc118128`，协调决定 `685dedfcc9897a532c854c81f6745372930c0bb9:poc/docs/commander/force-suite-20261128/integration-next.md`。共用接口与两份 schema 固定于 `a0ce12ba`，[A0 §§2–6](../../contracts/force-suite-v1.md) SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。故障、期限、服务与停止条件取 [F1 §§1–4](../../milestones/Force专项测试规范.md)，探测、选区、签名及回放取 [C2 §§3–9、11](../../milestones/多签委员会轮换状态机规范.md)。v10 GFR §§3–5 决定公开生效与实际锚，Regional BFT `691cfc14` DESIGN §3.1 / Commonware 2026.10.0 Simplex 决定区域签名与证书语义。下述 CLI、归档和端口调用属于适配层。

**版本与所有权。** 复用 R1 `899e7698` 与 R2a `aac7c167`。FS02 取受验 `adf96aa6`、API/交接 `51510f5e`；FS03 取 `264da637` 加 `a952925f`；FS04 消费者 `8a4d18f7`；FS05 loader/cases `88478558`。FS01 单 writer 负责 A0 §1 中 `poc/prototypes/i1b-runtime/src/{m1_smoke,bin/m1-smoke.rs}` 下的 Hub、worker、profile、public、L1、模块登记及 FS01 私有接线/证据文件，和 `poc/scenarios/force-suite/l1.py`。临时获准的 FS05 路径仅 `poc/scenarios/force-suite/{run,validate_inputs}.py` 的真实 CLI/材料薄绑定。FS02/03 模块及 Python port 只读；需要改组件时提交实际输入、最早失败位置和所需路径给原 owner/协调者。A0、schema、case/profile 模板和链 ABI 不在本合同写入范围。

## 唯一运行入口与材料

FS05 严格模式于新 attempt 中重算所有绑定，运行实际核验过 SHA-256 的同一 `m1-smoke`。命令工作目录为 attempt，路径相对该目录，`runtime` 必须是新目录。

```sh
m1-smoke --force-suite --scenario inputs/scenario.json --input-root inputs/package --output runtime
```

1. 先由 FS01 按已配置的域和 seed 导出六份实际消费的材料：有序 15 身份注册表/公钥/原生 signer 对应，public config 与 genesis 的可验证依据，初始行政授权与分支 policy/history 引用，原始 DEP，实际普通交易 workload/付款初态，时钟/链路、探测与各读者交付配置。保留原有 PoC 域 codec 和 configRef；后续链上历史随实际公开记录形成。导出角色文件后从原字节计算 FileRef，生成本次绑定后的 profile 原文，再由 FS05 组装 ScenarioInput。模板、case、最终 profile 和组装字节分别存档。
2. 保留 FS05 的重复键、schema、路径/字节摘要、schedule、资源、候选/binary 和配对检查。实际运行拒绝 zero digest、synthetic、角色不符与缺失文件；runtime 按角色解码并核对与启动的身份、公开配置、工作负载、服务和后端一致。不能解析的真实材料报告具体缺项。结构预检独立保留，只有启动真实 binary 并取得运行产物才标记执行。
3. run_id、三个 seed、`config_hash=SHA256(profile原文)` 和实际 backend 贯穿全链路。默认 K4 profile 指定 native-15，运行 15 个固定身份原生 worker。case_id 仅归档；改 label 不改变协议行为。F1 输出值只进入独立比较。每个 FaultBatch 按固定 tick 与物理属性一次原子提交，按 A0 去重，下一 causal wave 才能交付结果。reachability、participation、production、publication 各自生效，不移故障目标，不把接口故障写作进程退出。

## 每个事件的 guard 与输出

| 真实触发 | guard、调用及证据 |
| --- | --- |
| 探测与逐 signer 读取 | Hub 用 FS02 `probe::challenge` 向每个固定身份发挑战，由该身份用注册 Ed25519 key 签答。按实到顺序保留原字节，≤close 的有效 distinct 回复先计入；各 signer 分别收到归档的 report 后调用 `probe_event`。两名或以上独立公共 GFR 读者各自重放；每个 signer 的 `SignerObservation/Observed` 只解其已交付并验证的 L1/Espresso、GFR pc/Tail、历史 policy、Clock sample/lease、G/G′/D 及预算 refs。缺输入 WAIT，收到补件后原位重放。故障回执、未来脚本和全局 head 不进入决策。 |
| 决策与交易 | FS02 `State::reduce` 调用同一 step；实测当前职责合格实体进展、ONLINE、到期与严格预算。唯一 L1 driver 给各 signer 当前 lane 的收录承诺。桥接真实 GovernancePort/Authority 域，三人中两名不同成员独立核同一 payload/digest 并签名；初次广播前复核预算/期限。审批状态、个人签名、pending 动作/ID、原 tx/hash/nonce 先持久，再校验绑定的 Grant/Ack 释放。已广播或结果未知只对账原交易。 |
| 统一 L1 | 治理与批次均由唯一 Anvil 手动出块驱动接收 `L1Enqueue`，按 release_seq、Ack 内顺序分配持久 queue_seq，保留两 lane 容量、实际 nonce/原始交易。按实际 receipt 回送 inclusion、canonical finalized、每个读者可见时刻和真实 block/tx/log 位置；同块两 lane 可共存，tx 内 log 用完整收据中过滤前序号。 |
| 区域与公共控制 | 由实际已 finalized 的 L1 覆盖和 Espresso watermark 推进 GFR。同键按控制→Expire→SessionEnd→Espresso，在实际 Tail、G anchor 与历史 Plan 上得出 BranchClosed/Assign/NOOP；新职责按 descriptor/anchor 在实际成员独立 Ready/Enter，复用 R2a 连续 cid 与既有 terminal/签名门禁。4/5 原生 Final 须验域与 subject；进展票、Final proof、含正文/连续祖先的有效区域交付、G 接纳分别落证。新区首个合格实体进入 G 才计生产恢复。 |
| 已提交 G → FIFO → 双 D | 每次实际 GFR commit 向 Batcher、Certifier 两个 `CommittedGSource::capture` 分别交可见 ChainView、coverage/resumes、逐行原证据/实到时间；保留精确 encode_position(pc)、G 行、实体来源/祖先、padding、真实父/后状态。两者各验自己的 finalized cursor，以同一冻结 job gpos 调 `Delivery::prepare`，连续 FIFO 积压≥2 取两高，否则一高。Ack 后 `released` 入 batch lane；用原收据分别 `observe_inclusion/observe_finality`，只用完整 finalized prefix 对账。K1/K2 首批延迟由外部服务/队列输入控制。 |
| 双 D 与 G′ | 两个 `DeliveryReader` 各自只收本读者 finalized L1/Inbox、实际 DA 原帧、config 和 DEP，`receive_block/offer_da/step` 逐高从自身父状态重执行。已接纳缺 DA 保持 WAIT；窗口完整方按 N64 与父 origin 回退。G′ 只投影接纳的 Inbox；G、G′ 与双 D 分别保存来源、逐高 hash/root/DEP/Kept 及阶段时间，再作比较。禁止向 D 注入 G、目标块或 checker 答案。 |

## 首份 bundle 与 K4 开发判据

K4 用冻结 6 个 FaultBatch、46 s 硬终点。F1 §1 的下表时刻均为核对用预期；保留实测首个偏差的 event_id、前置输入、公共位置和收据，禁止据预期补行或移动事件。

| 检查点 | 核对独立事实 |
| --- | --- |
| 11.250 s 后 A/B/C 低于门槛；B 13.800 s 三人，14.800 s 恢复第四人 | 先见停滞、NO_TARGET 且零治理交易。直至实际第四份及时认证与两 signer 材料到齐方可签发；预期 15.310 s ONLINE、15.320 s 齐备、15.340 s 广播，b8/t16 收录 mask=2。 |
| 16.250 s B 掉线；18.800 s C 恢复 | 保留先前广播的原名单、hash 与 nonce，仍按实际公开控制处理。预期 26.001 s 激活指向 B，记录新职责与当时实际锚；30.280 s 无首实体进 G 时恢复仍待观察。 |
| B 停滞、C 可用；A/B 43.800 s 恢复 | 预期 33.011 s 的最早新收录 b17/t34 已使最迟激活加 6.75 s 赶不上 h2 的 42 s 严格截止，WINDOW_BUDGET，零第二笔 Force。预期 42.001 s 公开 HALT，至 46 s 持续记心跳、零治理唤醒；不要求 RESUME。 |

首份真实记录即封存 A0 EvidenceBundle（`provenance=recorded, check_report=null`）交 FS04。manifest 绑定实际候选/dirty、命令、所有执行 binary/toolchain/lock、期望/两 schema、输入原文、后端/seed/资源和首末实际交付 EventPoint。每个流给出可解析 FileRef，含全部实交付尝试（含 WAIT/REJECT/REPLAY）、原 Grant/Ack/身份 journal、探针/签名、公共重放位置、治理快照、链收据、DA 与逐高 G/Inbox/双 D；尚无采集能力记 null，完整且无事件用实际空文件。资源停止保留原目录、最后提交位置及未完成工作。

FS04 在证据根外运行 `check.py BUNDLE --report NEW_REPORT --candidate SHA`。保留原件和报告引用；未解码的原生 proof/frames、治理重放或前缀等按缺口列 INCONCLUSIVE，已见违例优先报告 FAIL。生产端不判 PASS。正式矩阵、同 clean SHA/binary 的 K1–K4、K2 命名 Grant 的 650 ms 对照及后续长跑另验。待集成候选确定具体材料生成命令、全部 binary 哈希、实跑输出路径与首份报告。
