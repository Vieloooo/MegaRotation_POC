# FS02-C v1 · 地区探测与自动 Force

2026-11-28，供 feature lead 冻结。适用 profile 为 `force-f1-n64-v1`。工作基线 `82fc03a2fd3140dcc7605204319bce8827a3fd89`。FS01-I r2 提交 `a0ce12ba328a6a83c39b447d8e84b627b5088609`，公共合同 SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。本合同给出组件验收条件，运行结果另行登记。[公共合同 §§2–6](../../contracts/force-suite-v1.md) · [接口冻结](../../commander/force-suite-20261128/interface-freeze.md)

## 1. 依据、路径与最小依赖

- F1 §§1–4、C2 §§2–9、11 定义本 profile 的治理选择。历史 M3 的 2s/旧 mask 行为继续由原入口提供。P1 §1–3 指定未广播提案的半开期限、变更签名内容时换号以及离线快照范围。[F1](../../milestones/Force专项测试规范.md) · [C2](../../milestones/多签委员会轮换状态机规范.md) · [M3](../../milestones/M3-auto-force-task-contract-zh.md) · [P1](../../commander/force-suite-20261128/interface-decisions.md)
- 协议规则来自 v10 Authority §§3.9、3.11–14、GFR §§3–4、Manager §§3–4。Force 的实际激活键、历史 Plan、永久 Close 和 G 接纳分别由其协议组件决定。Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` 的 DESIGN §3.1 与 Commonware 2026.10.0 Simplex Protocol Description/Certification 区分 notarization/nullification、Finalization 与完整交付。本配置五人一地区，Final 要四个不同合法区域签名；探测和治理签名各用自己的域。[Authority](../../../../formalization_v10/01_l1_authority_zh_v0_1.md) · [GFR](../../../../formalization_v10/09_finality_rules_zh_v0_1.md) · [Manager](../../../../formalization_v10/03_session_manager_zh_v0_1.md) · [锁定 Simplex 源码](../../../vendor/commonware-consensus/src/simplex/mod.rs)
- Builder 独占 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/{probe,governance,policy,request}.rs`、对应专属 `*_tests.rs` 及 `poc/scenarios/force-suite/governance_port.py`。可定义组件内部持久状态。FS01 拥有共享 DTO、模块登记、Hub、公共 reader、CLI 和统一 L1 driver；公共 proto/types、ABI 与 lock 的变更交协调者分配。FS04 拥有独立判定。
- 直接依赖为 FS01 的 RegionPort challenge/原回包、受控 Grant/Ack、逐 signer 交付的 SignerObservation 与 §4 budget、GovernanceAction、原 tx 入队及 receipt/GFR 回送；FS03 的真实 G′/D 交付经既有公共端口进入观察。复用 authorization 的 RegionalPolicy/ActivePolicy/HistoricalPlan、真实成员表与验签、M3 CommitteeL1 的 digest/sign/calldata 和 CommitteeControlAuthority。治理 port 按请求归档并交 FS01 入队，出块与广播应答由其唯一 driver 处理。[历史授权](../../../crates/authorization/src/history.rs) · [M3 port](../../../scenarios/m3-auto-force/l1.py) · [Authority](../../../contracts/src/CommitteeControlAuthority.sol)

## 2. 唯一事件入口

快速向量与真实接线逐次调用同一个 `step(持久状态, 一个已交付事件) → 新状态、decision_log、pending_actions`。传输与字段采用 FS01-I §§3–5。三名 signer 各自维护已公布/已验证前缀、GFR pc、Tail 和 G/G′/D heads、q/θ 序列、时钟样本及 lease、探测/历史 policy/预算引用。验证引用的来源、身份、内容及对应位置。决策只用本人已交付材料。各轮探测、当前职责公共进展、逐高 G′、在途槽和首块恢复分别持久化，在全部请求阶段持续更新。

