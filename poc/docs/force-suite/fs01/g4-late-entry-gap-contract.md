# G4 v1 · 迟入实例的 Build 高度与稀疏 physical 链

基线 `b431a1e815967582a464a2898a055995e93c708a`。协调合同 `g4-late-entry-physical-gap.md` SHA-256 `504f0be6355239cffdc3a8404dd70212b1393d57c8eaa84fea5a0d775bab71ff`；数据盘来源草案 `fs01/k3-h14-triage/spec/proposed-contract.md` SHA-256 `3aa5a4ada853a672bf71ea5d2a4611544e3e8026efe5a1d6599517b5c27c1fa8`。旧 K3 首次工作在本地 h14 槽尝试 h11，24.0075 s 返回 invalid。固定 24.250 s 生产故障扣住的是后续工作。原轨迹继续归档。

**适用范围。** v10 定义 slot、Build/Accept、Merge 与公开接纳；本修订将这些规则接到 normal Simplex adapter。FS01 单 writer 只改 `poc/prototypes/i1b-runtime/src/native_application.rs`、`m1_smoke/{profile,hub}.rs`（后两项相对同一 src），测试用内联或既有 FS01 harness。需额外路径时先报明确缺口。保持原 Simplex 引擎、Plan、cid、密钥/签名域、时钟/lease/terminal、受控 Grant/Ack、非 normal fixture、GFR/Force 与 core 算法、子模块及原 K3 输入；不增依赖、协议格式或恢复框架。[v10 Session §§3.5–3.9](../../../formalization_v10/02_session_program_zh_v0_1.md:178) · [A0 §3](../../contracts/force-suite-v1.md:40)

## 四个接点的守卫与输出

1. **受控 Build 开始。** 合法 Enter 后，取本 view 的真实安全 physical parent P（首块取已验证 anchor），满足 NotBefore(P)、时钟安全、输入齐备时，在该项工作真正开始的受控边界取本地 c。以公开 L2 schedule 的半开 slot 算 h，要求 P.h<h 且 h 在固定窗口。将 cid、view/parent、选定高度及所构造的提议 subject 绑定该工作；重试/完成沿原工作对账。在下一槽完成也保留原高度和内容；释放前仍须核 cid、生产门、有效 lease、未终止且本地钟严格小于 stop。未到最早时间/缺料 WAIT，关闭或到达 stop 后不再新签。[v10 时间定义](../../../formalization_v10/00_arch_zh_v0_1.md:108) · [Build](../../../formalization_v10/02_session_program_zh_v0_1.md:196) · [NotBefore](../../../formalization_v10/02_session_program_zh_v0_1.md:232)
2. **执行前态。** 从真实 anchor/已验证 physical parent 的执行后状态起，依既有 Merge、metadata、origin、DEP 逐高 Apply 至 h−1；缺高 ordinary 交易为空。h 的 pre-root 取该真实执行后 root，h 的 DEP 与正常 workload 仍按原规则执行。每个 virtual 高度的 native parent/hash、Kept、执行后状态可复核；本地构造不能向公共 G 提交任何行。[v10 Merge](../../../formalization_v10/00_arch_zh_v0_1.md:530)
3. **祖先与验证。** 首个 physical block 以真实 anchor digest 为 parent；后续按 digest 找齐实际 physical 祖先，沿当前 cid/window 的严格递增高度重新验证执行。缺真实父正文或必需材料 WAIT；已知 parent/cid/窗口、DEP 或 pre-root 矛盾则拒绝。接收者保留原 first_received；5a/5c/5d 失败拒绝，仅 5b 未满足则 WAIT(time) 并以原首收时刻重试。历史 Final 另走原证书验域/subject/门槛路径。[Accept](../../../formalization_v10/02_session_program_zh_v0_1.md:204)
4. **完整区域交付。** 验证过的 Final 可先记录；只有从已交付 physical tip/anchor 至被证明目标的全部实际正文和连接已验证后，按 digest 路径顺序释放真实 physical blocks，各一次。Hub/Publisher 组装相同的稀疏实体链和真实证明，保留发布及 GFR 接纳的独立事件。中间 virtual 行只由现有合并规则导出，没有虚构的正文、签名或证书。[Manager §3.6](../../../formalization_v10/03_session_manager_zh_v0_1.md:188) · [GFR §4.2](../../../formalization_v10/09_finality_rules_zh_v0_1.md:227)

## 最小直接回归

| 受控输入 | 断言 |
| --- | --- |
| anchor h1、window [11,20]、首 Build 的本地 c∈[24,25) s | 得到 h14，parent 为真实 h1，h2…13 全部 Apply 后得到 h14 pre-root。该数值只作给定输入的断言。 |
| 同 cid 内后续成功 Build 跳过至少一个高度 | parent 指向前一个真实 physical digest；按实体链核验、交付和组装。独立重执行比较逐高 native hash/root/DEP/Kept；重投无重复交付。 |
| 错父/错域、错误 DEP 或 pre-root；Final 先到而真实祖先缺失 | 已供材料矛盾则拒绝；缺料时可记录合法 proof，补齐并验证后才交付。 |
| 跨槽完成与到 stop 的对照；接收端在 slot 起点前等待 | 其他门禁成立时，新槽中完成仍输出开始槽原 subject；在 stop 恰等或以后不新签。早到在 5a 允许范围内者到时重验，早于该范围或恰到 5c 上界者拒绝。 |
| 切断前已发有效正文，随后真实投票/证书、交付/发布输入到达 | 保留生产门对尚待受控完成的 Propose 的约束；其余门禁成立、证据凑足时，已发正文可获 Final、完整交付和发布。保留三个阶段各自的原件。 |

先对新具名候选作窄复核和直接回归，再按原 K3 输入实测首个成功 view、四人共同参与、完整交付、公开键及 Force 的实际锚/序号。可固定 SUT 为 `--release --locked --offline` 且沿用 overflow-checks；记录直接测试与 SUT 各自的 profile、命令、工具链和 binary hash，同一正式组/配对使用同版同 binary。旧 debug 证据保留原绑定。耗时及 F1 覆盖须由实跑判定。[F1 K3](../../milestones/Force专项测试规范.md:37) · [成功 view 的适用条件](../../../formalization_v10/02_session_program_zh_v0_1.md:391)
