# E2 实机前缀独立审查

当前生产原件为 `rs01/formal-e2-55d95c8/attempt-01/E2`，候选 `55d95c82e02ad7b999305718ed81e5ca5f66230e`。首份快照为 RS05 的 `live-e2/formal-e2-55d95c8/attempt-01/prefix-000000939`。该次取了 939 条完整行、661,532 字节，到虚拟 7,280,251µs，SHA-256 为 `1ba2c945a4c98a95870ebba442f243f1ff940756f3f5ad384df2fb13e3a8e058`。待继续核对更新前缀与封存包。

## 先发现的对接项

| 证据起点 | 实际格式与动作 |
|---|---|
| seq 1 signer0 L1 b0、seq 4 public-b L1 b0、seq 971 signer0 D | RS03 L1 原件是带 `gateway_reader,deliver_command,read_command,verified_block` 的包，RPC 原件在 `verified_block` 内。公共读者另用 `L1FinalizedDelivery`。验证端按实际源 reader 和 command ID 解包，driver read 时钟与 Hub 对该读者的送达时钟分开。例如 d_b 首次 b3 读取命令 100/101 的 7.500 秒早于 v1 送达 7.510 秒。 |
| seq 6 的首个 signer0 决策、seq 13 signer1 Clock | 签署人实际 Clock 和 PELG 位于不可变 `live_signer_observation.input_receipts` 下，外层原始 `governance_evidence` 的接收方是 Hub。复查须从该层回到具名收件原件。原 PELG q0 在 signer0 seq 1325 送达 10,001,000µs，seq 1339 内排序观察是 10,001,001µs。原物件身份一致，两个时刻分列。 |
| seq 2009 原生 h1、seq 2051 第一条具名 G append | 原生 H3RS、Ack 和 q5 的物件绑定初核成立。g_append 的 outcome 保存物理 hash、cid 和首完整位置。正式 G/D 对照还需要同一 reader、同一 G 重放位置的实际 `native_hash` 与执行后 `post_state_root` 或可核验的原始逐高行引用。请 RS01 确认可直接关联的原件，或在 outcome 中补这两项。 |
| seq 3377 d_a、seq 3396 d_b 读 b6 | `d_snapshot COMMITTED` 提交的是尚未打开 DA 时的原 h0 快照。原始等待为 `trace.jsonl` seq 2866/2891 的 `ResumeDeliveryWait`，位置 `(6,0,0)`。seq 3385/3397 的具名 DA 送达后，两个 D 到 h1。验证端核对不完整输入时的原前缀；若专门验 WAIT 位置，需封存旧 trace 或补具名 v1 WAIT、接受位置和对应快照引用。 |
| seq 32663 / 32720 g_replace | 旧编码在 raw GRecord 的 `effects[]` 和 `events[]` 中保存 reset 与实际 anchor。修订编码的 `outcome_ref.cut` 提供 `source_reader,cut_ref,receipt_ref,produced,delivered,verified`，外层提供 `l1_position,target_height,cut_digest,native_hash,post_state_root,applied`。请封存同一读者的 `d_cut`、`g_cut_delivery` 和原交易收据，checker 将其绑定到实际历史切面及 G apply。 |
| seq 27221 之后的旧 control_release | 修订编码需封存每个首次释放的 `driver.command_reply_ref`、`rpc_ref`、队列凭据，以及每个 `l1_reconcile` 的 `release_ref`、`command_id` 和 `driver_observation_ref`。若首个提交回复未知，保留同命令 ID 的查询 sidecar 与实际 RPC 回复，原始发送与查询分开。 |

这里的观察只覆盖各截点已经提交的事件。未发生的释放、恢复窗口或终端结果由随后到达的原件判定。

## 已核前缀

`prefix-000023149` 到虚拟 54,960,251µs，16,279,650 字节，23,149 条完整行，SHA-256 `348cd28963ac496b0510794b158a3f817875ff9825b36fe037da097bee79c15d`。从原始命令/RPC 复核至 b26，L1 有部署和 h1 批次两个收据。五名核心具名 D 的独立前缀均到 h1。已对账 6,571 对原始 Grant/Ack 线格式，验证 2,750 个具名观察原件以及首个四人 Final。权威 G 的 h1 从原始 q5 和实体块独立执行，native hash 为 `f4eb9eb54a0712fa6a6f759994ed161e9975c53684822ff2d563fa524fcda4b9`，与原始 GAccepted 和 D 一致。归档的 h1 旧 trace 对应 seq 1176。

