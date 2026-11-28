# Force 专项测试集：功能拆分与后续聊天交付总览

版本 FS-PLAN-1，2026-11-28。本文交付的是实施拆分与聊天提示词，**不代表新专项已实现或通过**。本轮只新增本目录文档，没有运行 K1–K4 或长跑。

核心原则：**实现一套程序，以多份输入验证它。** K1–K4、节点掩码穷举、状态转移向量、种子长跑共用地区接口、探测、治理、GFR、批次和派生逻辑。案例文件只描述参数、外部输入、故障、读者延迟和结束条件。生产代码不得按 `case_id == K2` 等条件决定选区、发送 Force、拼装 G 或输出预期结果。

## 1. 阅读依据与当前基线

本次在 `/mnt/reth/jy/megaroation_poc` 阅读和定位，代码 HEAD 为 `549e98f8123d6809b66761c55eda95713cecb753`；Regional BFT gitlink 为 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware 固定 `2026.10.0`。没有修改子模块。

主要依据按职责使用：

1. [Force 专项 F1](../Force专项测试规范.md)：本次范围、K1–K4、快速覆盖、N64 参数、长跑与通过条件。
2. [委员会状态机 C2](../多签委员会轮换状态机规范.md) §§2–8：认证探测、公共进展、历史授权、同 payload 多签、请求持久性和优先级。
3. [时间规范](../仿真时间参数与恢复窗口规范.md)、[逐例时间线](../逐例时间线-Force与RESUME.md)：原生父 origin 截止和历史 F 编号背景；其中 N28/T2 不覆盖 F1 的 N64 选择。
4. [v2](../../../../formalization_v10/poc_design_zh_v2.md)、[GFR](../../../../formalization_v10/09_finality_rules_zh_v0_1.md)、[Authority](../../../../formalization_v10/01_l1_authority_zh_v0_1.md)、[Manager](../../../../formalization_v10/03_session_manager_zh_v0_1.md)、[Session Program](../../../../formalization_v10/02_session_program_zh_v0_1.md)、[流程与参数](../../../../formalization_v10/10_pipelines_zh_v0_1.md)：协议和受控执行边界。
5. [M2 合同](../M2-healthy-force-task-contract-zh.md)、[M3 合同](../M3-auto-force-task-contract-zh.md)、[批次合同](../../contracts/task-contract-batch-services-v1.md)、[派生合同](../../contracts/task-contract-derivation-v1.md)：复用组件及旧验收范围。

本次读取时 F1、C2、时间规范、逐例时间线、实验清单及 `poc/scenarios/force-long-run/` 是工作区已有未跟踪输入，不在上述 HEAD 中。**后续仅从该 HEAD 创建 worktree 会缺这些材料。** 派发前由协调者单独保存所需规范/日程及本目录为可审查的文档基线提交，记录完整 SHA；不得顺带纳入无关修改。若暂时只能按文件交付，须显式归档内容与 hash，并在功能 worktree 建立相同输入基线后再编码。

本轮来源指纹（SHA-256）：

| 输入 | 指纹 |
| --- | --- |
| F1 `Force专项测试规范.md` | `7ea69c1ccce973a7e76d342a46a8250104663eb2458403f12f2dc9a823a72246` |
| C2 `多签委员会轮换状态机规范.md` | `dcc4d9b4180df3aee21b4c43e3c05e085985fd6b258ed9395d37c48c692f9b77` |
| `仿真时间参数与恢复窗口规范.md` | `7254372888f0c016652335e9b7dc78de813ea43595df30394b249e1fa519b1a7` |
| `force-long-run/make_schedule.py` | `6fb9c8bae4a78e832ddccff3df3ca3b8f97dc85d088bcdcb46bb336cba5279c5` |
| `force-long-run/seed-20261128.jsonl` | `952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2` |

### 已有能力与真实缺口

以下是本次源码/合同定位，不是对旧实验的重新运行。

