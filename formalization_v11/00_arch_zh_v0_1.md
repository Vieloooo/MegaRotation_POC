# 系统架构与模块总览（v11 工作稿 v0.2）

日期：2026-12-08。基线为 [v10 架构](../formalization_v10/00_arch_zh_v0_1.md)。本版沿用 v10 的外部服务、授权、公共事件全序和原生派生，在 §3 规定新的区域块类型、四个生产/验收操作及交接接口。区域和全局性质分别见 [02](02_session_program_zh_v0_1.md)、[11](11_global_chain_safety_liveness_zh_v0_1.md)；其余模块按此接口沿用 v10。逐项对照见[修订差异](revision_diff_zh.md)。

## 0. Overview

系统由区域生产、公开排序和 L1 派生三部分组成。区域共识决定 Plain/Sealed mini 链；每个 Sealed 把含自身的一段确定为一个已完成的 EVM block。Espresso 为区域结果提供公开顺序；Global Finality Rule（GFR）根据 L1 控制记录和 Espresso 日志选择全局链。随后，Batcher 编码所选内容，Certifier 认证其来源，Batch Inbox 在 L1 上接纳批次，Derivation Rule 从 L1 与数据可用性层（DA）重建 L2。

正常轮换时，后继区域可以提前准备并运行以不同 anchor 为起点的候选共识实例。Anchor 是实例采用的起始 L2 block。GFR 最终确定其中哪个实例可以贡献全局结果。提前运行的区域结果不因此自动获得全局接纳资格。

```mermaid
flowchart TB
    AUTH["L1 Authority"] -->|"配置与控制"| MGR["Session Manager"]
    MGR -->|"创建、进入、关闭"| BFT["Regional BFT"]
    BLD["Block Builder"] -->|"普通交易"| BFT
    BFT -->|"封口结果与证明"| PUB["Publisher"]
    BFT -->|"实例事件"| MGR
    PUB --> ESP["Espresso"]
    ESP --> GFR["Global Finality Rule"]
    L1["L1 finalized log"] --> GFR
    GFR -->|"职责与选择"| MGR
    GFR -->|"全局 virtual chain"| BAT["Batcher"]
    BAT --> DA["DA"]
    BAT --> CERT["Certifier"]
    CERT -->|"批次证书"| BAT
    BAT --> BIN["Batch Inbox"]
    AUTH -->|"RESUME / override"| BIN
    BIN --> DER["Derivation Rule"]
    L1 --> DER
    DA --> DER
    DER -->|"派生 virtual chain"| SET["状态结算"]
    DER -->|"派生状态与恢复 anchor"| MGR
    DER -.->|"RESUME 切面"| GFR
```

本文先给出外部 building blocks（§1），再定义参与者和 session（§2），随后给出 L2 链数据类型及其映射（§3），最后给出模块总览和模块之间的接口连接（§4）。各模块的接口、最终性规则和端到端流程在单独的文件中给出，见 §4.1。

## 1. External Building Blocks

真实时间记为 $\tau\in\mathbb R_{\ge0}$。它是分析执行时使用的坐标，不意味着所有读取者都有同步时钟。$\mathbb N$ 包含 0；$\{0,1\}^*$ 是有限比特串的集合。对有限序列 $X,Y$，$X\preceq Y$ 表示 $X$ 是 $Y$ 的前缀，$X\Vert Y$ 表示拼接。

本节分别说明外部服务提供什么输入、这些输入有什么保证。后面的模块通过这些输入作决定：L1 提供已经确定的历史，Espresso 提供公开消息顺序，DA 提供可取回的数据内容。

本节的诚实提交者或读取者，是遵守相应外部服务规则的参与方；系统中 replica 的故障模型在 §2 给出。

### 1.1 数字签名、hash 与编码

令 $\kappa$ 为安全参数，$\mathrm{negl}(\kappa)$ 表示可忽略函数。协议使用数字签名方案

$$
\mathsf{Sig}=(\mathsf{KeyGen},\mathsf{Sign},\mathsf{Verify}).
$$

$\mathsf{KeyGen}(1^\kappa)$ 生成密钥对 $(sk,pk)$；$\mathsf{Sign}_{sk}(x)$ 对消息 $x\in\{0,1\}^*$ 签名；$\mathsf{Verify}_{pk}(x,\mathit{sig})\in\{0,1\}$ 验证签名。公钥集合记为 $\mathcal{PK}$。方案满足正确性与 **EUF-CMA 安全性**。

协议另使用具有 hiding 与 binding 性质的 hash 函数：

$$
\mathsf H:\{0,1\}^*\longrightarrow\{0,1\}^{\kappa}.
$$

签名用于验证一条消息是否获得相应密钥持有者的授权；hash 用于在消息和记录中引用具体内容。验证签名后，接收者仍要按协议检查消息的用途、所属实例和内容是否合法。

### 1.2 L1

L1 是具有公开验证依据的 finalized block 序列

$$
\mathcal L_1=(L_0,L_1,\ldots).
$$

下标 $\ell\in\mathbb N$ 是 L1 height。给定 $\tau^0_{\rm L1}\ge0$ 和 $b_{\rm L1}>0$，采用 fixed-pace 模型

$$
\mathit{ts}_{\rm L1}(\ell)=\tau^0_{\rm L1}+\ell b_{\rm L1}.
$$



L1 满足以下性质。任意两份通过验证的 finalized 日志互为前缀；读取者已取得的 finalized 前缀不回退。同一前缀中的合约调用按记录顺序原子执行。

令 $\tau^{\rm prod}(\ell)$ 为 block $\ell$ 的真实产出时刻，$\delta_{\rm L1}\ge0$ 为已知常数。

**Timestamp accuracy（L-TS）。** 对所有 $\ell$，

$$
\bigl\lvert\mathit{ts}_{\rm L1}(\ell)-\tau^{\rm prod}(\ell)\bigr\rvert\le\delta_{\rm L1}.
$$

L-TS 对所有执行成立。

存在已知常数 $T_{\rm L1}>0$，使一笔在 $\tau$ 提交、满足 L1 准入条件的交易，在 $\tau+T_{\rm L1}$ 之前 finalized，并对持续在线的读取者公开可读。特别地，block $\ell$ 在真实时刻 $\tau^{\rm prod}(\ell)+T_{\rm L1}$ 之前 finalized 且可读；由 L-TS，这个时刻不晚于 $\mathit{ts}_{\rm L1}(\ell)+\delta_{\rm L1}+T_{\rm L1}$。$T_{\rm L1}$ 取这些时限的共同上界。

同一 L1 block 内的记录位置为

$$
p=(\ell,j,k),
$$

其中 $j$ 是交易索引，$k$ 是该交易内的日志索引。L1 位置按字典序排列。下文的“处理到 $p$”包含该位置；“严格早于某 L1 height”不包含该 height 的任何记录。

### 1.3 L2 时间与 L1 强制交易输入

令 $\mathcal T$ 为原生 L2 交易集合，$\mathcal T^*$ 为有限有序交易列表集合。给定 genesis height $h^0$、genesis timestamp $\tau^0_{\rm L2}$ 和间隔 $b_{\rm L2}>0$，定义

$$
\mathit{ts}^*(h)=\tau^0_{\rm L2}+(h-h^0)b_{\rm L2},
\qquad h\ge h^0.
$$

height $h$ 的 slot 是 $[\mathit{ts}^*(h),\mathit{ts}^*(h+1))$。对 $\tau\ge\tau^0_{\rm L2}$，定义

$$
\mathrm{slot}(\tau)
=h^0+\left\lfloor\frac{\tau-\tau^0_{\rm L2}}{b_{\rm L2}}\right\rfloor.
$$

这两个函数从相反方向描述同一份时间安排：$\mathit{ts}^*(h)$ 给出 height $h$ 的 slot 起点，$\mathrm{slot}(\tau)$ 给出时刻 $\tau$ 所处的 slot。Slot 已经开始或结束，本身不表示该 height 一定已有获区域决定的完整 EVM 段。

我们将 L1 强制交易抽象为列表输入。$\mathrm{DepLog}(\ell)\in\mathcal T^*$ 是 L1 block $\ell$ 所确定的有序 deposit 列表。

为了定义一个 L2 height 使用的强制前缀，令

$$
\omega:\{h^0,h^0+1,\ldots\}\longrightarrow\mathbb N
$$

为给定的 L1-origin 轨迹。$\omega(h)$ 表示 height $h$ 依据的 L1 block；合法轨迹相邻增量为 0 或 1。对 $h>h^0$，定义

$$
\mathrm{Deposit}_{\omega}(h)=
\begin{cases}
\mathrm{DepLog}(\omega(h)),&\omega(h)\ne\omega(h-1),\\
[],&\omega(h)=\omega(h-1).
\end{cases}
$$

例如，相邻两个 L2 heights 都使用 L1 block 20 作为 origin，后一个 height 不再重复执行 block 20 的 deposits；第一次推进到 origin 21 时，才加入 $\mathrm{DepLog}(21)$。

原生规则给出两个确定列表：$\mathrm{Attr}_{\omega}(h)$ 是把 origin 信息写入 L2 执行上下文的 attributes transaction；$\mathrm{Sys}_{\omega}(h)$ 是该 height 适用的 system／upgrade transactions。它们只读取 origin 轨迹、已 finalized 的 L1 数据、固定的原生规则版本和 genesis 上下文。定义强制前缀