- 排序恢复后 q 6–15 在同一 tick 乱序送达，q6 送达后才能覆盖连续前缀。gfr_a 首个公开过期为 seq 8965，公共键 24 s，处理 tick 24.501 s。放入具名缓冲是解析调整，严格处理顺序仍取真实公共前缀。
- 先前 `prefix-000018290/review.json` 将 Ack 的接收方当作 worker。实际是 worker 发布、Hub 接收，seq 1330 就能复现。新版按真实方向复核，`prefix-000023149/review.json` 没有该误报。
- 权威 gfr_a 的原始旧 trace 已能核验 h1 的执行态。完整同次 G/D 整窗仍需 gfr_b 等具名 `g_append.outcome_ref` 的原生哈希和执行后根，或同一 reader/position 的逐高原件。当前看到该短缺的最早 A/B 源位置是 seq 2053/2058。

## b32 至恢复首块

截至 `prefix-000037564` 已收 37,564 条完整行、26,479,882 字节，到虚拟 80.023 秒，SHA-256 `8cdbe1552b89b53418f1d41127e1c37dbee55e66b7dbb8c2f5923e3eabf21ccf`。原件和报告在该 RS05 快照目录。

- 首次释放是 seq 27221 / 63.530502 s。独立验签成员 0、1，原请求 r1/seq1/target68/signed_origin32。308 条旧 `control_release` 外层行只有一个 `(hash,nonce,raw_SHA,request_SHA)`。driver 命令 1236 在同 tick 只有一次实际 `eth_sendRawTransaction`，持久 slot 只记录该 hash、nonce 2，真实 b32/tx0 成功一笔，ResumeRecorded 为 `(32,0,1)`。同一原交易 `0x97aab861e85de30ed26d975e459dcff91a165941fb628869304114f2df232ec5` 的对账行单列为记账重复。不同已提交原交易仍单独检验。
- D-A/D-B 由真实配对收据、具名 L1 与 DA 独立复算出同一 h68/b32，cut digest `2682443d364393e0aa745c108eb5333f1085ffdc14a100a4e4759b057fcdebd7`。A/B 在各自 q213 水位后于 seq 32663 / 74.001 s、seq 32720 / 74.006 s 应用同一 act=74 的位置，并分配同一 R2 cid。
- **错时覆盖缺口**。原始 `Enter` trace seq 33480、33484、33488、33492、33496 分别对应 pid 14、13、11、10、12，五者 Hub tick 均为 74.001500 s。各自 local time 不同，第四名到达仍满足 500 ms。原行保存在快照 `recovered-enter.jsonl`，SHA-256 `feef3055c2f58f7b22be861ac55aae3768fa312960abc6940226dd6d0ccc1550`。修订后的候选需保留同一 cid 上独立错时的原生 `started` Ack 和旧 trace 对照。
- **四人 Final 与首块协议进展分别成立**。原生 h69/b33 在 seq 36737 / 79.068 s 由 pid 11、14、10、12 满足 4/5，首块接独立 h68 锚且执行了普通交易。A 的原始 q234 在 seq 36779 / 79.074 s 接纳 G，独立执行的 native hash 为 `77a5a0153b1977063670db936a4685c416fe58b4dd5a0254fecd8147a84ae838`，与权威实际 G 行一致。79.074 s 是实测，仍在首块时间预算内。该截点双 D 尚在 h68。

## 恢复窗与参考偏差

`prefix-000050344` 截 seq 50344 / 93.771001 s，35,477,847 字节，SHA-256 `e02ad2eabe4cae9240647de3b3c548b6a076bb3fafe5b9fee96c8e06726227ae`。独立重放 signer0 和 signer1 各自原始的 HALT/D 越过、Clock/PELG、路径、两人区间求解和发送前复检。两人的 HALT 原行分别为 seq 8960/9033，D 首次越过为 seq 27116/27148，签署为 63.510502/63.520502 s，复检后 63.530502 s 广播。唯一目标 h68，实际 b32 一笔。

逐高核验 h69–78 及下一会话首个 regular h79 的原生 Final、原始 PELG 和权威 G 执行状态。双 D 从各自 L1/DA 达到 h81，h69 至 h79 的 origin、原生哈希和执行后状态根与权威 G 一致。h79 归 R0、`r=1`，G seq 46074，双 D 采用真实 b45/tx0/log0 批次，origin 为 b42。旧候选 GFR-B 可核至相同实际 h68 切面、cid 与具名公开输入，具名执行后状态缺项起点仍为 seq 2058。该缺项先保留为证据不足。

首个 G 接纳 79.074 s（参考 79.280 s），首批实际在 b40（参考 b41），距 G 接纳 0.926 s，符合 6 s 预算。D-A/B 首次独立执行 h69 在 81.500/81.510 s（双读者参考终点 83.510 s）。五个 R2 Hub Enter 同 tick 仍是现场错时覆盖缺口。冻结专项 §7 要求按实际位置核对协议守卫，参考调度的偏差单列。

