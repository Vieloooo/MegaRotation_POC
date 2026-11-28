# G1 最小统一接线：下一阶段交接草案

2026-11-28。协调者已确认R2a正常交付：受验代码 `aac7c16760125c2c5e1484364f7fa682fd9d07a0`，仅文档交接HEAD `a17c70a66aaa67babf687ee60f948645dc118128`。同一真实worker两cid、独立个人票/namespace验签、T1–T6持久边界和8项旧回归已通过。**现续派原FS01 lead进入G1，先冻结实际小接线合同再编码**。仅消费现有阶段结果，不将R2a当完整FS01/F1通过；不新增完整I1恢复、每节点reader、官方Espresso或通用快照前置。

## 既有可消费检查点

| 组件 | 精确版本与限制 |
| --- | --- |
| FS01-I/R1/R2a | r2 `a0ce12ba328a6a83c39b447d8e84b627b5088609`；R1 `899e7698e3a99a86063fc08b51c139c2ffdf6946`；R2a `aac7c16760125c2c5e1484364f7fa682fd9d07a0`，文档HEAD `a17c70a66aaa67babf687ee60f948645dc118128`。原FS01分支已有，不重复cherry-pick。 |
| FS02-C | 受验 `adf96aa687f737ba36135dd5aecf24de2c13fdc2`，文档HEAD `51510f5e78b4d2f2365151a9c1c053495b62c7ec`。按其交接消费完整组件提交链、跳过等价R1。独立Rust复放的中断限制正在单独收尾，未完成前保留。 |
| FS03-C | 已有R1的分支依次消费 `264da63713a6c709ce753229ffc36431bbe92133`、`a952925fd81caacbc26611cbe2243b381d353c97`，交接在 `poc/docs/force-suite/fs03/{delivery-checkpoint,integration}.md`。真实Inbox/双D，G输入为明确fixture；健康40s服务及整前缀仍未验。 |
| FS04-P2 | `8a4d18f76c72842ef8f422896682cbb72df85291`。轻量消费者可读第一份真实bundle、暴露缺项；原生proof/frames/journal、治理重放、完整G/D等未接通事实仍INCONCLUSIVE。 |
| FS05-D | `88478558e9783f400f01bcfb8208405ff5605f46`。loader/cases/manifest准备通过55项探针，默认材料占位且没有执行真实binary；必须填实物及准确哈希再运行。 |

## 单writer与最小工作

1. 保留原功能分支，在原FS01独立managed worktree从已验R2a加仅文档的HEAD `a17c70a66aaa67babf687ee60f948645dc118128` 建立 `codex/force-suite-g1-integration`。沿用熟悉runtime的原lead，减少重读与交接。先冻结一份小接线合同，Verifier按F1/C2先给独立断言，再一个Builder；FS04独立消费者在首份真实bundle时回接。
2. FS01继续独占Hub、worker、profile、public、统一L1 driver、共享模块登记/CLI和证据出口。FS02/03组件先只读消费；确需改组件时给最小复现与路径，由协调者指定原owner或有序转交，不双写。集成分支不自行更新main。
3. FS05已结束D阶段；本次明确把 `poc/scenarios/force-suite/{run.py,validate_inputs.py}` 中必要的真实CLI/材料绑定薄修改暂交FS01/G1单writer，FS05原writer保持等待，不并发编辑这些路径。case/profile默认模板不当作实跑输入，不删除结构校验与原绑定重算；模板内容确需改动时先列具体输入差异交协调。
4. 真正启动同一 `m1-smoke` 读取ScenarioInput；归档registry/public-config/history/DEP/workload/clock-link实物、原profile/case/组装字节与真实binary。故障只按预登记身份/tick，case_id不驱动规则。
5. Hub交付认证探针、每signer实际公共前缀/预算/lease给FS02同一step；状态及动作先持久，再Grant/Ack释放。治理与批次共用真实Anvil队列，保留raw/hash/nonce、tx/log顺序、included/finalized/各读者时间。GFR按实际Tail/锚及公共覆盖激活，生命周期/首个实体G分列。
6. 在实际GFR提交点向FS03两个来源捕获精确gpos及祖先/逐行证据，各自finalized cursor；Ack后入队，回送真实收据。两D只读各自L1/Inbox/DA/DEP/config。K1/K2首批刻意延迟必须在明确外部输入/队列层表达，保留准备时延与服务曲线，不能藏每case程序分支。

## 最早开发 smoke 与正式门槛

优先一条K4开发smoke：NO_TARGET零交易；B第四份及时回复后才形成mask2；广播后B掉线/C恢复不改原payload；控制生效但无首个G不得标恢复；下一次最迟收录推得a_max+6.75赶不上h2/42时WINDOW_BUDGET且零第二笔；公共Expire后HALT，恢复心跳至46s零Force/零唤醒。具体时刻按F1冻结输入和真实位置查首次偏差，不能回填预测结果。此次只计开发smoke，不当四条正式通过。

第一份真实bundle立即交FS04：明确原始帧/journal定位、签名/正文/祖先、同位置GFR/治理快照、G/Inbox/双D完整前缀的实际缺口。缺证据INCONCLUSIVE，不以部分reader强报PASS。K1/K2/K3冻结整次覆盖h60/h40/h20的实际G提交，逐高查native hash/root/DEP/普通交易及N64父origin截止、40s服务与A/S事件。

正式验收在同一干净且独立复核的集成SHA、同一binary上完成规定快速矩阵、K1–K4、K2命名Grant处650ms对照；暂停点以实际冻结合法入口为准，不假定必须第一条Grant。四条通过后再校准资源、跑长跑与暂停对照。所有新修复有新SHA并复核受影响范围，有限证据不扩成协议证明。