$$
\mathrm{DEP}_{\omega}(h)
:=
\mathrm{Attr}_{\omega}(h)\Vert
\mathrm{Deposit}_{\omega}(h)\Vert
\mathrm{Sys}_{\omega}(h)
\in\mathcal T^*.
$$

固定 origin 轨迹和原生规则版本后，简写为 $\mathrm{DEP}(h)$。同一输入下，所有读取者得到相同列表；leader 不能删改它。它按列表顺序、在普通交易之前执行。所需 L1 前缀尚不可读时，计算等待，不返回空列表。

不同恢复起点可以对应不同的 origin 轨迹，因此 $\mathrm{DEP}(h)$ 的简写始终相对于一个已固定的轨迹使用。具体轨迹在 §3.4 定义。

### 1.4 Espresso

Espresso 是 finalized block 序列

$$
\mathcal L_E=(J_0,J_1,\ldots),\qquad
J_q=(q,\theta_q,\mathcal M_q),
$$

其中 $q\in\mathbb N$ 是 Espresso height，$\theta_q\in\mathbb R_{\ge0}$ 是 timestamp，$\mathcal M_q\in(\{0,1\}^*)^*$ 是该 block 对本协议提供的完整有序消息列表。

服务状态是公共信息

$$
\mathsf{Live}_E:\mathbb R_{\ge0}\longrightarrow\{0,1\}.
$$

所有在线参与方知道当前的 $\mathsf{Live}_E(\tau)$。值为 1 表示 live，值为 0 表示 non-live；这项公共可知性是模型假设，不由观察者的本地超时推导。外部观察者无需知道 $\tau$ 的数值。

**Safety（E-S）。** 任意两份通过验证的 Espresso finalized 日志互为前缀，已经 finalized 的前缀不回退，且

$$
\theta_q\le\theta_{q+1}.
$$

每份已知前缀的消息列表可以完整读取，包括确定某个 block 的列表为空。E-S 对所有执行成立。

给定已知服务时限 $T_E>0$ 和 timestamp 误差上界 $\Delta_{\rm ts}\ge0$。

**Liveness（E-L）。** 若消息 $x$ 在 $\tau$ 被诚实方提交，满足服务的准入条件，且

$$
\mathsf{Live}_E(t)=1
\quad\text{对所有 }t\in[\tau,\tau+T_E],
$$

则不晚于 $\tau+T_E$，一份包含 $x$ 的 Espresso block 已 finalized，并对该区间持续在线的读取者可读。在同样持续 live 的区间内，到 $\tau+T_E$ 时，还存在已 finalized 且可读的 $J_q$ 满足 $\theta_q\ge\tau-\Delta_{\rm ts}$。

**Timestamp accuracy（E-TS）。** 令 $\tau_{\rm prop}(J_q)$ 为 $J_q$ 的真实提出时刻。在 live 期间提出的 block 满足

$$
\mathsf{Live}_E(\tau_{\rm prop}(J_q))=1
\quad\Longrightarrow\quad
\bigl|\theta_q-\tau_{\rm prop}(J_q)\bigr|\le\Delta_{\rm ts}.
$$

E-L、E-TS 只在各自的 live 条件下使用。Non-live 期间不假设 timestamp 贴近真实时间；一个在 non-live 期间提出的旧 block，不因之后 finalized 而获得 E-TS 保证。

E-TS 约束 Espresso proposer 的时间，与 §2.3 的 replica 时钟无关；两者在预算中相加。协议不为 E-S、E-TS 不成立的执行增加规则。E-S 中的单调性对所有执行假设成立：它不成立时，读取者之间的 $G$ 可能分叉。E-TS 不成立时，$D$ 可能失去活性，$G$ 与 $D$ 可能不一致，由 RESUME 恢复。两者的说明见 [09 §3.5](../formalization_v10/09_finality_rules_zh_v0_1.md)。

对公开键 $x$，一份完整读取且末端 timestamp 至少为 $x$ 的 finalized 前缀，证明所有 timestamp 小于 $x$ 的 block 已被覆盖。下文称这种日志进度为 **watermark**。它依赖 E-S，不要求外部观察者读取同步时钟。

例如，规则要检查 timestamp 严格小于 100 的消息，读取者只需取得一个 timestamp 至少为 100 的 finalized block，并完整读取此前日志。由于 timestamp 不递减，后续 block 不会再补入 timestamp 小于 100 的消息。E-L 和 E-TS 用来估计何时能取得这份前缀；watermark 本身说明已经覆盖了哪一段公开历史。

### 1.5 Data Availability

DA 处理 payload $y\in\{0,1\}^*$。Dispersal 返回 commitment $d$ 和证书 $\pi_{\rm DA}$，两者均以有限比特串表示；公开谓词 $\mathsf{CheckDA}(d,\pi_{\rm DA})\in\{0,1\}$ 验证该 commitment 已按 DA 规则认证。读取 $d$ 返回它对应的 payload，或在数据尚未取得时等待。

**Binding。** 除可忽略概率外，同一个已认证 $d$ 不可能被有效打开为两个不同的 payload。证书认证的是该 commitment 的可用性条件，不替代对 payload 内容的协议验证。

**Availability。** 给定 $T_{\rm DA},\Delta_{\rm DA},T_{\rm ret}>0$。在 DA 持续可用且请求满足准入条件的区间内，dispersal 在 $T_{\rm DA}$ 内完成，已认证数据的取回在 $\Delta_{\rm DA}$ 内完成；DA 保留期为认证后的 $T_{\rm ret}$。

已经被 L1 接纳的数据，在派生和恢复仍可能需要它时必须可取回。保留期之后，这项可取回性由保管者保存相同 payload 来承担。违反可取回性时，依赖它的计算等待；不能用空内容代替未知但已经接纳的数据。

DA 的接口（Disperse、CheckDA、Retrieve）及编号性质 DA-S1、DA-S2、DA-L1、DA-L2、DA-RET 在 [08 DA](../formalization_v10/08_da_zh_v0_1.md) 中给出；本节是它们的模型概述。

## 2. Participants, Sessions and Assumptions

### 2.1 Position、replica 与 PKI

**Position 是 L1 Authority 维护的一条质押记录**，包含五个字段：

- **region**：replica 所属区域，取自有限区域集合 $\mathcal R$。
- **pk**：replica 用于签署共识消息的公钥，取自 §1.1 的公钥集合 $\mathcal{PK}$。
- **owner**：管理这份质押的 L1 账户，按 L1 账户授权规则发起注册、退出和资金释放等操作。
- **stake**：这份 position 当前锁定的质押金额（escrow），以固定的最小代币单位计，为非负整数。
- **status**：这份 position 的当前状态，取 Pending、Active、Exiting、Retired、Released 或 Cancelled；分别表示待纳入、已激活、申请退出、已退役但资金尚未释放、资金已释放、登记已取消。状态转换由 [01 Authority](../formalization_v10/01_l1_authority_zh_v0_1.md) 的质押接口规定。

每份 position 使用一个唯一且不复用的 **position ID**，记为 $\mathit{pid}$。Region、pk 和 owner 在这份 position 的生命周期内固定；stake 和 status 随 L1 上的质押操作更新。读取这些字段时，以已处理的 finalized L1 历史为准。

一个 owner 可以拥有多份 position。同一公钥同时至多绑定一份尚未 Released 或 Cancelled 的 position。

每份 position 对应一个逻辑 **replica**，使用该记录的 pk 对应的私钥签署共识消息。后文用 $m$ 表示 replica，用 $m.\mathit{pid}$ 表示其 position ID。Owner 是管理质押的账户，replica 是参与共识的身份；replica 不必对应一台独立物理机器。

采用 **PKI setting**：所有参与方都能从已验证的 L1 历史查到 position 登记的公钥。


### 2.2 快照与 session

**Position 与快照的关系。** Position 是一条持续更新的质押记录；snapshot（快照）是依据这些记录生成的一份固定的共识名单。一份快照可以收录多个 position，同一个 position 也可以出现在多份不同版本的快照中。

生成快照时，Authority 根据指定截止高度之前的 position 记录，按质押规则决定哪些 position 可以纳入，以及每个 position 的投票权重。快照按 position ID 保存纳入者的 region、pk 和投票权重 weight，其中 weight 为正整数。未纳入的 position 在这份名单中没有条目。

例如，Position 7 的 stake 为 100、status 为 Active。假设生成某份快照时，按质押规则将它纳入，投票权重确定为 10。后来它被罚没，当前 stake 降为 80：position 的记录随之更新，但这份快照中的投票权重仍为 10。Stake 如何换算为 weight 由质押规则决定；已经生成的快照不会被后来的质押操作改写。

Session 使用一份选定的快照来确定委员会及其投票权重。因此，即使运行期间 position 的 stake 或 status 变化，这个 session 也继续使用已经冻结的投票权重。

**快照记号。** 快照从 0 开始依次编号，编号记为 $e$，对应快照记为 $\mathcal C_e$。它是一张有限登记表；$\mathcal C_e[\mathit{pid}]$ 表示在快照 $e$ 中查找编号为 $\mathit{pid}$ 的 position 条目。

**生成与启用。** 每份新快照先依据一段确定的 L1 历史计算，再从后续的一个 L1 height 开始使用。为此，协议预先规定两个 L1 heights：