| 能力 | 已有位置与可复用内容 | 本专项需要补齐 |
| --- | --- | --- |
| 原生运行与生命周期 | `poc/prototypes/i1b-runtime/src/m1_smoke/{hub,worker,profile,public}.rs`，15-worker、Clock、Grant/Ack、真实 Final、发布和 GFR | worker 当前启动后固定一份 Launch/Resolved/Replica/StepJournal；需同身份跨多个 cid，故障恢复不清 terminal/签名历史；地区掩码事件不能继续等同于固定杀 R0 |
| Force/GFR/Manager | `poc/crates/viewer-gfr/`、`session-manager/`、M2 向量 | 扩展并复验实际 Tail、PENDING、多个窗口与反复 Force；已有规则正确时直接复用，不另建 Force reducer |
| 自动治理与多签 | `m1_smoke/governance.rs`、`poc/contracts/src/CommitteeControlAuthority.sol`、M3 L1 向量 | 旧 `STALL=2s`，旧 mask 清掉当前区；没有 C2 的认证逐身份探测及恢复重新纳入。改为命名新 profile 的 3s 与动态候选，不改写旧 M3 结果 |
| 历史选区 | `poc/crates/authorization/src/history.rs`，`RegionalPolicy/ActivePolicy/HistoricalPlan`，M3 plan-vectors | 已有真实 policy/order/history 基础，补行政授权与临时排除的来源区分。不得退回 `(β+r)%3` 猜 Force 目标 |
| L1、批次与 D | `poc/crates/{l1-adapter,batch-services,derivation}/`、`m1_smoke/m4.rs` | 已有真实收据、DA、cursor、独立 D；当前 M4 是有界单高度编排，需连续 FIFO、每批 1–2 高、N64 和逐高期限/前缀验证。`DerivationConfig` 本已支持窗口参数，无需重造窗口算法 |
| 运行入口与日程 | `poc/scenarios/m3-auto-force/run.py`、`m1_smoke/mod.rs`、`hub.rs` | 旧入口固定 seed 42/场景枚举，M3 截止 60s，Hub `MAX_EVENTS=100_000`；缺统一配置读入、1860s 运行和资源校准。已存在的长跑生成器与日程保留 |
| 独立检查与页面 | `poc/verification/m{2,3}-*/`、`m3-auto-force-replay/`、`poc/web/m1-gfr-replay/auto-force.*` | 复用密码/收据核验经验；新 checker 需支持多控制、穷举、长跑全前缀和覆盖判定。旧页面封存单条 AF01，需任意新 bundle 的共用视图 |

### 本次 profile 决议

- 本专项命名 `force-f1-n64-v1`：3×5 固定等权身份，区域 Final 4/5，治理 2/3，10-height，`ts(h)=10+h` 秒、L1 间隔 2s、`W_exp=30s`、`M_a=10s`、`T_init=3s`、停滞 3s、正常 grace=8s，K3 grace=3s。
- 原生 sequencing window 为 **64 个 L1 块**，`T_batch=40s`。`W_seq=126s` 是 F1 的保守预算值；实际合法性仍逐高按父 origin、批次 origin、真实 inclusion 和块内顺序计算。40s 不是 `ts(h)+40s` 的新 D 回退规则。
- 用 M3 已有历史 policy/order 和真实 2/3 Authority，C2 明确增加行政授权/临时故障排除的区分。v2 的最初单一 M、固定公式和旧 N28/T2 作为历史 profile 保留。
- 本专项验证 Force；K4 正确 HALT 后零 Force、零自动唤醒，不实现新的 RESUME 功能。旧 M4/M5 只做受影响回归。
- 地区接口把可达性与生产分开。保留 15 个注册身份、连续 journal 和同身份跨 cid。集成默认复用已有 15 进程原生 adapter；快速层可采用明确标记的 `region-model` 后端。模型结果须经过相同下游证明/正文/祖先/执行校验，并记录证据来源，不能标成 native engine 输出。每次运行封存后端类型；模型通过与原生联调通过分别报告。原生内部 Byzantine 容错和完整恢复 R1–R18 不扩大为本专项前置。

## 2. 六个可独立交付的功能

