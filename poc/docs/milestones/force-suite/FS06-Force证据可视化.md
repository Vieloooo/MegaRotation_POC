# FS06：同一数据视图下的 Force 专项证据回放

状态：待派发。依据 [总览](README.md)、F1判定字段、C2日志要求、v2 §11。本次建设面向测试解释的共用可视化，不新增协议逻辑。

## 1. 目标与复用

一个页面/播放器可以加载K1–K4和任意种子长跑的真实EvidenceBundle与CheckReport。案例之间只换数据，不复制四份HTML/JS，更不在页面重算或补写控制决策。

复用 `poc/web/m1-gfr-replay/auto-force.*` 的离线时间轴、筛选、播放和证据引用经验，以及 `poc/verification/m3-auto-force-replay/` 的bundle核验/投影思路。旧AF01页面和封存数据保留；其固定一次Force、b7/act24/h18假设不能沿用为新投影逻辑。

首轮交付采用现有可离线打开的回放方式。完整实时observer-server/SSE不是本专项额外前置；后续可在相同数据接口扩展。UI只是读者，慢浏览器或页面关闭不能影响协议运行。

## 2. 所有权和依赖

- 页面与静态资源：`poc/web/force-suite/**`。
- 数据投影、bundle导入、页面生成与测试：`poc/verification/force-suite/replay/**`。
- 文档：`poc/docs/force-suite/fs06/`；必要导航链接 `poc/web/index.html`、`poc/web/README.md` 在最终集成时由协调者指定单一writer修改。
- 不改被测程序、schema、checker结论、case输入或原始证据。缺字段向FS01/FS04提出请求，不能从参考时间线补行。

可在FS01/04证据合同冻结后使用标为synthetic的样本开发。正式交付必须加载同一集成SHA的真实K1–K4与长跑证据；样本通过仅算UI组件验证。

## 3. 必须回答的用户问题

| 问题/视图 | 展示字段及交互 |
| --- | --- |
| 现在谁负责？ | 当前Tail/branch/r/cid、实际锚/窗口、physical parent与virtual padding；沿公共replay position查看历史，不能只看最新head |
| 哪些区可用、谁能被选？ | 三区×五身份，物理故障真值（仅诊断）、本轮不同回复数/close/TTL、ONLINE/SUSPECT/UNREACHABLE/UNKNOWN；行政授权、已生效enabledMask、实际获选区分列 |
| 为什么此时签或不签？ | 逐signer已公布/已验证L1/Espresso前缀、GFR pc、q/θ、x_begin/x_progress、差值、Clock/lease、候选/order/mask、预算及WAIT/NO_TARGET/NO_QUORUM/WINDOW_BUDGET原因 |
| 一笔Force走到哪一步？ | proposed、同digest不同signer、durable raw tx、广播未知/同hash重试、真实inclusion/finalized/读者可读、act键/实际处理tick、APPLIED/NOOP/FAILED；每次request可单独定位 |
| 换区后真的恢复了吗？ | 四名同cid成员各自Ready/Enter、区域ProofObserved/Delivered、PublicComplete/q_avail、首个合格实体G接纳；只到APPLIED或Final不能显示“恢复成功” |
| 交付是否跟上？ | G/G′/D分轨；逐高ts、padding/physical、真实batch范围/commitment、父origin最后及时块、实际inclusion/finalized/DA/D执行、native hash与post-root；A/S曲线、积压与预算余量 |
| 两读者是否一致？ | 各自pc与WAIT缺口，在同一公共位置的比较结果。位置不同本身不判错链；已验证共同高度的hash/root冲突仍须展示checker失败，不能用落后掩盖 |
| 这次测试算什么结果？ | 候选/后端/profile/input hash、断言PASS/FAIL/INCONCLUSIVE、服务承诺与覆盖状态、首次差异/原始证据定位、虚拟区间和限界 |

虚拟τ、节点clock、Espressoθ、L1 timestamp、墙钟耗时分列。播放动画可以使用浏览器时间控制UI，但协议倒计时、过期判断、停滞判定只显示封存数据，不用 `Date.now()` 生成协议事实。

故障真值与治理所知必须视觉区分：例如真实R0于11.533517掉线，与31.310某次ONLINE记录是不同事件来源。不能把Hub mask直接画成signer已验证候选。

## 4. 共用交互和数据约束