- **cutoff（历史截取高度）**：计算该快照时，只使用严格早于这个高度的 finalized L1 历史，按固定的质押规则确定纳入的 position 及其权重；不包含 cutoff 高度本身的记录。
- **activation（激活高度）**：从这个高度开始，该快照用于授权查询，直到下一份快照激活。

同一份快照的 cutoff 必须小于 activation；后续快照的 cutoff 和 activation 分别严格增加。初始快照 $\mathcal C_0$ 及其 activation 由 genesis 配置直接给定。读取或计算快照不需要额外发布交易。

**查询使用哪份快照。** 在某个 L1 height 查询授权时，使用截至该高度已经激活的最新快照。记 $\mathsf{SnapshotAt}(\ell)$ 为这项查询返回的**快照编号**，其中 $\ell$ 是查询依据的 L1 height，不早于初始快照的 activation。“最新”指 activation 不超过 $\ell$ 的快照中编号最大的那一份。

例如，快照 1 使用 L1 height 90 之前的历史，从 height 100 激活；快照 2 使用 height 190 之前的历史，从 height 200 激活。那么，在 height 150 查询授权时使用快照 1，即 $\mathsf{SnapshotAt}(150)=1$；在 height 200 查询时使用快照 2，即 $\mathsf{SnapshotAt}(200)=2$。多个 session 可以使用同一份快照。

**Session** 的标识为 $s=(\beta,r)\in\mathbb N^2$。$\beta$ 标识一条生产分支，$r$ 标识该分支中的区域职责安排；改变分支与常规推进的具体规则见 [09 §4](../formalization_v10/09_finality_rules_zh_v0_1.md)：常规交接使 $r$ 加 1，Force 和 RESUME 开出新分支 $\beta+1$。一个 session 的固定参数包括：

$$
\bigl(s,i_s,e_s,V_s,w_s,F_s,
h_{\min,s},h_{\max,s},\mathrm{Leader}_s\bigr).
$$

其中 $i_s\in\mathcal R$ 是负责区域，$e_s$ 是采用的快照编号，$V_s$ 是所选 replica 委员会。对每个 $m\in V_s$，快照条目 $\mathcal C_{e_s}[m.\mathit{pid}]$ 必须存在，且其 region 等于 $i_s$。Replica 的投票权重和委员会总权重分别为

$$
w_s(m):=\mathcal C_{e_s}[m.\mathit{pid}].\mathit{weight},
\qquad
W_s:=\sum_{m\in V_s}w_s(m).
$$

给定故障权重上界 $F_s\in\mathbb R_{\ge0}$，要求 $3F_s<W_s$。View $v\in\mathbb N_{>0}$ 是一次提议机会，$\mathrm{Leader}_s:\mathbb N_{>0}\to V_s$ 是固定的 leader 函数，没有 term 或恢复代。

$h_{\min,s},h_{\max,s}\in\mathbb N$ 分别是可提议的最低和最高 EVM 高度，满足 $h^0<h_{\min,s}\le h_{\max,s}$。窗口宽度（每个 session 可使用的 height 数量）为公开常数 $\mathrm{TB}=h_{\max,s}-h_{\min,s}+1>0$，运行边界为

$$
\tau_s^{\rm start}:=\mathit{ts}^*(h_{\min,s}),
\qquad
\tau_s^{\rm stop}:=\mathit{ts}^*(h_{\max,s}+1).
$$

同一个 session 可以有不同起点的候选 program；这些 program 共用上述 session 参数，但各自的起点、共识状态和签名域固定。它们以 context 标识 cid 区分，cid 由 session、anchor 身份和 program 配置计算，定义见 [02 §3.2](../formalization_v10/02_session_program_zh_v0_1.md)。

因此，session 描述一段生产职责：由哪个区域、哪份委员会负责哪些 EVM 高度；program 是在某个具体起点上执行这份职责的共识实例。每个 EVM 高度内可有多份 mini。最后一个 EVM slot 在 $\tau_s^{\rm stop}$ 结束，但这个窗口定义不承诺每个 height 都有 block。

### 2.3 故障与时钟

Honest replica 按指定协议状态转换；敌手可以读取和控制 Byzantine replica 的内部状态与签名密钥，并使其任意偏离协议。对每个 session $s$，敌手控制的集合 $\mathrm{Byz}_s\subseteq V_s$ 在其配置公开前固定。这是每个 session 内的**静态敌手**设定：$\mathrm{Byz}_s$ 在该 session 运行期间不变。不同 session 可以有不同的 Byzantine 集合。

**本地时钟。** 每个 replica 及其本地 Session Manager 读取一个本地协议时钟。Replica $m$ 在真实时刻 $\tau$ 读到的值记为 $C_m(\tau)$。给定已知常数 $\delta_G\ge0$。条件编号沿用 [v10 §2.3](../formalization_v10/00_arch_zh_v0_1.md)。

- **C2 偏移界。** $\lvert C_m(\tau)-\tau\rvert\le\delta_G$。
- **C3 单调连续。** $C_m$ 不递减且连续。校时只调整速率（slew），不跳变（step）。
- **C5 同节点同源。** 同一节点上的 replica 与 Manager 读同一个时钟。

C5 是部署要求，对所有节点成立。在一段时间内满足 C2、C3 的 replica，称为在这段时间内**时钟正常**。

**容错阈值。** 对 session $s$，记 $\mathrm{Clk}^{\rm bad}_s\subseteq V_s$ 为从 $s$ 的配置公开到真实时刻 $\tau_s^{\rm stop}+\delta_G$ 之间某一时刻时钟不正常的 replica。即使 replica 没有发现自身故障也计入。要求

$$
\sum_{m\in\mathrm{Byz}_s\cup\mathrm{Clk}^{\rm bad}_s}w_s(m)\le F_s.
$$

时钟损坏的 replica 在区域 BFT 中按故障节点计入阈值，后果与等量的 Byzantine 权重相同。下文的 honest replica 都指 $V_s\setminus(\mathrm{Byz}_s\cup\mathrm{Clk}^{\rm bad}_s)$ 的成员，各性质只对它们陈述。

**下线。** Replica 发现自己的时钟不正常时下线：关闭当前实例，不再进入新实例。一旦无法根据有效时源样本、样本年龄及本地振荡器界确认绝对误差满足 C2，就停止新签名；该判据依赖受信时源，整区共同偏移可能不被互相校时发现；时钟恢复后，可在之后配置的 session 中重新参与。可选判据是 $C_m<\mathit{ts}_{\rm L1}(\text{head})-\delta_{\rm L1}-\delta_G$ 时下线，其中 head 是该节点已读到的最新 L1 block；由 L-TS，时钟正常的节点不会触发它，但它只能发现慢时钟。

**推论。** 令 $\Delta_G:=2\delta_G$。由 C2，对任意两个 honest replica $m,m'$：

- **C1 两两偏差。** 对任意 $\tau$，$\lvert C_m(\tau)-C_{m'}(\tau)\rvert\le\Delta_G$。
- **C4 时长。** 对 $\tau\le\tau'$，$\bigl\lvert(C_m(\tau')-C_m(\tau))-(\tau'-\tau)\bigr\rvert\le\Delta_G$：本地测得的时长与真实时长至多相差 $\Delta_G$。

§3.5 的诚实选格与交接余量使用 $\Delta_G$，这是保守的界。

**到达时刻。** 对公开时刻 $x\ge0$（如 $\tau_s^{\rm start}$、$\tau_s^{\rm stop}$、$\mathit{ts}^*(h)$），记 honest replica $m$ 的本地时钟到达 $x$ 的真实时刻为

$$
\tau_m(x):=\min\{\tau\ge0:C_m(\tau)\ge x\}.
$$

由 C3，$C_m(\tau)\ge x$ 当且仅当 $\tau\ge\tau_m(x)$。

**L-CLK。** $x-\delta_G\le\tau_m(x)\le x+\delta_G$。对任意两个 honest replica $m,m'$，$\lvert\tau_m(x)-\tau_{m'}(x)\rvert\le\Delta_G$。

*证明。* 由 C2，$C_m(x+\delta_G)\ge x$，故 $\tau_m(x)\le x+\delta_G$。若 $\tau_m(x)>0$，由连续性 $C_m(\tau_m(x))=x$，再由 C2 得 $x\le\tau_m(x)+\delta_G$；若 $\tau_m(x)=0$，则 $x\le C_m(0)\le\delta_G$。第二个结论由第一个得到。∎

**用法。** 规格中“协议时刻到达 $x$”都指本地判断 $C_m\ge x$，用于 session 开始、停签及 Sealed 的当前批准门槛。普通 mini 的格点与采样时间按首次接收区间验证。由 L-CLK，各 honest replica 在真实时间区间 $[x-\delta_G,x+\delta_G]$ 内触发这一判断。性质仍以真实时刻 $\tau$ 陈述；接口输入中的“协议时刻”一律指 $C_m$ 的读数。v11 取 $\delta_G=50$ ms、$\Delta_G=100$ ms；§3.5 给出配套时间参数。[v10 的 1 ms 校准](../formalization_v10/10_pipelines_zh_v0_1.md) 仅作版本对照。

外部观察者不需要同步时钟。读取者、Publisher 和 Batcher 通过公开日志验证结果，不以自己的接收时刻改写历史顺序。

