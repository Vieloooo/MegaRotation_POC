# 封口 mini 怎样把一段区域共识结果变成一个 EVM block

**提案。** 区域委员会对两种 mini 投票：普通 mini 给当前 EVM 高度追加一份数据，封口 mini 追加自己的数据，并在同一次投票中封住整个高度。封口 mini 占一个正常的 `index` 和 `number`。G 在该高度只增加一个 EVM block。本文把讨论中的 CO 理解为封口值 `seal_value`，具体取为可重算的承诺。普通 mini 的选格、时间戳和新鲜度规则是已有输入，本方案只规定封口额外做什么。

## 1. 一个例子

G 的末端是 EVM 800。区域链在高度 801 已有普通 mini A、B。下一位 leader 选择以 B 为 parent，提议封口 mini C。若 A、B、C 的原生编号为 80、81、82，则 C 的块内 index 是 2。下一 EVM 高度的首个 mini 从 index 0、number 83 开始。

| 对象 | 代表的内容 |
| --- | --- |
| C 的普通 mini header/body | 只描述 C 自己的交易、receipts、gas 和时间。 |
| C 指向的**此前前缀** | A、B，范围为从 EVM 800 的区域边界之后到 C 的 parent B，包含 B。 |
| C 封住的**完整范围** | A、B、C，包含 C 自己。EVM 801 的交易列表按这个顺序拼接。 |
| G 中的 EVM 801 | 执行整段并完成块末处理后得到的原生 header 和 body。C 的区域证明和分段依据随结果提供给验证者。 |

