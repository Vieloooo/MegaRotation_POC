# FS04：独立 oracle、快速覆盖与统一检查器

状态：待派发，来源准备可立即开始。此功能拥有测试期望与最终判定；先从F1/C2/v10冻结期望，再读实现。依据 [总览](README.md)，不等待Builder解释后反推答案。

## 1. 目标和复用边界

建立同一套检查基础：快速驱动被测 `RegionPort/step`，离线检查K1–K4与长跑的原始证据，明确每条断言的来源和前提。旧M2/M3中密码、L1字节与历史Plan向量可复用，但旧M3 checker绑定一次Force、b7/act24/h18，不能简单放宽计数当成多控制checker。

独立oracle不调用生产governance、selector、GFR reducer、Merge或D派生算法来计算期望。公共wire codec、hash和签名原语可以共享，须逐项登记。尤其现有交易生成链本来会导入 `verification/anvil-l1` 编码模块；不能把同一编码器两次调用宣称为完全独立的编码证明。对共享编码增加手写已知字节、篡改与域边界向量。

## 2. 所有权与接口

- `poc/verification/force-suite/` 下除 `tester/`、`replay/` 外的文件：`source-expectations.md`、coverage表、`oracle/`、`vectors/`、`check.py`、`check_report_schema.json`、`independent/**`、checker自检。
- 本功能lead统筹独立Verifier对FS01/02/03分配的 `independent/fs0x/`，一个路径一个owner；被测实现owner不写这些期望。
- 不写生产组件、FS05的 `tester/`、FS06的 `replay/` 或页面。Checker发现缺证据，向FS01接口owner提交最小字段请求，不自己补生产日志。
- 输入为冻结合同、scenario原文、manifest、原始受控帧/日志/公共字节/签名/收据/journal/DA；输出每断言报告、覆盖、首次差异与有来源的派生投影。生产程序不得消费oracle结果决定行为。

`CheckReport`至少区分断言正确性、服务承诺、证据完整性、覆盖。每条带source_ref、输入位置、guard/前提、expected/observed、verdict和证据引用。汇总不靠候选自报summary或两个同实现viewer的最终head。

## 3. 必测覆盖矩阵

### A. 32768具体身份掩码

枚举15位u，低/中/高五位为A/B/C。通过被测地区接口逐个交付认证回复或超时，驱动两轮状态机和相应公共进展。基础夹具固定A→B→C，当前A健康时生产持续；A不足时提供独立停滞证据。Oracle只用独立popcount、冻结policy/order和输入公共事实。

预期：零Force6144，选B4992，选C4056，等待17576，合计32768。统计吻合还不足：每个输入都检查实际状态、候选mask、选区、reason和控制数。另做真实地区标签置换，保持角色顺序映射；再单独测“ping在线却停产”与“探测不足但公开进展正常”。

快速矩阵可以使用冻结的轻量密码fixture或测试适配，必须走相同规则入口；真实认证、真实Authority和原生Final的边界另测，不能声称32768次都运行了完整15进程E2E。

### B. 64有向状态转移

八种地区达标位状态之间8×8=64转移（含不变）。每个多地区变化既测同tick原子注入，也测改变地区的全部逐区排列；逐步重算，不只检查最终状态。编码前冻结与职责/控制状态的组合表及去重规则，明确哪些交叉格由其他边界向量覆盖。

位状态仅是可达门槛抽象；UNKNOWN、SUSPECT/UNREACHABLE连续性、TTL、行政撤权、在途请求等不能被这64格抵销，另行覆盖。

### C. 原F01–F17保留分支

