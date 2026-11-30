# N64 安装容量的独立冻结判据

冻结依据为 RESUME 专项 §6、I1 原生合同 §9、独立预期 051f1867ad92ead813f64b30ce45e0b4e54ab656，以及 b813a511c86530e03d7a4b56f7b8f3a9f4eeabd2 的既有 Hub、worker、journal 和实际 E2 归档。RS02 容量交接 SHA-256 为 88f216c1fa4f6f99dd97d1820dd6f8c5d8b18aead34703f0c473beb2c238140a。本文在读取新 N64 编码或接线候选前定版。 [专项 §6](../../docs/milestones/RESUME专项测试规范.md#短轨迹通过后的种子长跑) · [I1 原生合同](../../docs/contracts/task-contract-i1-v1.md#9-journal-restart-and-termination)

## 原件与向量

- N64 固定 N=64、Expire=30s、SessionEnd grace=3s，DEP h1–h2048，L1 头至 b1024。profile SHA-256 为 7c7b2e21402def2abbfc669c7809206ec468f66464b50f5e9369c98bd13b6432，DEP 为 432f3161df20e07ce6ad090e999489a9cc123aebfde9e24cc2b186af4a6bc245，L1 为 1e7fc59313c9ac2ddc48c38cba6aee39a01b0eaf01161dd9ca65ad779e5bcb28。N28 共用这份 DEP 和 PublicConfig。按可信入口预绑定的 run ID、profile SHA 与 cutoff 验 SuiteRun 和安装版本资格。未获授权的输入自行声明 long 档须被拒绝。
- 对 h1170、h1588、h2048，各取完整、可执行的本地定向切面。保存具名 D 来源、实际配对 CursorSet/ResumeRecorded、收录位置和原始 L1/DA/DEP。由独立 D 重放逐高 parent、origin、DEP、Kept、native hash 和执行后状态根。前缀长度独立于控制 target。另测 D 已高于历史 target，保留全前缀和当时执行锚。
- 每个高度分别覆盖冷 Launch、复用已终止 worker 的热 Install、初次安装和夹具内允许且可证明的最长历史。记录已验证 AnchorStep 数、各段物理链长和整帧字节；若步数最大与整帧字节最大的合法样本不同，保留两者。历史从所选切面出发，使用实际 descriptor、完成位置、ancestry、Final 和历史 Plan，连接到当前安装锚。空贡献会话按原规则过渡。h2048 作为 target 时固定 DEP 的后续高度已耗尽，仍可验证两种入口。大前缀加长历史可用合法的较早 target 与完整保留前缀组合，历史终点落在可用数据内，缺合法原件则留缺项。
- h68 旧见证来自 b813 E2 完整封包 070a9e33c579737c74b9e3412e275de64a06a7e55f233fa1926f1a1547e5afbb。cut 原字节 101,802 B，SHA-256 c0c3d7bf23d27e6cf227d7f8762e3cfcfcf79c5499c5322ffe7fc08ac845939d，切面域摘要 2682443d364393e0aa745c108eb5333f1085ffdc14a100a4e4759b057fcdebd7。worker-10 冷 Launch 当前锚 h68/b32，payload 868,475 B，SHA-256 24d92a4a537060641aa130f9784ce68d4489776a35a9f61c142603e75f9bf143。worker-0 热 Install 保留同一 cut，当前锚 h78/b41，一段真实历史。完整 dispatch 339,050 B（37 B 头、158 B Grant、338,855 B Install），SHA-256 a5dba62f6b5c8967f85bd491a28501b5d83da939c24d8181ae8a8886be54d747，journal 序号 2144，逻辑步 13563。保留软件原来的短测字节、域和重放结果。 [b813 E2 原包](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06/formal-b813a51-E2-20261129T213827356533502Z-002/manifest.json)
- 既有 47549a3 E2 归档中的最长观测热历史为 8 段，r8 当前锚 h148，Install 395,376 B，SHA-256 ba732188afd390c5a020ad0ba8c38600acac2aac5e36cb2e59aef0c95d1cbee8。归档内最长观测冷历史为 2 段，r2 当前锚 h88，Launch 884,585 B，SHA-256 efc8ff626e38c1f7baa20c30dc1f60b3877bd91a977092d5b40f3e64cdf7d04a。两项为历史样本覆盖，N64 的最长合法历史由该夹具的实际完整受证轨迹决定。

复算旧十进制字节数组中仅含固定 DEP 的必要前缀，h1170、h1588、h2048 分别为 **4,197,357 B、5,706,941 B、7,370,827 B**。这些是旧表示的下界。h1169 的下界 4,193,755 B 仍不足以判定完整旧帧可容纳。h1588 在末轮两侧恢复后确有合法新释放时才构成现场下界。h2048 是供给与容量夹具边界。 [RS02 容量交接](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs02/n64-capacity-handoff.md)

## 验收

| 判据 | 从原件核对的结果 |
| --- | --- |
| **完整外帧** | 用实际 encoder 和受控 worker ingress 取整个帧。4 字节大端长度字段计后续 payload。冷帧包含 Launch、Install、PublicInputs 和 SuiteRun；热帧包含整个 dispatch、目标 CID、内嵌 Grant 和安装内容。旧热头为 1 B tag、32 B CID、4 B Grant 长度。4 MiB 等号是 payload 4,194,304 B，连长度字段为 4,194,308 B。单列热帧内嵌 Grant、普通 Step 和 Ack 的旧 1,048,576 B 界。保存整帧摘要、版本、声明与实际长度、各段分界。 |
| **长度边界** | 合法完整夹具通过发送与接收；每种安装入口测 4 MiB 等号和 +1。若合法 canonical 编码无法凑到精准等号，则用真实 transport 接口测边界并注明层级。空帧、截断头/体、声明/实长不符、内嵌 Grant 错界、尾字节和超长解码结果均留证。journal 另验普通 16 MiB 与可信长安装 32 MiB 的记录体边界，连同独立记录外封。 |
| **还原字节和域** | 传输原字节和还原后的 Install/Launch、canonical ResumeCut 与完整历史材料分别归档。逐字节校验还原，单独复算传输摘要、切面域 PoC/Derivation/ResumeCutCheckpoint/v1 和实际持久记录的安装摘要。旧安装域 PoC/Force/M1-install/v1 必须可重放。新版明确其受证域及覆盖范围，通用旧域和版本间误用须被拒绝。 |
| **语义绑定** | 具名 L1 的收录块与配对位置、D 全前缀、目标 h′ 和实际 target origin、执行后根、当前安装锚、分支/会话/cid、旧会话 terminal 与新会话签名身份均匹配独立执行。每段 Final、实体 tip、父状态和历史 Plan 匹配原件。错 branch/cid/reader 或改变历史 parent、实际 origin、root 和签名须在成功 Ready 或新签名前拒绝。签署 origin 和实际执行 origin 各自核验。 |
| **版本和损坏** | 覆盖未知/降级或跨档版本、合法版本单点损坏、截断、重复或冲突尺寸、帧合法但内层不合法。保留实际 transport、Reject/Wait 的失败类型；核失败前后的执行状态、有效签署及末提交。旧 N28 用同 configRef 的旧绑定重放，保持其输入字节、旧上下界与原逻辑输出。 |
| **重投和 journal** | 合法提交前故障、合法提交后未释放 Ack、已提交 Ack 三种边界分别验。失败尝试不得建立成功 Ready、释放效果或推进有效末态。提交后同原 Grant 和完整 dispatch 重投返回原逻辑 Ack、原 durable step/hash 和效果次序，同逻辑步更改任一绑定/dispatch 字节必须拒绝。按受控入口验证新 CID 安装和旧 CID terminal，保留旧有效签署，核末提交与真实 88 B head。这也适用于声明支持的重开入口。没有相应支持时保留原 journal，按既有入口 fail closed。 |

旧帧以 b813a51 的 m1_smoke/hub.rs:1752–1798,1894–1936,1970–2024、m1_smoke/worker.rs:44–74,110–141,274–318,374–436、native_wire_support.rs:7 为准。旧 history 每次真实 RESUME 清空，后续实际 assignment 的不同实体父锚才新增一步。journal 原件按 native_step_journal.rs:37–54,356–410,417–508 验证记录体与前后摘要；独立解析各编码的原始字节。跨版本比较独立重建的逻辑状态及效果。已有普通 open_recovery 的 16 MiB 和 M1 dispatch 限制分别保留，新增可重开能力须用实际原件证明。 [独立切面重放](../m4-resume/check_cut.py)

每案记录候选、encoder、worker、checker、固定输入和原件 SHA，实际完整帧长度、首差、重投和末提交。以上为容量与受控安装组件验收。N64 正式长跑仍使用六轮实际故障、1,800 秒 p* 和 1,860 秒双 D，以及实测资源与 650 ms 配对。P1/B1 和短测队列继续保留各自封存原件、范围及独立判定。