### 2.4 区域内与跨区域通信

通信模型分三条：

- 所有点对点信道都是**认证信道**：接收者能确认消息的发送身份，敌手不能伪造 honest 参与方发出的消息。
- **区域内**通信为部分同步。
- **跨区域**通信在 Espresso live 期间同步，在 Espresso non-live 期间异步。

**区域内。** 对区域 $i$，存在未知 $\mathrm{GST}_i$ 和已知 $\Delta_i>0$。对于同一区域内持续在线并运行同一实例的 honest replicas，$\mathrm{GST}_i$ 之后发送的消息在 $\Delta_i$ 内送达并完成规定的有界协议处理。区域 agreement 不依赖这个延迟界；有界进展需要相应同步与参与条件。

**跨区域。** 给定已知 $\Delta_{\rm cross}\ge\max_i\Delta_i$。记 $\tau_{\rm del}(x,n)$ 为消息 $x$ 送达 replica $n$ 的真实时刻。设 honest replica $m$ 在时刻 $\tau$ 向另一区域的 honest replica $n$ 发送消息 $x$。若 $n$ 在 $[\tau,\tau+\Delta_{\rm cross}]$ 持续在线，且

$$
\mathsf{Live}_E(t)=1
\quad\text{对所有 }t\in[\tau,\tau+\Delta_{\rm cross}],
$$

则 $\tau_{\rm del}(x,n)\le\tau+\Delta_{\rm cross}$。这是跨区域信道的同步假设，直接转发区域结果也适用，不要求该结果先在 Espresso finalized。

在 non-live 期间，跨区域信道异步：对于持续在线的接收者，已发送消息最终送达，但没有适用于所有执行的有限延迟上界。若发送后的同步区间被 non-live 状态打断，不再使用该次发送的同步上界。若在 $\tau_0$ 恢复 live 并持续至少 $\Delta_{\rm cross}$，则仍在信道中的消息向持续在线接收者的送达时间也不晚于 $\tau_0+\Delta_{\rm cross}$。这项在途消息界是本模型的恢复条件。

这使正常交接可以对跨区域结果的到达时间使用 $\Delta_{\rm cross}$；停机期间则只能等待消息，不能据此给出固定的交接完成时间。即使消息已经到达，接收者仍可能需要取得 anchor 状态才能进入对应实例。

### 2.5 治理与认证角色

治理方 $\mathsf M$ 和 Certifier $\mathsf C$ 的认证公钥 $pk_{\mathsf M},pk_{\mathsf C}$ 在协议配置中给定，对应签名密钥为 $sk_{\mathsf M},sk_{\mathsf C}$。$\mathsf M$ 向 Authority 提交授权的分支控制；恢复活性要求它在规定的紧急情形下发出适当控制。$\mathsf C$ 是按 [06 Certifier](../formalization_v10/06_certifier_zh_v0_1.md) 的规则签署批次声明的可信方，不被敌手腐化，但可以离线。其签名不能替代该规则之外的事实。

Publisher、Batcher 和证据提交者是角色。某项交付的活性保证，只在相关区间存在一个诚实在线承担者、输入可得且负载与费用满足声明条件时使用。以下服务预算用于 [09 §3.5](../formalization_v10/09_finality_rules_zh_v0_1.md) 的时序条件，不作为区域 agreement 的前提：

- $T_{\rm pub}=2$ s：完整区域结果交给诚实在线 Publisher 后，在输入可得、负载允许时，完成向 Espresso 提交的时间上界；之后的收录和可读性使用 E-L。
- $T_{\rm cert}$：Certifier 在线且请求所需输入完整时的响应上界。
- $T_{\rm batch}$：批次角色和服务正常、且原生期限仍允许完成交付时，覆盖排队、接手、channel 完成、DA、认证和 L1 接纳的交付预算。这项服务条件不单由存在诚实 Batcher 推出。

## 3. Mini 链、虚拟执行与 EVM 投影

### 3.1 两种高度

$h$ 为 §1.3 的 EVM 高度；**$k$ 为 mini-block 高度**，以 $b_m=10$ ms 为一格。锚定启用点 $(h_0,k_0,T_0)$，$T_0=\mathit{ts}^*(h_0)$。设 $N=b_{\rm L2}/b_m$ 为正整数，本版取 $b_{\rm L2}=1$ s、$N=100$。定义

$$
t^*(k)=T_0+(k-k_0)b_m,\qquad
h(k)=h_0+\lfloor(k-k_0)/N\rfloor,\qquad
I_h=[i_h,j_h],\quad i_h=k_0+(h-h_0)N,\quad j_h=i_h+N-1 .
$$

$k$ 可跳格。区域物理链上的后继 mini 须满足 $k'>k$，在同一 $I_h$ 内可有多份。view 是一次提议机会。对需要原生流的读取者，链级实际序号 $n_C(k)$ 在选定历史的每一份实际 mini 后加一；空格不占序号，$n_C(k)$ 与 $k$ 一般不同。窗口、origin、Expire、RESUME 目标均用 $h$。下文 $B.h$ 简写 $h(B.k)$。

### 3.2 物理 mini 与 anchor

沿 v10 的 physical block 记法，$ph$ 为上一个实际对象的 hash 或 anchor 身份，$os$ 为本 EVM 高度的 L1 origin，$p$ 为形成该 mini 时生产方采样的物理时间，$X\in\mathcal T^*$ 为有序**普通候选交易**。两种物理对象及其共同部分为

$$
u=(ph,k,p,os,X),\qquad
B_{\rm plain}=(\texttt{Plain},u),\qquad
B_{\rm seal}=(\texttt{Sealed},u,\pi_{\rm seg},z,\rho).
$$

对象身份为带版本域和类型的规范编码 hash。普通 mini 无状态根。封口 mini 占一个正常的 $k$ 和实际序号，$\rho$ 是执行完整个 $h$、含本份交易和块末处理后的状态根。$\pi_{\rm seg}=(a,ph,n)$ 引用此前前缀：从本段起点边界 $a$ 后至 $ph$ 恰有 $n$ 个同 cid、同 $h$、连续且全部为 Plain 的祖先。首份即封时 $a=ph,n=0$。封住的段共 $n+1$ 份，含封口者自身。令 $E_h$ 为 §3.3 得出的原生 EVM 块，封口值为

$$
z=\mathsf H(\mathrm{enc}(\texttt{SEAL11},\mathrm{chain},\mathrm{cid},h,
               \pi_{\rm seg},\mathsf H(\mathrm{enc}(u)),\mathrm{nativeHash}(E_h))),
\qquad \rho=E_h.\mathit{stateRoot}.
$$

此式可以在计算封口对象的最终身份前求值。$\rho$ 与原生 header 的 stateRoot 是同一承诺。上述为证明所用对象，具体传输可用正文引用；缺材料时要能按承诺取回所需输入。原生编码细节由对应 fork 处理。[原生块与 mini 的层级](../megaeth_specs/specs/protocol/blocks.md)

一条区域链为 $C=(A,B_1,\ldots,B_n)$。$B_1.ph=\mathrm{id}(A)$，后继 $B_{i+1}.ph=\mathsf H(B_i)$；实际 mini 高度严格递增。开放段的后继继续同一 $h$，只有从封口或完整 anchor 出发才能开更高 $h$。实例中提议的 $h$ 须在固定窗口 $[h_{\min,s},h_{\max,s}]$。Anchor 沿用 v10 的高度、origin、原生块身份、精确执行后状态 $A.\sigma$ 及来源依据。区域来源以封口 mini 身份作 $\mathrm{id}(A)$；派生来源沿用 $\mathsf H(\texttt{DERIVED},h,\mathrm{nativeHash}(D[h]))$。跨整高度补位时，区域 $ph$ 指向实际区域边界，原生 $E_h$ 指向补齐后的直接父块 $E_{h-1}$。cid 绑定规则版本、配置、session 与 anchor。

### 3.3 Virtual mini、Merge 与 VP1–VP3

**mini 高度上的强制前缀。** 固定 $C,A$、实际可用的 finalized L1 输入和 origin 轨迹 $\omega$。对 $C$ 已覆盖的高度 $h$，记 $J_C(h)$ 为 $I_h$ 中的实际 mini 高度的有序集合。若已由较高后继覆盖一个整段缺失的 EVM 高度，则约定该高度以 $i_h$ 作为唯一**虚拟补位代表**，普通交易为空。记 $J^+_C(h)$ 为加入这种代表后的集合，$k_1^C(h)=\min J^+_C(h)$。定义

$$
\mathrm{Dep}^{m}_{C,\omega}[k]=
\begin{cases}
\mathrm{DEP}_{\omega}(h(k)), & k=k_1^C(h(k)),\\
[], & \text{该高度已覆盖且 }k\ne k_1^C(h(k)).
\end{cases}
$$

这里的覆盖以所选父链为准：$C=(A)$ 时没有新格。末端为 Plain 时，区域虚拟前缀只展开到它的 $k$；末端为 Sealed 时，可将该段其余格确定为空至 $j_h$。较高 Plain 开段所需的中间整高补位可在区域执行中先计算，进入 G 要等覆盖它的封口。第一份确定以前不预填 DEP。

