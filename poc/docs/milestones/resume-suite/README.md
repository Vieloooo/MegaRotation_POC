# RESUME 实现拆分与派工入口

2026-11-30。目标是在 Force 已合入的代码上，完成五类 RESUME 故障轨迹及后续种子长跑。**这是纯仿真实验**：在单机 SimHub、SimEspresso、本地 Anvil 和 15 个区域 worker 中，按预先给定的日程模拟服务暂停、退出、重启、消息延迟。只读历史主网块头用于算术对照。实验不涉及安全攻击或真实网络操作。

**一个 feature 交给一个子 chat。** 本批六个 feature 的子 chat 统一为 **`gpt-6.2-sol`、`ultra`、`service_tier=default`（Fast 关闭）**。这是本批 feature lead 的设置。总协调由当前 chat 承担；feature 内调用 Docer、Verifier、Builder、Tester 时，继续按仓库 AGENTS 和[内部角色模型政策](../../commander/model-policy-20261128.md)分工。每份任务书末尾都有完整的可复制 prompt。[排程、20 分钟巡检和 coordinator prompt](排程与巡检.md)

## 基线与已有成果

| 已核对的对象 | 派工时如何使用 |
|---|---|
| xuelab checkout `/mnt/reth/jy/megaroation_poc`，本地 main = **`3fbf7a672271068d2e2a4cd7f8af465f521a6abc`** | 这是本拆分的代码基线。只读查询确认远端 main = `549e98f8123d6809b66761c55eda95713cecb753`，是本地 main 的祖先，落后 235 个提交。直接从远端旧 main 开工会缺 Force 实现。 |
| Force K1–K4 的受测提交 `41d3ff20e098189b9aac6ee1aa8c92a225f441e4` | 已验收四个有限场景及 K2 的 650 ms 墙钟暂停对照。当前 main 含其后合入的运行时、治理、交付、独立检查器、回放页和限时长跑入口。限时运行只证明其封存前缀；完整 RESUME 长跑需另验。[Force 实跑结果](../results/Force四个短场景测试报告.md) · [限时入口](../../../scenarios/force-suite/run_timed.py) |
| Regional BFT 子模块 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware 2026.10.0 | 保留现有子模块目录和历史；复用原生 Final 校验、Clock、Grant/Ack 和持久 journal。 |
| 最新测试规范、委员会 §12 和本文档包 | 这些工作区文字尚未全部包含在上述代码 SHA 内。正式派发前，总协调在该基线上**只收录本轮输入**形成文档基线，登记完整 SHA 和文件哈希，再从该基线创建 managed worktree。若 main 期间有新提交，先核对 Force 基线祖先关系和变更，再指定共同起点。 |

本轮输入的 SHA-256（按当前文件字节）：

