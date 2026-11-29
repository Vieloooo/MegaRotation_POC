# RS05 独立预期 v1

文档基线 `c8a923427f7778fef7885f4af2cc53f73ab308aa`，Force 后代码祖先 `3fbf7a672271068d2e2a4cd7f8af465f521a6abc`。本版只从冻结文档推导，候选证据状态为 **NOT_RUN**。本目录的 Git 提交识别本版，报告另记逐文件 SHA-256。规则或场景变更须把文档基线、受影响的检查项与预期一并升版。

| 输入 | 冻结内容 |
|---|---|
| [RESUME 专项](../../docs/milestones/RESUME专项测试规范.md) | 方案 A，短轨迹、§5/6、整窗及长跑判据。`407d824f899394c24d04034a083e9657ff41a71b18ef35d8db158c388d0c01aa` |
| [委员会规范 §12](../../docs/milestones/多签委员会轮换状态机规范.md#resume-broadcast) | 三次完整水位观察、发布路径、独立双签与广播前复查。`aabd5dc064dfc68f8251b1d84751a547562d0d1aa6eef89c2198fff99e6d217a` |
| [M5 窗口算术](../../docs/M5恢复后分叉的原因与窗口选择.md) | 只读主网块头与固定 L2 对照。`385cdd9d6c764057aa2277a7cb8243548dc34400d3f449c65d6c9e0a7aa3a29f` |
| [v10](../../../formalization_v10/poc_design_zh_v2.md) · [派工](../../docs/milestones/resume-suite/README.md) | v10 协议、v2 mock、P0 组件合同。专项参数及委员会 §12 用于本轮；旧 M4/M5 封存按原合同解释。 |
| [BFT 设计入口](../../../DESIGN.md) | Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`；固定设计映射 Chan–Pass Simplex（ePrint 2023/463）及 Commonware `v2026.10.0`（`92a2f68`）。本轮 3 个独立 5 人区，各自 N3f1，f=1、quorum=4。 |

RS01/06 可先用[原始证据交付表与报告约定](evidence.md)对接。协议预期见[短轨迹、整窗和长跑](expectations.md)及[边界表](boundaries.md)。[报告 schema](report.schema.json)描述 RS05 输出草案，原始包编码和接口版本由协调者另行冻结。

证据层级按实际使用标记 `end_to_end`（真实本地 15-worker 和合约路径）、`component`（生产入口/定向注入及其边界）、`independent_replay`（独立规则重放或算术）。旧 M1 健康运行、Force K1、M4/M5、D 和切面向量提供已知边界及解析工具。本轮 E/P/B、整窗、长跑配额均待取证；旧 M5 的 N4 只覆盖其原约定。涉及共用路径的变更，按受影响范围补同候选回归。[M1 封存](../../docs/milestones/results/M1-healthy-smoke-result-zh.md) · [Force 封存](../../docs/milestones/results/Force四个短场景测试报告.md) · [M4 定向向量](../m4-resume/replay-vectors/README.md) · [M5 检查说明](../m5-auto-resume/README.md)
