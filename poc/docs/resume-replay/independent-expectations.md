# RESUME 封存回放独立验收预期

本页在查看回放器候选前完成。复核设计基线为 `e918ead18cd8567ba539aa0bd5ecfaf8ae4d99d7`，Regional BFT submodule 固定 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，其设计固定 Commonware `2026.10.0`（`92a2f68`）。这里复核的是 v10/v2 工程指南 §7–8 中的离线证据投影。区域为 3×5，各区 Simplex 需同 cid 下 4/5。治理需同请求 2/3。短测 N28、10 高度窗口，来源均封存。原包种子均为 `scheduler=42`、`workload=42`、`fault=20261130`。另由持久化 thread row 和本轮 `turn_context` 核对 Verifier 为 `gpt-6.2-sol` / `xhigh`。仓库配置保存 `service_tier = "default"`，可见实际线程持久化字段和本轮上下文无速度字段，运行时速度无法独立核对。[工程指南](../milestones/Force与RESUME故障处理工程指南.md#maincases) · [验收记录](../commander/resume-suite/验收.md) · [冻结合同](contract-v1.md) · [根设计](../../../DESIGN.md)

## 唯一入选原件

下列路径相对于 `.build/commander-jobs/resume-suite-20261130/`。封存包使用目录内 `manifest.json`。全部独立报告为 `PASS`，实际排除项及证据范围见下节。最后一列统计原包 `runtime/events.jsonl` 的封存位置账本，直接导入的 `runtime/trace.jsonl` 有独立 seq 和行数。

| 目录项 | 封存包 | 绑定的独立报告 | manifest / 报告 SHA-256 前 16 位 | 终点秒数 / 位置事件数 |
| --- | --- | --- | --- | --- |
| E1 | `rs06/e461f90-independent-short-matrix/attempts/01-E1-20261130T000926855881Z` | `rs05/e461f90-E1-signing/independent-e192ade.json` | `72f1fce1c5aae739` / `53ce6a017f8f027d` | 16.000 / 5,235 |
| E2 | `rs06/formal-f60f4a0-E2-20261130T025823183897603Z-001` | `rs06/formal-f60f4a0-E2-20261130T025823183897603Z-001.rs05-fdf49ce.json` | `e02ef7976b661382` / `ea1eae72dedef725` | 91.510 / 48,190 |
| E2-pause | `rs06/formal-f60f4a0-E2-pause-20261130T031118916736484Z-001` | `rs06/formal-f60f4a0-E2-pause-20261130T031118916736484Z-001.rs05-fdf49ce.json` | `24697487885103b0` / `34a9b39264e085c8` | 91.510 / 48,190 |
| E3a | `rs06/e461f90-independent-short-matrix/attempts/02-E3a-20261130T001512294493Z` | `rs06/e461f90-independent-short-matrix/attempts/02-E3a-20261130T001512294493Z.rs05-f288d2a.json` | `0b19a0c81479647a` / `f7705e4b0772a9bd` | 20.000 / 7,808 |
| E3b | `rs06/e461f90-independent-short-matrix/attempts/03-E3b-20261130T001747595278Z` | `rs06/e461f90-independent-short-matrix/attempts/03-E3b-20261130T001747595278Z.rs05-f288d2a.json` | `82e8ac220a660e17` / `4466bdb5325509ba` | 97.510 / 47,986 |
| P1 | `rs06/formal-e461f90-P1-20261129T232014818637298Z-003` | `rs06/formal-e461f90-P1-20261129T232014818637298Z-003.rs05-f288d2a.json` | `7099e507bbfef69e` / `164f8f457be007d4` | 91.510 / 49,370 |
| B1 | `rs06/formal-e7f4d00-B1-20261130T001753473876850Z-001` | `rs06/formal-e7f4d00-B1-20261130T001753473876850Z-001.rs05-e192ade.json` | `6a27f0b94bd82d1f` / `933aca5cbf00dc13` | 93.510 / 93,271 |
| B1-batcher-b31 | `rs06/parallel-short-matrix/attempts/01-B1-batcher-b31-s2-20261130T004146566880Z` | `rs06/parallel-short-matrix/attempts/01-B1-batcher-b31-s2-20261130T004146566880Z.rs05-f288d2a.json` | `8f98fdee3c1a2178` / `10f4a41e67892e1c` | 68.000 / 62,926 |
| E2-fourth-enter | `rs06/rs01-fourth-enter-b348c8e-s2-20261130T013151Z` | `rs05/fourth-enter-b348c8e/independent-fdf49ce.json` | `237b8ba8b89e4b9f` / `78af35ec3e1aff50` | 93.510 / 47,906 |
| E2-first-slot-miss | `rs06/parallel-short-matrix/attempts/03-E2-first-slot-miss-s4-20261130T004146575067Z` | `rs06/parallel-short-matrix/attempts/03-E2-first-slot-miss-s4-20261130T004146575067Z.rs05-f288d2a.json` | `ba4f864e7b5acdcd` / `a11cda47d6aad0da` | 93.510 / 48,015 |
| B1-certifier-b32 | `rs06/parallel-short-matrix/b1-dependent-e7f4d00/attempts/04-B1-certifier-b32-s3-20261130T010833912560Z` | `rs06/parallel-short-matrix/b1-dependent-e7f4d00/attempts/04-B1-certifier-b32-s3-20261130T010833912560Z.rs05-e192ade.json` | `509cc1de4f44e3ab` / `74e1c4d38bcf8694` | 93.510 / 93,284 |
| E2-E-first | `rs06/parallel-short-matrix/b1-dependent-e7f4d00/attempts/05-E2-E-first-s4-20261130T010833916263Z` | `rs06/parallel-short-matrix/b1-dependent-e7f4d00/attempts/05-E2-E-first-s4-20261130T010833916263Z.rs05-e192ade.json` | `83ff7c08da1db4e9` / `2d86df1d38a180de` | 93.510 / 50,131 |
| E2-B-first | `rs06/e2-b-first-rerun/attempts/E2-B-first-s2-20261130T020940022373Z` | `rs06/e2-b-first-rerun/attempts/E2-B-first-s2-20261130T020940022373Z.rs05-e192ade.json` | `f58a70c9994db272` / `f4d6a6b3248fa087` | 93.510 / 46,211 |
| B1-recovery-b61 | `rs06/b61-resealed-e7f4d00-001` | `rs06/b61-resealed-e7f4d00-001.rs05-e192ade.json` | `8d95ff95a8ef884e` / `520258729359ebe6` | 133.510 / 140,627 |
| P1-path-late | `rs06/parallel-short-matrix/attempts/08-P1-path-late-s1-20261130T005849903994Z` | `rs06/parallel-short-matrix/attempts/08-P1-path-late-s1-20261130T005849903994Z.rs05-f288d2a.json` | `399c6f8f1d0f21b6` / `8eb68bc226b23387` | 93.510 / 50,228 |

绑定时比较 SHA-256 全值，报告使用 `provenance.evidence_manifest_sha256`。两臂 E2 同有 `run_id=5c8069ab93db2daffe1dbe15088d44ecad6a3b1576730d45176198099080f454`，两个报告的原始 `case_id` 均为 `E2`。暂停目录标识来自封存臂，报告原字段保留。已实读两臂独立报告、manifest 与 `rs06/n64-f60f4a0/E2-pair-six-streams.json` 的 15 个文件引用，全部通过 SHA 和长度核对。另验证配套 `rs06/n64-f60f4a0/E2-pair-runner.json`（191 字节，SHA-256 `18a1d57e887869af747df69348eb2ff0e219cfbae01594dd2eab1b0b6b66aa3c`）完整 JSON 与六流报告内 `/runner` 的两臂 manifest SHA 和状态一致。六流分别为 frames 29,438、controls 2、batches 69、g_rows 1,488、d_rows 304、fault_receipts 2 项，逐字节相符。`runtime/events.jsonl` 原字节亦相符。`runtime/trace.jsonl` 两臂不同，暂停臂为 38,190,061 字节，正常臂为 38,189,528 字节。暂停回执记录首个受控 Grant（event ID 3943，虚拟 tick 10,001,000 µs）前墙钟实际暂停 650,811 µs。报告、暂停回执和六流配对须分别可追溯。[新版 E2 六流](../../../.build/commander-jobs/resume-suite-20261130/rs06/n64-f60f4a0/E2-pair-six-streams.json)

B1 同时以具名报告 `rs06/formal-e7f4d00-B1-named-rs05-d39f1b2.json` 追溯。第四人晚到的 `rs05/fourth-enter-b348c8e/evidence-index.json` 标记为原生开发包、`formal_review: false`。原检查把补位 h69 当首个普通实体而失败，同包按首实体 h70 的独立报告通过。b61 为同一次运行重封存，重新批准归档预算 2 GiB，实际索引负载 1,438,428,477 字节。B-first 仅使用 R19 审核通过的 `f57c2a2` 重跑。E1 旧检查对治理原观察适配不完备，绑定读到三名持久身份零签署的更正独立报告。[B1 具名报告](../../../.build/commander-jobs/resume-suite-20261130/rs06/formal-e7f4d00-B1-named-rs05-d39f1b2.json) · [第四人晚到索引](../../../.build/commander-jobs/resume-suite-20261130/rs05/fourth-enter-b348c8e/evidence-index.json) · [b61 逐笔证据](../../../.build/commander-jobs/resume-suite-20261130/rs06/b61-resealed-e7f4d00-001.b61-d-r2-proof.json) · [通过版 R19 审核](../../../.build/commander-jobs/resume-suite-20261130/rs06/e2-b-first-rerun/attempts/E2-B-first-s2-20261130T020940022373Z.r19-audit.json) · [E1 零签署](../../../.build/commander-jobs/resume-suite-20261130/rs05/e461f90-E1-signing-handoff.md)

## 场景预期

下表时刻为虚拟秒。位置总以 `b/tx/log` 表示。成功恢复的终点是两个独立 D 都验证了下一次 regular 的首个普通块。结束时 G 可以继续往前，显示最后一个 G 高度时仍要保留实际审核终点。

| 场景 | 通过回放应看到的记录与区分 |
| --- | --- |
| E1 | 11.250 停 E，13.000 恢复。h2 12.028 区域交付、13.001 入 G，h2–h3 批次进 b7。完整观察至 16，零 Force、零 RESUME，且三名成员持久签署均零。 |
| E2 和 E2-pause | 11.250 停 E，24.500 恢复，公共 Expire 键 24 与 24.501 观察 HALT 分列。到 63.500/63.510 双 D 形成 h2，治理才具备越过冻结 h1 的条件。0/1 分别在 63.510502 和 63.520502 签（位置事件账本 seq 27477、27512），63.530502 广播 h68，64 收录于 b32，65.500 起可读 finalized。历史 ResumeCut b32/0/1，对应 CursorSet b32/0/0，act=74，GFR-A/B 在 74.001/74.006 各自应用。第四人 74.011500。h69 79.078 区域交付、79.084 入 G、b40 收录，81.500/81.510 双 D。h79 于 89.074 入 G，91.510 双 D 完成。原报告一次 RESUME，零 Force。墙钟暂停由暂停臂回执支持。 |
| E3a | 三次开放区间从 13.000、14.500、16.000 起。实际 h2 和 h3 同一开放段在 13.001/13.074 入 G，h4 在 14.501 入 G。20.000 边界零 Force、零 RESUME。指南参考示意中三次放行分别给 h2–h4，现场入 G 次序按原件。 |
| E3b | 断续空心跳。24.501 已 HALT，63.510 双 D 已越过。排序持续恢复于 68 后才够守卫。68.531001 广播 h74，b35 收录，80.001 应用，h75 85.084 入 G，h85 95.074 入 G、97.510 双 D 完成。 |
| P1 | 区域 h2 于 12.028 交付时触发共享 Publisher 停发，E 继续。24.001 HALT，30.000 Publisher 恢复，闭合的旧 cid 保持关闭。等 D 越过与发布路径证据，63.530502 广播 h68，b32 收录，74.001 应用，h69 79.084 入 G，91.510 双 D 验到 h79。 |
| B1 | Batcher 13.520 停，G[h2] 仍有普通转账。b31/62 无 h2，两 D 在 63.500/63.510 得仅存款 h2，且同高原生哈希冲突。原迟批 nonce 2 在 b32/0/0 成功，D[h2] 保留，迟批的 h3 有自己的派生因果。两名分别在 65.510003/65.520003 签 h70，65.530003 广播 nonce 3，b33/0/1 的历史 ResumeRecorded 与 b33/0/0 的 CursorSet 配对。76.001/76.006 依 GFR 读者各自应用。GFR-A 原 G 到 h65，以共同 h1 换掉冲突后缀。h71 81.083 入 G，h81 91.074 入 G，93.510 双 D 完成。独立对照 h71–81 原生哈希和执行后根。 |
| B1-batcher-b31 | 13.520 停、61.600 重开 Batcher，原 h2/h3 批次及时进 b31/62。双 D 于 63.500/63.510 使用有效批次，保留 h2 转账。68.000 终点零控制。 |
| E2-fourth-enter | 63.541 把 R2 参与/可达降至三人。74.001 依据 b32 历史 h68 应用，pid10/11/12 先分别 Enter，pid13 于 79.400500 第四个进入同 cid。首个 4/5 Final h70 在 80.931500。q241 公共完整键 80.936500，G 80.937500 接纳虚拟补位 h69 和实体 h70。两 D 都从 b41/0/0 的同批分别读两行，h70 有普通转账。93.510 双 D 验完 h79。 |
| E2-first-slot-miss | 65.000 开始扣新区锚材料，74.001 公共应用仍发生，80.001 才放锚材料。最早 Enter 80.001500。首个区域实体 h70 于 80.028500 交付，80.034500 与 h69 补位同时入 G。其共同批次为 b41。93.510 双 D 验完 h79。 |
| B1-certifier-b32 | Certifier 于 13.600 停在认证前，DA 已有字节但 b31/62 没有旧批。63.600 重开，已独立回退的 h2 保留。原批 nonce 2 进 b32，随后是 h70 控制 b33，76.001 应用。81.083 入 G 的 h71 批次进 b41，93.510 验到 h81。 |
| E2-E-first | E 从 24.500 恢复，24.501 HALT，第二名 25.011001 已有连续排序证据。双 D 越过后仍需批次路径。65.600 重开 Batcher，0/1 分别于 65.660003/65.670003 实签，65.680003 广播，b33 收录 h70，76.001 应用，h71 81.084 入 G，93.510 双 D 验 h81。 |
| E2-B-first | 30.000 重开 Batcher，E 恢复后指定 q 的公布时间键依次为 63.750/64.000/64.250，63.751 首次 finalized 并公共 HALT，63.752 九个旧积压关闭。第 2 人见到第三次进展后 64.281001 广播 h70，b33 收录，76.001 应用，h71 81.084 入 G，93.510 双 D 验 h81。原失败包的广播 64.031001 属另一次运行。 |
| B1-recovery-b61 | 继承 B1 的迟批 b32、控制 b33 和 h70 恢复锚。h71 81.083 入 G。首批原交易 81.150 被扣，122.000 原样放行，b61/0/0 的唯一高度是 h71。双 D 以该收据执行普通转账。第二批 h72 为 b62/0/0。h81 在 b66 入 L1、133.510 双 D 完成。父 origin b33 + 28 = b61，首块自身 origin b34，专项两高度同进 b61 的输入未覆盖。 |
| P1-path-late | 12.028 已停 Publisher 且 24.001 已 HALT，30.000 服务恢复。63.510 双 D 越过后若第二签署人仍无路径证据，继续 WAIT。65.610 放行证据、65.630001 广播 h70，b33 收录，76.001 应用，h71 81.084 入 G，93.510 验完 h81。 |

## 确定性复核用例

1. **目录与绑定。** 核对精确 15 项、各自大小和来源 SHA、证据选择与独立报告。新版配对明确引用真实 runner 与两臂资料，复核双方 manifest SHA 和每流来源。实测 E2 正常/暂停互换 report 并让辅助清单使用交换后的真实摘要，仍须因绑定的 manifest 不同被拒。另用任一其他 run 互换 report，分别测试报告内容一个字节变更、版本或 manifest 摘要变更、`..` 或链接越出根目录。测试文件在临时目录。
2. **投影与坐标。** 对原始 JSONL 用二进制逐行累积偏移，按投影的源名、byte range/JSON pointer 复取。E2 正常臂 `runtime/trace.jsonl` 第 33354 行、0 基偏移 22,899,675、长度 1,020 的 `ResumeActivated`，原 seq=33354、虚拟 tick=74,001,000、公钥 74,000,000、b32/0/1。暂停臂同事件偏移 22,900,208。E2 的 `runtime/events.jsonl` 第 27541 行、0 基偏移 19,404,046、长度 821 是 `control_release`，实际送达 tick=63,530,502。相同 tick 的多源记录顺序只按实际可用源坐标管理，同 tick 两条事件仍能在时间轴分别前后查看。使用缺 time 的证据夹具，只有可追溯连接到原生 runtime 的事件才可给精确点。截断时原坐标与截断提示均须保留。
3. **前缀。** E2 seek 到 HALT 前/后、广播前/后、b32 收录和 finalized、两个读者切面各自可见、应用前/后、首块、D 两读者各自接纳以及下一 regular。越过每个点只获得该前缀事实。seek 回到零时清掉历史 cut/签名/广播/已完成/比较结果，再切 E1，验证该场景报告和事件只体现自身证据。E2 终点 tick 91,510,000 内，raw seq 54105 的 D-B 为 h77，seq 54111 为 h79，seq 54112 才是 `ResumeRecoveryEndpoint`。前一 D-B h79 的 prefix SHA `1fbe1a2b…` 与位置流 seq 48178 的 `d_snapshot.outcome_ref` 一致。按原始 seq 逐步应可观察 h77、h79、随后完成。顺序负例至少两条 seq 重复及 tick 倒序，禁止凭排序掩盖坏输入。
4. **双 G / 双 D。** B1 的旧 G[h2] 原生哈希 `357139b9…`，D[h2] `1a552270…`，以共同高度实际原生哈希见冲突。对照 E2 早期 G 已有 h1 而 D 还在 h0，显示为滞后。验证高度相同但原生哈希不同应判不一致，独立比较执行后 root，缺其中任一字段时显示未知。恢复后用共同 h71–81 的逐高原件验证四者 hash/root，并把双 D 分开到达的瞬间与全部完成区分。
5. **实体与补位。** 第四人晚到原始 `GPadding` h69 和 `GAccepted` h70 位于 `runtime/trace.jsonl` seq 38888、38889，同为 80,937,500 µs。两条共用的 physical_id 指覆盖结果。h69 的执行行 `padding: true`、`physical_digest: null`。`GDerived` 则记录 RESUME 采用的派生前缀。保留实际 4/5 的 pid 和顺序，检查首实体高度取 h70。h69 与 h70 的 b41 同批可显示。用 b61 的 h71 单高度和 b62 的 h72 分批对照防止按相邻 G 高度推断 L1 批次。
6. **离线路径与回归。** `file://` 浏览器加载首案，切入、seek 和退出 b61；确认页面只读投影、惰性解开所选运行。原始 runtime/trace.jsonl 单独导入，至少能辨识其 `ResumePublicHalt`、`ResumeHistoricalCut`、`ResumeActivated`、`ResumeRecoveryEndpoint`，并保持原生 seq/tick。旧 Force K1–K4、K2 pause、M4/M5 页面可独立打开及回放。

本轮来源检查读取 15 对 manifest/报告、所列孪生流和范围内若干原生行，同时验证报告状态及 manifest 哈希，未运行共识、签名重验、协议独立 checker、运维或 N64。原包完整结论的范围由各独立运行报告界定。样本、失败尝试及进行中的 N64 不在回放目录。源码、投影版本和浏览器复核留给候选审查。[v10 GFR 位置与派生规则](../../../formalization_v10/09_finality_rules_zh_v0_1.md#55-deriveatresumep_res) · [冻结验收合同](contract-v1.md)