| 类别 | 最低边界与期望 |
| --- | --- |
| 探测 | 0…5份、4→3→3→4、重复/跨轮/错误认证，第4份在300ms及+1µs；TTL2.300s及+1µs；服务失败UNKNOWN；连续性中断；日志2.400s/1.400s界 |
| 生产计时 | 新职责x_begin、首次合格扩展、重复/旧cid/未选候选/proof先到body后到；停滞3s−1µs/等号/+1µs，同批先安装新进展 |
| 排序/时钟 | q/θ双推进三次观察、q增θ冻结、排序停止、缺已公开材料、freshness1s/超界、lease等号/过期；均不能把本地超时当公共进展 |
| 候选/授权 | (B,C)回复数(4,5)→B、(3,4)→C、无目标；两种真实policy输入；临时排除恢复、行政撤权、尚未生效/重新授权历史；PENDING公开NoEligiblePlan边界的有候选/无候选/缺历史、sourceRegion=None，不套NEXT停滞，HALT不恢复 |
| GFR | NEXT有贡献r+1/零贡献沿用r，PENDING保存Boundary，HALT/stale branch NOOP；实际锚与floor；同键控制→Expire→SessionEnd→旧结果；缺材料原子WAIT |
| 请求 | 一签/两签/不同digest/重复成员/坏域/坏签名；同request同内容不同合法签名组、冲突内容/旧序号、缓存命中坏签名回滚；1s提案到期边界、仅一签等待、弃用后重启、预留序号不复用、旧签名晚到；广播前失效与广播后目标掉线；未知广播/reload原hash；未finalized收录移除重算act、规范finalized失败、已finalized前缀矛盾停止自动控制而不回滚历史 |
| 运行/交付 | Close后所有旧分支准备/运行/暂停cid不复活；NotBefore/Ready/Enter；实际收录和读者晚读分列；已接纳缺DA的WAIT；父origin末块及后一块 |

逐分支登记F编号→来源→输入→真实被测入口→断言→候选/报告。可复用同候选M2/M3向量，不只链接旧PASS。需要真实Authority负例时保留revert前后存储/序号/日志，证明无部分更新。

### D. 四条E2E

| 轨迹 | 独立检查关键点 |
| --- | --- |
| K1 | 备用C故障/恢复期间A→B→C→A零Force；B实际获选后从新x_begin计时；一笔Force，实际h40锚→C，[60,69]；D整前缀到h60 |
| K2 | 两笔有效控制mask2→mask1；丢应答不增加控制；A恢复仅ONLINE、零额外交易；B后来新停滞才发第二笔，β2/r2锚h22→A，[40,49]；旧身份新cid与整前缀D(h40) |
| K3 | 签署来源A，regular后实际来源B且已贡献，锚h14→C，β1/r2；缺控制日志慢读者WAIT，补齐后同位置一致；迟旧cid不能追加；冻结包含h20的前缀全交付 |
| K4 | NO_TARGET零交易，第四份后首次mask2；广播后B掉线仍用原payload；APPLIED未等于恢复；a_max+6.75赶不上h2/42，零第二笔；42.001公共HALT，46s终点前心跳恢复也不唤醒 |

参考时刻从F1读取，不复制一张输出表当oracle。实际事件按真实公共位置、签名和收据重算。偏离参考profile时报告第一次分歧及原因，不能动态改期望。K4预期HALT是正确负例，不因此判系统意外失败。

### E. 长跑与服务证明义务

核日程hash、60次注入回执、固定物理身份与同时变化；核1800s冻结p*/H*、到1860s单一连续运行，不能拼接短跑。逐次核两签可行≤120ms广播、承诺收录、实际Force/regular/anchor/cid/Ready/Enter/首次实体G；核健康进展≤2.5s、正例实体G间隔<33.101s及首尾开放间隔。

独立从原始G接纳与Inbox连续cursor事件计算A(t)/S(t)，按F1§3检查任意区间到达上界d+34、服务inf曲线及同tick左右极限。给出违反的最小区间和真实积压。逐高核native父origin安全截止、批次origin合法界、G→inclusion/finalized/D时间及普通转账/DEP/root/hash；p*最迟1840.5s全部验证。与FS03共享原始格式，不共享判定算法。

核覆盖≥3Force、≥2目标区、三区实体新块、≥10regular、临时排除区后来合法再纳入、备用恢复零额外控制；预测六次不作实际证据。K2与长跑各做650ms成对比较，规范化仅删除预先白名单的宿主诊断字段，比较完整虚拟事件、frames、公共日志、收据、p*、journal及checker输出，输出首次差异。

