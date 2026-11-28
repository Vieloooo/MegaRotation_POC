# FS02 独立验收预期

冻结输入为 `82fc03a2fd3140dcc7605204319bce8827a3fd89`。本文与 [vectors.json](vectors.json) 在读取候选实现及 Builder 说明之前推导。向量只供验证端使用。除标为真实 Authority、公共重放或集成的检查外，刺激为确定性的组件输入，时间单位为整数微秒。

## 依据与运行配置

| 来源 | 适用范围 |
| --- | --- |
| [公共合同 v1-r2](../../../../docs/contracts/force-suite-v1.md) §§2–6 | SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。输入、端口、提交预算、持久与证据边界。 |
| [FS02-C v1](../../../../docs/force-suite/fs02/task-contract.md) §§2–5 | SHA-256 `cbf84683634edf7329d6fa016a9cf32eec515e8e49b88c68e6b344fa6f3ee1e8`。独立推导后补核逐 signer 步、预算内剩余工作、PENDING 来源仍可入完整 mask、治理快照字段。 |
| [F1](../../../../docs/milestones/Force专项测试规范.md) §§1–4、[C2](../../../../docs/milestones/多签委员会轮换状态机规范.md) §§2–8、11 | 专项窗口、完整轨迹及服务界；可达、公开进展、候选、请求、恢复。SHA-256 分别为 `7ea69c1ccce973a7e76d342a46a8250104663eb2458403f12f2dc9a823a72246`、`dcc4d9b4180df3aee21b4c43e3c05e085985fd6b258ed9395d37c48c692f9b77`。 |
| [协调决议](../../../../docs/commander/force-suite-20261128/interface-decisions.md) §§1–4、[接口冻结](../../../../docs/commander/force-suite-20261128/interface-freeze.md)、[FS02](../../../../docs/milestones/force-suite/FS02-地区探测与自动治理.md) §§3–5 | 提案半开期限、广播前 payload 弃用换号、治理离线快照和同候选要求。 |
| [M3](../../../../docs/milestones/M3-auto-force-task-contract-zh.md) 和 [v10 Authority](../../../../../formalization_v10/01_l1_authority_zh_v0_1.md) §§3.9、3.11–14 | EIP-712、签名包、请求幂等、收录与历史 Plan。旧 M3 的 2 秒和现有 mask 减去 incumbent 的规则仍属旧 profile。 |
| [v2](../../../../../formalization_v10/poc_design_zh_v2.md) §§4–6、8、[v10 GFR](../../../../../formalization_v10/09_finality_rules_zh_v0_1.md) §§3.2–4.5、[Manager](../../../../../formalization_v10/03_session_manager_zh_v0_1.md) §§3.8–4.2 | 本地时钟与公共键分离，资格证据、GFR 全序、实际激活锚、持久 terminal。 |

Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` 的 DESIGN §3.1 从参考 Git 对象读取。Commonware 固定 `2026.10.0`（release `92a2f68`），本地 `commonware-utils/src/faults.rs` 的 `N3f1` 对每区五人给出 `f=1`、quorum=4。Simplex `consensus/src/simplex/mod.rs` 的 notarization、certification、finalization 与完整交付为分立证据；以实际 `N3f1` 配置验四份，不把说明中一般的 `2f+1` 当成此 profile 的三份阈值。可达四份只认证探测。治理走独立 2/3 EIP-712 域。

独立验证会话 `01a2219a-b652-71d2-b894-0a3cebc25068` 的保存条目与 turn context 均显示 `gpt-6.2-sol/xhigh`。项目配置明确为 `service_tier=default`；保存条目和可见 turn context 无服务档或 Fast 字段，实际服务档未由遥测确认。

## 探测和生产守卫

| 向量 | 前状态、事件与守卫 | 期望观察 |
| --- | --- | --- |
| P01–P02 | 三区固定注册 5 人，1 秒一轮，闭轮前处理同 tick 回复。前三人已认证，候选第 4 人分别于起点前、起点、截止、截止 +1 到达。变体为重号、未注册/跨区、错 run/config/round/nonce/recipient 或篡改签名。 | 只计 `[start,close]` 内认证通过的不同注册者。有效第 4 人恰在端点计入，晚到不移轮；闭轮重复或无效回复没有新状态/计数效果。记录每轮认证材料和实际到达顺序。 |
| P03–P05 | 四个完整轮各有 4/3/3/4 回复；独立插入服务失败、缺报告、ClockUnsafe、TTL 过期及重启无法证明轮次连续；比较从 close 起 2,300,000 和 2,300,001。 | ONLINE→SUSPECT→UNREACHABLE→ONLINE。异常立即或在约定检查内 UNKNOWN，断开失败连续性；TTL 恰等价仍新鲜。下一失败完整轮 SUSPECT。任何控制阶段继续探测，正常完整每轮 ≤100,000 写摘要，持续失联/恢复条件成立时最坏 2.4/1.4 秒落盘。 |
| G01–G02 | 当前 NEXT 窗口 h1…h10，assignment=10,000,000，初始进展 11,000,000。三次完整严格推进观察，预算/候选充足。分别测试差值 2,999,999/3,000,000/3,000,001 及生产窗末 `ts(h11)=21,000,000`。 | 差值边界依次普通观察、可提案、可提案。`x_obs=21,000,000` 已离开职责生产窗，即使仍在 grace。regular 后使用新 cid 的 `max(ts(h_min),assignment_key)`；旧职责键不带过去。 |
| G03–G04 | 两次而非三次完整点、重复 poll、q 增 θ 平、服务无新 finalized 直到陈旧、pc 落后或已公布材料缺失。正例取 `q=(10,11,12)`、`θ=(13.5,13.75,14)s`，令保守 Clock 年龄为 −1/0/1,000,000/1,000,001。比较安全租约的到期前 1 与到期等号。 | 两个真实且连续严格推进区间才具 live 证据；相同 tip 不新造点、不打断正常链；冻结/输入失效/陈旧打断并重新累计。年龄 [0,1,000,000] 两端可用，负值、超界、材料未齐或租约等号 WAIT/停新签名。不得用虚拟推进、墙钟或重复 poll 补 q/θ；Clock 不确定性必须计入年龄。 |
| G05–G06 | 当前 cid 正常进展但探测只有三份；当前 cid 不产但探测四份。交付有效 Final proof，再给正文/祖先，再给完整公开/G 接纳，另有重复结果、旧/未获选 cid、padding-only、过期或错误证明。 | 只有目标 cid 真正新增且合格的 physical G 接纳刷新进展，用该接纳公共键 `x_G`，保存原 `q_avail`。若同键先有合格接纳则先更新进展。未公开齐可继续公共重放；明确已公开且本地缺材料则 WAIT。当前区探测与所分配的生产判断互相独立。 |
| G07 | 一名 signer pc 落后，另两人先后核完同一 digest；或只一人核完。优先恢复原因成立或已占请求槽。 | 仅一人时拒绝广播，另两名各自确实就绪且同 payload 可广播。优先恢复原因压住 Force；已占槽只对账。 |

## 候选、期限和签名

| 向量 | 前状态、事件与守卫 | 期望观察 |
| --- | --- | --- |
| C01–C03 | NEXT 实际 incumbent R0，order 012；行政 mask 7，旧分支 mask 1。R1/R2 最新回复 3/4、4/5、3/3。插入临时排除后恢复、行政撤权、历史缺失、无合法 proposer 与 order 置换。 | 分别目标 R2/mask4，R1/mask6，NO_TARGET。候选用 `authorized ∩ fresh ONLINE ∩ proposer-eligible` 再排除 incumbent，旧 enabledMask 不截断。恢复本身仅修改可达；新合法控制才重新装 policy。行政撤权保持，历史不明 WAIT。按历史 order 跳过不合格项；保留所有合格位。 |
| C04–C05 | 公开 PENDING/NoEligiblePlan、有效历史与排序，无 incumbent；order 012，R1/R2 合格。分别使用保存 sourceRegion=R1 和 None，另测无候选、缺历史、缺公开原因、无预算、HALT。 | 正例以 `NO_ELIGIBLE_PLAN_RECOVERY` 提议，mask6，分别目标 R2 和 R1；sourceRegion 仍在 mask，绕回时可选，不借 NEXT 的停滞时钟。无候选/缺历史/缺原因/无预算零交易。HALT 不走 Force。 |
| B01–B02 | 最早缺 h2，`Expire=42s`。最迟纳入 24/26 秒，预算完成界 40.75/42.75 秒。逻辑层补足完成界 41,999,999 /42,000,000 /42,000,001。变体为承诺缺失/过期/倒序、预计发送超过 `broadcast_by`、新职责期限不满足、最新缺高或预算变动。 | 仅 `a_max+6,750,000<ts(missing)+30,000,000` 且新职责可行时可签/广播。从每名实际收到且仍有效的预算算 `a_max=(inclusion_max_s+10)*1,000,000`，使用 checked 算术与真实发送能力。`as_of ≤now<valid_until`，计入剩余签名、聚合、传输的最迟发送时刻须 `≤broadcast_by`。无可证明预算时不签。h2 的精确等号在固定整秒 ABI 中不可表达，须在调用真实严格比较的规则层构造，不伪造链上分数秒。分别观察 NO_TARGET、WINDOW_BUDGET、NO_QUORUM。 |
| S01–S02 | 已固定提案。依次输入未就绪、第一份签名、重复/错 digest/错域/非成员/坏签名、第二名合法同字节签名；签名者视图可能错开。广播前再交新进展或旧预算失效。 | 仅两个不同且独立核验该 payload 的合法签名构成门槛。签前与首次广播前各自复检并保存预算引用。失去守卫并能确认未广播即弃用、保留旧审计；缺材料、日志或存储不可用时无新签名。正例如果服务前提可实测，从两人同一 payload 均具资格到广播 ≤120,000。 |

## 提案寿命、对账和公共激活

| 向量 | 前状态、事件与守卫 | 期望观察 |
| --- | --- | --- |
| R01–R02 | 持久化时间 t0，证实尚未广播。第二签/轮询/重启分别发生在 t0+999,999、+1,000,000、+1,000,001；至少一次仅一签后到期。后续恢复可提案，另交旧签名。 | 有效、到期、到期；重放、续租、重试不延长寿命。到期销记旧未释放动作但留原字节、签名与预留号；重新提议的 requestId 和 controlSeq 分别大于此前全部预留和链上已接纳对应序号。迟到旧签名不能填新槽。 |
| R03–R04 | 尚未首次广播。最新资格令 mask 从 2 纯扩张至 6、从 6 缩小至 4、或只改变规范 payload 的其他字段；另交改变观察但 payload/守卫都不变的对照。 | 每个规范字节变化均弃旧并新编号，旧签名与证据可审计。等 payload 且守卫仍成立可复用；禁止原位改字节和混签。若广播已释放或无法证明未释放，仍查/重发原 hash、raw tx、nonce、名单，不另分号码或切换 sender 内容。 |
| R05–R06 | 持久 raw tx 前/后、Ack 前/后掉线，广播已释放但应答丢失，重复事件、sender 重启/更换。成功普通收录被移除，再在新规范块收录；普通失败收据未 final 与后来规范 final 失败。 | 状态与稳定 action 先 durable，再验 Ack 和释放。UNKNOWN 只对账原 tx；未 final 收录被移除则回 UNKNOWN，新的实际收录决定新 act。未 final 失败不释放槽；规范 final 失败才 FAILED。已 finalized 前缀矛盾冻结自动控制并报告，保留已提交历史。重复同事件合法幂等，同 ID 异内容拒绝。 |
| R07 / A01 | 同一真实 Authority 验签入口依次提交一签、重复/非成员/错误域或顺序/改 payload、两签、相同请求换另一组合法两签、坏签命中缓存、相同 requestId 冲突和旧 controlSeq；读真实收据、控制计数和状态。 | 成功仅一次写入 Force 记录；合法同内容返回首结果，坏签先于缓存检验；冲突或旧序号不改变日志、最高序号或 policy。APPLIED/NOOP/规范 final FAILED 持久后才能释放请求槽，下一请求使用新号；首块跟踪独立。真实 Authority 用例仍不替代真实治理控制接线。 |
| A02–A04 | L1 收录/finalized 后分别缺 watermark、控制前缀、历史，再补齐；Force 在途发生同 branch regular，实际 G 推进到 h14；另测 stale branch、HALT、零贡献 NEXT、PENDING source、同键控制和 Expire/End/旧 publication。 | 材料缺失原位 WAIT，后在真实位置一次应用。按实际 Tail、G/head state、Ref origin 和 `max(old_floor,inclusion_height)` 安装已签 policy，历史读取高度 `max(Ref.origin,new_floor)`。有效 Force 保留 G，关旧分支全部 cid。贡献则 r+1，否则沿用，PENDING 用其 Boundary；K3 已签 mask6、实际 B→C、β1/r2、锚 h14、窗 [20,29]。stale/HALT NOOP。随后只在正确新 branch 的首个及时 physical G 接纳才恢复。 |
| J01–J02 | 保存完整治理快照于同一交付流的 COMMITTED 行。包括至少一轮失败、当前职责进展、一个预留后弃用请求、在途 raw tx、G′ 行与历史 policy/恢复首块。另试损坏 through/raw hash、错 run/config、必需引用缺失、轮次缺口。 | 创世和快照后缀比较轮/可达、进展键、逐高 G′、request/digest/raw tx、历史 policy、恢复 hash 和输出顺序。through 绑定 trace 原行及 LF 的 SHA-256；重放保留 WAIT/REJECT/REPLAY，读取日志且禁重复外发。错误快照拒绝，无法证明轮次连续先 UNKNOWN。完全在线全系统 snapshot/restore 不由这段证据覆盖。 |

## 快速矩阵与集成判定范围

- 静态夹具各区五位掩码有 6 种达标与 26 种未达标。固定 A 当前时，独立计数为 `6×32×32=6144` 健康持续生产零 Force，`26×6×32=4992` 选 B，`26×26×6=4056` 仅 C 合格选 C，`26³=17576` 无目标。两轮均经同一 `step`，保留15 个具体身份与地区标签置换；产出状态另行喂给 GFR，心跳不作其推导函数。
- 8 个可达二值地区状态之间 64 个有向转移覆盖自环，跨区多位变化同时提交及逐区的所有顺序。前置上下文和每一步重算依实际职责、branch、可见输入与在途状态。快速矩阵依赖能驱动同一候选 `signer.step` 的端口，独立输入或算术枚举自身不算组件通过。
- K1 一笔有效 Force，健康 A 的备用区故障零交易，B 新职责从 51s 起算。K2 两笔有效 Force（mask2、mask1）、第一次丢应答原 hash、A 恢复本身零交易、第二次 β2/r2。K3 参考的签署来源 A 与实际激活来源 B、h14 锚、B→C，慢读者原位 WAIT 后一致。K4 首次 NO_TARGET，恢复第四人后原 mask2，广播后 B 掉线仍按原名单激活，第二次因 WINDOW_BUDGET 拒发，HALT 后零 Force。
- K1–K4、K2 同输入 650ms 暂停对照、1800s 冻结/1860s 截止的固定长跑与同输入暂停对照须使用同一已复核集成 SHA。运行原始收据、验证前缀、每名 signer 的预算/签名依据和回放位置必须可读。PENDING 或活性条件只能在真实证据已交付的范围内验收。四份 ping 不证明 Ready/Enter、同 cid 同时参与、可用 Publisher 或 G/G′/D 完成。组件向量、原生证书 fixture、真实 Authority 部分证据分别归档。缺证据时保留明确缺口，有限通过不推广到未运行场景。