对新提案可仅看已验证的 parent 判定首份：parent 是完整 anchor 或属于更低 EVM 高度的 Sealed 时，这份为新高度的首份；parent 是同段 Plain 时，这份的虚拟强制列表为空。此判定与 $k=k_1^C(h)$ 在合法链上等价，无需等下一份 mini。若改用实际序号查询，同一前缀上序号 $n_C(k)$ 的强制列表就是此处 $k$ 的值。

普通物理 mini 和封口物理 mini 的 $X$ **都不携带 DEP**。虚拟执行在上述唯一位置加上 v10 的 $\mathrm{Attr}\Vert\mathrm{Deposit}\Vert\mathrm{Sys}$。若第一份实际 mini 跳过段首格，DEP 跟随第一份实际 mini；若只有一份 Sealed，DEP 就在这份之前执行。例：100 个格中第 23 格是首份 Plain、第 99 格是 Sealed，DEP 给第 23 格；前 23 个空格不执行。整高补位代表执行一次 DEP，无区域签名。没有后继覆盖的未来高度尚未定义，时钟前进不能造出代表；实际祖先正文暂缺则 WAIT，不能按空格处理。

**虚拟执行。** 对已确定范围内每个 $k$，写
$Y_C[k]=\langle k,t^*(k),\omega(h(k)),\mathrm{Dep}^m_{C,\omega}[k],X_C[k]\rangle$，
实际位置取该份普通候选列表，空格和补位代表取 $[]$。位置的实际/补位身份由 $J_C,J_C^+$ 给出，不能从 $X=[]$ 推断。在 $k_1^C(h)$ 调用一次 v10 的 $\mathsf{Begin}(\sigma_{h-1},(h,T(h),\omega(h)),\mathrm{Dep}^m[k])$，其中 $T(h)=\mathit{ts}^*(h)$。随后按 $k$ 及列表顺序用 $\mathsf{Valid}/\mathsf{Run}$ 处理普通交易，维持同一 EVM 上下文；通过者进入 $\mathit{Kept}_k$，执行 revert 的合法交易仍计入，状态准入失败的候选跳过。物理对象先满足 v10 的 $\mathsf{BasicTx}$。已封段或整高补位才作一次原生块末处理得到 $\sigma_h$。只展开到 Plain 的部分执行可供下个区域提案使用。

**EVM 投影。** 令 $s(C)$ 为最后一份已给定的 Sealed 对应的 $h$，若无封口则取 $A.h$。$\mathrm{Merge}_\omega(C)$ 从 $A.h+1$ 逐高度执行到 $s(C)$，在区域决定前缀上亦记 $\mathrm{Virt}(C)$（区域 origin 取 $\omega_A$）。对每个这样的 $h$：

- **VP1（时间）**：$E_h.ts=T(h)$。区间内每个虚拟 mini 高度 $k$ 的计划时间为 $t^*(k)$，实际采样 $p$ 单独接受时间检查。
- **VP2（强制输入）**：$\Vert_{k\in I_h}\mathrm{Dep}^m_{C,\omega}[k]=\mathrm{DEP}_{\omega}(h)$。原生执行列表为 $\mathrm{DEP}_{\omega}(h)\Vert(\Vert_{k\in I_h}\mathit{Kept}_k)$。同一 origin 延续时按 §1.3 只有新增 deposit 子列表为空。
- **VP3（执行连接）**：从 $\sigma_{h-1}$ 开始执行该完整列表，所得原生根是 $\mathrm{root}(\sigma_h)$。真实封口须提交 $\rho=\mathrm{root}(\sigma_h)$。需要 v10 六元组时，兼容视图取 $\langle h,T(h),\omega(h),\mathrm{DEP}_\omega(h),\mathrm{root}(\sigma_{h-1}),\Vert X_C[k]\rangle$（末项遍历 $I_h$）；前态检查值从父状态导出，无需在 mini 里传输。

**反向映射的域。** 令 $I(C)$ 为原链的有序实际 mini 高度表（排除虚拟补位），$\eta_C$ 保存各实际位置的采样 $p$ 与类型。固定原公开 descriptor（同一 chain、cid、anchor 与规则配置）、同一 origin 轨迹、完整执行输入及规范编码，则$\mathrm{Strip}^m(Y_C;A,I(C),\eta_C)=C$：枚举 $I(C)$，从 $Y_C$ 取 $k,os,X$，从 $\eta_C$ 还原 $p$ 和类型，逐份重建 $ph$；遇 Sealed 从同一已验证前缀与后态重算 $\pi_{\rm seg},z,\rho$。等式是规范物理元组相等，原签名字节不在此映射的值域。反向等式仅对这样的可表示虚拟前缀成立。仅看 $E_h$ 的已执行交易与状态，不能恢复被 Valid 过滤的候选、mini 切分、原空位、$p$ 或原签名。下游按 EVM 高度 Strip 出 $\mathit{Kept}_h$ 写入批次，不使用一个从裸 EVM 块到原区域链的逆函数。

### 3.4 区域生产的固定 origin：要求、前提与规则

上面的 Merge 接收一条给定的 origin 轨迹。本节规定区域生产怎样从固定 anchor 和 L1 时间表确定这条轨迹，使 replicas 对每个 height 使用相同的 origin 与 DEP。下面先说明原生兼容要求，再列出参数和 anchor 前提，最后给出构造规则。

**原生兼容要求。** 令 $T_{\rm drift}$ 为原生 origin 的时间滞后上界。区域生产的 origin 轨迹 $\omega$ 需要满足：

- **O1 Continuity：** $\omega(h)-\omega(h-1)\in\{0,1\}$。每个 L2 height 最多推进一个 L1 block，不跳过中间 origins。
- **O2 Not ahead：** $\mathit{ts}_{\rm L1}(\omega(h))\le\mathit{ts}^*(h)$。L2 block 不能采用 timestamp 晚于自己的 L1 origin。
- **O3 Drift：** $\mathit{ts}^*(h)\le\mathit{ts}_{\rm L1}(\omega(h))+T_{\rm drift}$。L2 block 采用的 origin 不能过旧。

这些是输出需要满足的要求。下面的参数约束和 anchor 条件是区域 schedule 使用的前提，不由 BFT 投票产生。

**参数前提。** 给定 deposit lag $T_{\rm dep}\ge0$，表示 schedule 为 L1 finalized 和读取留出的时间。要求：

- $b_{\rm L2}\le b_{\rm L1}$：相邻 L2 slots 对应的 scheduled L1 height 至多前进 1。
- 活性预算取 $T_{\rm dep}\ge T_{\rm L1}+\delta_{\rm L1}+A_++\delta_G$ 为一个保守充分条件。§3.5 中诚实接纳 $k$ 时，真实首收的下界为 $t^*(k)-A_+-\delta_G$，且 $t^*(k)\ge T(h(k))$。该预算为最早使用该 EVM origin 的正常生产留出 finalized 与读取时间；anchor 自有的 finalized 输入仍按下项检查。输入缺失时 Build/Approve 等待，O1–O3 及 DEP 规则仍须满足。
- $T_{\rm dep}+b_{\rm L1}\le T_{\rm drift}$：等待余量加上 L1 block 间隔仍落在允许的 origin drift 内。

**Anchor 前提。** Session Manager 在 Enter 前确认 $A.\mathit{os}$ 对应的 L1 block 已 finalized 且可读，并准备好与 anchor 一致的 $A.\sigma$。Anchor 自身满足

$$
\mathit{ts}_{\rm L1}(A.\mathit{os})
\le\mathit{ts}^*(A.h)
\le\mathit{ts}_{\rm L1}(A.\mathit{os})+T_{\rm drift}.
$$

生产窗口仍是 §2.2 给定的固定窗口，满足 $A.h<h_{\min,s}\le h_{\max,s}$；更换候选 anchor 不重新计算窗口。

**Scheduled origin。** 对需要展开的 height $h$，定义

$$
\ell^{\rm sch}(h)
:=\max\{\ell:\mathit{ts}_{\rm L1}(\ell)+T_{\rm dep}
\le\mathit{ts}^*(h)\}.
$$

实例只使用该集合非空的 heights。$\ell^{\rm sch}(h)$ 是在 L2 timestamp 之前已经留足 $T_{\rm dep}$ 等待时间的最高 L1 height。

**从 anchor 接续。** 恢复 anchor 的实际 origin 可能偏离 schedule。先取 $\omega_A(A.h)=A.\mathit{os}$，然后对 $A.h<h\le h_{\max,s}$ 定义

$$
\omega_A(h)
:=
\min\{A.\mathit{os}+(h-A.h),
\max\{A.\mathit{os},\ell^{\rm sch}(h)\}\}.
$$

若 anchor 落后 schedule，origin 每个 L2 height 前进 1，逐步追赶；若 anchor 超前 schedule，则先保持不动，等待 schedule 追上。若两者在 anchor 处已经对齐，之后就沿 schedule 推进。这里的限制使新链从 anchor 的实际 origin 连续接续。

记

$$
\mathit{os}_A^*(h):=\omega_A(h),\qquad
\mathrm{Dep}_A^*(h):=\mathrm{DEP}_{\omega_A}(h),\qquad
\mu_A^*(h):=(h,\mathit{ts}^*(h),\mathit{os}_A^*(h)).
$$