按C2§11，同一已交付事件流从创世与最近持久快照重放，核对探测轮次/状态、当前职责最后合格键、逐高G′记录、request/digest/raw tx、历史policy与恢复首块hash。此对照验证恢复一致性，仍需独立oracle校验正确性。每个run的报告先独立验证manifest/输入绑定，再比较预注册语义投影；路径、manifest hash、墙钟暂停参数等归档字段原文保留。协议run_id必须稳定，否则challenge/签名/raw frames的差异是真实协议差异，不能后归一化删除。

## 4. Checker自身必须能拒绝错误证据

至少构造并拒绝：删故障回执、伪造第4份回复/跨轮复用、进度键被旧cid刷新、改单个mask/anchor/收录位置、缺一签/换digest、删旧terminal后新签名、改DA字节/commitment、删中间G或D高度、改普通转账或root、把Final标作G、篡改p*或后端标记、删协议事件却声称规范化一致、重用不匹配候选/hash的报告。

checker遇到格式损坏/缺必需证据不能默认通过，保留已有输出且返回明确非成功状态。损坏证据本身拒绝。汇总规则与总览一致：明确违例/已承诺服务超界优先FAIL；否则缺证据/外部前提不明/资源触界未完成为INCONCLUSIVE，触界reason=RESOURCE_LIMIT；否则必测未完成或覆盖不足为INCONCLUSIVE并单列coverage。仅全部必测断言、证据、服务和覆盖通过才PASS。每条原因定位区间，后发生触界不能覆盖此前FAIL。

## 5. 完成交付

先交来源预期和覆盖映射提交，再交checker/夹具提交，最后在准确集成SHA运行完整快速矩阵、真实边界、四条、长跑和成对对照。FS05提供执行编排，但不替代本功能独立判定。有限模型范围、真实原生与模型后端结果分别写清。

## 6. 可直接投递的新聊天提示词

```text
后续聊天及子agent禁用Fast mode，使用标准服务档default，不继承全局priority；功能聊天保持Ultra，内部角色effort不变。
你负责 FS04：Force专项独立oracle与覆盖检查器。源checkout /mnt/reth/jy/megaroation_poc。先读AGENTS.md、DESIGN.md、formalization_v10下handoff/setup/v2，poc/docs/milestones/force-suite/README.md、FS04-独立oracle与覆盖检查器.md及F1/C2/v10/模型政策。先从来源冻结source-expectations和coverage，再读生产实现；不要用Builder解释推导答案。

使用协调者提供的准确文档基线与FS01-I合同SHA/hash，在managed worktree、codex/分支工作，缺失时先只读准备，不猜最新main。lead gpt-6.1-sol/ultra（不变），Docer gpt-6.2-astra/high，Verifier gpt-6.2-sol/xhigh，Builder/Tester gpt-6.2-sol/high；不可用明确报告。你不是唯一参与者，不覆盖他人，Regional BFT子模块不动。

独占poc/verification/force-suite除tester/replay外的oracle、vectors、independent和checker。协调FS01/02/03的独立Verifier各写专属子路径。生产源码只读。公共codec/hash/crypto共享清单要透明，不调用生产governance/selector/GFR/Merge/D算法计算期望，生产也不得读oracle答案。

按FS04全文完成32768身份掩码逐项断言、64有向转移及同时/逐区排列、标签置换、F01–F17剩余边界、真实Authority和历史Plan向量；同一step入口接受不同数据。完成同一checker对K1–K4和长跑的实际控制/锚/前缀/服务曲线/期限/覆盖/650ms差分核验。K4正确HALT应通过其预期，不新增RESUME。预测时刻或六次Force表不作证据。

增加能拒绝篡改/删失原始证据的checker自检；明确FAIL、INCONCLUSIVE、覆盖不足和配置服务承诺失败。先快速层，再在已独立复核的同一集成SHA上判定真实轨迹。Tester使用宿主heavy lock串行运行重任务，原始证据存数据盘。交预期/合同/候选完整SHA、共享边界、矩阵与逐断言报告、命令/seeds/hash、首次差异与限制。不要自行更新main、推送或创建其他用户聊天。
```
