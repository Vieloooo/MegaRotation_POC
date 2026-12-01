# v10 RESUME 派生规则与证明审查

2026-11-29，审查基线 `3fbf7a6`。范围为 `formalization_v10` 模块 00–11 中涉及 RESUME 的定义、接口、性质与算例，另用 PoC v2、M5 封存记录和 11 月 28 日的时间规范交叉核对。本文给出审查意见，文中建议的规则尚未写入 v10。

**如果设计意图是让每个普通高度从自己的 L2 slot 起享有完整的 sequencing window，v10 的派生规则需要改。** 原文从 L1 origin 起算。RESUME 可提前确定目标锚块，这一点在两套规则中都成立。区别在于锚块之后，D 多久才有权宣布普通批次缺席。第 11 章已有证明能说明多个读者采用同一个锚块；要证明新区随后产出的普通块也会成为 D 的块，还需要独立的交付与派生论证。

## 一、旧 M5 定位了什么问题

| 量 | 封存主运行的值 |
|---|---|
| 恢复锚块 | h30，L2 时间戳 40 s，实际 L1 origin 为 b13，b13 时间戳 26 s |
| 授权填充 | b13 收录 RESUME。读者 A 于 27.500 s 读到 finalized 记录并取得 h30。h30 的派生原因为 `cursor_set` |
| D 的普通回退 | 父 origin b13 加 4 个 L1 块得到 b17。其时间戳为 34 s。A 在 35.500 s 读完 b17，h31 的原因记为 `fallback`，普通交易数为 0 |
| G 的恢复 | 36.001 s 用历史 h30 对齐，D 此时已到 h31。R2 第四名成员于 36.0115 s 进入同一会话 |
| 新区首块 | h31 的 slot 为 [41, 42) s。首提议 41.056 s，区域 Final 41.078 s，进入 G 为 41.084 s。G[h31] 保留一笔普通交易 |