| 功能与提示词 | 共用逻辑和终点 | 主要依赖 |
| --- | --- | --- |
| [FS01 共用运行时与地区故障接口](FS01-共用运行时与地区故障接口.md) | 配置/事件/证据接口先冻结；唯一 Hub 接线、同身份多 cid、地区掩码、持续日志及限界；完成运行基础联调 | 文档基线；其他组件真实接线在后续集成阶段接入 |
| [FS02 地区探测与自动治理](FS02-地区探测与自动治理.md) | C2 探测、进展、候选、PENDING恢复、历史 policy、2/3 请求持久性；同一治理实现处理所有 case | FS01 接口；真实集成需 FS01 runtime |
| [FS03 N64 连续交付与独立 D](FS03-N64连续交付与独立D.md) | FIFO 批次、DA/认证、真实 Inbox、两名 D 读者、逐高服务/期限数据 | FS01 G 提交/端口接口；无需等待完整 FS02 |
| [FS04 独立 oracle 与覆盖检查器](FS04-独立oracle与覆盖检查器.md) | 来源先行的独立预期、32768/64 快速矩阵、边界向量、E2E/长跑 checker 与防篡改 | 可立即准备；执行需相应组件及证据 schema |
| [FS05 统一运行器与案例语料](FS05-统一运行器与案例语料.md) | 一个入口加载 K1–K4/长跑；日程校验、同版本批量运行、资源校准、650ms 重放、manifest | FS01 接口先做 runner；正式运行等 FS01–04 集成复核 |
| [FS06 Force 证据可视化](FS06-Force证据可视化.md) | 一个数据驱动回放页加载任意 bundle，展示故障/观察/控制/生产/交付与失败证据 | FS01/04/05 数据接口；可先做标明样本的数据联调 |

不是六套 Force 实现。FS02 唯一拥有治理规则，FS01 复用唯一 GFR/Manager，FS03 唯一负责连续交付；FS04 是独立判定者，FS05 只编排输入，FS06 只呈现证据。

## 3. 先冻结的跨功能合同

下列是本拆分采用的接口责任，**字段编码/函数签名由 FS01 先形成 `poc/docs/contracts/force-suite-v1.md`，交协调者冻结后编码**。此文不虚构已存在的新入口或 schema。

| 接口 | 提供方 → 消费方 | 必须包含/隔离 |
| --- | --- | --- |
| `SuiteProfile` / `ScenarioInput` | FS01 定义，FS05 供输入 | profile/schema、backend、身份/配置/hash、三个独立 seed、整数微秒、稳定逻辑run_id、服务预算、故障/读者/发布事件、停止/冻结/排空条件。归档attempt_id与墙钟暂停变体单列，不能改变协议challenge/签名输入。期望输出只给checker，不送生产逻辑 |
| `RegionPort` / `FaultBatch` | FS01 → FS02/Hub | `(region,pid)` 挑战/认证回复，独立生产控制、Ready/Enter/Final/Delivered。物理故障真值仅 Hub 与诊断可见，不给 signer；同 tick 多区故障原子投递 |
| `SignerObservation` / `GovernanceAction` | FS01 公共交付 → FS02 → FS01 受控出口 | 每名 signer 自己的已公布/已验证前缀、GFR pc、q/θ、Clock/lease、认证探测与授权依据；动作携 request/digest/raw tx 引用，无直接 `force()` 改状态 |
| `CommittedGSource` / `DeliveryEvent` | FS01 → FS03 → FS04/06 | 精确 gpos 的不可变已提交快照；含 padding 的连续区间、真实父状态/native hash；收录/finalized/可读/执行时间分列。D 的执行输入不含 G head |
| `EvidenceBundle` | FS01/02/03/05 → FS04 → FS06 | manifest、原始 trace/frames、公共字节/交易/收据、逐身份 journal、探测日志、逐 signer 决策、G/G′/D、p*、checker 报告及其输入 hash |
| `CheckReport` | FS04 → FS05/06 | 每条断言的来源、前提、输入位置、期望/实际、判定、首次差异；正确性、服务承诺、覆盖、证据完整性分列，汇总状态可审查 |

共享文件单一 owner：FS01 拥有 runtime `hub.rs/mod.rs/profile.rs/public.rs/worker.rs/l1.rs`、CLI、共享schema及 `poc/scenarios/force-suite/l1.py` 统一端口接线；FS02/03 分别提供 `governance_port.py`/`delivery_port.py` 和独立模块API，不同时改Hub或driver。跨功能的 `poc/crates/types/`、`poc/proto/`、Cargo manifest/lock、核心执行和合约 ABI 由协调者决议，指定一个 writer 串行修改。FS03 如需 L1 adapter 数据通道变更，也先列精确路径由协调者分配；不能与 FS02 抢改 ABI。

## 4. 覆盖归属：case 是数据，feature 是能力

