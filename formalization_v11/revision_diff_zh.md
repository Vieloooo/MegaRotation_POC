# v10 → v11 修订对照（v0.2）

v10 基线为主库 `b6f2e5e`。v11 的规范由[架构与四个操作](00_arch_zh_v0_1.md)、[区域性质](02_session_program_zh_v0_1.md)和[全局安全与交接](11_global_chain_safety_liveness_zh_v0_1.md)组成。v10 的其余模块按这三个接口解释。本文给出改动边界与证明索引。

| 问题 | v10 | v11 |
| --- | --- | --- |
| 高度 | $h$ 是可跳的 physical L2 高度，虚拟执行按连续 EVM 高度展开。 | 区域有独立 mini 高度 $k$，每格 10 ms，可跳；$h(k)$ 为所在 EVM 高度。实际流中逐份递增的序号与 $k$ 分开。 |
| 块的表达 | $(ph,h,ts,os,root,Txs)$，physical 的 root 是执行前根，原生 EVM header 已含后根。 | 普通和封口共用 $(ph,k,p,os,X)$。封口才增加此前前缀引用、封口值、**包含自身的执行后根**。$X$ 继续表示普通候选交易；Valid/Run 决定 Kept，原生编码细节不进入证明元组。 |
| 执行输入 | $\mathrm{DEP}_\omega(h)$ 对每个 EVM 高度加一次。 | 定义按 mini 高度索引的 $\mathrm{Dep}^m_{C,\omega}[k]$，只在该 EVM 段的第一份实际 mini 取 $\mathrm{DEP}_\omega(h)$。只有一份 Sealed 时即加在它上面。跳过的空格不执行；已覆盖的整高补位另有唯一代表。按 $k$ 拼接恢复 v10 的强制前缀和执行结果。 |
| Build | 到 NotBefore 后取当前 slot。 | Plain 与 Sealed 都取内区间最小合法后继格；Plain 为封口保留最后格与容量，达到 $K(h)$ 后优先在本高度提最后一份 Sealed。 |
| Approve | 首收早/晚界加当前钟到点；停签与证书公开另判。 | 同一首收分别检查格点和物理采样。Sealed 还须当前钟过 $K(h)$、前缀和自身均已执行且后根一致。APPROVE、区域出证、G 接纳分别发生。 |
| 时钟与发布 | 旧校准 $\delta_G=1$ ms，$\Delta_G=2$ ms；旧示意 Publisher 预算 30 s。 | 本版 $\delta_G=50$ ms，$\Delta_G=100$ ms，$T_{\rm pub}=2$ s。$D_{\rm recv}=20$ ms、$L/A_+=150/120$ ms、$L_p/A_p=120/100$ ms 为本版时窗配置及其运行前提。部署版 $T_E,\Delta_{\rm ts}$ 与末封口 handoff 样本仍须校准。 |
| 交接与用户视图 | regular、Force 保留已接纳的 G；RESUME 从具体 L1 切面替换后缀。 | 接班单位成为完整封口的 EVM 段。用户在不同候选 cid 上看到的 regional-final 快速确认可被重组，未封口 mini 也在受影响范围内。严格截止、控制事件优先级、D 不回退仍生效。 |

### 哪些证明换了？

- **VP1–VP3、G2。** 把 v10 单层 Merge 改成先在 mini 高度上虚拟加入 DEP，再将完整封口段投影到 EVM。用首位置的唯一性证明恰好一次，用逐交易归纳证明相同原生父状态下执行一致。只有原始元组、位置和封口依据足够时才能反向恢复物理链。
- **BFT-5–7、G1、G3。** 旧 5b 支撑的超前界和基于 `slot(c)` 的证明不再适用。分别按诚实 Build、实际发送、诚实首收、区域最终证明的事件推界；对任意被接纳的标签只能无条件给出出证时的超前界。封口活性还需合法新格、同 cid 活跃 quorum、整段输入及停签余量。[区域命题与证明](02_session_program_zh_v0_1.md)
- **G-S1–3。** 公共重放的归纳对象是已进入 G 的封口投影。无 RESUME 的 G 只追加；乐观客户端尾部可在 regular/Force 被排除。G-S3 的及时性只覆盖从 genesis 起没有 RESUME 的执行。[全局命题与 1b](11_global_chain_safety_liveness_zh_v0_1.md)
- **$T_{\rm grace}$。** 对已完整公开的前驱结果只在 $\theta_{q_{\rm avail}}<S+g$ 时有截止资格。1b 轨迹中迟到 79 s，$g=79$ s 仍失败。按健康末封口的成对观测选择覆盖分位数，再比较正确选锚后的生产间隔与丢弃量；要保留对所有及时 offer 的服务预算保证，还须 $g>2.050\,{\rm s}+T_E+\Delta_{\rm ts}$。宽限不延长签名期，也不保证候选正确。[grace 的选择及两类保证](11_global_chain_safety_liveness_zh_v0_1.md)

[独立核验记录](verification_zh.md)列出被复核的文本版本、边界算例与复跑命令。现有 1 ms PoC 实验继续对应历史版本。