固定 anchor 时省略下标 $A$。区域实例的 VP2 就是要求 virtual block 的 origin 和 Dep 分别等于这两个 should-be 值；满足 VP1 和这项 VP2 的链称为该 anchor 下的 **fixed virtual chain**。Fixed 表示 timestamp、origin 和 DEP 已确定，普通候选交易取自 §3.3 的 $X_C[k]$，实际保留列表 Kept 由执行唯一确定。

为沿用 BFT 的记号，定义

$$
\mathrm{Virt}(C):=\mathrm{Merge}_{\omega_A}(C).
$$

因此，区域的 Virt 是通用 Merge 在固定 schedule 下的实例。GFR 对选定的区域链使用 Virt；Derivation 对 L1 上选出的内容使用实际派生 origin，不能把其 origin 强行替换为这个区域 schedule。RESUME 采用派生 anchor 后，新的区域实例再从该 anchor 的实际 origin 应用本节规则。

**Sequencing window 与窗口回退。** 原生派生规则要求：每个 L2 block 的批次必须在其 L1 origin 之后的一段 L1 区间（sequencing window）内被 L1 接纳；否则到期后，派生规则在该 height 自行补入只含强制前缀、普通交易为空的 block，称为 **deposit-only block**，这一过程称为**窗口回退**。记 $\mathrm{ddl}(\mathit{VB})$ 为该 virtual block 按其 origin 与适用原生规则得到的 L1 接纳截止位置，$W_{\rm seq}$ 为窗口参数换算成时间、扣除边界余量后的预算。满足 VP 与 origin 要求，只说明内容及执行一致；要被派生原样采用，批次还必须在 $\mathrm{ddl}$ 之前完成交付。

### 3.5 Build 与 Approve

本节固定 §2.3 的时钟模型。**v11 校准配置**如下，时间均为 ms。$\delta_G$ 是单机对真实时间的绝对偏移上界；两机最坏偏移为 $\Delta_G$。$D_{\rm recv}$ 为健康运行下诚实 leader 从取样构建到活跃 voter 首次收到完整提案的预算。$L,A_+$ 分别限制计划时间相对首次接收读数的落后与超前，$L_p,A_p$ 用于物理采样。数值是配置及运行前提，尤其 $D_{\rm recv}$ 要覆盖 Sealed 的完整构建负载。

| $b_{\rm L2}$ | $b_m$ | $\delta_G$ | $\Delta_G$ | $D_{\rm recv}$ | $L,\ A_+$ | $L_p,\ A_p$ |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1000 | 10 | 50 | 100 | 20 | 150，120 | 120，100 |

物理采样的数值按诚实采样者也具有 50 ms 的绝对误差、采样至完整首收至多 20 ms、示例时间可精确编码选定。前置排队或量化误差存在时，令总耗时为 $d$、最大编码误差为 $q$，应取 $A_p\ge\Delta_G+q$、$L_p\ge\Delta_G+d+q$ 才能保证上述诚实样本均过。参数逐 cid 固定。$S_s=\tau_s^{\rm stop}=T(h_{\max,s}+1)$；对 $h$ 预定封口门槛 $K(h)=T(h+1)-R(h)$，其中 $T(h)\le K(h)<T(h+1)$。

**共同选高函数。** 令 $a$ 为开始 Build 的真实时刻，$c=C_\ell(a)$。令 $\ell=c-L+\Delta_G+D_{\rm recv}$、$u=c+A_+-\Delta_G$；配置保证 $\ell\le u$。对 Plain parent $P$，目标 $h=P.h$，后继下界 $k_b=P.k+1$。对 Sealed 或 anchor，令 $h_b=\max(P.h+1,h_{\min,s})$、$k_b=i_{h_b}$，由 $h=h(\max(k_b,k_0+\lceil(\ell-T_0)/b_m\rceil))$ 选第一个仍可生产的 EVM 段。任何目标须在授权窗口内。由所选亲本补齐必要的中间 EVM 高度并验证状态，缺输入返回 WAIT。给定目标 $h$ 和类型 $q$，定义

$$
k_*=\max\{k_b,i_h,k_0+\lceil(\ell-T_0)/b_m\rceil\},\qquad
k^+=\min\{j_h-\mathbf1_{q=\mathrm{Plain}},\,k_0+\lfloor(u-T_0)/b_m\rfloor\}.
$$

$k_*\le k^+$ 才可取 $k_*$。区间未来有格则等待重算；当前 parent 的开放段已无新鲜封口格时，不能跳过该段去写下一高度。此前发出的合格提案仍可按其原首收处理。时间超预算不改变公共重放。

**共同首收谓词。** $c_r$ 是本地同一 cid/view/parent-view/摘要的合格提案头和匹配目标正文首次齐备时的读数，重复、补祖先和重启不刷新它。对普通和封口均验
$$
\mathsf{TimeOK}(B,c_r)\ \iff\
 c_r-L\le t^*(B.k)\le c_r+A_+
 \ \land\ c_r-L_p\le B.p\le c_r+A_p
 \ \land\ c_r<S_s .
$$
跨界则该副本拒绝此次提案。缺必要输入返回 WAIT(missing)。批准要求实例已进入、本地 start 已到、时钟可用、未 Close 且当前钟严格早于 $S_s$。实际新签名还须通过 Simplex 锁和防重复签名规则，先持久化状态。历史 CheckFINAL 不再用读者当前时间调用 Approve。

两个 Build 的共同入口须满足：本节点已 Enter 并调度此 cid、持有相应 view/parent、时钟可信、未 Close、$\tau_s^{\rm start}\le c<S_s$。返回可发送提案前再次检查当前时钟、Close 和 stop，不能依靠先前的取样补签。两个 Approve 共用连接和内容检查：重算 cid 与提案绑定，核对 $ph$、$k$ 的严格后继与 $h(k)$ 授权、开放段只在同一 $h$ 延伸或合法封口后开段、$os=\omega_A(h(k))$、BasicTx、TimeOK 和通用签名资格。原生流如需实际编号，按 §3.6 核对来源。

1. **BuildPlain$(P,c)$。** 本地 $c<K(h)$，有合法 view 及后继格时，取 $k_*$。由 parent 前缀识别是否为 $h$ 的第一份 mini；若是，先用虚拟 DEP 建立执行上下文，在该状态上调用 Payload。填 $ph,k,p,os,X$，返回 Plain。Plain 保留 $j_h$ 及一份合法无普通交易封口所需的容量。容量计量由版本配置固定，同一已验证前缀上可重算。
2. **ApprovePlain$(P,B,c_r)$。** 核对 cid、$ph$、$k$ 严格递增、$h(k)$ 与授权、$os=\omega_A(h)$、同段延续或合法新段、$k<j_h$、资源保留、BasicTx 和 TimeOK。按 §3.3 在已验证 parent 上执行。全部通过才能批准。诚实 leader 选最小合法格，voter 无须重建其私有读数。接收者自己的钟尚未走到 $t^*(k)$ 不触发逐格等待；已到 $K(h)$ 本身也不拒绝一份合法在途 Plain。
3. **BuildSealed$(P,c)$。** 当 $K(h)\le c<S_s$，诚实 leader 优先构建同一目标 $h$ 的 Sealed，选同一公式的最小可用格（可占 $j_h$）。沿所选 parent 回溯到本段的区域边界，确定 $\pi_{\rm seg}$ 所指此前前缀。填本份普通交易，执行至本份并收尾，产生 $\rho,z$。若此前无 Plain，本份既承接 $\mathrm{Dep}^m[k]$ 又封口。没有新格或未到门槛，不能把旧 Plain 改签为 Sealed。
4. **ApproveSealed$(P,B,c_r)$。** 先验本节两个 Approve 的全部共同检查（含 $os=\omega_A(h)$），再验该类型的整段资源上限。封口可以使用保留的 $j_h$。验证 $\pi_{\rm seg}$ 恰好覆盖 base 之后至 $ph$ 的此前 Plain，并加上 $B$ 自己。按同一 origin 轨迹重算 §3.3 的 DEP、实际执行和收尾，核对 $\rho$、原生块身份和 $z$。可复用同一已验证前缀的中间执行状态。资料齐且 $K(h)\le C_m(\tau)<S_s$ 才批准；提前到达可以等 $K$，资料缺失可以等待恢复，但到 stop 不新签。批准、本 cid 的区域决定、G 接纳是三个事件。

这四项替代 v10 的 slot 选高和 5a–5c。其区域 agreement、时间有效性、DEP 完整性与条件进展所需的假设及证明见 [02 区域性质](02_session_program_zh_v0_1.md)。

### 3.6 全局边界

令 $\mathrm{Closed}(C)$ 为 $C$ 从 anchor 至最后一个 Sealed 的前缀；没有 Sealed 时定义为 $(A)$，新增的 EVM 投影为空。$\mathrm{Virt}$ 向 G 输出 $\mathrm{Closed}(C)$ 的 EVM 投影。后代证明可以覆盖其中的封口；必须核验选定 cid、完整祖先链、公开正文及 native 执行输入。若据 v10 的接纳事件键 $x$ 追加若干个高度，则整段逐高度验 $x<T(h)+W_{\rm exp}$。设 $g_s=T_{\rm grace}(s)>0$ 随配置预先公布，$\theta_s^{\rm end}=S_s+g_s$。首次完整公开键、接纳键与截止满足 $\theta_{q_{\rm avail}}\le x<\theta_s^{\rm end}$。发布宽限不延长签名时段。

