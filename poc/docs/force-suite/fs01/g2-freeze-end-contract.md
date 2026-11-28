# G2 v1 · 冻结已提交 G 的完整前缀，按配置结束运行

基线 `009dc2ff8c07ba3442190c181402690b7f7d1517`，协调合同 `g2-freeze-end-handoff.md` SHA-256 `dae2abe78d7fded339fdc069a8e29f8f28921621f18d2b134b1248eae40e3910`。F1 定义冻结、交付与期限；A0 定义端口、位置和证据编码。G2 属于 Hub 的观察与停止规则。lead 先集成 FS02 已验 `b5006787`→`20ade159` 的 APPLIED/同键监视修复。G1 原 K4 包 `99660240…19ce` 和外层 `c3574699…668d8` 仍绑定原候选。[F1 §§1、3–4](../../milestones/Force专项测试规范.md) · [A0 §§2、4–5](../../contracts/force-suite-v1.md)

**所有权与入口。** FS01 单 writer；相对 `poc/prototypes/i1b-runtime/src/m1_smoke/`，允许 `hub.rs`、`force_suite/{g1,events,evidence}.rs` 及必要的同模块 `types.rs` 适配。外层只在 `poc/scenarios/force-suite/run.py` 透传实际结果。同一 `m1-smoke --force-suite` 将原始 `ScenarioInput.end={freeze,stop,hard_end_us}` 完整传到 Hub 和证据出口。执行分支只读这三个配置值。沿用 before-first-controlled-grant 的 650 ms hook 和原 Grant/Ack 顺序。GFR/D 算法、共享 schema、在线快照/存储恢复、staking、TLA 均在切片范围外。

| 实际输入 | 冻结时机 | 停止条件与虚拟硬截止 |
| --- | --- | --- |
| K1 / K2 / K3 | 首次权威 G 提交连续覆盖 h60 / h40 / h20 | 两名 D 分别覆盖同一冻结前缀；最晚 120 / 100 / 100 s |
| long | 1800 s 的全部同 tick 因果 wave 提交后 | 同一系统继续生产、治理、regular、批次与双 D 至 1860 s；记 1840.5 s 验证期限 |
| K4 | none | 46 s，HALT 后继续观察实际心跳 |

表中配置来自 [FS05 五份 case](../../../scenarios/force-suite/cases)。时刻均取 Hub 虚拟时间。原始证据中公共 replay key、链时刻、各读者执行时刻及宿主暂停各自保留。

## 触发与证据

1. 在权威公共 GFR 的已提交 ReplayRecord 边界判断 `first_g_covering`。一次 `advance` 含多条实际 record 时按其原顺序观察。第一条覆盖目标的 record 若一次追加多高（含 padding），取该 record 完成后的**整个** p* 和 H*。后续提交、慢 reader 补齐及事件重投均不能改写原冻结。Final 观察、区域交付或 Batcher/Certifier 稍晚的 capture 不触发权威冻结。
2. 对 `at_tick(t)` 在处理完 ≤t 的全部实际事件及其同 tick 后继、进入 >t 之前锁定权威 G 的实际 pc/前缀；即使 t 恰无 G 追加，也取截至该切面的已提交位置。分别记所依据 GFR 原位置和 Hub 切面的 trace EventPoint。有未完成的同 tick wave 时不能提前取值。
3. 使用 A0 `frozen_prefix={through,gpos,height,rows}`。`through` 对应实际冻结切面记录的 seq、交付 tick 和原始 UTF-8 trace 行（含 LF）的 SHA-256；`gpos` 使用 encode_position(p*) 的小写 hex；height=H*；rows 是指向不可变完整前缀材料的 FileRef。h0 保留真实 genesis anchor/state，其后 h1…H* 连续逐高可核对来源/祖先、physical/padding、父 native、DEP/Kept、native hash 与执行后 state/root。源数据和索引可引用已有原件；不能截取虚构的 h目标 位置、在结束时重算移动头或以缺失引用伪造冻结成功。[EvidenceBundle schema](../../../scenarios/force-suite/evidence-schema.json)
4. Host 观察 d-a/d-b 各自持久的连续 D_EXECUTED 原件及覆盖到 H* 的实际时刻，绑定各自的真实执行位置、父链/后状态和证据引用。两者原位核对同一冻结前缀；单读者、单条 tip、缺行/等待 DA、已知矛盾均不足以报双 D 完成。D 只使用原本获准的输入；覆盖与比较在观察侧完成。独立 checker 用冻结原件逐高复核等价性、期限与服务预算，停止本身不判 F1 PASS。
5. `both_d_cover_frozen_prefix` 仅在已冻结且双 D 实际覆盖时提前停止；`at_hard_end` 保留至硬终点当 tick 的合法事件，long 即使双 D 已达标也继续。截止时封存实际 stop_reason、停止 tick、冻结状态、各 reader 已覆盖高度/时间、缺口及待处理工作。达到硬截止而短例排空条件未达时为 WAIT_AT_END；资源/中断按 A0 另记。long 即使按时停止仍须逐高核验最迟 1840.5 s 的实到时间，记录迟到或缺证。只有未冻结或 none 才输出 frozen_prefix=null；outer 引用/透传原 bundle，保留 through 和 rows 的可解析字节。

## 最少验收

- 一次提交从目标以下跳到目标以上；同次 advance 后续还有 record。核 p* 为首个覆盖 record、H* 为其完整末高，后续 G 前进/补读/重投后 rows digest 保持一致。
- 双 D 错时到达，先到者单独满足、另一名仅到 H*−1 时继续；后者交齐后按配置停。有高度但原件缺行，或直到硬截止均未冻结/未排空，保留实际缺口。
- 指定 tick 的较晚 causal wave 再提交 G，核其算入冻结；下一 tick 的提交留在活动链。用同一路径的短时参数验证冻结后继续、双 D 齐备仍至硬截止；长跑正式验证另用 1800/1840.5/1860 s 原输入。K4 none 至 46 s，冻结字段为 null。

新候选另记 SHA、命令/seed、冻结/两读者原件和证据哈希。具体原件文件名由 FS01 随候选登记。此合同先用于小边界验证；正式四例、暂停配对和资源校准后的长跑按协调排程执行。
