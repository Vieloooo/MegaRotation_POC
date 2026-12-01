# RESUME 封存回放独立复核

离线原件与预期先于实现审查冻结。协议判断来自各封存的独立报告。本轮运行的是回放投影、来源校验和呈现检查。样本、失败包和活跃 N64 都在复核范围之外。[独立预期与真值坐标](independent-expectations.md) · [冻结合同](contract-v1.md)

## 首版实证与定向复验

| 履约规则 | 首版行为及影响 | 修正版证据 |
| --- | --- | --- |
| 已选前缀，含同虚拟时刻的原始行序 | 首版 `resume.js` 相同 tick 排除另一源，令向前移动时状态消失。E2 在 raw 54112 显示完成 h79，到同一 91,510,000 µs 的 e48178/e48190 消失。第四人晚到 raw 38889 显示 h69 补位、h70 首实体，向前到同 tick e37031 这两项消失，过 5 ms 的 e37038 才重新出现。 | E2 修正预览用明确的合并展示序切前缀。raw 54105 的 D-B 为 h77、raw 54111 为 h79，两个游标均未显示终点。raw 54112 首次显示 h79 终点，e48178 和 e48190 仍保留它。raw 33354 的激活也在 e32417 留存，G-A/B 分别只到 h68/h1，直到 e32455 才同到 h68。 |
| 工程指南 §7–8 的公共 HALT 与下一 regular | 首版 `resume.js` 只认识 `Regular`，真实 `SessionAssigned` 的原因是 `Handoff`。E2、B1、第四人晚到能看到原块但缺下一 regular 首块信号。E2 raw 9830 已发生 HALT，职责卡仍保留 `Genesis`。 | E2 预览 raw 9830 当前职责为 HALT，raw 51213/h79 形成下一 regular 首块，末端还保留。 |
| 按已记录的实际故障展示 b61 | `project.py` 首版未取 `runtime/boundary-receipts.jsonl`。原件行 1 与行 2 分别在 81,150,000 与 122,000,000 µs 记录当前确切 `original_tx_held` 与 `same_object_reoffered`，均同 action_id、`[71,71]`。缺此信息会掩盖 b61 达到父窗口末块的原因。 | 修正版增加路由回执源，单独行序和字节坐标。最终导出实测见下。 |
| 次级报告绑定与可点原件摘要 | 首版仅用独立报告的 `provenance.evidence_manifest_sha256` 做绑定检查。部分已列为归档来源的次级证据自带 manifest 摘要但未比较。`project.py` 的展示路径还复制了一些未经内容校验的引用，比如第四人晚到已投影的 q241 Espresso `.pelg`。 | 最终导出与负例见下。 |

首版全量导出静态核对覆盖 15 个运行 gzip、15 对独立报告和 manifest、30 个原事件文件全 SHA-256，以及 486 条跨案例定位抽样。样本均从归档对应字节位置读回，原 seq、tick、kind、event ID 相同。首版界面复现用实际 gzip 的内容，执行了候选 ResumeReplay 的前缀 reducer。首版 reducer SHA-256 `6cf10ffda545b1a17c509bedbbb190df6bc71515854cce48fd92d0d9b8842603`。E2 修正预览嵌入片段 SHA-256 `4307462dd71a27825647801b50df57b5819979fb3335b7113dee5b5cdd51b155`。首版全量静态检查耗时 7.20 秒，峰值 RSS 290,616 KiB。

## 冻结成品

成品位于 `.build/commander-jobs/resume-replay-20261130/`。`index.html` 24,435,810 字节，SHA-256 `f8bd6220f693d040292062250c1d6a3f0e2784a8ef8120777e0d70ce2f25aede`。`provenance.json` 41,219,133 字节，SHA-256 `373338a1d7d507e6cf3b62d6f630049e2e542a9b1c8f5cdb69dc98653228182b`。其中 12 个播放器、导出器及目录源指纹逐项与当前 checkout 完全匹配，7 个 CSS/JS 的实际字节亦嵌入该 HTML。[离线成品](../../../.build/commander-jobs/resume-replay-20261130/index.html) · [源文件指纹与投影索引](../../../.build/commander-jobs/resume-replay-20261130/provenance.json)