- 加载bundle/index、切换run/case/backend，显示候选与checker输入hash绑定；hash不符、缺原始材料或缺报告时显示缺口，不继承另一run的PASS。
- 播放/暂停/单步/拖动/缩放，按region、pid、cid、request、事件类型和判定筛选。相同虚拟tick按trace seq/公共位置保持顺序，不能随图表排序更改控制优先级。
- 选择一笔控制可同时定位其签署视图和实际激活视图；选择高度可联动G→Inbox→D。展示K3的来源变化和K4未恢复首块的空缺，而非补一颗预测成功点。
- 长跑支持分段索引/按需加载、虚拟化表格和多分辨率绘图，避免一次把千万事件都放入DOM。聚合轨道不替代原始证据，可点击下钻；聚合规则不能丢失失败/终止/控制事件。
- 页面对接checker给出的结果，投影不重新实现治理/Plan/GFR/D作为第二oracle。缺字段记未知，synthetic/sample有固定明显标识，不能与正式bundle混用。
- 离线导出保持输入/hash/报告引用可追溯，运行只需本地/loopback；无需公网发布、新账户或外部素材。

## 5. 验收

| 案例/检查 | 页面必须正确呈现 |
| --- | --- |
| K1 | 备用区故障不触发控制；切到B后重置计时；仅一次Force，G/D整前缀交付 |
| K2 | 两次独立request/branch；A恢复ONLINE但policy仍{B}；后来mask1选回A；未知应答按同hash对账 |
| K3 | 签署来源A与激活来源B、实际h14锚/C目标；慢读者WAIT后同位置一致；旧cid结果被拒而非进G |
| K4 | NO_TARGET、第四份、原mask2不改、APPLIED但无首块、WINDOW_BUDGET零第二笔、HALT后零Force/零自动唤醒 |
| 长跑 | 可检索全部故障/控制/regular，展示p*/H*冻结与排空、覆盖和逐次最大时延、最大积压、失败或覆盖不足原因 |
| 证据绑定 | 缺/坏hash、错候选报告、少一段数据、篡改mask/root均拒绝正式展示或明确缺口，不显示虚假PASS；不同pc但已验证共同高度冲突仍展示失败；不得覆盖先前有效输出 |
| 操作与规模 | 离线打开、播放/单步/拖动/筛选/回退/高度联动正常；长轨迹能定位最后区间和首次错误，记录浏览器版本、样本规模和实测资源 |

使用真实bundle与FS04报告核对页面关键标记到trace seq/原始文件的映射。UI测试与投影负例按实际风险验证；不以截图代替原始证据，也不将样本联调视为Force协议验收。

## 6. 可直接投递的新聊天提示词

```text
后续聊天及子agent禁用Fast mode，使用标准服务档default，不继承全局priority；功能聊天保持Ultra，内部角色effort不变。
你负责 FS06：Force专项证据可视化。源checkout /mnt/reth/jy/megaroation_poc。先读AGENTS.md、DESIGN.md、formalization_v10下handoff/setup/v2，poc/docs/milestones/force-suite/README.md、FS06-Force证据可视化.md、F1/C2日志要求、v2§11及模型政策。

从协调者提供的准确文档基线、EvidenceBundle/CheckReport合同SHA/hash开始，在独立managed worktree和codex/分支工作；缺真实bundle时可用明确synthetic样本做UI，但不能宣称正式验收。lead gpt-6.1-sol/ultra（不变），Docer gpt-6.2-astra/high，Verifier gpt-6.2-sol/xhigh，Builder/Tester gpt-6.2-sol/high；不可用就报告。你不是唯一参与者，不覆盖他人，不动Regional BFT子模块。

独占poc/web/force-suite和poc/verification/force-suite/replay及本功能文档。先冻结展示/投影合同，独立Verifier从来源定义关键标记，再一个Builder实现同一数据驱动页面，加载K1–K4/长跑任意bundle。复用旧回放经验、保留旧AF01封存页面，不复制四套页面，不硬编码h18/act24或预期Force时刻。

分开展示物理故障真值与signer已知、可达性/行政授权/已生效policy/实际选区、逐signer公共前缀与原因、多请求交易链路、实际锚/窗口、四人Ready/Enter、Final/完整交付/公共完整/G/Inbox/D。APPLIED不是生产恢复，缺首块不能补预测点。K3显示签署与激活来源变化，K4正确HALT和零第二笔。长跑支持索引/聚合/下钻，不把千万事件塞DOM；协议时间不从浏览器墙钟生成。

页面只消费FS04结果，不重算治理或派生当oracle；hash/候选/证据缺失时明确未知，不造PASS。按文档完成真实K1–K4与长跑的证据映射、交互/规模和篡改负例验收；真实数据未交付则如实保留正式验收待接线。交完整合同/预期/候选SHA、生成命令、页面绝对路径、数据/报告hash、浏览器验证与资源记录、限制。公共导航改动最终由协调者分配writer，不自行更新main、推送、部署公网或创建其他用户聊天。
```