每次先安装本次已认证输入、同键合格进展/探测及对账结果，再判断时钟/输入可用性、既有请求、已成立的优先恢复理由、PENDING、NEXT、普通观察。HALT 或已成立 RESUME 理由阻止新 Force；专项只输出 Force。GFR 公共同键按 L1 控制真实位置、Expire、SessionEnd、Espresso 排序。100ms 定时器仅做超时/复查。日志绑定 signer、event/位置、输入及缺口、reason、候选/order/mask、预算、请求和签名依据。`propose/sign/submit/reconcile` 及其稳定 ID 与新状态先持久提交，再经验证 Ack 释放。相同 run/recipient/event ID 同内容返回原结果，异内容拒绝。重试保留原效果标识。

## 3. 守卫与输出

| 触发 | 守卫和可观察结果 |
| --- | --- |
| RegionPort 报告或服务故障 | 三区每 1,000,000µs 开轮。按原字节验 run/config/region/round/唯一 nonce/接收 pid 及冻结注册公钥签名。收到时刻在闭区间 [start,start+300,000]，先收入截止当刻回复再闭轮。每身份只计一次，迟包不转轮。4–5 份首轮 ONLINE；0–3 份首次 SUSPECT、连续第二轮 UNREACHABLE。服务失败、不可验挑战、丢轮、ClockUnsafe 或过期为 UNKNOWN，中断失败连续性。正常轮从 close 起年龄 ≤2,300,000µs，超出后下次 ≤100ms 检查记 UNKNOWN；已知服务失败立即处理。每个完整轮在 close 后 ≤100ms 持久记录摘要，状态改变另记 transition。正常持续故障/恢复的最坏落日志上界为 2.4s/1.4s。 |
| 当前 NEXT 与公共时间 | 每次新职责初始化 `x_progress=x_begin=max(ts(h_min), assignment_key)`。仅首次合格、当前所选 cid 的新 physical 扩展实际连续入 G 时以 max(旧值,x_begin,实际接纳公共键 x_G) 更新。归档 result_id、q_avail/θ、qualified_at 和 GAccepted position。ping、Notarize/Nullify、ProofObserved、缺正文/祖先/执行、PublicComplete、重复/未获选/过期、纯 padding 均不能独自刷新。已公开而本读者缺材料时原位 WAIT。 |
| 判断 NEXT 停滞 | 本 signer 的 advertised/verified tips 对齐、pc 已完整处理到观察点；Clock 有效且 now<lease_end，计入钟不确定性的年龄在 [0,1s]。连续三次完整 finalized 观察形成两段 q 和 θ 同时严格递增，x_obs=末次 θ。重复 poll 同一 tip 保持原序列；输入失效/陈旧、q 增而 θ 不进清 live 后重建。只在 x_begin≤x_obs<ts(h_max+1)、x_obs−x_progress≥3s、无优先理由/在途控制且目标和预算齐时提案。备用区故障只更新地区记录。 |
| 历史候选 | 验证历史行政 authorizedMask、当前分支 policy/order、registry/合法 proposer 与 floor 的来源。NEXT mask 含全部已授权、最新有效轮 fresh ONLINE 且有合法 proposer 的地区并排除 incumbent，按历史循环 order 从 incumbent 之后取首个。临时排除区恢复只更新日志，后一次合法控制可重新纳入；撤权区继续排除。无法区分授权历史记 AUTHORIZATION_UNRESOLVED。完整历史下空集记 NO_TARGET。 |
| GFR PENDING 或 HALT | 只有公开 NoEligiblePlan Boundary、完整历史、健康公共排序、合格候选和预算齐备才以 NO_ELIGIBLE_PLAN_RECOVERY 提案。PENDING 无 incumbent，不扣除 sourceRegion、不套 NEXT 的 3s 职责计时。按保存的 sourceRegion 之后扫描；None 从 order 首项扫描。无候选/缺历史/服务或预算不足时零提交。HALT 即使所有区 ONLINE 也零 Force。 |
| 提案、签署、首次广播 | 各阶段按本次真实观察复核，保留本人已收 submission_budget_ref。检查承诺/适用条件、as_of≤now<valid_until，含签名、聚合与发送延迟仍可在 broadcast_by 当刻或以前广播，inclusion_min_s≤inclusion_max_s。checked 整数微秒计算 a_max=(inclusion_max_s+10)×1,000,000。首块完成上界 a_max+6,750,000 必须严格早于 ts(G 下一缺高)+30,000,000，且赶上投影新职责自身的截止；逐高实际接纳由 GFR 另验。缺承诺、过期、溢出或守卫失败阻止签/发，区分 WINDOW_BUDGET、NO_TARGET、NO_QUORUM 与输入缺失。正例从两名对同提案各自合格计，经 poll/sign/broadcast ≤120ms，仅在服务预算成立时断言。 |
| 真实多签与变更 | 一次最多一个预留/在途槽。固定 caller、requestId、controlSeq、targetBranch、policyHash 与实际域，逐 signer 重查。收集两名不同注册成员对完全相同规范 payload/digest 的有效 EIP-712 签名；提交恰两份 65 字节、按恢复地址严格升序、规范 low-s/v。未广播提案自首次持久化起 age<1,000,000µs；等号到期。过期、失去守卫或任何 payload 改变（包括候选纯扩张）且能证明未释放时，销记旧提案及未释放动作、保留签名/原字节和序号；新 requestId/controlSeq 各严格超过所有预留及链上已接纳对应号。仅 payload 未变且所有守卫仍成立可沿用。 |
| 对账、激活与恢复 | 先 durable 保存请求/意图、签名、raw tx、nonce、hash；不能证明未释放即 SUBMITTED_UNKNOWN。按 caller/requestId/digest 保存全史；查/重发原 hash 对应原字节，重启、丢应答、换 sender、候选变化和提案年龄均不换交易。INCLUDED 被移出规范链回 UNKNOWN；新收录据实际 timestamp 重算 act=t+10s。成功 finalized 后等 watermark、完整 finalized 控制前缀与公开材料，随后按 GFR 的 APPLIED/NOOP 释放。失败 receipt 也须 canonical finalized 才 FAILED 释放。已 finalized 前缀矛盾停止自动控制并记录假设破坏。 |
| 公开生效后的记录 | 以实际 Tail、G 锚及历史 max(Ref.origin,branch_floor) 重算 Plan；同 branch regular 改 cid 仍可有效，stale branch/HALT 为 NOOP。有效 Force 安装签定的完整 policy，关闭旧 branch；旧 cid 的 terminal/签名继续可追溯。记录 PREPARING/WAIT_FIRST_G；新职责首个合格实体块实际入 G 才 RECOVERED。恢复监视独立于已释放槽；最早待填 Expire 与新 SessionEnd 取早者，超预算/被替换留位置。 |