| 事件 | 从何处接续 |
| --- | --- |
| Regular | 上界的完整封口进入 G 则立即换届；否则在公共 SessionEnd 取截止前最后已接纳的封口，无新段则沿用初始 anchor。后继窗口仍从旧上界加一开始。后继可在尚未选定的 anchor 上提前运行；其快速确认尾部可能整体退出。 |
| Force / Expire | 有效 Force 以公共激活前的 last(G) 开新分支，旧开放段不转交；同键 L1 控制先于 Espresso。Expire 保留 G、进入 HALT，此后由 RESUME 恢复。 |
| RESUME | 取指定 L1 位置的历史 ResumeCut，原子对齐 $G\gets D_L[h^0:h_{\rm res}]$。派生 anchor 可以没有区域封口，D 不回退。缺已接纳 DA 则在原位置等待；低目标沿用对齐后判 HALT 的规则。 |

若要跨 RESUME 接续原生实际序号 $n_C(k)$，需有绑定该历史切面与原生块身份的末号或逐高度计数依据；整高补位代表计一份，无历史区域签名。同一 EVM 内容可由不同 mini 切分，只有其原生 hash 不能反推 $n_C(k)$。EVM 对齐和依赖续号的新区域生产分别判定。G 的 EVM 前缀、用户所见的可撤销快速尾部及 $g_s$ 的选择见 [11 全局安全与活性](11_global_chain_safety_liveness_zh_v0_1.md)。

## 4. 模块总览

前三节给出了所有模块共同使用的模型：外部服务提供什么（§1），参与者、session 与故障如何定义（§2），以及链数据如何从区域 mini 前缀投影到 EVM 高度（§3）。本节说明系统由哪些模块组成、每个模块在哪个文件中定义，以及一个模块的输出如何成为另一个模块的输入。各模块的完整规格不在此重复。

### 4.1 模块与文件

v11 的 02 与 11 给出变更后的性质及证明；模块入口及其他行为继承下列 v10 接口。v10 模块文件采用以下结构：

1. **定位与直觉**：模块做什么、处在架构的哪个位置。
2. **最小假设**：模块依赖的本文模型条目，以及它对其他模块输出所作的假设；同时列出上游输入和下游输出所对应的具体接口与记录类型。
3. **接口**：状态、数据结构、接口概览，然后逐个给出输入、输出和处理。
4. **性质**：只对 Regional BFT、Publisher、Batcher、Certifier 和 DA 给出编号性质。其余模块的行为由接口规格直接确定，其全局效果在最终性规则和流程文件中讨论。

| 模块 | 文件 | 运行位置 | 作用 | 性质 |
| --- | --- | --- | --- | --- |
| L1 Authority | [01_l1_authority](../formalization_v10/01_l1_authority_zh_v0_1.md) | L1 合约与纯函数 | 质押登记、快照、Plan／授权、Force 与 RESUME 控制记录 | — |
| Session Program（Regional BFT）与 Block Builder | [02_session_program](../formalization_v10/02_session_program_zh_v0_1.md) | 每个 replica | 在固定 context 中决定 mini 链，按 §3.5 生产与验收 | [v11 BFT-1…7、G1–G3](02_session_program_zh_v0_1.md) |
| Session Manager | [03_session_manager](../formalization_v10/03_session_manager_zh_v0_1.md) | 每个 replica | 准备、进入、调度和关闭 program；把公开职责落实为本地实例 | — |
| Publisher | [04_publisher](../formalization_v10/04_publisher_zh_v0_1.md) | 角色 | 把完整区域结果提交到 Espresso；交付违规证据 | PUB-1…5 |
| Batcher | [05_batcher](../formalization_v10/05_batcher_zh_v0_1.md) | 角色 | 把全局链编码为原生批次，完成 DA、认证与 L1 提交 | BAT-1…4 |
| Certifier | [06_certifier](../formalization_v10/06_certifier_zh_v0_1.md) | 可信方 $\mathsf C$ | 核对批次与全局链、cursor 和 DA 的对应后签名 | CERT-1…5 |
| Batch Inbox | [07_batch_inbox](../formalization_v10/07_batch_inbox_zh_v0_1.md) | L1 合约 | 维护接纳进度 cursor，接纳认证批次，执行 RESUME 的 override | — |
| DA | [08_da](../formalization_v10/08_da_zh_v0_1.md) | 外部服务 | 保存批次字节并提供 commitment 与可用性证书 | DA-S1，DA-S2，DA-L1，DA-L2，DA-RET |
| Global Finality Rule、Derivation Rule、原生结算 | [09_finality_rules](../formalization_v10/09_finality_rules_zh_v0_1.md) | 公共重放规则 | 从 L1 与 Espresso 选出全局链 $G$；从 L1 与 DA 派生 $D$ | 各层结果的保证（09 §7） |
| 全局安全与活性 | [v11 模块 11](11_global_chain_safety_liveness_zh_v0_1.md) | 公共重放与快速视图 | 1b、封口接纳与交接 | G-S1…G-S3、条件活性 |
| 端到端流程 | [10_pipelines](../formalization_v10/10_pipelines_zh_v0_1.md) | — | Regular handoff、Force handoff、两类 RESUME 恢复 | — |

Espresso 和 L1 是外部服务，其模型就是 §1.2 与 §1.4，不再单独成文。

### 4.2 通用调用语义

**协议配置。** 协议配置给定 chain 标识 $\mathit{chain}$、规则版本 $\mathit{rule\_version}$、规范编码 $\mathrm{enc}$、相关 L1 合约地址，以及委员会选择规则、故障权重规则和 leader 规则。它们的具名记录 `ProtocolConfig`、`RuleSpec` 与引用 config_ref 在 [01 §3.2](../formalization_v10/01_l1_authority_zh_v0_1.md) 定义。节点内接口绑定调用节点的模块状态，读取哪些本地状态会在输入中列明；公共重放规则显式接收重放状态。协议时刻是 §2.3 的本地时钟读数 $C_m$，不由远端请求者指定。

**L1 写接口。** L1 写接口统一接收请求标识 $req=(caller,rid)$：caller 是 L1 认证的调用者，rid 是该调用者分配的请求编号；L1 执行位置由执行环境提供。相同请求标识和内容的重试返回原结果，不重复执行；相同标识对应不同内容时拒绝。L1 输出表示 finalized 执行结果和事件。合约拒绝时回滚该次调用；L1 只读接口缺少历史时可以等待。

**返回值。** 所有接口使用四种返回形式：

- **成功输出**：按各接口列出的字段返回；列表可以为空。
- **WAIT**：缺输入取 WAIT(missing)，等待可提议位置或封口批准门槛取 WAIT(time)。流式重放接口（AdvanceGlobal、Derive、DeriveAtResume）写作 WAIT{next_position, missing}，同时返回已完成的状态和停止位置，不撤销已完成前缀。
- **REJECT(reason)**：已经判定请求无效；验证失败不成为新的有效协议输入。
- **$\bot$**：在已验证的输入范围内确定不存在，不用于表示未知。

**完整对象。** 输入中的 block、证明、交易和 DA payload 都指完整对象，或本地已经能解析出完整对象的标识。只有 hash、state root 或下载地址时，接口仍要等待其实际所需的数据。

**输出事件。** 标为“输出事件”的项目由模块产生，不是供外部直接调用的操作。图示展示主要调用与数据流，表格汇总主要输入和结果；完整参数、状态更新及 WAIT／REJECT 条件以逐接口规格为准。

### 4.3 架构图

下图在每条边上标出产生数据的接口。实线是正常路径，虚线是只在 RESUME 时使用的路径。

```mermaid
flowchart TB
    AUTH["L1 Authority"] -->|"Plan → PlanRecord"| MGR["Session Manager"]
    MGR -->|"Create / Enter / Close"| BFT["Session Program（Regional BFT）"]
    BLD["Block Builder"] -->|"Payload → Txs"| BFT
    BFT -->|"Final / Evidence"| MGR
    MGR -->|"Offer(Res)"| PUB["Publisher"]
    PUB -->|"publication"| ESP[("Espresso")]
    PUB -->|"SubmitOffense"| AUTH
    AUTH -->|"Force / RESUME 控制记录"| L1[("L1 finalized log")]
    ESP --> GFR["Global Finality Rule"]
    L1 --> GFR
    GFR -->|"LifecycleEvent、Tail"| MGR
    GFR -->|"Chain → G"| BAT["Batcher"]
    GFR -->|"Chain → G"| CERT["Certifier"]
    BAT -->|"Disperse(y) → d, π_DA"| DA[("DA")]
    BAT -->|"CertifyBatch"| CERT
    CERT -->|"Certified(next, I, gpos, χ)"| BAT
    BAT -->|"SubmitBatch"| BIN["Batch Inbox"]
    AUTH -.->|"SubmitResume → Override"| BIN
    BIN -->|"CursorAdvanced / CursorSet"| L1
    L1 --> DER["Derivation Rule"]
    DA -->|"Retrieve(d) → y"| DER
    DER -->|"D、IncompatibilityFact 依据、状态材料"| MGR
    DER -.->|"DeriveAtResume → ResumeCut"| GFR
    DER -->|"DerivationInputRef"| SET["原生结算"]
```

### 4.4 接口连接表