因此，若 B 已经作为普通 mini 决定，leader 不能事后给 B 加一个标记。需要在选定的 parent 后提出新的封口 mini C。C 可以没有普通用户交易，仍有自己的编号和可验证的正文。若本高度一开始就到封口时机，C 也可同时是第一份和最后一份 mini；此时此前前缀为空，C 承担首份 mini 的强制输入职责。[原生 block 与 mini 的包含关系](../../../megaeth_specs/specs/protocol/blocks.md#block-hierarchy) · [首份 mini 的交易顺序](../../../megaeth_specs/specs/protocol/sequencing.md)

## 2. 两种 mini 怎样编码

在区域协议的提案外层使用带类型标记的结构。原生 mini header 继续使用其八字段编码。以下字段描述签名和验证需要绑定的内容，正文可以按哈希取回。

```text
RegionalMini =
    Plain(common)
  | Sealed(common, seal)

common = {
    parent_id, native_mini_header, body_ref, regional_position
}
seal = {
    prefix_ref, evm_header, seal_value
}
prefix_ref = {
    base_id, tail_id, count_before
}
```

- `base_id` 是本高度开始前的已验证区域边界，可以是前一个封口或本 session 的授权 anchor。`tail_id` 必须等于 `common.parent_id`。从 tail 按区域 parent 哈希回溯，必须恰好经过 `count_before` 份同高度普通 mini 到达 base。空前缀要求 `tail_id = base_id` 且计数为零。原生 mini header 不含 parent 哈希，所以这条连接放在区域外层。
- 封口 mini 的 `index = count_before`，整段 `mini_count = count_before + 1`。按实际 mini 检查 index、number 和 parent 连续性。若外层另有可跳格的虚拟位置，虚拟空格不占原生编号。所有 mini 的 `block_number`、`block_timestamp` 与候选 EVM header 一致。
- `evm_header` 指向上一个原生 EVM block hash，包含整块的交易根、receipts 根、gasUsed 和 **stateRoot** 等该 fork 的字段。建议把用户提出的 `post_execution_state_root` 定义为这个 `evm_header.stateRoot` 的必验值。若消息格式还单列一份，解码时必须要求二者相等。v10 的 virtual block 另有执行**前**的 root，两者在各自高度上分别检查。[v10 的 VP3 与原生执行后根](../../../formalization_v10/00_arch_zh_v0_1.md) · [原生 EVM header 与 mini header](../../../megaeth_specs/specs/protocol/blocks.md#evm-block)

一个可用的封口值定义是：

```text
seal_value = Hash("REGIONAL_SEAL_V1", chain, cid, EVM_height,
                  prefix_ref, Hash(encode(common)), native_hash(evm_header))
```

各项使用规范编码。`Hash(encode(common))` 只对最后这份 mini 的公共字段取摘要，因此计算封口值不需要预先知道封口 mini 自己的最终 ID。Simplex 的提案摘要再绑定类型标记与整个对象，区域签名使用对应的 chain、版本和 cid。更换此前前缀、最后一份正文或 EVM 执行结果都会改变受签内容。已有的区域 parent 哈希链加上范围端点就能绑定这个前缀；仅提交一个高度范围或一个 post-state root 都不足以表达相同的切分。原生 header 签名与区域共识证明继续使用各自的验证规则。[区域应用与 Simplex 的接口](../../../regional_BFT_sim/DESIGN.md)

## 3. 何时选择 Seal，何时 approve Seal

为每个授权 EVM 高度 H 公布一个封口门槛 K(H)。给出一个可落地的选择：设 E(H) 是该 EVM 时间段的计划末端，取 **K(H) = E(H) − R(H)**。R(H) 是预留给最后一份 mini 构建、补齐、执行和共识的时间。最后一个授权高度的 R(H) 还须给 session 停签留足余量。K(H) 固定在该高度的合法生产窗口内，随协议配置确定。R(H) 越大，留给封口核验和换主的时间越多，但一个诚实 leader 也可能更早封住本秒，使随后到达的交易只能进下一高度。若要接近秒末再封，应按允许的故障与负载给构建、传输、执行和共识留出可验证的余量。点到即满足门槛。这个设计允许末份 mini 真正占用本高度内的合法位置。

| 谁、何时 | 应当做什么 |
| --- | --- |
| **leader 在 K(H) 前** | 提普通 mini，可持续执行此前前缀、缓存中间状态、预计算封口。若数量、gas、字节或位置已接近上限，必须留出一份合法封口 mini 的空间。容量已满到只剩该空间时，等待门槛。 |
| **leader 的本地钟到达 K(H)** | 在自己取得有效 view、满足普通构建条件且 session 仍开放时，优先从 Simplex 选定的 parent 构建 `Sealed`。选定最后一份交易，执行、生成 EVM header，绑定前缀和 `seal_value` 后提出。只有 leader 的本地选择发生在这里；超时本身不封块。 |
| **voter 收到封口提案** | 立即开始取数和验证。首次收件读数按既有规则保留。即使所有数据齐全，自己的本地钟未到 K(H) 也先 WAIT。若本地钟已到但正文、前缀或执行未就绪，仍须等。 |
| **voter 可以 approve** | 普通 mini 检查、下节的封口检查均通过，且当前本地时间满足 `K(H) ≤ now < session.stop`、实例未 Close。此时才可给出应用层肯定答复；真正签票还要满足 Simplex 对本 view、parent 和锁的规则。每次实际签名前重查 stop。 |

举例：某高度计划在 **11.000 s** 结束，配置 K 为 **10.960 s**。leader 本地到 10.960 时选择封口。甲收到时自己的钟是 10.952，已验证完也须等到 10.960。乙收到时已是 10.970，但缺 B 的正文，直到 10.982 补齐并执行通过后才可 approve。甲、乙都无需猜测 leader 真正按下发送键的物理时刻。这个 40 ms 只演示事件次序，不能据此认定 40 ms 足以封口。

**时间规则的边界。** 如果单节点对真实时间的误差至多为 δ，最早诚实批准可发生在真实 K−δ；所有正常钟都达到门槛则要算到 K+δ。设最后一段的 E 等于 session.stop，最早停止签名可在 E−δ。要让所有活跃节点过门槛后还有足够时间，在 parent、合法位置和同 cid 的 quorum 已就绪的前提下，保守条件是 **R > 2δ + T**，其中 T 覆盖尚需的换主、提议、取数、执行与区域决定。若普通 mini 自身的时间或位置检查更紧，还须满足那些检查。有固定格数时，至少把最后一个可用位置保留给 `Sealed`，诚实 leader 优先选封口不能替代 voter 对普通 mini 占用保留位置的拒绝。停签前未形成新签名，不能用发布 grace 延长签名期；停签前已有的票仍可能晚些组成证书。

K(H) 是诚实 leader 的提议策略，也是新封口的本地批准门槛。它不让接收者把此前合法的在途普通 mini 一律判坏。同一高度一旦在某条可扩展的父链上出现封口，沿这条父链就只能在一个后续 EVM 高度追加新 mini，且仍须满足后续高度自身的授权和启动条件。若跨过整段空缺 EVM 高度，要先按 v10 补齐它们并验证得到的直接原生父块及状态。尚未决定的竞争提案按 Simplex 锁和换主规则解决，不能用“我先看到哪个封口”永久关闭高度。

## 4. ApproveSeal 必须验证什么

| 次序 | 验证动作 | 未通过时 |
| --- | --- | --- |
| 1 | 按普通 mini 验授权、共识 parent、原生字段和编号、正文承诺、资源限制、适用的时间条件。核对本高度仍可从该 parent 扩展。 | 确认矛盾则拒绝。缺必要输入则 WAIT。 |
| 2 | 沿 parent 链从 base 核对至 tail，逐份验证并取得全部此前数据；再加上本封口 mini 自身。范围内不能漏项、重排、跨分支或包含同高度的另一个封口。 | 缺一份就 WAIT；已证明范围或哈希错误就拒绝。 |
| 3 | 从已核验的上一个 EVM 执行后状态开始，在该高度只做一次开块，在第一份 mini 处理规定的强制前缀，按序处理每份实际交易及本封口 mini，承接累计 gas、nonce 和执行上下文，最后只做一次原生块末处理。 | 允许复用**同一 base、同一父链、同一执行规则**下自己已验证的中间状态及交易、receipt 累积结果。单有前一份 QC 或别人报来的 root 不能替代执行。 |
| 4 | 用完整有序交易和 receipts 重算原生整块 roots 与 gas，再核对 parentHash、执行后 stateRoot、其他 fork 字段、EVM hash 和 seal_value。 | 任一确定不符即拒绝。尤其不能把各 mini 的交易根简单拼成 EVM 交易根。 |
| 5 | 在批准门槛到达、仍有签名资格且满足 BFT 守卫时签署绑定整个提案的消息。 | 缺数据或未到时保持 pending；已永久关闭、过 stop 则不再新签。 |

这里的 approve 是**本地应用验收**，区域 finalize 则要有覆盖该提案的有效最终证明。任何将封口当作可扩展 parent 或作出决定的路径，都须保留 v10 的 BFT-2 验收保证。等待每一份祖先各自取得单独最终证书会额外串行化流水线；有合法父链、已验证的完整执行以及覆盖它的最终证明即可。重启需要恢复已签记录、锁和终止状态；执行缓存丢失时可从验证过的边界重放。[BFT-2 与 CheckFINAL](../../../formalization_v10/02_session_program_zh_v0_1.md) · [EVM block assembly](../../../megaeth_specs/specs/protocol/state-sync.md#evm-block-assembly)

## 5. 哪些东西上 G

对当前选定的 cid，Publisher 提供包含封口 mini 的最终证明或可验证的后代覆盖路径、必要区域祖先及正文、与封口承诺匹配的原生 EVM block。GFR 依原有公共日志计算首次完整公开位置，验证责任、从已选 anchor 的连接、完整性、原生输入、公开截止和逐 EVM 高度的 Expire。通过后，G 在 H 只追加该 EVM block 对应的 v10 记录，并保留区域封口证据的引用。只见到 Seal 证书或一个正确的 stateRoot，尚不足以交付这个高度。历史重放用公开输入核验，不能用读者今天的钟重做当时的 approve。[GFR 的完整公开与接纳](../../../formalization_v10/09_finality_rules_zh_v0_1.md)

若 Force 先于 H 的接纳激活，从当时的 last(G) 接班。旧区在 H 上已批准甚至已区域决定的 mini 不会凭自己的证书进入新区；如果 H 已先进入 G，Force 必须保留它。常规轮换仍可走公共 SessionEnd，RESUME 的执行锚点仍按历史切面取到 EVM 高度。若业务另要求恢复旧原生 mini 的编号和切分，仍需相应恢复数据。

**与独立 Seal 的取舍。** 将最后一份有数据的 mini 直接标为封口，可以少一次独立提案。若普通末份早已决定，仍需要再提一份封口 mini，哪怕它没有普通用户交易。末份因此比普通 mini 多承担一项延迟：最慢的必要数据或整块执行校验会推迟它的批准。验收时应专门覆盖单 mini 成块、封口自身带交易、前缀缺中段、错误后根、普通 mini 抢占最后位置、早到后等待、补齐前到 stop，以及同高度竞争封口。这些是待实现和验证的协议规则。

## 6. 相对 v10，轮换和 RESUME 具体改哪几条

采用本文的当场封口：若 A、B、C 组成 EVM 801，C 的提案就承诺整个 ABC 及其原生执行后根。C 自己的有效最终证明即可支持发布；同链后代的证明也可按既有覆盖规则使用。下文的 D 专指 L1 派生链。窗口上下界、Expire 和 RESUME 目标一律按 EVM 高度计。

| 路径 | v10 的规则 | 当场封口后的修改 |
| --- | --- | --- |
| Regular，接满窗口 | G 接纳前驱上界高度的 physical block 后立即换届。 | 以该上界的**完整封口结果进入 G**为触发。收到最后一个普通 mini、收到一份 approve 或只见到封口证书，都不触发全局交接。 |
| Regular，窗口未满 | 公共日志覆盖 SessionEnd 并处理完前序事件后，取最后已接纳的前驱块，无新块则沿用初始 anchor。后继起始高度为旧窗口上界加一。 | 取本届最后已接纳的**完整 EVM 段**；本届没有这样的段就沿用初始 anchor。旧开放段不交给新区补封。后继首个结果如跨过空缺 EVM 高度，按 v10 的 origin/DEP、执行与逐高度过期规则处理。 |
| 有效 Force | GFR 在激活事件处保留当时的 last(G)，关闭旧分支，按公开准备余量开新窗口；HALT 时 Force 无效。 | last(G) 指同一公共位置已接纳的 EVM 末端。新区不继承旧区未进入 G 的 mini 执行状态。旧 NEXT 是否已贡献内容也按其是否推进过 G 的 EVM 末端计算；私有区域产量不推进职责序号。与 Force 同键的 Espresso 封口结果排在控制事件之后。 |
| RESUME | 按具体 L1 位置的 CursorSet 重放出历史 ResumeCut，把 G 原子对齐至该切面的派生前缀，再用派生 anchor 安排新区。 | 恢复目标仍是完整 EVM 高度。新区从派生执行后状态开一个新的 mini 段，首份 mini 的 index 为 0。派生块可能是 deposit-only，允许它直接作为恢复 anchor，无须旧地区给它补签一个 Seal。 |

**交给新区的两个连接标识。** 对区域生产并获选的 EVM 块，建议在交接记录中同时给出封口 mini 的区域 ID 及其最终性和来源依据，以及原生 EVM block hash、origin 和验证过的执行后状态或其可核验引用。前者用于区域父链和 cid，后者用于原生 EVM 连接与执行。若 anchor 继承自派生切面，区域父引用直接采用 v10 的派生 anchor ID。原生直接父块如含中间补位高度，须先执行到直接父块，再取其原生哈希。后继的 Plan 仍可用前驱初始 anchor 提前计算；Manager 可根据直传的已区域决定封口预备候选和执行状态。GFR 选中后，只有与所选 anchor 身份相符的 cid 能推进 G。

**恢复到哪一层，决定需要哪些数据。** 若只恢复 EVM 交易、状态与时间，原生批次、Inbox cursor 和历史 ResumeCut 可继续按 EVM 工作。若落实 §2 的完整原生 mini header 并检查链级 `number`，则新区在首个 mini 投票前，还必须验证**所采纳历史的下一 mini 编号**。Regular/Force 可从已采纳区域封口及其已验证前缀取得；派生 anchor 则需与该历史切面绑定的末号，或从可信起点累计的逐高度计数，并给补位、替换规定统一计数。仅凭 EVM hash 无法计算它，换 cid 也不能把原生编号重置为零。缺这份资料时原生 EVM 派生仍可推进，需要原生编号的新生产必须等待。若只实现区域预确认，可用 cid 内的位置提供服务，并把原生续号能力列作独立要求。

**时限与完成条件。** 末高度要预留封口位置、完整执行和签名时间。stop 约束新签名，grace 约束完整结果公开；增加 grace 无法使未签的开放段变成已封口段。Force 的停滞计时以选定职责实际推进 G 的公共事件为准，应重新测量健康情况下相邻封口进入 G 的间隔。RESUME 缺已接纳的原生 DA 数据时仍在同一位置 WAIT，不能用本地旧 mini 顶替；低目标仍按 v10 的过期键先对齐再判 HALT。三种交接的生产恢复终点均为**正确新 cid 的第一份封口结果进入 G**；首份普通 mini 区域决定可单列为较早的进度指标。

对照依据：[GFR 的接纳、regular、Force 与 RESUME](../../../formalization_v10/09_finality_rules_zh_v0_1.md)、[Manager 的候选准备与关闭](../../../formalization_v10/03_session_manager_zh_v0_1.md)、[L1 Authority 的恢复目标和 CursorSet](../../../formalization_v10/01_l1_authority_zh_v0_1.md)。
