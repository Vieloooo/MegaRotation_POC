# B1 整机迟批与控制顺序交接

复核对象为 RS06 `formal-b813a51-B1-20261129T222200541033690Z-001`，运行候选
`b813a511c86530e03d7a4b56f7b8f3a9f4eeabd2`。结论取该运行已归档的原始记录，时间为虚拟秒。

## 判定

旧工作清账缺少一项语义。B1 输入只有 Batcher 的退出与重开，尚未声明 §4 中的旧工作放行规则。整机接线在 h1 本地对账刚完成、h2–h3 尚未开始组包时，使用真实空队列给治理生成了可签证据。三个 signer 都看到了各自的 b31 和同一组真实 probe。证据证明未来两槽的通用提交容量有界，无法证明指定迟批已经收录和清账。代码将这两种事实用于同一个可签判据。事件顺序决定可重复的 nonce 抢先，属于接线与证据范围缺口。没有发现 probe 造假、具名 signer 错读 b32 或 Batcher 重开丢失现存工作。

## 可重建的因果顺序

| 虚拟时刻 | 原始证据与事实 |
| --- | --- |
| 13.520000 | `rs03/batcher-process/9dfb6c94…86e21.json` 记录 PID 2124872 实际退出。h1 早已真实接纳于 `(6,0,0)`，但子进程仍只持有 nonce 1 原 raw，terminal 为空。h2–h3 尚无 job。 |
| 63.500000、63.510000 | 双 D 读完 b31。D[h2] 仅存款，实际 origin b4，原生哈希 `1a5522703ec067b7e8bd6b065b038392537d6411d337b138c381c766080b6a4d`。对应公开 G[h2] 普通块哈希 `357139b9015271aa9dae64492bb1e09e144c35c333af12c397987bea979ae2b7`。 |
| 63.600000 | `rs03/batcher-process/cdb76ae1…8f06.json`、事件 96296，真实 PID 2151432 按同一身份、部署域和 `delivery/batcher` 重开。进程收据中的 journal Keccak 为 `38dcf766d13a9a8fbb962f489d55d411d6f63198cfd2ebf40d1868583d3b5a54`，与退出时一致，仍只有未本地记账的 h1。 |
| 63.600001 | `rs03/live-capability-sample/ebbc492c…f4a.json`，已重开但旧 h1 未对账，返回 `capability sample still awaits reconciliation`。三 signer 分别于 63.600002、63.610002、63.620002 收到该 WAIT。 |
| 63.650000 | 首个重开后执行的 BatchPoll 只做 h1 对账，`rs03/batch-terminal/d6186246…69d2.json`、事件 96435 记为 `Accepted`。该 poll 清除 h1 的 active plan、outbox 和 nonce 1 预留后返回。 |
| 63.650001 | capability revision 触发立即重采。样本 `29f8ffb8…8a07` 和 pending `6376a3e5…f465` 见下节。此刻没有 h2–h3 持久计划，下一批 poll 要到 63.750000。 |
| 63.650002、63.660002、63.670002 | signer0/1/2 分别消费 b31 样本，事件流 seq 57870、57876、57882。首次 eligible 为 63.650003、63.660003、63.670003。signer0 在 63.660003 签，signer1 在 63.670003 签，分别为 seq 57881、57887。signer2 在本次原始释放中无签名。 |
| 63.680003 | 两份签名用原 b31 材料重验，seq 57888–57891。`runtime/l1/00001274-command.json` 的 Submit 使用 nonce 2，交易 `0x97aab861e85de30ed26d975e459dcff91a165941fb628869304114f2df232ec5`，目标 h68、签署 origin b32，queue 序号 2。 |
| 63.750000 | Batcher、Certifier 各读当前 h1 cursor 后，真实旧 h2–h3 第一次组包、认证、签署并发出。`runtime/l1/00001276-command.json` 使用 nonce 3，交易 `0x84139cd4b44f13dce1b2f456dee0695707208b8905a13f6309dc7ebc0df63156`，queue 序号 3，seq 57963。 |
| 64.000000 | `runtime/l1/00001278-{command,rpc}.json` 的真实 b32 包含两笔。nonce 2 在 tx0 成功，`CursorSet (32,0,0)` 和 `ResumeRecorded (32,0,1)` 将 h1 改为 h68，实际 origin b32、act74。nonce 3 在 tx1 状态 0、零日志，b32 无旧 h2–h3 `CursorAdvanced`。按两个合法 input 的 prev 与顺序可推断旧 cursor 被抢先替换，收据未提供 revert selector。 |
| 65.500000–65.550000 | signer0/1/2 分别于 65.500000、65.510000、65.520000 读到自己的 b32，内容是成功控制及零成功批次接纳。Batcher 是 65.500000 收到 b32，65.550000 对 nonce 3 的同一原件写入 `Reverted`。见 `rs03/batch-terminal/b4bbacb3…d0e.json`。 |