## 4. 持久快照与复核

按公共合同 §5 生成 scope=governance-replay 的版本化完整治理快照，绑定 run_id/config_hash、已提交 through.seq 与 delivered_us、含末尾 LF 的原始 trace 行 SHA-256、必需 region_journals/public_readers 引用。保存未闭/已闭轮、响应去重与失败连续性/TTL、逐 signer 观察/pc/三点与进展、历史 policy、逐高 G′、所有预留序号、全部历史提案/签名/交易/终局及在途槽、首块跟踪、日志/已处理事件与待释放动作索引。reload 无法证明轮次完整则记 UNKNOWN；存储有缺口时停止新签，安全 driver 可对账既有原交易。

从创世与快照 through.seq+1 顺序消费原本送达各 signer 的同一流，保留 WAIT/REJECT/REPLAY 的位置，仅离线比较动作。逐项核对 C2 §11 的轮次/状态、最后合格键、每高 G′、请求 digest/原 tx、历史 policy、恢复首块 hash 与输出。错版本/run/config/through/hash、残缺状态或所需引用缺失，拒用快照。跨 Hub/native/Anvil/DA/D 原子在线恢复不在此 gate。

## 5. 验收向量与交接

| 向量 | 独立期望 |
| --- | --- |
| 同轮 0…5 个有效身份；第 4 份在 start−1、start、close、close+1µs；重复/错域/错 run/pid/nonce/跨轮/伪签 | 两端含，区间外及认证失败均不计。4→3→3→4 得 ONLINE/SUSPECT/UNREACHABLE/ONLINE；在两次不足间插 UNKNOWN 重置。TTL 等号有效、+1µs 失效；服务失败立即 UNKNOWN。 |
| 4 ping 停产、3 ping 有新 G；proof 先到后补 body/祖先；先公开后获选；同 θ 多实体 | 可达性与生产独立。只在实际完整合格接纳点推进时间；reader 落后 WAIT，重放补齐一份扩展只记一次。 |
| 差值 2,999,999 / 3,000,000 / 3,000,001µs；x_obs 等于职责末端；两点/三点、重复 poll、冻结 θ；年龄 −1/1s/1s+1µs、lease 等号 | 其余守卫齐备时中后两值可提案，末端等号不可。两点不足；冻结清 live。负年龄、过龄、lease 等号阻止新签。一人齐零广播，两人独立齐可达门槛。 |
| order=012，incumbent=R0，R1/R2 的响应数 (3,4)/(4,5)/(3,3)；临时恢复、撤权、历史不明；PENDING 的来源有/无、HALT | 依次 mask4→R2、mask6→R1、NO_TARGET。恢复本身零控制；只有新有效控制安装新 policy。PENDING 有完整 Boundary/历史时按独立理由；无资料、零候选及 HALT 零广播。 |
| h2 截止 42s，最迟收录 24/26s；严格比较等号；budget 缺失/过期或不能按承诺发送 | 完成上界 40.75/42.75s，后者 WINDOW_BUDGET。等号拒绝；缺少可核实承诺不得签。等号可对比较函数给整数微秒向量，真实 inclusion 仍取链上整数秒。 |
| 门槛 1/2、重复/异 digest/坏签；age=999999/1000000/1000001µs，广播前 mask 扩张/收缩、原 payload 不变、广播后同样变化 | 仅合格两签可提交。已知未广播按有效/过期/过期及 payload 换号规则，重启保留已弃序号、拒绝迟到旧签。已广播/未知保持原 hash。真实 Authority 验同请求有效重试的一次接纳，缓存命中坏签、冲突内容、旧序号回滚。 |
| 丢 Ack/广播应答后 reload，同 hash；非终局收录移除/再次收录；canonical revert；终局前缀矛盾；连续两请求 | 一次效果与原 tx 持久对账；仅用新 canonical inclusion 算 act，FAILED/NOOP/APPLIED 分别持久释放。矛盾停止。第二请求使用新号且能读回第一笔。APPLIED 后 proof-only 不算 RECOVERED。 |
| 完整快照/创世同流、损坏快照/缺引用；快速 32768 个身份掩码及 64 个有向地区转移（同时/逐区各序） | 按 §4 逐项相等或拒用。FS04 从来源给期望，通过同一 step 喂逐身份响应和交付事件；生产模块不读取故障真值、case 名称或 oracle。 |

组件交付记录合同/期望 hash、候选 SHA、命令/种子、trace 原件及限界。独立 verifier 核对命名候选，tester 对同 SHA 运行。集成另验 K1 新 B 职责起算、K2 两次控制 mask2→mask1 且 A 恢复本身零交易、K3 签署来源 A/激活来源 B→C、K4 原 mask2 保留且第二次 WINDOW_BUDGET、HALT 零 Force。真实 Grant/Ack/进程签名、Authority/Anvil、历史 Plan 与公共 G、独立 G′/D、长跑/650ms 对照须在同版本接线后报告；缺证据项为 INCONCLUSIVE。

待接线的是 FS01 的具体可编译 DTO/模块登记、挑战认证字节与公钥对应关系、budget/receipt/reader 原件和受控动作交付。字段遵循 r2；若其实现不能表达必需事实，提交最小输入/缺口给唯一 owner 定稿。当前无待选协议分支。