| 文件 | SHA-256 |
|---|---|
| [RESUME 专项测试规范](../RESUME专项测试规范.md) | `407d824f899394c24d04034a083e9657ff41a71b18ef35d8db158c388d0c01aa` |
| [多签委员会规范，特别是 §12](../多签委员会轮换状态机规范.md#resume-broadcast) | `aabd5dc064dfc68f8251b1d84751a547562d0d1aa6eef89c2198fff99e6d217a` |
| [M5 窗口与主网块头对照](../../M5恢复后分叉的原因与窗口选择.md) | `385cdd9d6c764057aa2277a7cb8243548dc34400d3f449c65d6c9e0a7aa3a29f` |

## 六个子 chat 各交什么

| 子 chat（点开即有 prompt） | 输入 → 可独立交付的结果 | 代码依赖 |
|---|---|---|
| [RS01 共用接口、运行时与新会话](RS01-运行时与新会话.md) | Force 的 15-worker runtime、M4 的按位置切面 → 冻结共享接口，接入真实 GFR/Manager，在同一批 worker 上从旧分支切换并运行到下一次 regular | 先交接口；后接 RS02/03/04 的组件 |
| [RS02 Espresso 与 Publisher](RS02-排序与发布故障.md) | 受控服务事件、完整区域结果 → 可独立停/放排序与发布，交付各读者的 q/θ、首次公开位置和目标区发布路径就绪证据 | 只等 RS01 接口 |
| [RS03 批次、独立 D 与历史切面](RS03-批次交付与历史切面.md) | G 提交位置、L1/DA 记录 → Batcher 可真实退出重开，Certifier 可独立暂停，双 D 与 signer 读者独立计算，按交易位置给出恢复锚 | 只等 RS01 接口 |
| [RS04 多签治理与 L1 请求](RS04-多签与恢复请求.md) | 各 signer 实收的公开证据、就绪探针、候选与时间预算 → 两签、广播前复查、唯一在途请求及其收据 | 接口冻结后可用夹具开发；联调消费 RS02/03 |
| [RS05 独立预期与离线检查](RS05-独立预期与检查器.md) | 先读规范写预期，再消费原始证据 → 分段判定、逐高复算、指出首个不一致的位置 | 立即开始；正式判断需要集成包 |
| [RS06 运行器、用例语料与正式实验](RS06-运行器与实验.md) | 配置、故障日程、已复核二进制 → 一个入口运行五类短测、边界、暂停对照与长跑，输出可重放证据和中文结果 | 可先编输入；正式运行等统一候选和 RS05 检查器 |

这一轮将五类测试作为**同一程序的输入**。E1/E2/E3 都要消费 RS02；P1 同时经过发布、治理和批次层；B1 同时经过批次重启、公开判定与新会话。若按五个场景各写一套实现，同一段治理和派生代码会被五个 chat 重复接线。页面可继续消费现有封存格式，本轮交付以可独立核对的事件、命令和中文结果为准。

## 接口冻结和路径所有权

RS01 起草公共合同，协调者决定跨组件依赖、字段与版本。RS02/03/04 提交端口需求，RS05 先独立写预期，RS06 确认输入可装载。下列为拟建边界；正式类型、文件名、注册方式和编码在接口提交中锁定。

| 跨组件交付 | 提供者 → 消费者 | 冻结前必须写清 |
|---|---|---|
| Profile、外部事件与读者交付 | RS06 提供输入，RS01 装载、驱动 RS02/03/04 | 唯一 Hub 时钟；稳定 run ID，profile/schema 版本、三个种子、configRef、N、L1/DEP 资料摘要、各读者延迟、同 tick 顺序、fault receipt、停止与排空条件。故障真值仅由执行端和检查器取得。 |
| 发布与排序观察 | RS02 → RS01/04/05 | 区域交付键 (cid,块哈希)、证明/正文、队列/提交/首次完整公开位置、q/θ、读者实收时刻；Publisher 路径能力和 Espresso 水位分别取证。 |
| 交付、切面与治理观察 | RS01 的 GFR 提供 G 位置给 RS03；RS03 按读者给 RS01/04/05 | 同一 Anvil driver 的规范 block/tx/log、CursorSet 和配对 ResumeRecorded；真实 cursor、未决工作的可证上界、verified DA、D 来源/哈希/执行后根、精确 cut、读者缺项。保留控制前后两份历史 G；D 只用自己的原始输入。 |
| 治理动作 | RS04 → RS01 的唯一控制出口；RS05 查原始证据 | 逐 signer 时钟/前缀/见证、理由、三次排序观察、可用服务、H_guard 与预计区间、目标、完整签名请求、nonce/原交易/回执、复核与唯一在途状态。实际收录后再有 ResumeCut。 |
| 运行包与检查结果 | RS01/02/03/04 产原始事件，RS06 封存；RS05 消费 | 公共键、Hub tick、节点本地时钟与墙钟分列；原始帧、已提交 Ack、L1/DA、逐 reader 输入、旧/新 cid、停止前缀；独立报告绑定候选、二进制、输入与证据摘要。 |

路径以仓库根为基准。`R=poc/prototypes/i1b-runtime/src/m1_smoke`。每个子 chat 另有专属 `poc/docs/resume-suite/rsXX/` 作为实现记录；此派工目录由协调者维护。

- **RS01** 独写 `R/hub.rs`、`mod.rs`、`worker.rs`、`public.rs`、`profile.rs`、`l1.rs` 的共用接线，以及拟建 `R/resume_suite/{mod,api,config,runtime}.rs`、`poc/scenarios/resume-suite/schema.json` 和 `poc/scenarios/resume-suite/l1.py` 的统一 L1 driver 接线。RS01 管理父模块注册；根 Cargo/lock、共享类型和 protobuf 的变更由协调者持有。
- **RS02** 独写拟建 `R/resume_suite/upstream/` 及其专项测试；需要调整现有 Publisher 或 SimEspresso 行为时，按文件登记 `poc/crates/publisher`、`poc/crates/sim-espresso` 中的最小改动。
- **RS03** 独写拟建 `R/resume_suite/downstream/`、`poc/scenarios/resume-suite/ports/delivery.py` 及其测试；按需改 `R/m4.rs`、`R/force_suite/{delivery,delivery_source,g1_delivery}.rs` 的可复用部分。涉及 `batch-services` 或 `derivation` 的具体叶文件先登记，本人实施。
- **RS04** 独写拟建 `R/resume_suite/governance/`、`poc/scenarios/resume-suite/ports/governance.py` 及其测试；可对 `R/{governance,m5}.rs` 与 `R/force_suite/{governance,request,policy,probe}.rs` 作兼容扩展。复用现有 Authority/Inbox 合约。
- **RS05** 独写 `poc/verification/resume-suite/`，含预期、快测、检查器及报告 schema。**RS06** 独写 `poc/scenarios/resume-suite/` 内的运行器、profiles、cases、日程、封包测试和说明；其中上述 `schema.json`、`l1.py` 与 `ports/` 按 RS01/03/04 所有权排除。每个 feature 的 Rust 测试文件各用自己的 `rsXX_` 前缀。
- 未列出的共享文件由协调者在需要时指派**唯一** writer；其他 chat 提供调用契约或可重现样例。所有并行写入使用同一命名文档基线的 managed worktree。现有 Force/M4/M5 默认参数、旧证据和旧检查器按原版本可读。

## 最终交付的判据

1. 短轨迹按 N28 运行 E1、E2、E3a/E3b、P1、B1；覆盖规范中晚收录、发布路径就绪延迟、批次首块截止前/等号/晚一块、跨层恢复先后及 §5/6 边界。每一项标明真实端到端、组件或独立重放层级。M1 健康和 Force 短测复用原证据，动到共用路径时补有因果关系的回归。
2. 正恢复包含真实 2/3 请求与同交易切面、4/5 Final、首个含普通转账的块进 G、真实 Inbox、独立双 D 执行；连续验证恢复十高度和下一 regular 第一块 `h′+11`。零控制、WAIT 或有意迟批再分歧用各自预期判断。
3. 短测通过后才发 N64 长跑：按规范的 `resume-long-v2` 六轮日程，冻结 1,800 秒的 G 位置，至 1,860 秒检查交付，另做同输入墙钟暂停的配对。一次一个重型 build/仿真。覆盖不足、墙钟限时、输入不全和已证实的行为错误分别报告；保留最后已验证前缀。
