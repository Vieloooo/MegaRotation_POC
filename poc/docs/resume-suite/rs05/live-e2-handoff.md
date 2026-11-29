# E2 实机前缀独立审查

当前生产原件为 `rs01/formal-e2-55d95c8/attempt-01/E2`，候选 `55d95c82e02ad7b999305718ed81e5ca5f66230e`。首份快照为 RS05 的 `live-e2/formal-e2-55d95c8/attempt-01/prefix-000000939`。该次取了 939 条完整行、661,532 字节，到虚拟 7,280,251µs，SHA-256 为 `1ba2c945a4c98a95870ebba442f243f1ff940756f3f5ad384df2fb13e3a8e058`。待继续核对更新前缀与封存包。

## 先发现的对接项

| 证据起点 | 实际格式与动作 |
|---|---|
| seq 1 signer0 L1 b0、seq 4 public-b L1 b0、seq 971 signer0 D | RS03 L1 原件是带 `gateway_reader,deliver_command,read_command,verified_block` 的包，RPC 原件在 `verified_block` 内。公共读者另用 `L1FinalizedDelivery`。验证端按实际源 reader 和 command ID 解包，driver read 时钟与 Hub 对该读者的送达时钟分开。例如 d_b 首次 b3 读取命令 100/101 的 7.500 秒早于 v1 送达 7.510 秒。 |
| seq 6 的首个 signer0 决策、seq 13 signer1 Clock | 签署人实际 Clock 和 PELG 位于不可变 `live_signer_observation.input_receipts` 下，外层原始 `governance_evidence` 的接收方是 Hub。复查须从该层回到具名收件原件。原 PELG q0 在 signer0 seq 1325 送达 10,001,000µs，seq 1339 内排序观察是 10,001,001µs。原物件身份一致，两个时刻分列。 |
| seq 2009 原生 h1、seq 2051 第一条具名 G append | 原生 H3RS、Ack 和 q5 的物件绑定初核成立。g_append 的 outcome 保存物理 hash、cid 和首完整位置。正式 G/D 对照还需要同一 reader、同一 G 重放位置的实际 `native_hash` 与执行后 `post_state_root` 或可核验的原始逐高行引用。请 RS01 确认可直接关联的原件，或在 outcome 中补这两项。 |
| seq 3377 d_a、seq 3396 d_b 读 b6 | `d_snapshot COMMITTED` 提交的是尚未打开 DA 时的原 h0 快照。原始等待为 `trace.jsonl` seq 2866/2891 的 `ResumeDeliveryWait`，位置 `(6,0,0)`。seq 3385/3397 的具名 DA 送达后，两个 D 到 h1。验证端核对不完整输入时的原前缀；若专门验 WAIT 位置，需封存旧 trace 或补具名 v1 WAIT、接受位置和对应快照引用。 |
| 待实收的 g_replace | 冻结生产编码在 raw GRecord 的 `effects[]` 和 `events[]` 中保存 reset 与实际 anchor，outcome 可为空。验证端依原始控制位置和同 reader 已核 D cut 解释该效果。请保留逐读者实际 cut 的 FileRef 和取得该 cut 的实际坐标，便于验证停在原位及恢复后的第一次应用。 |

这里的观察只覆盖各截点已经提交的事件。未发生的释放、恢复窗口或终端结果由随后到达的原件判定。

## 已核前缀

`prefix-000023149` 到虚拟 54,960,251µs，16,279,650 字节，23,149 条完整行，SHA-256 `348cd28963ac496b0510794b158a3f817875ff9825b36fe037da097bee79c15d`。从原始命令/RPC 复核至 b26，L1 有部署和 h1 批次两个收据。五名核心具名 D 的独立前缀均到 h1。已对账 6,571 对原始 Grant/Ack 线格式，验证 2,750 个具名观察原件以及首个四人 Final。权威 G 的 h1 从原始 q5 和实体块独立执行，native hash 为 `f4eb9eb54a0712fa6a6f759994ed161e9975c53684822ff2d563fa524fcda4b9`，与原始 GAccepted 和 D 一致。归档的 h1 旧 trace 对应 seq 1176。

- 排序恢复后 q 6–15 在同一 tick 乱序送达，q6 送达后才能覆盖连续前缀。gfr_a 首个公开过期为 seq 8965，公共键 24 s，处理 tick 24.501 s。放入具名缓冲是解析调整，严格处理顺序仍取真实公共前缀。
- 先前 `prefix-000018290/review.json` 将 Ack 的接收方当作 worker。实际是 worker 发布、Hub 接收，seq 1330 就能复现。新版按真实方向复核，`prefix-000023149/review.json` 没有该误报。
- 权威 gfr_a 的原始旧 trace 已能核验 h1 的执行态。完整同次 G/D 整窗仍需 gfr_b 等具名 `g_append.outcome_ref` 的原生哈希和执行后根，或同一 reader/position 的逐高原件。当前看到该短缺的最早 A/B 源位置是 seq 2053/2058。

## T11 定向臂

[专项 §5 第 169 行](../../milestones/RESUME专项测试规范.md#L169)规定的已授权输入是组件状态机验证。checker 在 `E2-t11-late-expired` 和 `E2-t11-expire-equality` 使用专门终点。保留真实 2/3 合约接纳、原始交易、日志配对、同位置 D cut 和 GFR 生命周期。等号臂另须把 `directed_authorization.raw_tx_sha256` 与 `request_sha256` 关联至实际交易字节和请求 FileRef。h68/b41 对齐后即过期，h67/b40 先 Assign 再执行有效的同键 Expire。低目标仍由独立回滚臂验证。E2 主线走原有自动治理与恢复整窗判据。

七项入口以 [RS06 定向输入](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06/positioned-followup.md)为准。X05/T14 的真实逐 reader 重开与材料阻断证明另按各自分项接收。