下表逐项列出跨模块的数据交换（W1–W28）。每一行的“产生接口”给出对象，“使用接口”消费它；两侧的记录类型相同。这张表是检查模块能否组合的依据：每个模块文件的“最小假设”一节列出的上游与下游，必须是这里的某一行。

| # | 产生接口 | 交换对象（定义位置） | 使用接口 |
| --- | --- | --- | --- |
| W1 | Authority.`Plan` | PlanRecord $\Pi_s$（01） | Manager.`PrepareCandidate`，Program.`Create`，GFR 在 `AdvanceGlobal` 中选区 |
| W2 | Authority.`Auth`／`Leader` | AuthorizationView、$\mathrm{Leader}_s(v)$（01） | Program 的 ProgramConfig 与 leader 计算 |
| W3 | Authority.`SubmitForce` | ControlEntry（Force，01）进入 L1 日志 | GFR.`AdvanceGlobal` |
| W4 | Authority.`SubmitResume` | ControlEntry（RESUME，01）与同交易的 Inbox.`Override` | Inbox 产生 CursorSet；GFR.`AdvanceGlobal` 的 RESUME 事件 |
| W5 | Inbox.`Override` | CursorSet 事件（07） | Derivation.`Derive`（OverrideInput），Derivation.`DeriveAtResume` |
| W6 | Authority.`ReadAuthority` | AuthorityRead（01） | Plan 验证、Manager、GFR |
| W7 | Builder.`Payload` | 候选普通交易列表（02；§3.3 筛选后入原生正文） | Program.`Build` |
| W8 | Program 输出事件 `Final` | FinalEvent（02） | Manager.`HandleProgramEvent` |
| W9 | Manager.`HandleProgramEvent` | RegionalResult Res（02 的外层，§3.6 的完整封口） | Manager.`ObserveRegional` → Publisher.`Offer` |
| W10 | Program 输出事件 `Evidence` | EvidenceEvent（02）→ EvidenceTask（04） | Manager.`HandleProgramEvent` → Publisher.`QueueEvidence` |
| W11 | Program.`CheckFINAL`／`CheckEvidence` | true／false | Manager.`ObserveRegional`，Publisher.`Offer`，GFR 接纳规则，Authority.`SubmitOffense` |
| W12 | Publisher 向 Espresso 提交 | publication 消息，收录于 $J_q$（§1.4） | GFR.`AdvanceGlobal`；Publisher 输出事件 `Recorded` |
| W13 | GFR.`AdvanceGlobal` | LifecycleEvent（09） | Manager.`ApplyLifecycle`；Publisher（停止对已排除结果的重试） |
| W14 | GFR.`Responsibility` | Tail（09） | Manager.`ObservePublic` → `PrepareCandidate` 的候选来源 |
| W15 | GFR.`Chain` | $(G,\mathrm{src}_G,pc)$（09） | Batcher.`BuildPayload`，Certifier.`CertifyBatch`，Manager（状态准备、G 判死），Inbox 读取者物化 $G'$ |
| W16 | Batcher.`Deliver` | 提交字节 $y$（SubmissionPayload 的编码，05） | DA.`Disperse` |
| W17 | DA.`Disperse` | $(d,\pi_{\rm DA})$（08） | Certifier.`CertifyBatch`，Inbox.`SubmitBatch` |
| W18 | Certifier.`CertifyBatch` | CertifiedResult（06） | Batcher.`Deliver` → Inbox.`SubmitBatch` |
| W19 | Inbox.`SubmitBatch` | CursorAdvanced 事件（07） | Derivation.`Derive`（AcceptedBatchInput），Batcher 交付任务 |
| W20 | Inbox.`ReadCursor` | CursorRead（07） | Batcher，Certifier（Authority.`SubmitResume` 在合约内直接读取 InboxState.cursor，不经此接口） |
| W21 | DA.`Retrieve` | DAObject（08） | Derivation.`Derive`、`DeriveAtResume`，Certifier（取得已接纳 frames） |
| W22 | Derivation.`Derive` | $D$、DerivedItem（09） | Manager（状态材料、IncompatibilityFact），原生结算 |
| W23 | Derivation.`DeriveAtResume` | ResumeCut（09） | 各处本地 GFR 的 resumeReader（Manager、Batcher、Certifier 与读取者），Manager 取得恢复 anchor 状态 |
| W24 | Manager.`PrepareCandidate`／`EnterCandidate`／`ApplyLifecycle` | 控制调用 | Program.`Create`／`Enter`／`Close` |
| W25 | Derivation.`InputRef` | DerivationInputRef（09） | 原生 claim 提交者 → 原生结算.`SubmitStateClaim` |
| W26 | Manager.`HandleProgramEvent` | RegionalResult Res（§3.6） | 后继区域（$\Pi_{s^+}$.region）各 Manager.`ObserveRegional`（跨区域转发） |
| W27 | Batcher.`Deliver` | CertificationRequest（06） | Certifier.`CertifyBatch` |
| W28 | Publisher.`SubmitEvidence` | descriptor $\nu$、被指控 pid、证据 ev | Authority.`SubmitOffense` |

### 4.5 四条链

系统中有四份按 L2 height 组织的链视图，以下比较的是 §3.3 已完成的 EVM 投影；区域还有未投影的 mini 进度：

- **$R$**：Session Manager 跟踪的区域结果。对每个 cid，$R_{\rm cid}$ 是该 program 的区域决定前缀经 §3.3 的 $\mathrm{Virt}$ 投影至最后封口、再接上已验证 anchor 前缀得到的候选 virtual chain；$R$ 是这些候选视图的集合。定义见 [03](../formalization_v10/03_session_manager_zh_v0_1.md)。
- **$G$**：GFR 从 L1 与 Espresso 公开历史重放得到的全局链。定义见 [09 §3–§4](../formalization_v10/09_finality_rules_zh_v0_1.md)。
- **$G'$**：Batch Inbox 已接纳记录认证的源 virtual chain，即 cursor 所标记的前缀。定义见 [07](../formalization_v10/07_batch_inbox_zh_v0_1.md)。
- **$D$**：从 finalized L1 与已取回 DA 数据按原生规则派生出的链。定义见 [09 §5](../formalization_v10/09_finality_rules_zh_v0_1.md)。

它们之间的处理关系为

$$
R\xrightarrow{\text{Publisher、Espresso 与 GFR}}G
\xrightarrow{\text{Batcher、Certifier 与 Inbox}}G'
\xrightarrow{\text{L1 选择、DEP 合并与执行}}D.
$$

正常运行且交付及时时，四者可以看作同一条流水线上的不同进度：

$$
D\preceq G'\preceq G\preceq R_{\rm cid}\quad(\text{cid 为当前选定实例}).
$$

这里的前缀比较按 §3.3 检查实际执行形成的原生 blocks 和执行结果。两类故障会打断这个关系：发布／排序层故障使 $R\to G$ 停住；批次交付层故障使 $G\to G'$ 停住。错过原生 sequencing window 后，$D$ 按原生规则补入 deposit-only blocks，可能越过 $G$ 或与 $G$ 分叉。RESUME 是让 $G$ 重新与 $D$ 一致的唯一入口；恢复先将 G 对齐至具体历史切面；新分支的后续前缀关系仍取决于正常交付等条件。快速尾部和 1b 的时限见 [v11 全局性质](11_global_chain_safety_liveness_zh_v0_1.md)。

### 4.6 共享记录的定义位置

每个具名记录只在一个文件中定义，其他文件链接到该定义。

| 定义位置 | 记录 |
| --- | --- |
| 本文 §3 | 物理 mini 元组、段引用、封口值、mini 高度 DEP、EVM 投影与兼容视图、Anchor 与 $\mathrm{id}(A)$、$\omega_A$、$\mathrm{Virt}$、Build/Approve 与封口接纳 |
| 01 Authority | Positions、StakingRequest、OffenseRecord、SnapshotEntry、Policy、Window、BlockRef、RuleSpec、ProtocolConfig、PlanRecord、CommitteeEntry、AuthorizationView、ControlEntry、AuthorityRead |
| 02 Session Program | PendingTx、PayloadRequest、$\mathsf{BasicTx}$、ProgramConfig、Descriptor、AnchorEvidence、BFTInstance、RegionalResult、FinalEvent、EvidenceEvent |
| 03 Session Manager | ProgramEntry、ReadyState、StateMaterial、CloseReason、ClockEvent、IncompatibilityFact、ManagerState |
| 04 Publisher | PublicationTask、EvidenceTask |
| 05 Batcher | HeightRange、BlockRecord、Frame、SubmissionPayload、ChannelBuilderState、BatchDeliveryTask |
| 06 Certifier | CertificationRequest、BatchAttestation、CertifiedResult |
| 07 Batch Inbox | Cursor、CursorRead、BatchSubmission、BatcherPermissions、InboxState、CursorAdvanced、CursorSet、AcceptedView |
| 08 DA | DAObject |
| 09 Finality Rules | ReplayPosition、Boundary、Tail、PublicationEntry、GlobalSource、ReplayRecord、ReplayState、LifecycleEvent、GlobalCheckpoint、ReplayResult、ChannelAssembly、AcceptedBatchInput、OverrideInput、DerivedItem、ResumeCut、DerivationState、DerivationCheckpoint、DerivationInputRef、StateClaim、ClaimResolution |
