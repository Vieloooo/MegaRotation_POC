# v10 修改提案：时钟可能相差 100 ms 时，怎样做 10 ms mini-block 共识

这是对 v10 的修改提案。每个 Data 提案承载一个 mini，Seal 另占一次共识提案。以下按 1 s 的 EVM 间隔推导，误差与延迟取值用于算例。§1–§4 说明区域生产，§5 展开跨 RESUME 复原历史 mini 切分的版本，§7 说明这个版本相对 v10 的额外成本和较小的落地范围。对照版本为主库 `b6f2e5e`、MegaETH 快照 `a738f9b1` 和区域子模块 `f5eb724`（Commonware 2026.10.0）。

## 1. 建议改什么

1. **保留 10 ms 虚拟高度。** 每秒有 100 个可重放的位置。一次成功的 mini 提案占一个位置。连续两次成功提案之间可以有空位。只有决定的后继 Data 或 Seal 承诺了这段前缀，读者才能确定哪些位置为空。
2. **改写 `Build / Accept / NotBefore`。** 正常按父块的下一个位置生产。Data 的逐格时间条件只检查“这个位置的时间戳离收到提案的时间够不够近”。容许区间可以跨多个 10 ms 格子。验证者无需等自己的钟走到这个格子的起点，Simplex 可以跨格收票和决定。
3. **增加一种区域共识提案 `Seal`。** 它封住一个 EVM 高度的有序 mini 前缀和剩余空位，提交据此执行得到的原生 EVM block。可以把它实现成共识日志里的一种“特殊块”。它不占原生 mini 编号，也不再执行一遍交易。
4. **轮换和恢复采用已封口的 EVM 边界。** 单个 mini 可在其区域决定后先行确认。GFR 只把已封口、已完整公开的 EVM 段接入全局链。若要求 RESUME 后复原原始 mini 切分，新增随结算数据提交的分段清单；若恢复目标只到 EVM 状态，见 §7 的选择。

比如某一秒内，上个 mini 占第 40 格，一次换主花了 37 ms。下一位 leader 仍可提议第 41 格，只要它还落在该 leader 的选高区间内。若停顿更久，第 41 格对下一位 leader 已太旧，leader 可以跳到一个足够新的格子，原生 mini 编号仍只加一。回放这个决定时，两名读者会看到完全相同的跳格。

## 2. 高度、编号与时间戳

设首个采用新规则的 EVM 高度为 $H_0$，其固定 EVM 时间为 $T_0$，配置给出首个虚拟位置 $v_0$。对每个位置 $v\ge v_0$，定义

$$
t(v)=T_0+(v-v_0)\cdot10\,\mathrm{ms},\qquad
H(v)=H_0+\lfloor(v-v_0)/100\rfloor .
$$

| 字段 | 规则 |
| --- | --- |
| `v` | 虚拟 mini 高度。每个 EVM 高度占连续 100 格。一个已选定前缀中的实块按 `v` 严格递增，可跳格。 |
| `H, block_timestamp` | 原生 EVM 高度与整秒时间。该高度内全部 mini 使用同一个 EVM 执行上下文和 EVM 时间。 |
| `index, number` | 原生 mini 的块内序号从 0 开始，链级序号从父前缀末号加一。只有实际切成的 mini 占号。 |
| `timestamp` | 生产方形成这份 mini 时采样的本地钟，记为 `p`。按 fork 编码其单位；区域提案绑定这个值及虚拟位置 `v`。回放按 `v` 还原计划时间 `t(v)`，从已承诺 header 取回实际采样值。 |
| `view` | Simplex 的轮次。失败的 view 可以没有块。锁、换主和 parent 选择继续按 Simplex 规则运行。 |

**空位只表示该 10 ms 格没有 mini。** 它不产生 EVM block，不占原生 mini 编号，不重复执行 L1 attributes 或 deposits。整个 EVM 高度被 v10 的跨高度 padding 或原生派生补出时，仍须执行该 EVM 高度自己的强制输入。两层空位必须分开。原生规范允许每个 EVM 高度有不同数量的 mini，要求每个已表示的 EVM block 至少含一个，mini 排序取决于编号。[原生块结构与时间戳](../../megaeth_specs/specs/protocol/blocks.md) · [v10 的 Merge](../../formalization_v10/00_arch_zh_v0_1.md)

## 3. 替换逐格的时钟检查

### 3.1 Data 的投票规则