本表基于未封存的旧候选前缀。后续 `prefix-000067199` 到 seq 67199 / 109.007500 s，SHA-256 `5571ecebb0ee26464c13909051ff60415e1c42cc629cf1b1cce15032470fc3df`，由 Authority 目标与调用选择子从原 driver RPC 独立枚举治理发送，仍只见命令 1236。独立原件和逐高值见 [RS05 前缀报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs05/live-e2/formal-e2-55d95c8/attempt-01/prefix-000067199/review.json)。修订候选的错时覆盖及真实封存终点待其新命名运行。

## 旧候选封存与复验状态

生产封存的 manifest SHA-256 为 `df2a69e7ac8725ff87bdc68a9b56c88f543d2ec7d83f5cbdff061def58872bb2`。墙钟上限退出码 124，记录 `truncated/wall_time_limit`。终点为 seq 71229 / 虚拟 112.310001 s，EventRecord SHA-256 为 `c3a28261bd46a09a81625287a9801bd5e36b8932ca499354c3008ce326a4f881`。正式整案判为 **INCONCLUSIVE（truncated）**，记录的第一缺项在 seq 1330 的持久 Grant/Ack 绑定。旧 manifest 顶层没有 `native_roots`、`derivation_inputs` 和 `runtime_capture`。 [生产 manifest](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs01/formal-e2-55d95c8/attempt-01/E2/manifest.json) · [RS05 整案报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs05/live-e2/55d95c8-truncated-checker.json)

同一封存 EventRecord 的专项复算确认 23,710 对原始 Grant/Ack 线格式、353 个 D 快照及一笔原始 RESUME。h69–79 的原生 Final、权威 G、双 D 逐高执行相符。GFR-A/B 的 11 个具名提交均绑定对应原 PELG，旧封套仍缺各自执行后状态字段。最终可证 D-A/B 均读至 b55、执行至 h99。两处独立结论分别保留同一摘要及适用范围。 [封存 EventRecord 专项复算](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs05/live-e2/sealed/formal-e2-55d95c8/attempt-01/prefix-000071229/review.json)

对错时反例额外用封存 `runtime-files.jsonl` 索引的五组 `runtime/worker-{10..14}/root-step[.head]` 原件复核。EventRecord seq 32710、32712、32714、32716、32718 的原始 `started` Ack 对应 pid 14、13、11、10、12，分别匹配各自 root-step 第 4 条和原 Grant。五条持久化 Grant tick 均为 74,001,500µs。 [原始 Enter 摘录](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs05/live-e2/sealed/formal-e2-55d95c8/attempt-01/prefix-000071229/recovered-enter.jsonl)

修订后的统一候选 `47549a3adf0f2fe1ed6e3f18a55343ce8fe93e3d` 已取共用锁开始 RS06 release 构建。构建、独立 review/run card、具名实跑与终端封存依次由统一流程产生。当前无该候选的命名 E2 EventRecord。 [构建日志](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06/release-e2-47549a3/build.log)

```sh
J=/mnt/reth/jy/megaroation_poc/.build/commander-jobs
ROOT="$J/resume-suite-20261130"
SRC="$ROOT/rs01/formal-e2-55d95c8/attempt-01/E2"
PIN=df2a69e7ac8725ff87bdc68a9b56c88f543d2ec7d83f5cbdff061def58872bb2
HELPER="$J/force-suite-20261128/fs04/actual-g1-009/final-builder-01/target/debug/fs04-actual-g1-final"
FINAL_SHA=aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06
python -B poc/verification/resume-suite/check.py --scope case --bundle "$SRC" --manifest-sha256 "$PIN" \
  --report "$ROOT/rs05/live-e2/55d95c8-truncated-checker.json" --final-helper "$HELPER" --final-helper-sha256 "$FINAL_SHA"
python -B poc/verification/resume-suite/live_prefix.py --bundle "$SRC" --manifest-sha256 "$PIN" \
  --snapshot-parent "$ROOT/rs05/live-e2/sealed" --final-helper "$HELPER" --final-helper-sha256 "$FINAL_SHA"
```

## T11 定向臂

[专项 §5 第 169 行](../../milestones/RESUME专项测试规范.md#L169)规定的已授权输入是组件状态机验证。checker 在 `E2-t11-late-expired` 和 `E2-t11-expire-equality` 使用专门终点。保留真实 2/3 合约接纳、原始交易、日志配对、同位置 D cut 和 GFR 生命周期。等号臂另须把 `directed_authorization.raw_tx_sha256` 与 `request_sha256` 关联至实际交易字节和请求 FileRef。h68/b41 对齐后即过期，h67/b40 先 Assign 再执行有效的同键 Expire。低目标仍由独立回滚臂验证。E2 主线走原有自动治理与恢复整窗判据。

七项入口以 [RS06 定向输入](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06/positioned-followup.md)为准。X05/T14 的真实逐 reader 重开与材料阻断证明另按各自分项接收。