两个 h31 的时间戳都是 41 s，origin 都是 b14。D 的 native hash 为 `611cfc22…`，G 的为 `fa3478e6…`。普通回退用的是**父块 h30** 的 origin；回退后 h31 自己的 origin 可以前进到 b14。原生窗口在首槽开始时剩余 `34−41 = −7 s`。旧 M5 的原生窗口名义长度只有 8 s，而 09 §3.5 预算左侧仅 `W_exp + M_a + T_drift = 12+10+15 = 37 s`，尚未计批次延迟。旧实验展示了再次分歧，也展示了它没有满足 v10 的原样派生预算。若仅对照同一个 h31，并改用 `ts(h)+40 s`，截止键为 81 s。完整切换规则后，触发恢复所依据的早期 D 高度也会改变，应重新求目标高度。[旧 M5 参数 §4](milestones/M5-auto-resume-task-contract-zh.md#L63) · [实跑时序](PoC架构与阶段工作报告.md#L243) · [封存核验](../../.build/commander-jobs/m5-auto-resume/artifacts/independent-review-d6a3643/run01/primary/report.json) · [两种窗口的定义](milestones/仿真时间参数与恢复窗口规范.md#L5)

## 二、需要校正的规则和证明

### 1. 模块 00、05、09、10 对普通缺批使用 L1 origin

00 §3.4 定义由 origin 得出原生截止。10 §2.4 进一步区分两件事。候选批次判断晚到，用候选记录的 `origin + W`。尚未有批次时，D 可以在处理完**实际派生父块**的 `origin + W` 后补块。原文例子里父 origin 为 2899，候选 origin 为 2900，W 为 3600；D 在 b6499 末就可以补，候选自身的单项晚到检查却允许 b6500。这会直接影响对“交付及时”的证明。11 月 28 日的 N28 加大原生窗口，保留上述机制。T2 才改为逐个 L2 高度定截止。[00 §3.4](../../formalization_v10/00_arch_zh_v0_1.md#L676) · [10 §2.4](../../formalization_v10/10_pipelines_zh_v0_1.md#L104) · [T2 §3](milestones/仿真时间参数与恢复窗口规范.md#L43)

若采用用户描述的规则，两处要一起改：普通批次按每个高度的 `d(h)=ts(h)+SW` 判晚到，普通缺批也按同一 `d(h)` 判定。以有效完整批次在规范 L1 的收录时间为准，等号算及时。D 须先读完覆盖截止的连续 finalized 历史，并先处理截止块中及时的记录。已接纳的 DA 正文暂缺时等待。对于已经到达但内容无效的批次，仍应单独说明原生校验和替代规则。G 的 `Expire` 用的是公开接纳窗口 `W_exp`，它处理 G 的停机，不能拿来作为 D 的缺批条件。[09 §3.2、§3.5](../../formalization_v10/09_finality_rules_zh_v0_1.md#L163) · [T2 收录与缺席](milestones/仿真时间参数与恢复窗口规范.md#L45)

### 2. 模块 01 对目标高度的论证少了两步

01 §3.10 用实际收录块 L 的时间给目标高度规定上下界。治理签署时尚不知道最终收录位置。PoC v2 §8.6 已给出可执行的做法：为预计收录区间选一个所有可能收录时刻都可用的整数高度，并超过收录前 G、D、Inbox 可达的高度上界；无解就等待。实际收录超出预计时，仍按真实收据重放。合约只要求目标高于当前 Inbox cursor，所以合约成功和治理目标合适要分别判断。01 所举“cursor 停滞”也只能作为线索，需以共同高度哈希分歧，或已公开 HALT 且 D 越过冻结前缀等证据判定。[01 §3.10](../../formalization_v10/01_l1_authority_zh_v0_1.md#L262) · [PoC v2 §8.5–8.6](../../formalization_v10/poc_design_zh_v2.md#L429)

01 又把相对 **L 的时间**的上界用作恢复锚块满足 drift 的理由。00 要求核对的是**实际派生锚块 A 的 origin**。填充时 origin 每个高度最多前进一块，且不超过 L；若 D 已经达到目标，直接读取历史块。证明须从派生历史证明两个 origin 足够接近，或直接验证 `ts_L1(A.os) ≤ ts(h′) ≤ ts_L1(A.os)+T_drift`。取 `A.os=L` 是两个示例可采用的条件。治理签署的 cursor origin 本身不能给出这个证明。[01 的上界结论](../../formalization_v10/01_l1_authority_zh_v0_1.md#L282) · [00 的锚块前提](../../formalization_v10/00_arch_zh_v0_1.md#L627) · [填充如何选择实际 origin](../docs/contracts/task-contract-derivation-v1.md#L124)

### 3. 模块 05 的 BAT-4 缺少从公开接纳到实际派生的完整论证

05 的 A-DELIVER 给出从块实际进入 G 到批次被 Inbox 接纳的预算；09 的 `x < ts(h)+W_exp` 约束的是**公共事件的时间键**。晚重放时，读者可能很晚才真正取得这个 G 位置。证明要约束从 x 到负责交付的 Batcher 读到该位置的延迟，再计入组包、DA、认证、完整 channel 在 L1 的收录。09 的公告提前量 `M_a` 只为 L1 控制日志的及时覆盖给出条件；未单独限制历史重放、缺验证材料等任意延迟。05 写出的原生窗口公式还漏了 09 公式中的 L1 时间戳误差 `δ_L1`。在原生规则下还需核对实际父 epoch 的回退边界；若以一个保守的 `W_seq` 代替，需写明边界余量如何得出。收录在候选自己的最后一块，不能自动推出 D 尚未回退。[05 的交付假设](../../formalization_v10/05_batcher_zh_v0_1.md#L23) · [BAT-4](../../formalization_v10/05_batcher_zh_v0_1.md#L164) · [09 的预算](../../formalization_v10/09_finality_rules_zh_v0_1.md#L163) · [11 明列重放延迟](../../formalization_v10/11_global_chain_safety_liveness_zh_v0_1.md#L115)

采用按 L2 slot 起算的规则后，可以直接表述要证明的量：对每个普通高度 h，其有效完整批次的 **L1 收录时间戳 ≤ ts(h)+SW**。事前论证可将“G 接纳键到 Batcher 可读”与“可读到完整批次收录”分别给出有界假设，计入适用的时间戳误差和排队，再检查最早受影响的高度也有足够时间。若中途再次 RESUME，要重新确定适用区间。[时间预算的具体示例](milestones/仿真时间参数与恢复窗口规范.md#L53)

### 4. 模块 06、07 的认证隔离证明有日志位置漏洞

06 §3.4 的字面规则要求认证方处理“不晚于写入 prev 的位置”的最后一条 RESUME。一次真实交易里，写 cursor 的 `CursorSet` 可以是日志 0，配对的 `ResumeRecorded` 是日志 1。直接拿日志 1 和写入位置 0 比较，就会漏掉这一次恢复。以新 cursor 为 prev 的认证，可能通过这个字面守卫，却没有证据证明认证方已经处理新分支；CERT-3(b) 的推导缺一步。PoC 后续组件合同已处理这一点：按写入位置寻找最后一条 **CursorSet**，再检查其配对的 **ResumeRecorded** 是否已被本地 GFR 处理。[06 的守卫与 CERT-3](../../formalization_v10/06_certifier_zh_v0_1.md#L97) · [07 的两种日志位置](../../formalization_v10/07_batch_inbox_zh_v0_1.md#L97) · [组件合同的明确修订](contracts/task-contract-batch-services-v1.md#L116)

CERT-4 还需要把**本段开头的 RESUME 已在比较位置 x 被处理**写作前提。反例可直接用旧 M5：27.500 s，G′ 已按 CursorSet 物化到 h30，G 仍在 h1；36.001 s，G 才处理 RESUME。中间还没有新批次证书，“x 不早于本段每份证书的 gpos”自动满足，却不能推出长至 h30 的 G′ 是长至 h1 的 G 的前缀。归纳应从双方已处理同一切面的基例开始，再逐批追加。07 也应明确写成只取 `cut.derived_prefix[:h′]`（含 h′）；若处理 CursorSet 前 D 已高于 h′，完整历史切面可能更长，D 自己不回退。[CERT-4 原文](../../formalization_v10/06_certifier_zh_v0_1.md#L130) · [07 的 G′ 物化](../../formalization_v10/07_batch_inbox_zh_v0_1.md#L167) · [09 的切面字段](../../formalization_v10/09_finality_rules_zh_v0_1.md#L478) · [M4 的低目标定义](milestones/M4-d-resume-task-contract-zh.md#L46)

### 5. 模块 00、09 中几个结论的适用范围

- 00 §4.5 在“正常运行且交付及时”的上下文里列出前缀关系，末句“恢复后……重新成立”容易被单独当作保证。准确写法是：本次 G 对齐到指定目标；之后每个高度还需符合按时交付、共同父状态和确定执行等条件。09 §7 末段和 10 §5.7 已这样限定。[00 §4.5](../../formalization_v10/00_arch_zh_v0_1.md#L808) · [09 §7](../../formalization_v10/09_finality_rules_zh_v0_1.md#L584) · [10 §5.7](../../formalization_v10/10_pipelines_zh_v0_1.md#L370)
- 09 §7 概括“撤销 G 中未进入 D 的后缀”。对治理选出的正常高目标，这描述了典型情况。对合约仍能接受的低目标，精确定义是截到 h′，即使更高处旧 G 和 D 原本相同。若新高度的 Expire 或窗口结束键严格早于激活键，则对齐后仍 HALT；等号按公共事件顺序处理。05 的 BAT-2 也应明确其“只有签名提交才改变 cursor”的范围，07 已规定治理 Override 同样能改变它。[09 §4.6](../../formalization_v10/09_finality_rules_zh_v0_1.md#L294) · [09 §7](../../formalization_v10/09_finality_rules_zh_v0_1.md#L578) · [BAT-2](../../formalization_v10/05_batcher_zh_v0_1.md#L160) · [07 的写入者](../../formalization_v10/07_batch_inbox_zh_v0_1.md#L44)
- 00、09 写 Espresso 时间异常时“D 可能失去活性”。应说明是哪一种进展。时间异常可以使新区无法公开激活，或使 G 的普通交易赶不上 D。只要 L1、DA 与执行继续满足派生前提，D 仍可依据 L1 独立增长。[00 §1.4](../../formalization_v10/00_arch_zh_v0_1.md#L207) · [09 §3.5](../../formalization_v10/09_finality_rules_zh_v0_1.md#L171) · [11 §3.1](../../formalization_v10/11_global_chain_safety_liveness_zh_v0_1.md#L158)

## 三、已有证明的有效范围

| 性质或接口 | 核查结果 |
|---|---|
| 09 的历史切面、11 的 G-S1 | 在相同 genesis、规则版本、公共日志及确定派生下，同一 RESUME 位置得到同一个切面。所需 DA 或公共日志未读齐时停在该事件之前。换用另一套确定派生规则后可以沿用归纳结构，但所有参与者必须绑定同一规则版本。 |
| G-S2、G-S3 | G-S2 只保证两个位置之间没有 RESUME 时 G 只追加；G-S3 的整条前缀及时性只覆盖从 genesis 起无 RESUME 的执行，使用的是 G 的公开时间键。两项都没有推出跨 RESUME 的首个 G 块等于 D 块。 |
| 02、03 的区域 BFT 和 Manager | 新锚块的身份与执行后状态必须通过核验。副本可提前 Enter，leader 在本地 NotBefore 后 Build。宣称首槽有进展还需同一 cid 的足够诚实权重、同步、可用 leader、输入与时间。若使用“同步开始”特例，需要权重在最快首槽之前 Enter；01 准备式取等号时须规定先后或留严格余量。旧分支关闭后保留已有签名与终止状态。 |
| 04 的 Publisher、08 的 DA、11 的恢复活性 | PUB-4 以完整结果交给在线 Publisher、Espresso 持续 live 等为前提；公开结果进入 G 之后仍有批次交付。DA 不可取回时必须等待。停机期间即使 L1 已记录 RESUME，只要 Espresso 水位未覆盖激活键，GFR 仍不能切换。即使 G 已对齐，也可能因为无合格 Plan、过期、准备或发布延迟而没有首个新区块。 |
| 03 和 09 的生命周期 | 两份文档都要求关闭旧分支和按新锚块准备。03 描述先取得 Resumed 的状态材料再处理 SessionAssigned，09 §4.6 按步骤先叙述分配，后列 Resumed。应规定一次原子事件的对外交付顺序。M4 已明确健康路径为 BranchClosed → Resumed → SessionAssigned，过期路径最后为 SessionClosed。 |

[11 的安全证明](../../formalization_v10/11_global_chain_safety_liveness_zh_v0_1.md#L13) · [11 的恢复条件](../../formalization_v10/11_global_chain_safety_liveness_zh_v0_1.md#L131) · [02 同步开始条件](../../formalization_v10/02_session_program_zh_v0_1.md#L378) · [03 恢复事件](../../formalization_v10/03_session_manager_zh_v0_1.md#L226) · [04 PUB-4](../../formalization_v10/04_publisher_zh_v0_1.md#L141) · [08 DA-RET](../../formalization_v10/08_da_zh_v0_1.md#L98) · [M4 生命周期顺序](milestones/M4-d-resume-task-contract-zh.md#L24)

## 四、核对第 10 章的恢复算例

- **例 A，Espresso 停机。** 在选定轨迹里，旧 G 到 35,999；采用 h88,212 的切面保留原 G 前缀。若此前 D 高度为 43,512，填充量为 44,700。提交到首提议 25 分 13 秒需要覆盖水位、执行和状态准备等条件。在 finalized 后的 48 秒内完成这些填充，单填充就需 931.25 块/秒。原文明确没有实测这个吞吐。[10 §5.3–5.4](../../formalization_v10/10_pipelines_zh_v0_1.md#L319)
- **例 A′，在途 Espresso 块。** 旧 G[h36,000] 在服务恢复后按早先公开键进入 G，再被恢复切面替换，与 G-S1 相容。文中说旧批次可在 00:00–00:25 期间得到认证和接纳，其中要使旧 prev 的交易成功上链，须排在 00:05:12 的 CursorSet 之前；00:25:12 是 GFR 的激活键。[10 §5.5](../../formalization_v10/10_pipelines_zh_v0_1.md#L342)
- **例 B，批次层故障。** 按文中的条件，撤销 35,401–78,564 共 43,164 个高度，填到 84,312，首槽为 23:25:13。第 418 行的目标上界有笔误：收录为 23:00:12，加 30 分钟 drift 再扣 2 分钟余量，结果是 **23:28:12**。该例所选 23:25:12 仍在区间内。例 A/B 的首提议时间不能直接充当首块的 L1 收录或 D 采用时间。[10 的参数](../../formalization_v10/10_pipelines_zh_v0_1.md#L54) · [10 §6.3](../../formalization_v10/10_pipelines_zh_v0_1.md#L418)
- 对 A/B 给定的实际锚点 origin（7,226 / 6,901）、12 秒 L1 间隔、3,600 块窗口，两例从首槽到父 origin 的原生截止均有 **41,699 秒，即 11 小时 34 分 59 秒**。这说明两例给出了生产机会，具体批次是否按时被 D 采用仍需验证。改成按 `ts(h)+SW` 时，原始触发、回退、填充数量、治理目标和后续投递时刻都要重算，尤其不能套用原来的 12 小时换算值。[10 的时钟与参数](../../formalization_v10/10_pipelines_zh_v0_1.md#L34) · [例 A 首槽](../../formalization_v10/10_pipelines_zh_v0_1.md#L326) · [例 B 首槽](../../formalization_v10/10_pipelines_zh_v0_1.md#L422)

运行仓库的 `python -B formalization_v10/checks/clock_margins.py`，现有断言通过；原生时间预算余量为 596 s，恢复准备预算余量为 0.999 s。脚本只重算所列不等式。另从旧 M5 的独立 D 重放、G 结果和 L1 头复核了上面的 h30/h31 时序。这里的证明检查是对规范论证和反例的审查，没有进行机器形式化证明或重新运行十五节点仿真。[算术检查脚本](../../formalization_v10/checks/clock_margins.py) · [独立 D 记录](../../.build/commander-jobs/m5-auto-resume/artifacts/independent-review-d6a3643/run01/primary/independent-D.json) · [公共重放记录](../../.build/commander-jobs/m5-auto-resume/artifacts/independent-review-d6a3643/run01/primary/public-replay.json)

## 五、建议补入的恢复性质

**锚块。** finalized RESUME 指定 h′。D 先处理此前的已接纳输入，在授权范围内填到 h′，并保留该位置的锚块和执行后状态。GFR 具备公共输入后采用同一切面。授权在 h′ 结束。

**普通子块。** 取 h=h′+1。假设无后续控制改变该分支，G 与 D 共享 h−1 的原生父块及执行后状态，恢复区域产出有效普通块，G 及时接纳，覆盖 h 的完整有效批次按规则截止时间被 L1 收录。D 得到经承诺核验的相同批次和所需 L1 输入，并通过 origin、强制交易和原生执行检查。在这些条件下，D 采用这份批次，执行相同内容，得到与 G[h] 相同的原生块哈希及执行后状态根。若要证明在一个恢复窗口持续一致，对每个后续高度重复验证这些条件，以前一高度的结果作归纳基础。

**时间。** 如果还要承诺“新区在限定时间内一定恢复”，须另外证明就绪、BFT、公开发布、GFR 重放、批次交付和 D 读取各阶段的预算能同时满足。PoC v2 旧验收止于首块进 G；检验恢复后不立即再次分叉，应继续观察一笔含有效普通交易的首块，直到 D 独立执行并对上其哈希和状态根。后来的恢复窗口规范已把验收延伸到整个恢复窗口及下一轮首块。[旧验收终点](../../formalization_v10/poc_design_zh_v2.md#L623) · [新窗口验收](milestones/仿真时间参数与恢复窗口规范.md#L91)
