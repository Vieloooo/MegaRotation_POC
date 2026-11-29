# FS05-D v1 · 统一输入与准备归档

基线 `82fc03a2fd3140dcc7605204319bce8827a3fd89`。Lead 于 2026-11-28 接受 v1 后冻结，先于 Builder 实施。本阶段交一份数据驱动的 prepare-only 入口、四份短例、一份长例引用和结构探针。验收边界是准备产物。真实运行、FS04 判定与重放由后续集成候选承担。

## 依据和所有权

- F1 §§1、3、4 规定故障、N64、批次服务、冻结前缀与长跑。首批时序按原时间线“正常块和批次”，健康 h1 在 b6/t12 收录。FS05 §§2–7 和公共接口 v1-r2 §§2、3、5 规定分文件输入、物理事件与证据绑定。FS01-I 提交 `a0ce12ba328a6a83c39b447d8e84b627b5088609`，合同 SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。[F1](../../../docs/milestones/Force专项测试规范.md) · [逐例时间线](../../../docs/milestones/逐例时间线-Force与RESUME.md) · [FS05](../../../docs/milestones/force-suite/FS05-统一运行器与案例语料.md) · [协调冻结](../../../docs/commander/force-suite-20261128/interface-freeze.md) · [公共合同](../../../docs/contracts/force-suite-v1.md)
- v10 Session §§3–4、GFR §§3–5 和 Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` DESIGN §3.1、Commonware 2026.10.0 Simplex / N3f1 区分进展证据、4/5 独立 signer 的 Finalization、正文/祖先验证后的连续交付。公共完整、G 接纳、Inbox 收录和双读者独立 D 执行各有原始证据。FS05 只保存输入与引用。以后由 FS04 独立检查实际输出。[v2 依据](../../../../DESIGN.md) · [FS04 来源预期](../source-expectations.md)
- 单 writer 可写 `poc/scenarios/force-suite/{run.py,validate_inputs.py,README.md,profiles/**,cases/**}`。结构测试、独立复核与本合同分 owner 写在 `poc/verification/force-suite/tester/`。共享 schema、Hub/真实 CLI/类型、L1、策略、交付、oracle、proto、ABI 和旧长跑文件保留各自所有权。

## 准备入口和入参

`python3 -B poc/scenarios/force-suite/run.py --candidate FULL_SHA --profile PROFILE --case CASE --input-root ROOT --binary PATH_TO_M1_SMOKE --binary-sha256 HEX --output NEW_DIR`。该入口仅准备和封存，可加 `--pause-grant NAME` 登记成对重放意图。结构检查入口 `python3 -B poc/scenarios/force-suite/validate_inputs.py --profile PROFILE --case CASE --input-root ROOT`。以上参数属于 FS05。计划启动的共享程序固定为 `m1-smoke`，所有案例使用相同候选及同一二进制哈希；计划 argv 标记待 FS01 定版。准备过程只读二进制，不启动它。

1. 完整 profile 采用既有 schema 的 SuiteProfile；case 采用 ScenarioInput 除 profile 外的字段，逐项组装；归档三份原始/组装字节。六个 FileRef 使用全零摘要的分发模板仍按同一共享 schema 验证，只在显式 `--structure-only` 模式允许准备；准备正式输入须有真实 registry、public_config、policy_history、dep、workload、clock_and_links，逐项验证相对输入根、原字节及角色。遇到缺失或占位材料给出具体缺口。模板、synthetic 及全零摘要均不能标为真实输入；不为模板另造接口。
2. 校验共享 schema、版本、封闭字段、重复 JSON 键、精确整数/u64、时间单位、N64、身份/掩码、批次 ID 唯一、同 tick 合为一批且属性不重写、freeze/stop/hard_end 组合、有限资源。拒绝越根路径（含符号链接逃逸）、错摘要/后端、未知动作、预设控制/Force 目标与预期 G/D。case_id 只作归档标签；运行行为只由输入字段决定。保留 registry 的真实物理身份和密钥映射。fault/scheduler/workload 分字段保留；本语料取 20261128/42/42。
3. 要求完整 40 位候选 SHA 等于实查 HEAD、工作树和暂存区干净（含未跟踪文件）；校验有名二进制的实际字节与外部期望 hash，并分别记录其来源，哈希一致本身只证明字节身份。检查准备前后候选和绑定。profile 原文 SHA-256 是 config_hash，组装场景、case 和所有原始依赖分别绑定。重放复用 run_id 和输入，冲突绑定拒绝对照。

## 物理输入与结束

下表为预登记的 adapter 选择。表中秒均精确换算为整数微秒。A/B/C 是物理 R0/R1/R2，五位掩码取注册表低位在先；三/四/五人取 7/15/31。“离线”同时把 reachability 与 participation 置 0，恢复同时置 31。batcher 开关只控制服务可用性。所有输入按固定 tick 投递，实际公共接纳与收录位置进入后续复核。

| case | 外部事件（虚拟秒） | freeze / stop / 硬终点 |
| --- | --- | --- |
| K1 | 11.250 C 探测降至 7，21.800 恢复 31。41.250 B 探测降至 7 且关闭生产和发布。batcher 在 [54,73.700) 关闭，给此前 h40 留出实际交付时间；开放后距 b37 有 300 ms。 | 首次 G 覆盖 h60 的整次提交、双 D 验完整前缀、120 s |
| K2 | 11.250 A/C 离线并预置丢治理 lane 下一广播应答。30.450 A 恢复。32.250 只关闭 B 生产（h22 的参考接纳后），探测保持健康。batcher 在 [14,33.700) 关闭，保留创世后 h1 的 b6 路径；开放后距 b17 有 300 ms。 | 同上，h40、100 s |
| K3 | grace=3 s。11.250 A 离线，扣留具名慢公共读者 `slow-gfr-control` 的 `l1_control/b8`。24.250 关闭 B 生产，位于 h14 参考接纳与 h15 槽之间。27.200 归还真实 b8 控制材料。B、C 探测保持健康。 | 同上，h20、100 s |
| K4 | 11.250 三区同时离线。13.800 B 两 mask 置 7，14.800 两 mask 置 15，16.250 B 离线。18.800 C 恢复。43.800 A/B 同批恢复。 | 无冻结，固定 46 s 结束 |
| 长例 | 只引用原 `force-long-v1` 原始文件，fault seed 20261128。保留 1 头 + 60 数据行、SHA-256 `952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2`，用原生成器原样复算；同 tick 原子批按 §3 保留所有源行号。DEP≥2048、L1≥1024、余额≥10000。 | 当 tick 所有因果事件完成后在 1800 s 冻结 p*/H*，同一系统继续到 1860 s；1840.5 s 的整前缀核验交 FS04 |

其余 grace=8 s。短例的硬终点是诊断界限。早停必须取得冻结位置处含 padding 的整个前缀、两名独立 D 读者的完成证据。K1/K2 的首批槽、K2 的 h22、K3 的 h14 均由 FS04 核验。若时序偏离，保留原输入、实际位置和首次差异。

## 准备归档与验收

在分配的数据根内排他创建新 attempt 目录，保留原输入、命令、hash 及错误。manifest 使用独立 `fs05-preparation-v1`，记录 run_id、attempt_id、候选/dirty、合同、schema、独立期望、profile/场景/引用、二进制/backend、工具链和 lock、三个 seed、实际/计划 argv、预登记暂停、限额、缺口与阶段。准备状态固定 `execution_started=false`、`pending_real_cli=true`、专项结论 INCONCLUSIVE；缺少实测位置/签名/报告留空。K2 和长例的复跑预登记同一具名 Grant 边界（首次受控 Grant 发出前）、650000 µs 宿主暂停；attempt 元数据不进入逻辑输入、签名或虚拟帧。

有限归档预算预留 manifest 和错误记录。超限保存已收字节的索引、最近已知位置、截断/未完成项和 RESOURCE_LIMIT；失败目录保留，重试另开目录。准备失败单列 REJECT/RESOURCE_LIMIT 等原因。后续真实运行以 FS04 明确违例或服务承诺超界优先 FAIL，随后缺前提/证据/覆盖或资源中断为 INCONCLUSIVE，全部必测、覆盖和重放完成方可 PASS。K4 的预期 HALT 由 checker 判定。

结构验收覆盖五份 case 的同一程序与参数绑定、换归档标签唯一路径、错候选/dirty/hash、synthetic/占位、未知字段与预期注入、重复键/跨根/u64/相同 tick 冲突、冻结/截止不一致、长例原字节复算、attempt 不覆盖、小归档限额与暂停元数据隔离。每项保存命令和输入指纹。本阶段只跑轻量结构探针。

FS01/03 须交真实六项角色材料、其可验语义、读者 ID/对象路由、公共二进制来源和最终 CLI/Grant 暂停挂点；FS04 须在同一集成候选检查实际 cursor、区域进展、完整 D 前缀及失败优先级。长跑运行限额待通过短例后校准。以上缺口在准备归档中逐项列明，维持未执行状态。