| 覆盖 | 输入/编排 owner | 共用被测能力 | 独立判定 owner |
| --- | --- | --- | --- |
| K1：备用区故障零误切、下任 B 真停滞一次 Force→C | FS05 | FS01/02/03 | FS04；FS06 展示职责重置计时 |
| K2：两次停产、恢复 A 由后续控制重新纳入、原哈希重试、650ms 对照 | FS05 | FS01/02/03 | FS04；FS06 展示可达/授权/policy/获选四列 |
| K3：在途 regular、实际 h14 锚/B 来源→C、慢读者 WAIT | FS05 | FS01/02/03 | FS04；FS06 展示签署与激活的来源变化 |
| K4：NO_TARGET→目标掉线→预算不足拒第二笔→HALT | FS05 | FS01/02 | FS04；FS06 展示 APPLIED 与未恢复生产 |
| 32768 组具体身份掩码、地区标签置换 | FS04 快速夹具 | 同一 FS02 step/RegionPort；不重写 selector | FS04 独立 popcount/order oracle |
| 8×8=64 有向地区状态转移、同时/逐区排列 | FS04 快速夹具 | 同一 FS02 状态机及 FS01 投递语义 | FS04；UNKNOWN/TTL 另列边界向量 |
| 原 F01–F17 剩余分支、签名/历史授权/GFR 边界 | FS04，复用同候选 M2/M3 向量 | FS01/02/03 对应真实入口 | FS04，登记来源与执行结果，不能仅列旧报告链接 |
| 1800s+60s 长跑、同种子暂停重放 | FS05 | 同一 FS01/02/03，不重置创世 | FS04；FS06 复用同页，支持长轨迹 |

静态分类基准：6144 组健康当前区继续生产而零 Force；4992 组选 B；4056 组仅 C 合格而选 C；17576 组等待。共 32768。该分布仅适用于 F1 所述基础夹具；“ping 在线却停产”“探测不足却持续生产”必须另测，不可从 popcount 直接推生产事实。

K1–K4 的表中数值是参考调度预期。封存本次 backend 与时间输入后，检查真实事件。时序变化时报告第一次偏离、前提和按真实公共位置重算的结果；不得回填预测事件、改故障目标或修改期望来制造通过。需要调整 profile 时先形成新版本，再重跑受影响范围。

## 5. 派发、并行与集成顺序

五个活跃job限制下的逐阶段活跃集合、依赖图和提前交组件策略见[排程与依赖](排程与依赖.md)。FS01/FS04先行；接口可消费后FS01/02/03/04/05并行，第一个组件job释放槽后接入FS06。集成job也占槽，组件交付与完整验收分开登记。

1. **G0 文档/接口 gate。** 保存包含未跟踪规范的精确基线。FS01 先交公共合同与 schema；FS04 同时只从来源写独立预期。协调者冻结接口、路径、backend 和 profile。此阶段没有多个源码 writer。
2. **组件开发。** FS01 继续 runtime；FS02、FS03、FS04 在 managed worktree 按已冻结接口开发。FS05/FS06 可先做不依赖真实结果的配置加载/投影，样本必须标记。最多五个活跃功能/合并 job，按就绪顺序补位，不把六项同时开满。
3. **G1 短轨迹集成。** 独立集成工作树合入准确候选 SHA；FS01 作为共享接线唯一 writer 接入组件。同一最终 SHA 通过独立源码复核及快速覆盖，再运行 K1–K4 和 K2 暂停对照。先完成四条，再运行长跑。
4. **G2 长跑 gate。** 短跑测事件率/存储量，封存资源上限。读原 seed 20261128 日程连续运行到 1860s，再做同输入 650ms 暂停对照。检查冻结前缀与覆盖，任何新修复产生新候选并重验受影响范围。
5. **G3 可视化/封存。** FS06 从同一候选的真实 bundle 和 FS04 报告生成页面；核对页面到原始证据映射。最终集成 SHA 回归受影响的旧 M1/M2/M3，涉及批次/D/公共接口时追加相关 M4/M5 组件或场景。记录精确命令与范围。

FS01 的合同提交和后续 runtime 提交应可单独消费，不能让所有功能等待整个 FS01 完成。后续真实接线仍归 FS01/集成 writer；此回接不构成第二个 Hub owner。每次派发填准确基线 SHA、必要依赖 SHA 和合同 hash，不使用“最新 main”。