旧批次 job 为 `1d77e7c1ee8f12f3dacc95d4f9d4b7b66e6e325dda619872823cd782ab734ea4`。
`delivery/jobs/<job>/job.json`、相邻 `batcher-cursor.json`、`certifier-cursor.json` 和 `raw.bin`
绑定 prev h1、写位置 `(6,0,0)`、h2/h3 的实际 origin b3/b4，各执行一笔普通交易，原 GFR
位置为 `00010000000003c8eee004000000000000010b`。该位置是组包时选择的已提交投影，
行的原始 G 接纳位置留在该投影的材料中。重开没有一个现存 h2 raw 可从磁盘取回。
“原迟批”在本臂指原 h1 cursor 上从原 G 提交选中的第一段。nonce 2 或 3 由实际释放先后决定。

## 样本的真实范围

`rs03/live-capability-sample/29f8ffb8fed6aeb755a87e1b0be4e641d4edb07c0c209f958c2b12fa56468a07.json`
递归引用如下原件。

- `pending_jobs_ref` 到 `6376a3e5…f465`。其 durable state 为 `plan:null`、
  `all_accounted:true`、唯一的 h1 `Accepted`。Batcher read 和 Certifier read 分别从命令
  1257、1265 读取 b31 独立确认前沿。最新被证明已完成的接纳是原 h1 `(6,0,0)`。
- Batcher probe `c066a4a1…3a43` 在真实新 PID 上复查 h1 的 nonce 1 及记账终态。Certifier probe
  `5e11d070…3b70` 复查自己的 h1 attestation。DA probe `af25ccd1…e8b4` 真实新写并读回自身挑战，
  命令 1543011、1543013。三项均未认证 h2–h3 已完成。
- driver queue `429c55d3…5ea9`、原始 source `2db3c755…5bae` 报 releases=[]、next_nonce=2，
  L1 头 b31，预计 `[64,66]`，覆盖到 b33。`18e0ef87…e466` 是第一可写槽 b32 的证据。此时确实
  无已发未读的批交易，已经提交的 G 为活跃 h53，原投影引用 `a3090da1…d3dc`。
- `bound_work` 对现有 journal 与 driver 已释放 suffix 的核对成立。容量上界为
  `1 + 2 × (33−31) = 5`。这是“从现在到 b33 最多还能提交的高度”口径。没有一项覆盖
  “恢复后该放行的 FIFO 首段”及其终态。以该证据通过现行 RS04 资格后，`[64,66]` 得 h68。

源代码对应 b813a51 的 `downstream/mod.rs:756` 和 `:800`（对账成功后结束此轮 poll）、
`hub.rs:3903`、`:5741`、`:6039`（终态触发 +1µs 治理重采，批 poll 周期 100ms）、
`l1.rs:340`、`:485`（driver 只归集已释放 nonce，且 Batch/Governance 分 lane）、
`downstream/capability.rs:732`（容量口径）及 `governance/policy.rs:633`（要求有限上界）。
即使让下一个批 poll 立即执行，仅靠优先顺序仍允许在原迟批已 broadcast、尚未 finalized 时
得到通用有限上界。还需把指定旧工作的完成条件做成可验证输入。

## 最小接线修复

1. **RS06 声明放行范围，RS01 保存外部语义。** 在故障输入中显式授权“对该旧 cursor 的首个
   合法 FIFO 范围只发一次，其余旧工作只处理已释放原件”。用既有受控故障/释放入口绑定该授权，
   配合 Batcher 重开事件安装范围。不得按 case 名或虚拟时刻修改 signer 资格。该输入是工作
   的放行上限和对账义务，公开档案应包含控制输入、绑定游标及作用域变更。
