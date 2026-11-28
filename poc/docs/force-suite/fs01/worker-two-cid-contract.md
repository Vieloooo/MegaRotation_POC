# FS01-R2a v1 · 同一常驻 worker 的第二次安装

依据为 A0 `a0ce12ba328a6a83c39b447d8e84b627b5088609` 的 `force-suite-v1.md` §§3、5–6，v10 Session §§3.4–3.6、Manager §§3–4、GFR §4.4，v2 §§4–6，以及 Regional BFT `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` DESIGN §3.1 / Commonware 2026.10.0 Simplex。R1 合同 SHA-256 为 `04f3e10a058426589586fe8d82408f314e676535db4b5c3bb1d28ccfc99be593`。用户另行批准的 `driver.rs` 仅用于本切片的 witness 切换。

**所有权。** FS01 单 writer。相对 `poc/prototypes/i1b-runtime/src/`，允许 `m1_smoke/worker.rs`、`native_replica.rs`、`native_step_journal.rs`、`driver.rs`；`native_config.rs` 按需沿用同一 run/config、既有 cid namespace/分区；`m1_smoke/mod.rs` 仅限必要入口登记。短夹具放在已分配路径或由验证者外部驱动。原生 Grant/Ack、protobuf、公共 types、manifest/lock、ABI、Hub 和 R1 接口保持原版本。本切片只验 worker；FS02 自动治理、整套 R2/F1 和通用 runtime 切换另验。

**触发与提交。**

1. 一个常驻 OS 子进程、同一物理 Pid/密钥、ControlledDriver、Clock 与 root-step 链承载 A→B。A Run 先经 Ready/Enter，并实际产生一条可验的本地原生 Simplex 签名。保留原始 wire、域/subject、witness 与对应 Grant/Ack。
2. 在受控 Close(A) 或本地 ClockUnsafe（含 tick=lease_end）处先持久化 A 的 terminal、签名历史和待释放动作，再提交关联 Ack 与 root-step head。只有经绑定校验的已提交 Ack 可释放原输出。保存 Close 前后文件/记录前缀、序号与 hash。
3. 切换须验证 A terminal 已提交、旧 actor 已停止、无活动 permit/进行中的 I/O、witness 持久操作或可误释放效果；未静止即拒绝或等候。继续原 Clock/Grant 序号，保留 A 的原生分区、witness 账本及去重索引，为合法 B 启用其独立分区/witness。B 须按真实 descriptor、历史 Plan、anchor/state 和本地安全时钟重新 Ready/Enter，方可在适当原生门禁下签名。
4. 安装与调度可用私有同 crate 帧携带 cid、原始 Install/Grant，绑定到受控 step、内容和 journal；语义内含 cid 的原生 Grant、Work、Timer、Envelope 必须与外层相符。先按完整身份/原始内容与既有 root-step 对账，再选择活动 Replica。精确重投 A 返回原 Ack，不再签名/释放；同 step/event 的内容或 cid 冲突拒绝。未提交过的 A 工作不能送给 B。

**冻结的短夹具边界。** R1 基线为 `899e7698e3a99a86063fc08b51c139c2ffdf6946`。固定 seed 42、同一 R0 注册身份，保留实际 OS PID、身份公钥与两个 cid 的安装材料。由 GFR 在 genesis NEXT(R0) 尚无实体进 G 时接收具名历史 Force，记录实际 finalized L1 覆盖、历史 Plan/floor 和覆盖 act 的 Espresso watermark。该隔离夹具使用具名的 F1 GFR 时间参数 announcement=10s、grace=8s、expiry=30s，不能沿用旧 M1 的 8s expiry 让 B 进入前已 HALT。具体合法 L1 header/act/新窗口由真实 GFR 计算并封存，输入时序须允许 A 已签、Force 生效、B 独立进入并签名；避开中途 Expire/SessionEnd。使用 `enabledMask=0b001,order=[0,1,2]`，`StaticScheduleProvider` 的历史 policy 从 R0 后循环完整三项，可回到 R0。有效 Force 保留 genesis anchor，未贡献时沿用 r=0，得到 B=(β1,r0,R0)。使用真实 GFR 导出物及 ReadyMaterial 复验；A/B 的具体 cid、窗口、签名或输出不由测试直接指定。具名控制可作为输入夹具，须标示来源；C2 §6 自动停滞候选排除 incumbent，这个控制只覆盖生命周期，个人票与原生 Final、完整交付及 G 接纳分开记录。

**验收。**

| 输入 | 原始证据与预期 |
| --- | --- |
| A 已签、A 关闭，B 正常安装和运行 | 同 OS 进程与身份、单一 root-step 持久链、两个 cid 的合法 Ready/Enter 和不同签名域的真票均可核验；A 的 terminal 仍可读，B 的签名不改变 A 的账本前缀。 |
| B 安装前后重投 A 的已提交 Grant；再改同键内容或外层 cid | 精确重复返回原 Ack；冲突无新增动作。分别送 A 的迟到 Work/Timer/Deliver，确认归属 A、零新签/发送，B 的状态无串用。 |
| A 尚未 terminal/未静止；B 欠材料或错 anchor/成员；A lease 到界后复钟 | 提前切换不成立，欠材料 WAIT，矛盾拒绝。到界先封存 A；复钟和旧输入都不能重启 A 的签名能力。 |
| 在 terminal/Ack 已持久而 Ack 未释放处断开并重查，另检安装中断 | 保留原盘文件、A/B 安装记录与可验证 journal 前缀，已提交 Ack 可从持久字节核对。切换未完整提交不得以可签的 B 启动；无法证明一致性时保全已存记录并停止新签。完整在线引擎恢复仍未获本切片验证。 |

Verifier/Tester 在命名候选保存命令、seed、输入原件、进程身份、原始帧/签名及持久记录。本稿不预判候选结果。

本切片只实现 normal M1 worker 的连续安装；旧单 cid CLI/Profile 保持兼容。可在现有 worker 增加内部带 cid 的安装/调度帧，原 Grant/Ack 字节仍单列保留。测试/夹具使用同一 worker 函数与同一签名/持久路径，不能加入 K1/K2 等分支或直接写入 G/Final。若需独立夹具辅助代码，仅使用 FS01 已有 owner 的 `m1_smoke/force_suite/runtime.rs` 与 `force_suite/mod.rs` 必要登记，或上述文件的内联测试；不加 Cargo manifest/新共享协议。

**本切片的信任与失败边界。** 私有安装 caller 须为已验证 GFR/Manager lifecycle 的可信控制器；夹具保存实际 GFR 导出和公共材料绑定。worker 的 ReadyMaterial 校验配置、anchor 和历史 Plan 的一致性，不独立认证完整 L1 Authority 控制或 watermark。真实 Hub 回接前必须把每次安装绑定到其已提交的合法配置；缺该回接约束不能声明 F1 通过。落盘或 witness 切换阶段失败（包括静止检查否决）会保全已有文件并停止此进程，本切片不承诺该阶段的在线重试；变更前已知缺材料/未终止等仍按现路径 WAIT/REJECT。两个持久中断边界由 Tester 从原私有帧独立触发并核盘，不以普通正例或内存缓存代替。
