# X02 批次进程停启接线

## RS01 的最小接入

在有真实子进程的 `LiveDelivery` 上安排以下受控事件。`first_height` 匹配持久活跃计划的首高，例如旧支 h2 或恢复批 h71。照常处理已有输出、提交单一 nonce 预留，并继续其他读者的具名投递。

```rust
live.arm_batcher_boundary(at, BatcherBoundaryTarget { phase, first_height })?;
let step = live.poll(poll_at, actual_terms)?;
let hit = live.batcher_boundary();
```

组包前、正文已写但 DA 未确认、DA 已确认和已签未发由正常 `poll` 产生。命中时 `step.intent` 为空，返回的 `Evidence` 和 `hit.evidence_ref` 指向同一份资料。对之后两个阶段，Hub 在真正释放已有 intent 后复用 `feedback(Enqueue(receipt))`，再把唯一 driver 的实际命令、应答和原始文件交给下游。

```rust
let hit = live.observe_batcher_l1_boundary(
    at, &command, &reply, &command_ref, &rpc_ref,
)?;
```

两个档案引用必须是同目录同编号的 `{:08}-command.json` 和 `{:08}-rpc.json`，命令文件含同一 `{command,reply}`，RPC 文件含该命令的原始交换。Submit 在原处理时刻、已成功发送原始 raw 的时点观察。Mine 在原处理时刻、B1 的批次对账 poll 前观察。归档和 app 回执可由已有 `SuiteL1` 处理继续分送。重放的 Ready 若无该命令实际 RPC，返回 `None`。收录证据使用实际块号、头时间、交易与日志索引。

命中后，依次调现有 `feedback` 与显式继续接口。每步的 `(delivered_tick_us, causal_wave, event_id)` 单调递增。

```rust
live.feedback(exit_at, BatchFeedback::BatcherRunning(false))?;
live.feedback(open_at, BatchFeedback::BatcherRunning(true))?;
let continued = live.resume_batcher_boundary(continue_at)?;
```

进程收据绑定原 PID、真实退出、重开 PID、身份、原持久目录及相等的 journal。下游暂停选中批次的准备、再次发 intent、对账和变动 journal 的能力采样。L1、DA、Certifier、D 与 GFR 仍按原输入推进。命中证据和继续证据分别保存当时的原始 journal 与两次进程回执。若边界尚未达到，Hub 继续分送并保留未命中，不能将配置写成已注入。

| `BatcherBoundaryPhase` | 实际到达条件 |
| --- | --- |
| `BeforeAssembly` | 根据具名当前 cursor 已确定并持久化合法的 GFR 范围和 terms，Batcher journal 尚无该活跃 job。 |
| `DaBytesWithoutReceipt` | 正常 DA I/O 已同步正文文件，签名收据还未发布，实际 `retrieve` 返回 WAIT，Batcher job 仍为 `Built`。这是 DA 发布事务未完成的边界。 |
| `DaDurable` | 正常读回验证匹配的 DA 收据与正文，子进程 job 为 `DaReady`，本轮尚未调用新批认证。 |
| `SignedUnsent` | 真实子进程完成签署并持久保存 raw、nonce、hash，尚无该 job 的 TxIntent 输出。 |
| `BroadcastBeforeReceipt` | 实际 `eth_sendRawTransaction` 的原始 RPC 返回同一 hash，已绑定当前队列和原 outbox，尚无已交付的收据。Hub 在原 Submit 后立即观察。 |
| `IncludedBeforeReconcile` | Mine 和原始 `eth_getTransactionReceipt` 显示该 job 成功收录，原始 BatchInbox 接纳位置和内容一致，子进程仍活着且 journal 无本地终态。 |

## RS05 与协调者的整机判定点

- B1 各臂从已确认 h1、含普通交易的 G[h2] 开始。结合每个受控事件的来源、两份进程回执、旁路推进，以及原 raw 的 nonce、hash、实际 receipt 和唯一接纳位置判定注入。独立查看首次本地 Accepted 在真实收录及这一次退出/重开之后。
- 在真实 b30 和 b31 两臂，双 D 读到完整截止前缀并执行普通 h2，观察段为零 RESUME、零 Force。b31 是窗口等号。b32 可以成功接纳迟批，双 D 保留此前按 b31 确定的仅存款 h2；从同一运行验证公开分歧和服务证据，随后恰好一次自动 RESUME、零 Force，以及合法换后缀和下一会话完成 h81。
- 恢复首批对照用 h70/b33 切面。实际 b60 和 b61 的 h71–h72 从同一父块执行；b61 是等号。b62 保留 b61 末已派生的 h71，仅在完整独立证据中判断新的分歧。已接纳而缺 DA 的读者在实际位置等待，不把它归为无批迟到。
- 旧六次退出、原交易及窗口对照由 RS03 `x02-fixture/sealed-history.json` 统一索引，独立复核见 `independent-verifier/x02/`。原 X05 与 T11 的资料和命令继续使用各自交接。

## 同候选实跑

工作树 `/home/jy/.codex/worktrees/91e2/megaroation_poc`，分支 `codex/resume-rs03`。
实测候选 `2e159c6789a96dceb121fc017e323c2fd80d85d6`，夹具二进制 SHA-256
`51ac3f4662b624a3f808f61c467857d6e4198b8e57363e226014255606b98a1c`。
RS03 产物目录的 `x02-fixture/fixture/README.md` 记录锁内构建、单 Anvil 串行运行和复核命令。
开发夹具首轮 Rust 借用编译失败保存在 `x02-fixture/build-2e159c6-r1/build.log`。
修复只在产物夹具，三个成功运行都使用 r2。

三条链分别从独立初态启动，每臂六次真实 Batcher 退出和同目录重开。原 h2 交易为
`0x1104bc7ae9987a04f1cfcc3cf0c8cc636c2fdca6c80bd1a29bd0c6f0b8208efc`，nonce 2。
各臂均有恰好一条该交易的成功接纳日志。

| 原始 Inbox 位置 | 父窗口判定 | 双 D 的 h2 |
| --- | --- | --- |
| `(30,0,0)` | 截止前 | 普通转账，origin b3，原生哈希 `415f7ed4bfcb7497d66bc45250e7cd36aa8eb0c5c7615b551df3bedf67886b6f` |
| `(31,0,0)` | 截止等号 | 普通转账，同一 origin 和哈希 |
| `(32,0,0)` | 晚一块 | 保留 b31 已确定的仅存款块，origin b4，原生哈希 `ee6873c9c57960f89561a903e78689d3b16eb38b08b670ebf367a9e75aa1abb0` |

每臂的 `composition-events.json` 绑定退出、重开、具名后续读取和 terminal。
DA 正文落盘边界保留 `Built` journal、完整已同步正文、缺失的签名收据，以及实际读取 WAIT。
原 Submit 的 RPC 在场。独立调用返回的缓存 Ready 缺原始 RPC，未命中。
各臂真实收录时旧子进程仍活着，随后在同一虚拟时刻的 wave 6 退出。
出块后 1.5 秒重开并继续，才投递该 Batcher 的具名原始收据并本地记账。

三份 `independent-verifier/x02/independent-live-2e159c6-b{30,31,32}.json` 独立复算
原始交易、RPC、接纳和 D 执行，也逐阶段核对原始 journal 的 SHA-256、Keccak 和 PID。
这些结果覆盖预设 G 输入下的组件 h2 与停启。DA 边界是完整正文落盘与签名收据发布之间；
物理写入半个文件、DA 自身进程退出属于其他运行边界。原生 B1 的调度、h2–h3 及时整批、
自动授权和 h81 终点，应使用上节的正式判定点。
