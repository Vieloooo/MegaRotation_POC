# Issue #1 · 一笔无效交易应该影响提案、单笔交易，还是整个高度？

**TL;DR**　建议在区域 BFT 投票前检查完整交易序列。Builder 可以在构造提案时删掉无效候选，但一旦提案发出，若有一笔在轮到它时不满足原生准入条件，副本就拒绝整个提案。这样，区域证书中的普通交易列表在该提案指定的父状态上就都能进入块。代价是副本要在投票前执行本块，应先测量这部分时延。L1 派生仍按它实际得到的父状态验证，并保留原生同高度后备规则。[Troublor 提出的 Issue #1](https://github.com/Vieloooo/MegaRotation_Public/issues/1)

## 现行规则到底确认了什么

取某一高度，假设强制前缀（含 L1 attributes 和应纳入的 deposits）执行后，Alice 的下一个 nonce 是 7。提案按顺序放入三笔签名正确的普通交易：Alice 的转账 `a7`、Alice 的另一笔转账 `b7`、Bob 的合约调用 `c`。两笔 Alice 交易各自都付得起，Bob 的交易满足准入条件，但合约执行时会 revert。假设其他块级检查均通过。

| 轮到哪一笔 | 此刻的执行状态              | 现行 Rotation 的处理                  |
| ----- | -------------------- | -------------------------------- |
| `a7`  | Alice 的下一个 nonce 是 7 | 执行并保留，nonce 变为 8                 |
| `b7`  | Alice 签的是 7，此刻需要 8   | 跳过，不执行，也不向这笔交易收 gas              |
| `c`   | Bob 的交易可以进入执行        | 执行并保留，revert 按原生规则计 gas，收据记录执行失败 |

`Accept` 检查 parent、metadata、执行前 root 和时间，并用 `BasicTx` 检查条目非空、可解码、签名有效、非 deposit 类型、总字节数在上限内。这三笔都能过格式检查。提案的 `B.root` 是**补完中间缺失高度后、本高度强制前缀执行前**的状态根。Builder 则在**本高度强制前缀执行后**拿到状态再选交易。即使 root 正确，也要先执行 `a7`，才能看出 `b7` 的问题。[Rotation · Build 与 Accept](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/02_session_program.md#L194-L222) · [Builder 的输入与 BasicTx](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/02_session_program.md#L281-L293)



因此区域 BFT 可以决定含三笔的原始列表。全局链 `G` 采用这个区域结果后，按它的前缀执行得到 `Kept = [a7, c]`。Batcher 只把这两笔编码进批次，Certifier 也对照这个 `Kept` 核验。观察者如果仅凭区域证书把 `b7` 标成“已上链”，就会和原生块、收据对不上。被跳过的条目仍占提案传播带宽；验证者要解码、验签，执行该前缀的节点还要检查状态。字节上限约束单个提案的大小，但这部分工作没有对应的交易 gas 收入。实际多大开销需要测量。[Rotation · Apply 与原生块输出](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/00_arch.md#L461-L523) · [Batcher](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/05_batcher.md#L120-L136) · [Certifier](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/06_certifier.md#L89-L106)

## 单 sequencer + Espresso 的对照

MegaETH 要求块中每笔交易在轮到它时均可被原生规则接纳。Espresso 已排序的记录仍可能包含状态无效的交易。在 certified 派生路径中，若上述三笔原样送到执行引擎并得到块级 `INVALID`，该高度立即替换为 deposit-only 块，保留已确定的 parent、高度、时间和 origin，只执行强制内容。\`a7\` 和 `c` 都不会上链。后续批次留在 channel 里，逐个在新的实际父块上检查。若记录只有 `[a7, c]`，则 `c` 的普通合约 revert 本身不会触发替换。[MegaETH · 交易准入](https://github.com/megaeth-labs/specification/blob/a738f9b14c7880953d8cff8788db14e8e3e79124/specs/protocol/sequencing.md#transaction-admission-and-ordering) · [执行拒绝与同高度替换](https://github.com/megaeth-labs/specification/blob/a738f9b14c7880953d8cff8788db14e8e3e79124/specs/rollup/derivation.md#channel-retention-after-execution-rejection)



两套规则的差异发生在送入批次的内容上。现行 Rotation 已在 `G` 上移除了 `b7`，L1 派生链 `D` 收到的是 `[a7, c]`。若此前某高度的后备块改变了 Alice 的 nonce，则 `a7` 可能在 `D` 上失效，整块仍可能被替换。若两笔在新状态上都能执行，则可保留两笔，执行结果仍可能变化。Certified 派生忽略批次编码中的 `parent_hash`，在当前真实父块上验证。Rotation 给出的 `G`、\`D\` 原生结果一致保证，以相同原生父状态、原生兼容和及时交付为前提。[Rotation · Derive 与各层保证](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/09_finality_rules.md#L517-L584) · [MegaETH · Batch Parent Hash](https://github.com/megaeth-labs/specification/blob/a738f9b14c7880953d8cff8788db14e8e3e79124/specs/rollup/derivation.md#batch-parent-hash)

## 三种可选补丁

| 方案                          | 对示例的决定                                                         | 收益                                               | 代价                                                          |
| --------------------------- | -------------------------------------------------------------- | ------------------------------------------------ | ----------------------------------------------------------- |
| **A · 投票前拒绝无效提案（建议）**       | Builder 可先选成 `[a7, c]`。若发出三笔原列表，副本查到 `b7` 即返回 `REJECT`，不投票     | 区域证书对该 parent 承诺完整列表可执行。无效提案不会成为已决定、公开且须长期重放的区域块 | 最后一笔才无效时，前面有效交易几乎都要在投票前执行。拒绝也已耗费验证资源，坏提案还可能浪费一个共识轮次         |
| **B · 决定原始列表，执行失败则同高度整块后备** | 三笔可被区域决定。执行发现 `b7` 无效时，丢弃试执行的全部普通交易效果，重新得到该高度的 deposit-only 结果 | 保持当前投票前检查较轻，对齐原生整块失败的处理单位                        | 一笔坏交易可连带清掉另外两笔。区域证书只确认排序。计算区域后继 root、解释 `G`、构造和核验批次都须定义失败路径 |
| **C · 保留逐笔过滤，补足承诺与成本说明**    | 区域决定三笔，原生块纳入 `[a7, c]`                                         | 能保住同块其他可执行交易，沿用现有的 Batcher 和 Certifier 接口        | 观察者必须执行才能知道哪几笔入块。提议者可把无效条目放进已决定的块，验证成本仍由其他节点承担              |

**建议落点。** 采用 A 时，\`Build/Payload\` 返回满足原生顺序执行条件的列表，\`Accept\` 在指定 parent 上执行 padding、核对原有 pre-state root，再用本高度的 metadata 与强制前缀逐笔检查、执行。缺父状态或必要 L1 输入时返回 `WAIT(missing)`。发现确定无效的条目才拒绝整个提案；执行中 revert 的交易照常保留。可复用现有 `Apply`：在该上下文中，\`Kept == B.Txs\` 等价于没有条目被跳过。同步更新 §4.10 的 G2.3、G3.4，并保留 Batcher 与 Certifier 的来源核对。[Rotation · 性质与时限](https://github.com/Vieloooo/MegaRotation_Public/blob/e2fc7a87bcb6968dad958e4094667feb37811f9b/specification/02_session_program.md#L352-L449)



**待决定。** 委员会能否在当前 `T_build`、\`T_fin\` 预算内完成 A？应以接近提案上限的有效块和“最后一笔才失效”的提案测量。若时间预算要求延后验证，选择 B 时要确定批次究竟携带原始列表供 `D` 独立整块验证，还是携带 `G` 已得出的空列表。两者在父状态改变时可能产生不同结果。选择 C 时，应明确对外把区域证书描述为对**候选列表及顺序**的确认，并解释为何保住同块其他交易的收益值得承担额外验证成本。