令 `A` 为允许超前量，`L` 为允许陈旧量，均在 session 配置中固定。收到新 `Data` 时持久化该提案第一次到达的本地读数 $c_r$。将 v10 `Accept 5a–5c` 对 Data 替换为

$$
 c_r-L\ \le\ t(v)\ \le\ c_r+A .
$$

界内可通过时间检查，界外永久拒绝该提案。缺正文、祖先或 finalized L1 输入时 WAIT，补齐或重启后仍用原读数。另验 cid、parent、授权高度、原生编号和执行。保留 session 级启动门槛：可提前 Enter，leader 到本地 start 才 Build；voter 到本地 start 才能通过首次应用验收。这个门槛每届一次。首次接收须早于 stop，每次新签名也须早于 stop，Close 后永久停签。历史 CheckFINAL 和回放只验既有证明及公开数据。[v10 的原检查与签名截止](../../formalization_v10/02_session_program_zh_v0_1.md)

**这条规则保证什么。** 设 $|C_m(r)-r|\le\delta_G$，则对执行该检查的诚实见证者，真实首次接收时刻 $r$ 满足 $r-(L+\delta_G)\le t(v)\le r+(A+\delta_G)$。这也是对任意被接为 BFT parent 或被决定的 Data 所要求的见证，沿用 BFT-2。诚实 leader 的采样或发送时刻还可以用下面的构建和传播预算换算。对任意 leader，观察者无法认证其私下构造提案的时刻。证书形成、全部节点交付和 Espresso 公开各有自己的延迟。

