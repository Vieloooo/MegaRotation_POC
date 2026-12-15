# 03　Simplex 和 Kudzu 到哪一票能说什么

[总览](README.md) · [位置与跨格履约](04-position.md) · [门槛复算](07-evidence.md)

这里用等权、同一签名域、静态故障上界 f、诚实节点重启后不丢签名历史的模型。所有计数均指同一确定对象、同一轮次、同一消息类型的不同合格签名者。若要在未达到原生门槛时推断安全性，还要求可逐张验签、不可伪造且可归属到具体成员的消息，例如这里使用的独立密钥 BLS multisig。不能假设任一阈值签名系统的份额都能对第三方证明归属。[上游单票说明](../../vendor/commonware-consensus/src/simplex/types.rs#L1657)

**新增观察者推论只供研究，不改变原生证书、投票规则或 CheckFINAL。**

| 路径 | 能往前走的证据 | 决定当前块的直接证据 |
|---|---|---|
| Simplex，5 人 f=1 | 4 Notarize 形成公证，正常接父还要成功 certify | 4 Finalize |
| Simplex，15 人 f=4 | 11 Notarize 加 certify | 11 Finalize |
| Kudzu v2，15 人 f=4、p=1 | 10 Notar，加完整父链和有效体。编码路径需 6 片 | 完整块加 14 First 或 10 Final |
| Kudzu v2，5 人 f=1、p=0，纸面参数 | 4 Notar，加完整父链和有效体。编码路径需 2 片 | 完整块加 5 First 或 4 Final |

两者都允许后代决定覆盖祖先。流程图中的一跳指健康情况下的一次单向传播，忽略构建、队列、带宽、验证、存储、取证和回客户端。当前五人 PoC 在 [轮转 elector](../../prototypes/i1b-runtime/src/native_elector.rs#L18) 和 [原生应用](../../prototypes/i1b-runtime/src/native_application.rs#L1593) 上跑 Simplex，使用完整正文。15 人两种后端是 [Regional BFT 的独立实验](../../../regional_BFT_sim/README.md)，没有跑出表中五人 Kudzu 的原生成绩。

## 1　Simplex 的第二跳值多少钱

[Simplex 原理](https://simplex.blog/protocol/) 给出提议、投票、跳过与最终化的基本结构。具体采用 [Commonware 2026.10.0](../../vendor/commonware-consensus/src/simplex/mod.rs#L32) 的 `N3f1` 及逐 view 换主，$q=n-f$。五人需要四票。

```text
提案与数据  →  Notarize 票汇合  →  Finalize 票汇合
   第 1 跳         第 2 跳             第 3 跳
                      └─ certify 成功可接父，子提案与第 3 跳重叠
```

诚实方每 view 至多公证一个提案，但公证投票后仍能超时签 Nullify。Finalize 与同一 view 的 Nullify 才互斥。`certify` 是应用的本地判断，`Certification` 事件携带的仍是原公证对象，不是第二组独立签名。[投票守卫](../../vendor/commonware-consensus/src/simplex/actors/voter/round.rs#L906) · [事件类型](../../vendor/commonware-consensus/src/simplex/types.rs#L1664) · [认证接口](../../vendor/commonware-consensus/src/lib.rs#L313)

### 正面结论，先给“这一轮”的条件保证

设看到 X 的公证，另一份同 view 的 Y 若也公证，两个 q 集合至少交于 $2q-n>f$ 人，必须有人诚实双投，矛盾。故**若最终链采用这一 view 的真实提案，只能是 X**。知道 X 确实含交易，还需完整绑定的正文或可验证开口。

甚至只看 $m$ 张同对象 Notarize，只要 $m+q>n+f$，也能排除不同对象的 q 票公证。五人 3 张、十五人 9 张即可用于这一单向推论。若要不绑定固定的 view 与格映射也能保护同一个 k，见 [04 的跨 view 签票约束](04-position.md)。这组票不证明 X 自己将获公证，两组这样的较小票集甚至可以同时存在，届时该 view 可能只能跳过。

若专门制定可公开验证的**一格只能由一个 view 分配**规则，见票时由配置或已决定前缀给出全分支一致的映射，且其他 view 禁止填回该格，就可以把上面的“同 view”结论变为“同 k”的 L1。好处是无新签名轮次。代价是慢轮次错过时窗、快速换主超前耗格、批边界与末格封口均需重设计，现有 v11 没有这条规则。

### 反例，连本地 certify 成功也保不住这一格

取五人 A、B、C、D 诚实，E 拜占庭。前一决定为 P，当前轮由 A 提 X，含 x。

1. A、B、C、E 都投 Notarize(X)，只让 A 及时收齐公证并成功 certify，发 Finalize(X)。E 可以给客户补一张 Finalize(X)。延迟传给 B、C、D 的证书及部分票。
2. B、C、D 在未见足够证据时超时，和 E 形成四票 Nullification。B、C 已投过 Notarize，仍可这样做。
3. B 先收到跳过证书，以 P 为父提出不含 x 的 Y。B、C、D、E 可以在下一 view 让 Y 最终化。A 的那张 Finalize 和公证都不能阻止它。

这先证明 X 可能被绕过。要进一步构造**同 k**，取段首格、零偏移、已就绪的上一封口，两个 Build 分别在段首和 20 ms 后。若该运行允许在这段时间内超时换主，两次选格下界 $c-30$ ms 都不晚于段首，故可以合法取同一格。示例是许可时序下的反例，没有假定 M1 默认定时器为 20 ms。固定一个很长的超时也需另证其他所有换轮路径均不能重用格，且不能由此保证 x 以后出现。

延长公证链不提供固定深度的最终性规则。例如 A、B、D、E 在前两轮各先投真实块、超时投 Nullify，再拿到该轮公证，诚实者仍可成功 certify。让 B 在第二轮先见第一轮的公证，以第一块为父提第二块。让第三轮 leader C 只先见两张跳过证书，从 P 接出。其他成员补齐跳过证即可验证 C 的父选择，不要求它使用各自最高的已认证父。要点在于每轮的跳过与真实公证可共存。见 [迟到认证](../../vendor/commonware-consensus/src/simplex/mod.rs#L96)、[父链选择与跳过](../../vendor/commonware-consensus/src/simplex/actors/voter/state.rs#L734)。

### 更有用的信号，排除绕过

逐 view 轮转下，若能排除覆盖 v 的 Nullification，则任何越过 v 的合法决定链都得经过这份唯一公证。**“我没见到跳过证”并不能排除它存在。** Commonware 也把两跳结论列为 [Optimistic Finality](../../vendor/commonware-consensus/src/simplex/mod.rs#L333)。

一个可独立检查的充分条件是完整核对 X、公证与祖先，再逐张验同一对象的原生 **Finalize** 票，数量满足

$$
m+q>n+f,\qquad m_{\min}=n+f-q+1=2f+1.
$$

若另有 q 张 Nullify，两个集合必交于诚实者，违反互斥。任何更高决定若绕开 v，沿父指针回溯必有一个子块跳过 v，必须存在刚刚排除的证明。故有以下两种同样票数、强度不同的结论。

| 五人 / 十五人 | 用什么票 | 能排除什么 | 还缺什么 |
|---|---|---|---|
| 3 / 9 | Notarize | 该 view 另一份实块的公证 | 本块公证、被跳过、其他 view 重占 k 都未解决 |
| 3 / 9 | Finalize，加上文核验 | 该 view 被绕过。若后续决定越过 v，必覆盖 X | 没有保证将来出现决定，仍缺原生 4 / 11 的直接最终证书或后代证明 |

五人反例中的两张 Finalize 展示了低一票的危险。新读端必须能获得且独验原始签名，不能截断 bitmap 冒充证书。它最多减少同一轮尾部等待，单票整批到达、验签占主导或网关只转发证书时可能毫无收益。先在影子读端计时。开启稳定 leader、多 view term 后，较早的 nullification 可以覆盖后续 view，必须重做同 term 的证明，不能照搬。[原生同 term 规则](../../vendor/commonware-consensus/src/simplex/mod.rs#L159) · [M1 最终证明入口](../../prototypes/i1b-runtime/src/m1_smoke/profile.rs#L223)

## 2　Kudzu 的两跳快路有另一套代价

依据 [Kudzu v2 §§3–4](https://arxiv.org/html/2505.08771v2#S4) 和 [安全性引理 5.4–5.8](https://arxiv.org/html/2505.08771v2#S5.SS1)，取 $n\ge3f+2p+1$，重建 $d=f+p+1$，普通门槛 $q=n-f-p$，快速门槛 $n-p$。p 是快路可容忍的故障预算，不取代安全预算 f。五人在 f=1 时 p 只能取 0，一名静默便无法走五票快路。若硬套 p=1 就会得到三票普通门槛，两个三票集合可以只交于一名恶意 leader，两个诚实小组都可能完成冲突块。

- 编码版领导者给每人发自己的带证明分片。首票检查提案身份、分片、完整父链和跳过依据，First 内含 Notar 签名。原生完整正文变体在首票前已拿到并验证实验正文。[完整正文实现](../../../regional_BFT_sim/src/backends/kudzu/full/state.rs#L882) 的首票含义因此有别。
- 有足够 First 时可以二次检查、补投 Notar，允许同一人在不同对象上留下 Notar。凑到 10 张 Notar 和 6 片合格数据，还须解码、验证应用与完整祖先才能进入完整树。只给 14 张 First 的聚合证书，正文缺失时仍等待。
- 完整树加 14 First 可在健康时两跳决定。若快路未成，符合“同 slot 未公证其他对象”条件的节点可发 Final，10 Final 加完整块也能决定。快慢证可以先后到，交付要去重。[门槛](../../../regional_BFT_sim/src/backends/kudzu/wire.rs#L26) · [完整与决定](../../../regional_BFT_sim/src/backends/kudzu/state.rs#L686) · [Final 守卫](../../../regional_BFT_sim/src/backends/kudzu/state.rs#L816)

### 两个容易误判的边缘

**即使全员投过 Notar 也可能跳过。** 同步前让 9 人先对 B 投 First，6 人先对超时投 First。让前 9 人各自只见自己的首票与 6 张超时首票，分散票数达到 6，允许增投超时 Notar。让后 6 人各自先见自己的超时票与 6 张 B 首票，二次检查有效后增投 B 的 Notar。延迟其他消息，就能让每人都签过这两种 Notar。让下一 leader 先见超时证即可绕过 B。Simplex 同 view 的公证唯一性推理不能套用。

**13 张 First 离快证只差一票，仍有明确反例。** 9 名诚实者 First(B)，2 名诚实者 First(超时)，4 名恶意者给观察者 First(B)，同时给另一组 First(超时)。观察者能见 13 张 B 票。暂缓 B 票互传，让足够多的 B 投票者先见 6 张超时首票，触发补投，形成 10 票超时证。下一 leader 可跳过该 slot。14 张门槛不能因健康样本总能凑齐而改成 13 张。

### 一个可量化的较弱保证

固定上述 15 人参数，已核验 B 的完整父链、数据和一致的应用有效性。若观察到 $m\in[10,14]$ 张不同 First(B)，则要使另一块或超时也形成 NotarCert，至少需要 **$m-9$ 名 First 双签者**。这是从论文规则推出的必要条件，不能从超时证本身提取双签名单。

证明如下。即便四个恶意签名者都对另一对象签 Notar，仅靠未投 B 的成员和这些恶意者也至多有 $15-m+4<10$ 票。因此至少一名对 B 投过 First 的诚实者要补投冲突 Notar。B 本身有效，二次检查 B 不会触发失败。若二次检查其他块或触发分散票超时，至少要在一张本地首票表里看到 6 位非 B 首票者。这 6 人与 m 位 B 签名者至少交于 $m+6-15$ 人，交集均双签。没有竞争公证或超时证，就可按引理 5.8 的父链归纳排除绕过。

于是 10、11、12、13、14 张 First 对应至少 1、2、3、4、5 人双签。在最多四故障下只有最后一个越过安全预算。对 10 到 13，反例可取恰好 $u=m-9$ 名恶意双签者、9 名诚实 First(B)、$6-u$ 名诚实 First(超时)。只让 B 组先见齐 6 个超时首票，四人补投就够形成 10 票超时证，故下界在这些点可达。中间档适合表达附加信任假设，**不能换算成回滚概率**。若把不同节点的本地首收时钟差异直接当成二次检查失败，本推理的确定性前提失效。与 v11 的接入风险见 [05](05-streaming.md)。