后续聊天及子agent禁用Fast mode，标准服务档为default，Ultra/角色effort不变。所有实现 chat 按 [2026-11-28模型政策](../../commander/model-policy-20261128.md)：lead `gpt-6.1-sol/ultra`（不变），子agent Docer `gpt-6.2-astra/high`，Verifier `gpt-6.2-sol/xhigh`，Builder/Tester `gpt-6.2-sol/high`；核对实际可用配置，不静默替代。若命名角色仍固定旧模型，以相同角色指令和显式新模型/effort启动generic agent（`fork_turns=none`），不宣称文件修改已切换运行中agent。先 Doc，再来源先行的独立预期与一个 Builder，再独立复核，最后 Tester 在已验证集成 revision 运行。遵守宿主并发槽和 `flock /tmp/megaroation-poc-heavy.lock`，一次一个 build/重仿真，不重启用户停止的聊天。

## 6. 最终通过条件与交接内容

- 四条短轨迹独立通过；K2 对照的规范化虚拟事件、原始受控 frames、收据、G/D 和 journal 一致。允许归一化的 PID/路径/墙钟诊断字段须提前列白名单，不能丢弃协议事件。
- 同一已交付事件流从创世和最近持久快照各重放一次，比较探测轮次/可达状态、当前职责进度键、逐高G′、在途request/digest/raw tx、历史policy与恢复首块。各run的manifest/hash绑定分别验证，checker报告再按预注册的协议语义投影比较；归档路径、绑定hash和墙钟暂停参数保留在原报告中。
- 全部静态掩码、64 转移及排列、规定边界和适用的 M2/M3 向量在同候选完成。输入不完整必须返回明确缺口；checker 还须拒绝篡改/删失证据。
- 长跑严格执行日程 60 条故障/恢复事件。固定 seed 20261128，调度和工作负载 seed 各 42，保留全程 15 身份、branch/cid、journal。DEP 至 h2048、L1 至 b1024，普通付款 fixture 余额至少 10000。
- τ=1800s 冻结 G 位置 p*、H*，继续同一系统到 1860s。p* 整条前缀最迟 1840.5s 验证完成，逐高核对真实 Inbox、N64 父 origin 截止、DA、D native hash/执行后 root/DEP/普通交易，而非仅比较 head。记录最大积压。
- 实测两签可行→广播 ≤120ms、承诺的收录范围、健康公开进展间隔 ≤2.5s、正例相邻实体 G 间隔 <33.101s（含首尾开放间隔的检查）、各段恢复时延中位数/P95/逐次最大值。FS03/04 验证 F1 的到达上界与服务曲线，不仅验证平均 G→Inbox。
- 长跑覆盖 ≥3 次有效 Force、≥2 个目标区、三区各有实体新块、≥10 次 regular、至少一次排除区经以后合法控制重新纳入、至少一次备用区恢复而零额外控制。预测六次 Force 不作配额或通过证据。
- 明确错链/越权/重复有效控制/有界超时为 FAIL；证据或外部活性前提无法确认是 INCONCLUSIVE；未达覆盖单列“覆盖不足”。运行器或批次未兑现本 profile 的服务承诺为配置验收失败，不能改成 INCONCLUSIVE 掩盖。K4 预期 HALT 是该负例的正确行为。

汇总优先级：已有明确违例或承诺服务超界则FAIL；否则缺证据、外部前提未确认、资源触界未完成则INCONCLUSIVE（资源原因为RESOURCE_LIMIT）；否则必测未完成或覆盖不足仍为INCONCLUSIVE并单列覆盖字段；全部必测、证据、服务承诺及覆盖完成才PASS。独立输入完整性错误使checker非成功退出。后发生触界不能抹去此前FAIL。

每个功能交付：合同与独立预期版本/hash、worktree/基线/依赖/候选完整 SHA、实际模型、路径清单、独立发现及修复、命令/种子/backend/限界、原始证据绝对路径及 hash、结果与未覆盖项、给下游的 API/样例。不把组件通过、样本页面或一次预演写成整个 Force 专项完成。

当前六项状态均为 **待派发**。本轮没有创建独立用户聊天或 worktree；每份子文档末尾提供可以直接复制的交付提示词。