**物理时间另验。** 上式约束虚拟格点。MegaETH 的原生 mini 时间戳是生产方形成 mini 时的墙钟采样 `p`。要求真实时间新鲜度时，voter 还要用同一个首次接收读数单独验 `c_r − L_p ≤ p ≤ c_r + A_p`。若采样到首次接收的真实耗时有界为 d，诚实时钟均满足 C2，最坏两钟相差 Δ_G，则取 A_p ≥ Δ_G + q、L_p ≥ Δ_G + d + q 足以让诚实样本通过；q 是原生时间编码的量化误差上界。由此得到相对于诚实见证者首次接收的界。旧数据重放时复用同一个 p，派生补出的内容标明来源，没有当时的物理采样可供证明。[原生时间戳语义](../../megaeth_specs/specs/protocol/blocks.md#why-mini-block-ordering-does-not-rely-on-timestamp)

### 3.2 leader 怎么选高度

令 $D=T_{build}+\Delta_{region}$ 为 GST 后从 leader 取样开始构建到活跃 voter 首次接收的预算，$\Delta_G=2\delta_G$。leader 读到 $c$ 时，在以下区间中选**最小**的合法后继格，同时满足当前 EVM 高度、session 授权与父链约束：

$$
c-L+\Delta_G+D\ \le\ t(v)\ \le\ c+A-\Delta_G .
$$

下端预留网络、构建和快钟 voter 的余量，上端预留慢钟 voter 的余量。于是任何在预算内收到的正常 voter 都通过外区间检查。当前后继格仍新鲜时就选它；父链走得太快、下一格超过上端时，leader 才等待；旧格都落在下端之前时可跳格。上一 EVM 已封口且中间整段过旧时，按 §4 的 EVM padding 规则选下一可生产的授权高度。若 Simplex 为本轮选定的 parent 仍有开放段，长停顿后先封旧段；失败 view 中缓存的 Data 不会开段。若窗口内已无可生产高度，等待已有段封口或 session 结束。在不受父链或边界限制时，令 $L+A-2\Delta_G-D\ge10\,\mathrm{ms}$ 足以保证内区间至少含一个格点。这个内区间用于诚实生产，投票者没有渠道重建 leader 的私有读数，统一只验外区间。

取 $\delta_G=50$ ms、$\Delta_G=100$ ms、$D=20$ ms、$L=150$ ms、$A=120$ ms。leader 可选 $[c-30,c+20]$ ms 内的格点。即使两个 voter 相差十格，诚实提案在声明的传播预算内也无需额外等十格。代价很具体：对任意合格 Data，真实首次接收时，时间戳最多落后 200 ms、超前 170 ms。需要更紧的界，就要收紧时间源误差、传播预算或改变时间见证方式。这里的 200/170 ms 仅指格点时间 t(v)。取样后构建超出预算时，诚实 leader 应放弃这个新提案或重选，不能改写已经签发的内容。

**换主仍可能让下一位 leader 等待。** 以上述参数为例，在某个格点取真实时刻为 0，快 50 ms 的 leader 选到 +20 ms。真实时刻 +5 ms 换到慢 50 ms 的 leader，其内区间上端只有 −25 ms，接下来要提的格点已是 +30 ms。即使 parent 此时就绪，这位 leader 也要再等 55 ms 才能按规则提议。要降低这类空转，可扩大诚实选高区间并接受更宽的新鲜度界；实验须包含快慢 leader 轮换。

也可以按要承受的正常抖动反算配置。若 parent 已就绪，leader 尝试下一格的真实时刻离该格点至多 J，则 A ≥ Δ_G + δ_G + J 且 L ≥ Δ_G + δ_G + D + J，足以让这格对所有正常 leader 都可选。取 J=10 ms、A=160 ms、L=180 ms，满足这个就绪和抖动前提的轮次无需等格，真实首次接收界放宽到落后 230 ms、超前 210 ms。若要覆盖上一段中已固定的 +20 ms 父格，尝试时刻 +5 ms 离目标 +30 ms 有 25 ms，按此充分条件应取 J=25 ms、A≥175 ms、L≥195 ms。

**完全取消逐 mini 读钟的取舍。** 若只在 EVM 开始和封口设粗门槛，即使提议和时间戳都能约束在同一个 1 s 窗口，两者也可相差近 1 s。本提案保留一次本地宽区间比较，以取得逐 mini 的真实时间界。

## 4. 给共识日志加两种提案

以下是新增逻辑字段。chain、规则版本、cid 与 Data/Seal 类型用规范编码绑定至应用摘要或实例签名域。Simplex 继续对其原生 round、parent 和 payload digest 执行投票、换主与最终证明验证。原生 mini header 没有 parent 字段，由区域协议外层绑定。

```text
Data = { parent_id, H, v, index, number, native_mini_header, body_commitment }
Seal = { parent_id, H, previous_evm_hash, first_v, end_v_exclusive,
         first_number, mini_count, manifest_root, native_evm_hash }
Manifest = ordered list of { v, index, number, native_mini_header_hash,
                             executed_tx_count, body_commitment }
```

- **打开与追加。** 只沿本轮 Simplex 选定 parent 的前缀工作。首份 Data 执行本高度的开块处理，把全部强制前缀放在普通交易之前。后续 Data 延续同一 EVM 执行上下文、nonce、累计 gas 和交易顺序。逐项核对原生八字段 header、交易根、receipts 根和 gas。原生记录保留实际执行的普通交易；影响执行的系统交易和 oracle 输入仍按原生顺序重放。不得用虚拟格点替换合约可读的高精度时间输入。整秒没有普通交易时仍可提一份仅含必需输入的 Data。[原生高精度时间服务](https://github.com/megaeth-labs/mega-evm/blob/main/docs/spec/system-contracts/high-precision-timestamp.md)
- **封口。** Seal 的 parent 是最后一份 Data，覆盖该 EVM 高度的全部虚拟格。每个 voter 重算清单、按序拼接的整块交易根与 receipts 根、按原生规则收尾后的 state root 及 header hash。首原生 mini 号等于父段末号加一，count 等于清单长度，首交易 offset 承接父段累计交易数。EVM hash 本身没有承诺这些切分字段。拒绝漏项、重排、跨高度和封口后向同段追加。空格是清单的补集。证书先到可先验签，缺必要正文则等。
- **何时封。** 普通高度的门槛 K 取该秒末 E，最后一个授权高度取 K=E−R。存在开放段时，诚实 leader 到本地 K 后优先提 Seal。每条可用为 parent 或可决定的 Seal 都须满足 BFT-2：至少一名诚实节点已完成上述内容验证，且当时本地钟已到 K。提前收到可 WAIT，超出当前 stop 不得补签。按这个选择，真实最早使用时刻是 K−δ_G；历史验证不重跑时间门槛。Data 的时间标签可以晚于 K，但不能跨 H，也不能跟在同高度 Seal 后。K 之后仍可验证在途 Data。到 stop 未封口的段交由 §5 的交接处理。
- **跨过整个 EVM 高度。** 只有从已封口边界继续生产时可跨过空缺的 $H$。后继 Seal 的 `previous_evm_hash` 必须等于逐个补完中间原生高度后得到的直接前块 hash。每个补出的 EVM 用完整强制输入、空普通交易及 §5 的单 mini 表示，占一个 mini 编号。缺 L1 输入就等。校验者先重放这些高度再验证后继 Data/Seal。GFR 在后继段被完整采纳时原子追加这段 padding，逐高度检查 Expire。长停顿时按同一 parent、origin 轨迹和规则版本缓存已验证的补位前缀；补位准备要单列预算，再用 D 计算下一次 Build。每轮从头追一个移动的目标无法保证赶上。

例如某个 $H$ 的虚拟区间是 `[1200,1300)`，上一原生 mini 号是 79，本秒只有第 1200、1201、1205 格有 Data。清单有三项，原生编号是 80、81、82，index 是 0、1、2。Seal 覆盖全部 100 格，自己不取 83 号。下一个有 Data 的原生高度从已选前缀的下一号继续。仅承诺“80 到 82”无法验证三份 mini 的切分，`manifest_root` 必须绑定每一项。[MegaETH 原生数据与签名](../../megaeth_specs/specs/protocol/blocks.md) · [State sync 的分段元数据及组装规则](../../megaeth_specs/specs/protocol/state-sync.md) · [首份 mini 的交易顺序](../../megaeth_specs/specs/protocol/sequencing.md)

## 5. 轮换、公开和 RESUME 怎么改

| 路径 | 新规则 |
| --- | --- |
| regular | 窗口继续按 EVM heights 计。G 接到末高度的完整 Seal 即可交接；否则在公开 SessionEnd 取最后已接纳的封口，若为空则沿用原 anchor。后继窗口仍从原计划上界加一开始。 |
| Force | 依原公共顺序取激活前 `last(G)` 的已封口 anchor。旧 cid 的未封口 mini 即使已有区域证书也不能接到新 cid 上，已关闭分支的迟到 Seal 不能推进 G。客户端需能撤销这段区域预确认。 |
| 全局接纳 | 以目标 Seal、从选定 anchor 至该段的完整区域 ancestry、可核验清单和必要正文确定首次完整公开位置 `q_avail`。整段按原规则检查严格公开截止和每个 EVM 高度的 Expire。读者本地时间、见到证书的先后和未公开的缓存均不能决定空格或切换分支。 |
| RESUME | L1 目标仍是 EVM 高度。按该条 CursorSet 的精确日志位置重放 L1 与已接纳 DA，取得派生前缀、执行状态、分段承诺与末编号，原子替换 G 的相应后缀，按原有 Expire/SessionEnd 的低目标检查，窗口可用时才分配新 cid，已过期时对齐后 HALT。D 的已派生前缀不回退，缺必需数据保持 WAIT。 |

**要从 D 复原已采用的原始 mini 切分，就要提交可验证的分段数据。** 现行 `BlockRecord{block_number,epoch_num,transactions}` 没有 mini 边界。相同的交易 `[a,b]` 可分成一份或两份 mini，EVM hash 可以相同，下一 mini 号却差一。即便数量相同，`[a] [b,c]` 和 `[a,b] [c]` 的 stream 也不同。建议给批次增加一份版本化 DA 对象。L1 接纳同一批次时原子绑定原生记录和这份对象的承诺，以父段承诺、EVM hash、虚拟区间、切分清单、各 mini 正文与恢复所需输入的可验证引用及原生累计 offset 为内容。一个批次可含多个 EVM 高度，每个高度恰有一份按高度绑定的布局。Certifier 对实际生产的段核对其 Seal，对跨高度 padding 核对覆盖它的后继 Seal 及单 mini 补位结果。DA 承担可取回性。D 最终采用哪个原生块由实际派生父状态决定。不同布局即使原生 hash 相同，也有不同段标识；anchor/cid 和客户端比较共同前缀时都应包含段标识。升级起点须固定父 EVM hash、父段承诺、末 mini 号和累计交易数。[v10 Batcher 编码](../../formalization_v10/05_batcher_zh_v0_1.md) · [BlockRecord 原生字段](../../megaeth_specs/specs/block-certification/block-records.md) · [原生派生规范](https://specs.optimism.io/protocol/derivation.html)

**给派生端增加一个布局游标。** 原生 D 继续按 L1 与原生 DA 独立执行。布局游标沿 D 的已确定高度前进；ResumeCut 需要执行和布局两个游标都覆盖目标。

1. **正常记录。** 由该条 L1 接纳记录唯一指定清单。验证对象与承诺相符，逐项核对虚拟区间、递增位置、连续原生编号、header 与正文、实际交易切分和 receipts，并与实际派生父段、EVM hash 对照。核对通过，采用同一布局。
2. **确定替换。** 原生规则补位或替换，或者已取得承诺的全部对象、但清单编码或内容无效，或清单与实际派生父段、EVM hash 或执行结果不适配时，统一把实际 EVM block 表示成一个派生 mini。它占该秒首格，index 为 0，编号为实际父段末号加一，包含全部实际执行的交易和 receipts。派生表示使用版本固定的首格时间作为占位，标明无在线采样或区域证书；不能把它当作历史签过的原生 header。
3. **数据缺失。** 暂时取不到匹配承诺的字节（包括收到 hash 不符的下载副本），布局游标 WAIT。只有确定的协议事实才能触发上项替换。若仅缺布局，原生 D 可继续推进；依赖该切面的轮换须等。两名读者不能按本地缓存任选切分。

规定同一套段标识为 hash(版本、父段标识、H、原生 hash、虚拟区间、原生 offsets、mini 数量、按规范编码计算的清单根)。正文承诺绑定规范的已执行内容，签名、cid 及 REG/DER 来源另存。相同父段和布局在 G、D 得到相同标识。重建布局与编号无需伪造旧 sequencer 签名。[v10 历史 ResumeCut 与派生](../../formalization_v10/09_finality_rules_zh_v0_1.md) · [MegaETH 派生与应急 override](../../megaeth_specs/specs/rollup/derivation.md)

**给客户端的承诺。** Data 决定后可立即发带 cid 和块 hash 的区域预确认；进入 G 还要有完整的 Seal，最终原生结算取决于 D。本提案的完整原生流版本将 Rex5 原生 mini 签名的发放推迟至对应 Seal 被 G 选中，并由 `sequencerAt(H)` 的合法密钥按原生格式签发。原生 ECDSA 签名不含 cid，换分支无法撤回已经公开的签名；即便 G 已接纳，RESUME 仍可能替换后缀。需要不可回撤保证的调用方须等相应原生最终性。代价是提前可见的 10 ms 流采用区域证明，普通原生 state-sync 客户端须等原生签名和 fragments。若业务要求 Force 后也保留所有未封口的区域决定，须另行把开放段纳入全局选择与恢复。

## 6. 安全边界、活性代价与修改清单

- **安全。** 同 cid、同父链的排序靠 BFT，时间戳精度依赖真实时间见证。第一版保留 v10 的加权 `Byz ∪ Clk_bad ≤ F < W/3`，放宽的是绝对误差参数和 Data 接纳区间。若同一上游时源静默出错，一整个地区即使互相签时间戳也可能一致地报错。部署应从有独立误差依据的时间源估算当前时间区间，计入往返不确定性、样本年龄与振荡器速率界；当区间无法证明本地钟满足配置时，停止新签名。相对 view timeout 用有速率界的单调计时器。停签会损失在线权重；要把可安全停签的节点只计为不可用，需要另行修改故障定义和证明。
- **活性。** 原 v10 的末高度充分条件不能逐 mini 套用 `Δ_G + T_build + T_fin < 10 ms`。仍需 GST 后同 cid 的在线诚实 quorum、可用 leader、合法 parent 和正文。末段要成功封口，保守地要求 `R > Δ_G + T_seal`，其中 `T_seal` 要覆盖所声明情形下等到可用 leader、同步、补齐必要 Data、验证并决定 Seal 的总预算；若最迟在 E−R+δ_G 有可用 Data parent 和同 cid quorum，就可从该时刻计总预算，至最早停签 E−δ_G 共余 R−2δ_G。若还需先产首份 Data，其进入可用父链的时限也必须落在上述起点前，且 $0<R<1\,s$。若没有失败 view 数或可用 leader 的界，就不给固定完成时限。P0 的 10 个授权高度按 EVM 计是 10 s；若改成十个 mini 格则只有 100 ms。$\delta_G=50$ ms 时，3 台快 50 ms、2 台慢 50 ms，快组停止时慢组才开始，无法保证 4/5 的共同生产时间。
- **吞吐与公平性。** 每个 1 s 区间最多有 100 份实际 Data，还要决定一次 Seal。空格及收尾会进一步降低实块数。持续 100 份已封好的不可合并 mini/s 输入时，反复空格没有余量补回积压；应在签发前排队交易并选合适的装载量。已有单区 Simplex 结果说明部分配置有原始容量，性能验证还须包含 Seal、执行、公开和轮换。宽时间带也允许恶意 leader 在可接受范围内跳过仍可用的格子；本方案保证有序和有界新鲜度，交易公平性、每格必产及持续满载吞吐需要另立条件。[已有实验的指标和范围](general-miniblock-batch-consensus-zh.md)

| v10 模块 | 要改的接口或性质 |
| --- | --- |
| 00、01 | 把 EVM 高度 $H$ 与虚拟位置 $v$ 分开。定义空位、清单、段标识、升级 anchor 和时钟参数。按允许的最早提议检查 L1 origin 是否及时可读，缺输入按 WAIT 处理。Plan、origin、DEP、RESUME 目标沿用 $H$。 |
| 02、03 | 新增 Data/Seal 提案。替换选高、NotBefore、Accept 5a–5c、BFT-5 和 G1/G3 的时间命题。BFT-2 覆盖 parent 使用与决定。签名前持久化锁和记录，重启先验 stop 和终止状态。Manager 按已封口 anchor 选 cid。 |
| 04–08 | Publisher 发布证书、正文及清单。Batcher、Certifier、Inbox 和 DA 新增并核验批次对清单的原子绑定；原生 EVM 记录仍按既有格式编码。 |
| 09–12 | GFR 以 Seal 接纳；Derivation 和 ResumeCut 输出分段身份及编号。重算 session 收尾、跨区交接、发布 grace、origin 准备与 RESUME 余量，区分区域、全局及原生结算的保证。 |

**提案验收。** 至少覆盖快慢钟相差十格且正常投票、首次接收恰在外区间两端和界外一单位、长停顿后跳格并恢复、最后一格没有 Data 仍可封口、同父竞争 Seal、先见证书后见正文、未封口时 Force、在途证书过公开截止、重启禁止旧 cid 再签，以及两名读者在同一 ResumeCut 上对相同 EVM hash 的不同切分、派生补位和暂缺 DA 得出同一结果。性能分别报告提议间隔、单 mini 决定延迟、封口延迟和全局接纳延迟。

**复核范围。** 一名验证代理独立检查了时钟与活性边界，一名规格代理独立核对了 MegaETH 分段、签名和恢复规则。算术检查覆盖 10、25、50 ms 三档单节点偏移、传播端点和格点相位，并复核了换主的 55 ms 等待。本文给出协议改法及验收条件；新提案类型、扩展 DA 和端到端 RESUME 尚待实现与联测。

## 7. 对整个 v10 的影响与取舍

**一次 Force 就能看清用户会得到什么。** 假设 G 已经接到 EVM 高度 800。旧地区正在生产 801，其中第 40 份 mini 含一笔转账，而且已经拿到 Simplex 区域最终证明。若有效 Force 排在 801 的完整封口结果进入 G 之前，新地区从 800 接班。这笔转账可以从选定历史中消失；用户手里的证明仍能证明旧 cid 确认过它。若 801 已在 Force 之前进入 G，新地区就必须保留 801。这两种结果只取决于公共事件顺序。ESPRESSO 或 Publisher 积压时，可能还有多个已封口的 EVM 块尚未进入 G，因此不能承诺故障最多影响一秒。[GFR 接纳与 Force](../../formalization_v10/09_finality_rules_zh_v0_1.md)

| 环节 | 整体代价和对应的协议选择 |
| --- | --- |
| 区域 BFT 与时钟 | 10 ms 是虚拟位置之间的距离。放宽时间带会让快慢节点更容易同意同一个位置，也允许 leader 用较旧或稍超前的位置；一次有效区域决定没有 10 ms 的精度或延迟保证。绝对偏移达到共同上界以外时，v10 仍把相关故障计入委员会预算。仅增大接受区间无法让整区失钟后继续对真实时间作保证。 |
| 常规轮换 | 后继可以直接收到前驱候选 Seal、核对其正文并提前准备状态。最终能接哪一个，仍由 GFR 确定。末秒预留 R 给旧区封口会压缩最后一段的生产时间；公开 grace 给已形成的完整结果留发布时间。增加 grace 无法补救旧区尚未封口，且可能延后后继知道选对 anchor 的时间。 |
| Force 和治理 | 公开进展以已选 cid 的完整 Seal 推进 G 为准。地区可能正在连续产 Data，而 G 仍在等封口、正文或 Espresso。需用健康情况下两次公开进展的间隔重新校准停滞阈值和截止余量。私有 Data 心跳只能辅助定位问题。 |
| G 的安全与确认 | 固定同一公共历史和输入后，仍可沿用 G-S1 的归纳结构，但要为新证书、空格和 EVM 投影证明确定性。G-S2 的前缀持续性仍限于无 RESUME 区间。针对成功 Data 的全局延迟须新计等封口、封口共识、完整公开与读者重放；原来的单个 physical block 延迟公式不能直接搬用。 |
| D、RESUME 和客户端 | 若把切分也定为链身份，EVM hash 一致时仍可能有布局冲突。现有 Manager 的 INCOMPATIBLE 和治理的原生 hash 分歧判据识别不了它。完整版本需单列绑定同一高度和历史切面的布局冲突证据及恢复规则；只有清单暂缺时应等待。只等原生 D 的客户端可继续推进，承诺原样接回 mini 流的客户端和新 session 可能被 DA 可取回性卡住。 |

上述影响分别对应 [Manager 候选与判死](../../formalization_v10/03_session_manager_zh_v0_1.md)、[全局链命题与交接预算](../../formalization_v10/11_global_chain_safety_liveness_zh_v0_1.md) 和[治理发起 Force/RESUME 的证据](../../formalization_v10/12_fault_tolerance_zh_v0_1.md)。

**一个健康运行也会丢格的例子。** 取 §3 的 A=160、L=180、Δ_G=100、D=20 ms。普通秒的边界为 E，慢 50 ms 的 leader 在真实 E+50 ms 到达封口门槛；快 50 ms 的下一位 leader 在真实 E+70 ms 拿到可用 parent。其本地读数是 E+120 ms，按选高下界，最早能提 E+60 ms 那一格。新秒开始的六格就这样空了。如果之后每 10 ms 推进一份 Data，这一秒仍只有 94 份。协议允许这个相位在普通秒边界重复；它是确定性的规则算例，不能读作实测吞吐。对已按 100 份/秒封好且不可合并的输入，反复空掉的格子会造成积压。要在每秒 100 格全部产 Data，独立 Seal 设计至少还要有每秒推进 101 个成功提案的能力，并留出跨秒等待的时间。最后一份 Data 同时携带封口承诺可作为优化，但须在同一次投票中绑定完整执行结果，已有开放段也仍需单独封口的路径。[现有基准测量的是哪些路径](general-miniblock-batch-consensus-zh.md)

**按对外承诺选择恢复范围。**

| 对外承诺 | 恢复所需输入 |
| --- | --- |
| 恢复 EVM 交易、状态和时间，提供区域 mini 预确认 | 建议先采用这一档。区域对象用 `(cid,H,v,摘要)` 标识，绑定实际交易切片、时间采样和父链。Seal 绑定有序范围与执行后的 EVM 块。GFR 仍须验证封口和所需正文；原生批次、Inbox、D 与历史 ResumeCut 继续按 EVM 高度工作。区域回放能还原有证据的格子。只持有 D 的节点可算出每格的计划时间，无法复原旧分支实际占用了哪些格。此档没有承诺跨 RESUME 接续历史原生 mini 流，区域标识也不能作为原生 number 交给已有客户端。 |
| 还要接续所采纳原生流的下一 mini 编号 | 增加绑定到具体派生分支、EVM hash 和历史切面的可信末编号，或从可信起点累计每个高度可验证的 mini 数量。覆盖补位、替换和重组时的确定计数。这足以算下一个编号，仍不足以复原原来的切分。 |
| 还要验证每份历史 mini 的实际切分和原生流 | 采用 §5 的清单、布局游标和恢复规则，并确保能从认证引用取回原始 header、正文及需要的签名和 state-sync 数据。只有规范派生出来的补位项本来就没有旧区域签名。即时对外发布原生签名还需另定允许的重组语义；按 §5 延迟签发时，普通原生客户端就要等封口进入 G。 |

**首选范围。** 如果本轮目的在于检验“大时钟偏差下能否做 mini 级 BFT，且三类轮换仍能正确恢复 EVM 链”，先实现第一档。通过交错快慢 leader、跨秒、停签、缺正文和三类交接来测实际效果。若必须让原生客户端在 RESUME 后无缝续号，则第二档是最低要求；若还要恢复历史原生流，再承担第三档的存储、治理与可用性成本。
