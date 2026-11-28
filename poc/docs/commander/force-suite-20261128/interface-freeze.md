# Force 接口冻结：组件开发基线 v1-r2

2026-11-28，协调者接受FS01-I修订 `a0ce12ba328a6a83c39b447d8e84b627b5088609` 作为FS01-R/FS02/FS03/FS05组件开发接口。公共合同 `poc/docs/contracts/force-suite-v1.md` 的SHA-256为 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`；独立来源预期仍由FS04先行提交 `32c8ef5231d38d9e4295f13c69d94314130130b3`，其P1检查点 `d8f3745f1d0e1f72cb36bf75501c1bc5589730bf` 与最小消费者合同 `f790cdde397b2dc06b83b65e4c3403bc0f86b69a` 可消费。

冻结依据：协调决议7684f21的三项边界落实；FS01修订有独立静态/边界复核、13项schema检查及完整归档，未声称运行验收；FS04先于实现冻结期望，原e9接口可启动短轨迹消费者，修订a0的跨功能只读复核仍在继续。若其提出具体语义阻塞，协调者修订具名合同并通知受影响方；不能以假定它已接受全部实现替代复核。

冻结范围为字段语义、owner、版本/证据绑定、提案半开期限/payload换号规则、治理离线快照范围。它不是FS01或F1通过。原始Grant/Ack/journal字节定位、签名/正文/祖先解码及完整G/D前缀验证必须在真实集成验收前闭合；当前消费者对未支持事实保持INCONCLUSIVE，不能删门槛换PASS。

## 本轮实施分工

- FS01-R优先交最小可编译共享DTO/接口提交，再做同一身份两次cid安装、关闭/签名历史与连续受控运行。批准新增 `m1_smoke/force_suite/types.rs` 并完成同crate模块登记。为多cid必需的 `native_config.rs`、`native_replica.rs`、`native_step_journal.rs` 最小适配单独归FS01；有明确修改再记录准确清单。proto、公共crate types、manifest/lock或ABI变化仍交协调者单writer决定，不自动扩大。
- FS01在实现阶段明确提出的 `poc/prototypes/i1b-runtime/src/driver.rs` witness切换最小适配也单归FS01：仅在旧cid已持久终止、其运行静止后切换新cid的验证上下文，保留旧签名/terminal/witness证据并做针对性回归；不借机建设通用runtime热切换框架。该R2工作不阻塞R1共享类型先行提交。
- FS02从同一step实现认证探测、C2守卫和多请求policy/签名对账，先交小组件及接线说明；不能写Hub或共享types。共享Rust类型由FS01提供，不因等待类型实现而另造协议。
- FS03复用Batcher/Certifier/DA/独立D，先交连续FIFO与N64的薄adapter/服务事件，再接真实G/L1；不改治理或共享driver。
- R1共享类型发布后，FS02/FS03可分别写专属 `poc/prototypes/i1b-runtime/tests/fs02_component.rs`、`tests/fs03_component.rs` 作为Builder组件回归harness，按路径加载自有模块并重导出上游types；不抢写共享mod.rs，也不占用Verifier的independent路径。正式Hub模块登记与接线仍由FS01/集成writer负责。
- FS04-P3提出实际step批量端口后，FS02另获准 `poc/prototypes/i1b-runtime/tests/fs02_rule_batch.rs`，及必要的 `tests/common/fs02_fixture.rs` 测试fixture抽取；只实现单进程carrier/fixture glue，生产算法保持受验版本。FS01负责所需实验命名空间模块导出；FS04负责独立生成与判断完整矩阵。端口只做少量smoke/认证负例，绝不把proposal或callback数当有效链上控制，也不阻塞G1/K4开发通路。
- FS04继续最小oracle/checker与接口复核，明确组件可判定范围和未解码事实；用户要求的F1必测保留，新增全面笛卡尔积不阻塞首条真实通路。
- FS05先交统一输入loader、四份case配置、日程/manifest/结束条件和测试编排，不预设Force输出。先开发后等集成执行，组件checkpoint可释放槽位。

保持五个活跃job上限。FS06在第一个组件job释放槽后接入。所有功能chat为Ultra/default，内部6.2角色effort不变。重build/仿真取唯一heavy lock。先打通共用程序的规定测试，不增加生产系统、通用框架或完整原生恢复工程前置。

协调基线仅汇入精确的接口/schema/独立来源与协调记录提交；原运行逻辑不变。FS01/04原始提交ID保留可追溯，后续组件/正式验收必须使用命名的新集成SHA，不改绑旧报告。

## G1 delivery leaf 转交（2026-11-28）

协调接受FS01交接提交 `4ee5bc8256931133ca3ad565ad11fa21b8f14f1d` 的 `poc/docs/force-suite/fs01/g1-delivery-handoff.md`，从代码基线273e6f7后的同一提交在原FS03 managed工作树建立具名新分支。FS03唯一新增源码owner为 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/g1_delivery.rs`（含inline tests），必要时用原批准fs03_component测试harness。FS01明确不写leaf，仍独占mod登记、Hub/GFR停点/原件、唯一Gateway、nonce、各role投递、Grant/Ack释放与全局证据。原受验delivery/delivery_source算法不在本次改动范围。

