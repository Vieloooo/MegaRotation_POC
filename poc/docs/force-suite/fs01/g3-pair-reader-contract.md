# G3 v1 · 已执行基线配对与 K3 独立公共读者

起点 `c172c4845d4607b4c47ca6cedf451ba8aa2cd1b2`，G2 源码 `642a1dde533aba1d894f887f98211a1404851538`。协调合同 `g3-pair-reader-handoff.md` SHA-256 `90b46f826502b0a928e41cdbeeec3469867e61c1a62f77e45cc76b18b815f780`。F1 §§1、4 规定 K3 的输入/公共结果及 K2/长跑暂停对照；v10 GFR §§3.2–3.5、4.4 规定公开前缀、全序与 Force 生效；A0 §§2–3、5–6 和 FS05-D 规定运行身份、原件绑定与读者交付。配对时点和具名读者路由属于适配层。[F1](../../milestones/Force专项测试规范.md) · [A0](../../contracts/force-suite-v1.md) · [FS05-D](../../../verification/force-suite/tester/task-contract-d.md)

**范围。** FS01 单 writer 负责 `poc/scenarios/force-suite/run.py`、`poc/prototypes/i1b-runtime/src/m1_smoke/{hub,public}.rs` 与 `force_suite/` 下已有 FS01 所有的 G1 接线、必要角色登记及证据输出。同一 CLI、冻结 K3 输入、3 s grace 和既有 `before-first-controlled-grant` 650 ms 宿主暂停继续使用。FS02/03 算法、Cargo/lock/schema/ABI、子模块及旧报告均在本切片写入范围外。

## 配对启动守卫

1. 真实配对的基线是新具名干净候选上已执行完毕的原始 attempt。基线与复跑各自按同一规则，在准备文件及实际 runtime 依赖齐备后，从归档原件校验摘要并重算输入 binding；复跑在开始受控执行前完成比较。核对既存 cached binding 与重算值。候选、backend、run_id、三个 seed、协议参数、六类角色原件、故障/工作负载、工具链/lock、m1-smoke 及实际使用的 Anvil、Python、L1 port 等执行依赖全部绑定。
2. 对真实 `--execute --paired-manifest`，沿用旧 manifest 的 `prepare_status=PREPARED`，还须 `execution_started=true`、`runtime_exit_code=0`、`runtime_ready=true`；从受限根重读 `bundle` 原件验 SHA-256，核其 recorded 身份、候选/运行绑定及实际 stop_reason。outer 的 `execution` 应与原件一致（COMPLETED，或运行正常退出且确实 WAIT_AT_END 时的同名状态）。后者可作相同输入的停止行为对照，仍保留未达目标。无需 F1 PASS。仅准备的归档继续用于 preparation-only 校验。
3. 仅沿用原合同允许的归档上下文、标签及命名暂停差异。缺原件、缺执行证据、摘要/依赖集合/逻辑输入不一致时拒绝真实配对并保存具体差异。虚拟事件、帧、链收据、G/D 仍由实际重放证据核对。

## 慢读者的输入和观察点

1. 按冻结的 `reader_material(slow-gfr-control,l1_control,b8)` 注册具名独立观察者。保留其独立验证的 L1/PELG 前缀、coverage 和 replay pc。故障只作用于该读者所收材料，健康权威读者沿原路重放；生产程序按角色、流、对象和 tick 调度。[K3 输入](../../../scenarios/force-suite/cases/K3.json)
2. 11.250 s 起暂扣尚待交付的 b8 原完整控制材料。慢读者首次需要该材料时，记录实际 WAIT 的缺项、最后可提交位置与已有前缀；即使后续块头/排序数据先到，也保持缺口。健康读者在自身输入就绪后按实际 Tail 处理 Force，分别留存其位置和结果。
3. 27.200 s 解除暂扣后按 FIFO/前缀约束给慢读者补交原始 b8 和必要已到后继。仅从其已验证状态按公共全序推进，同一控制在该读者只生效一次。保存补交材料、独立 replay 记录、两读者对同一 `ReplayPosition` 的锚、历史 policy、G 完整前缀依据和各自实到时间。F1 预期健康读者 26.001 s 已激活，K3 的实际来源为 B、锚 h14、新职责为 C；这是核对值。慢读者独立计算，不得复制健康状态、seal 或回填预计事件。

## 最小直接回归

| 输入 | 核对的输出 |
| --- | --- |
| 已执行基线已追加 runtime 依赖，复跑的原件、依赖和 seed 相同 | 双方重算同一 binding；允许进入命名暂停的配对运行。仅 PREPARED 的归档不可作为已执行基线。若以测试夹具验证守卫，报告明确标为夹具。 |
| 分别替换一个 runtime 依赖的字节、改变一个 seed；保留或重写 cached binding | 每项均在真实配对启动前拒绝，能定位原件校验失败或两侧重算差异。 |
| 健康读者取得完整 b8，慢读者缺 b8；随后补件并再投同一原件 | 两侧原始序列显示健康方独立推进、慢方 WAIT；补件后同一公共位置的锚/policy/G 一致，重投无第二次生效。单有故障回执或两侧末端高度相同不足以验收。 |

交付独立窄复核的候选 SHA、命令及依赖/结果哈希。通用 q 丢行后的补送仍属已知能力限界。正式 K3 需从实际 bundle 核验 WAIT/追赶、G2 冻结及双 D；完整 F1 配对与判定使用验后同版运行。本合同交付范围为 G3 组件检查点。