| 检查 | 结果与范围 |
| --- | --- |
| 精确来源与事件坐标 | 15 个 gzip 的 SHA、大小和投影版本均匹配导出索引。15 对 manifest/首独立报告的 SHA、大小及完整 `coverage` 匹配原件。30 个 `runtime/trace.jsonl`、`runtime/events.jsonl` 文件全量复算 SHA。每条投影行检查各源 seq/tick 单调，486 条抽样或具名行验证半开字节范围内的原 seq、虚拟 tick、kind 和 event ID。E3b 的 24 条、b61 的 2 条路由原件全检 SHA、半开字节范围、tick、event ID、状态与原因。B1、Certifier 臂的路由流在原档为空。 |
| E2 暂停配对 | 核对真实 `E2-pair-runner.json`、六流报告中的同一 runner 对象、两臂 manifest SHA。每臂的六个文件均核对真实路径、大小、SHA 和导出引用。暂停回执保留 650,811 µs 实测值和虚拟 Grant 10,001,000 µs。两臂原始 runtime trace 均定位到各自文件。 |
| 15 项状态投影 | 12 个恢复运行逐项验证目标锚、首个实体、下一 regular 首块、所记录终点、四个读者实际同高的原生哈希/执行后根。E1、E3a、B1-batcher-b31 在绑定独立报告中有零控制项，状态不显示控制、激活或恢复终点。以同一轨迹的零位置重算前缀时，只显示该位置的已知状态。E2 早期 raw 1176 的 D-A 无 h1 原件，后续同 tick 前缀按首版复现场景逐序通过。 |
| 第四人与首槽缺料 | 两案都在 h69 记补位、h70 记首实体。第四人实际 raw 38888 前缀只有补位，raw 38889 和同 tick e37031 保留首实体 h70；双 G 执行行明示两种块类。第四人具名部署范围沿 b348c8e 开发包。 |
| B1 与 b61 | B1 对照 G[h2] `357139b9…` 和 D[h2] `1a552270…`，两者执行后根也不同。恢复后 h71–h81 的四读者原生哈希和执行后根全匹配。b61 暂扣和放行为同一 action_id、分别在 81,150,000 和 122,000,000 µs。`e128601` 显示 b61/0/0 仅 `[71,71]`，`e130984` 显示 b62/0/0 为 `[72,73]`。双 D 的 h71、h72 因果位置各为 b61/0/0、b62/0/0。专项要求 h71/h72 同批进 b61 的输入仍未覆盖。 |
| 归档与导入负例 | 互换同 run_id 的 E2 正常/暂停报告并使用对方的正确原摘要，两方向均拒绝。E1 接 B1 独立报告拒绝。四种实际次级报告跨包互换拒绝，分别覆盖具名 B1、第四人索引、B-first 审核、b61 proof 和按案例选取的 E-first 历史索引。E2 runner 改同长字节被 SHA 拒绝，重算新 SHA 后仍因六流报告中的原 runner 不匹配拒绝。单字节原流改动、真实第四人 q241 链接的副本单字节改动、越界相对路径、越界软链接、重复 seq、倒序 tick、缺时间的 b61 回执均拒绝。 |
| 通用原始导入 | 用 Node 运行现有 `TraceInput.load` 读真实 E2 38,189,528 字节 `runtime/trace.jsonl`。54,147 行、1,591 个 RESUME 更新。HALT、历史切面、激活和终点的原 seq、tick 和 byte start 全吻合。原始导入显示无独立判定。重复 seq、倒序 tick 和缺时间的导入逐个拒绝。 |

候选文件路径与规则实现包括合并展示顺序和前缀读取、报告绑定、文件验证、路由回执投影。各源内部按原始坐标，同刻度跨源展示排序为 runtime → 位置事件 → 路由回执，因果来源仍取原始证据。已显示的失败复现经修复在相同成品重新验证。[前缀读取](../../web/force-suite/resume.js:148) · [报告绑定](../../verification/resume-replay/export_replay.py:38) · [原件摘要](../../verification/resume-replay/project.py:96) · [路由回执](../../verification/resume-replay/project.py:361)

## 复现命令

下列验证夹具在 `/tmp`，运行目录为仓库根目录。Python 3.12.8，Node 22.19.0。报告证据只读。导出索引的全部源码指纹、配对文件引用和路由回执坐标另以一次 Python 顺序读取复核。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-sources.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-output.py .build/commander-jobs/resume-replay-20261130/index.html
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-neg.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-extra.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-third.py .build/commander-jobs/resume-replay-20261130
node /tmp/resume-replay-verifier-ui.cjs .build/commander-jobs/resume-replay-20261130/index.html --final
node /tmp/resume-replay-verifier-local.cjs .build/commander-jobs/resume-suite-20261130/rs06/formal-f60f4a0-E2-20261130T025823183897603Z-001/runtime/trace.jsonl
```

全量静态坐标检查耗时 6.23 秒，峰值 RSS 294,176 KiB。逐案例运行解析器和前缀 reducer 耗时 10.25 秒，峰值 RSS 1,210,592 KiB，此命令在单一 Node 进程内依次解析样本和全量 15 臂。原始导入耗时 6.08 秒，峰值 RSS 338,028 KiB。

本次同摘要独立复核为 **PASS_WITH_LIMITS**，无阻断项。浏览器切场景、实际 seek 交互和旧 Force、M4/M5 的可达由 Tester 单列。独立复核未重跑封存时的协议 checker、密码学签名核验或仿真。封存结论仍受各自观察窗约束，不能推及其他故障时序、输入负载或 N64。

## 最终标签修正版

最终 `index.html` 为 24,435,830 字节，SHA-256 `2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1`。最终 `provenance.json` 为 41,219,133 字节，SHA-256 `d59956f0fa59725ca512cc5546188b918f95c387ff5b7c965e4f51354df4a58c`。上一版同名文件保存在 `label-before/`。逐字节重构确认 HTML 唯一改动是把「封存原件」标签移到 `localModel` 返回后赋值。直接本地导入仍显示「本地导入」。15 个运行的 gzip 数据和嵌入摘要逐字节一致，均重新计算 SHA-256。索引唯一变化是 `resume.js` 指纹，全部 12 个源码指纹与当前 checkout 匹配，7 个 CSS/JS 源码字节均与 HTML 内嵌内容一致。最终成品维持 **PASS_WITH_LIMITS**，无阻断项，前述独立结果适用于该标签修正版。实际浏览器复验由 Tester 单列。[标签赋值](../../web/force-suite/resume.js:53)

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-replay-verifier-label.py .build/commander-jobs/resume-replay-20261130
```