接口只是原组件薄转发：真实精确G pc与原件、sealed L1前缀/cursor、DA由外部按角色投递；PreparedBatch不直接入队；两个D不接G或case。私有seal使用既有真实Anvil harness，不造JSON。先可编译接口/最少必要验证，实际h1 Inbox/双D由FS01同binary集成。已验组件和开发smoke不能升级F1结论。任务派回原正常completed聊天，不恢复人工停止聊天；最大五活跃上限不变。

## 具体边界补充（2026-11-28）

- FS03原owner另获准delivery.rs仅新增从现有私有Plan读取已保留LegacyTerms的只读accessor（若leaf确需）。prepare返回WAIT仍可能已有持久nonce；leaf把真实terms交Hub，不能据WAIT释放/复用nonce。不改原交付算法、Plan生命周期或签名历史，不为getter另建存储。新候选明确标出这项与a952字节的差异，原受验报告不改绑。
- 原FS02独占F15同键APPLIED最小guard修复及直接回归，冻结合同fs02-applied-samekey.md；新提交按owner消费，FS01不默改组件。当前K4不依赖此边界，仍优先G1/FS03。

## FS06 actual companion格式分支（2026-11-28）

接受FS04 90b65938cd32e3e33b719ea192ffb232335865fe的现有API/字段交接，FS06独占原replay/和web/force-suite路径做单viewer薄适配，合同fs06-actual-companion.md。P2原pin/校验不变，不改FS04 checker/schema或生产模块。上游最终已验checker/报告pins到达前只做格式准备/fixture回归，不宣称真实630已导入验收；到达后同一候选验实际31k分页/首差。真实scopedFAIL与wholeF1 INC分开显示，不生成P2完整coverage。

## G2正式入口与新009检查（2026-11-28）

009真实K4纵向开发smoke已封46s。共享EndCondition透传、权威G冻结p*/完整前缀、双D覆盖停和long1800freeze/1860继续只归FS01，合同g2-freeze-end-handoff.md；现有650ms Grant暂停/K3 grace声明式链已接通，不另写case程序。已验FS02 b500→20ade按源提交集成，其他owner不写reducer。新009原包检查只归原FS04 actual_g1/专属independent，合同fs04-actual009-handoff.md；仍共用decoder、不调用生产GFR/D作oracle、不为缺证加全系统snapshot前置。FS06已完成静态页并明确释放fce4 hold，旧8b报告/pins/630页面均保留。

## G3必测接线与Final独立crypto补口（2026-11-28）

G2代码642已获窄验收但无实跑。根g3-pair-reader-handoff.md将已执行baseline依赖binding不一致、K3 slow-gfr-control无真实reader两项必测缺口归原FS01 shared writer；只修现有runner/真实独立读者，不改case输入追覆盖，当前固定轨迹未触发的通用q恢复不在本轮扩修。原FS04获fs04-actual009-handoff.md追加的通用Final独立CLI切片，限actual_g1/自有helper及必要私有build文件，用固定Commonware公开证书codec/crypto；不改旧native-engine-fresh helper/root Cargo/lock/子模块，不跑生产GFR/D当oracle。正例+7拒绝样本实际验证前不得close crypto gap。两个feature仍各单writer、Ultra/default，内部6.2角色effort。

## G3真实K3执行与前缀检查（2026-11-28）

G3 codeb431/binary438已窄验收，原FS05按fs05-g3-live-k3.md只读使用105f caller执行首条实际K3，105f保持b431/clean source lease。FS04复用959已验helper，按fs04-g3-k3-prefix-handoff.md并行来源/完整prefix准备，原始新包未sealed不验尾段。实际发现未有B h14，Force沿用h1/r1，属于关键覆盖未命中、不能改实际状态或直接当错选区；原FS01仅按fs01-k3-h14-triage.md只读诊断，数据盘输出，不写caller源码/HEAD/文档、不编译/另起SUT，不改故障追覆盖。

## G4待租约解除的迟入修订（2026-11-28）

只读triage确认24.0075首Build错误取h11，先于24.250 production cut；修订必须同时覆盖slot(c_start)、虚拟padding执行前态、digest物理祖先和完整交付，不伪造中间physical或Final，不改故障时刻。根g4-late-entry-physical-gap.md仅在FS05当前执行/封包结束且sourcehold明确释放后派原FS01实施；新增明确owner为native_application.rs及原profile/hub必要适配，未派代码任务、当前105f仍b431。公共Merge/metadata/bridge规则与子模块保持，不把G4扩成全系统恢复。

## 首K3封存后的租约交接（2026-11-28）

原K3 bundle8585802f…/outer28fa6e09…到51.510250/H20，FS05明确确认15workers及全部runner/封包进程退出、无锁、源码读完。sourcehold已释放后才续派原FS01 G4代码及原FS04 sealed验收；合同fs04-k3-001-sealed-handoff.md给全hash和frozen cut，覆盖未达/两次收录与一次已应用分列。G4新构建可固定release并保持overflowchecks，先实跑测量不承诺收益；不能重绑旧debug数据或混用同一suite binary。