2. **RS03 把工作义务与普通容量分开。** 在 `LiveDelivery` 下的 `BatchPort` 安装可持久核查的
   drain scope。绑定当时具名 `CurrentCursor` 的身份和写位置、原 G 分支；当前 cursor 的旧
   terminal 处理完成后，用既有 `CommittedGSource::next_range` 和 `prepare_until` 选择一次，
   保存实际 G 位置、首末高、job、nonce、hash 及开始来源。从范围安装到 plan 建好之间也必须
   对外为待核账。样本仍可分送真实服务 probe，`pending_advance_bound/through_block` 则保持无值，
   原始 evidence 说明是未选定、未释放、收据未达或未核账。只出现已签 raw、Submit Ready、
   Mine 普通应答或 driver 空队列，都无法满足具名 finalized 的完成条件。
3. **RS01 复用唯一 driver 和 nonce。** 重开后的受控批 poll 先消化原 h1 终态，随后可以安排一个
   后续因果波次尽快走正常 plan / reserve / intent / Ack。将 `reserved_terms` 照常镜像到唯一
   L1 driver。原迟批释放后保持同一 job/hash/nonce，仅按原件对账。禁止再为该旧分支选新范围，
   照常汇总已经释放的其他旧交易。不要把一次已发当成解除 scope。后续普通新区工作只在真实
   新 cursor 与配对 Resume 已由对应 GFR/D 应用后开放，复用现有 cut/source 守卫。
4. **完成条件跟实际前缀走。** 原迟批收据必须出现在完整的 Batcher 和 Certifier 具名 L1 前缀中，
   子进程完成原 hash/nonce 对账，整个已放行旧工作范围有原始终态。`sample_capabilities` 绑定
   该 closure、driver nonce/预算和这一实际 block/hash，再经原 `deliver_capabilities` 分送。
   每个 signer 用自己的同一完整前缀。b31、缺一读者、释放未知或旧样本均 WAIT。真实回滚可作为
   已完成账目事实归档，仍判该 B1 正臂失败。普通无 scope 的 E2 继续使用原通用容量算法。

该方案可先以 RS03 `arm_old_batch_drain(at, authorization_ref)` 挂接，保持现有 `poll`、
`feedback` 和 `deliver_capabilities` 签名。待核账条件只进入已有 `pending_jobs_ref` 及 missing
字段，RS04 用已有 finite-bound 守卫。Hub/driver 与输入格式由其原作者落地。本交接提交是
源和原件诊断以及可实现的接口方案。

## 正确 b32 与 D 回退的验收

- 在一条独立正式 B1 中，原 [h2,h3] 先用 nonce 2 发出，以 b32 原始成功收据、唯一匹配的
  `CursorAdvanced`、原 job/hash/raw、prev `(6,0,0)` 和新的 h3 cursor 为准。此前的 b31
  capability 仍可证明服务正常，各 signer 不得拥有包含已清账的有效上界，控制尚未签发。
- D_A/D_B 分别打开具名 b31 与 b32 原始前缀和实际 DA。归档两者 b31 已定的 h2 native hash、
  origin b4、执行后根和仅存款原因，确认 b32 成功收录及 DA 到达后该 h2 逐字节不变；同步归档
  不同的原 G[h2] 哈希和其中普通交易。若旧哈希日志还缺 DA，保留该读者的真实 WAIT。
- 等具名 b32 收据和终态对得上，重新算 `[66,68]`，`[68+12,66+15−1]=[80,80]`，期望 h70、
  签署 origin b33。核对最早两位 signer 真实齐证时刻和实际释放，不预填 65.531。预期 b33
  成功控制、0 Force，实测切面与合法 G 换后缀后验证首普通块及下一次 regular 的 h81。
- 保持及时、等号、迟到独立臂。已有 RS03 X02 三臂验证 b30/b31 普通 h2、b32 真实接受但
  保留 b31 h2，同一 nonce 2。这是组件对照。整机另核对及时 [h2,h3] 及零控制，并保留
  已接纳缺 DA 的原位 WAIT 对照。旧多组原件索引为 RS03 `x02-fixture/matrix-summary.json`，
  管线只到迟批收录的旧正式探针为 RS01 `checkpoint-34560b3/verification.json`。
