# RS06 E2 与 N64 的 650 ms 配对

## RS01 的接线点

沿用 Force `hub.rs::grant_with_install` 的 `next_step == 0` 原入口。选择首个受控 Grant 的 worker 和配置之后、分配步号与事件号并写帧之前，从实际绑定 invocation 调用：

```rust
Capture::begin_grant_pause(&self, invocation: &FileRef, tick_us: u64,
                           prior_step: u64, pid: u32) -> PortResult<Option<GrantPause>>
GrantPause::duration(&self) -> Duration
GrantPause::finish(self, tick_us: u64, prior_step: u64) -> PortResult<PausedGrant>
Capture::record_grant_pause(&mut self, paused: PausedGrant,
                            grant_ref: &FileRef) -> PortResult<FileRef>
```

`None` 对应基准臂。有配置时由 RS01 在同一 Force 分支执行一次 `tokio::time::sleep(pause.duration()).await`，立即用实际前沿调用 `finish`。它读取单调壁钟，要求实际至少 650,000 µs，虚拟 tick 和首步分配前的计数保持不变。RS01 正常提交该 Grant 后，将它的原始 protobuf FileRef 交给 `record_grant_pause`。采集器通过现有 native codec 验证 run ID、worker、Grant hash、tick 和逻辑步 1，记录实际 event ID。回执单列 `runtime/wall-pause-receipt.json`，最终索引由 `Capture::finalize` 自动绑定。Runner 再用首条已提交 `native_grant` 的原始引用及事件坐标匹配。新 Hub 接线仍由 RS01 持有。

## 六条规范流的实际来源

采集端已经提供的原生六流 FileRef 可直接沿用。缺少某一条时，runner 只从实际封存的记录导出以下内容。

| 流 | 原始来源 |
|---|---|
| `frames` | Force 同格式的原始 `runtime/frames.bin`。包中须同时有已提交的 `native_grant` 和 `native_ack`。 |
| `controls` | 已提交 `control_*`、`governance_release`、`l1_reconcile`，及 `l1_transaction` 中原始 lane=governance 的收录、失败和最终化记录。 |
| `batches` | 已提交 `batch_*`、`inbox_*`，及 `l1_transaction` 中原始 lane=batch 的记录。 |
| `g_rows` | 已提交 `g_append`、`g_replace`、`gfr_resume`、`g_commit`，按实际 seq 和具名读者保留。 |
| `d_rows` | D A/B 的已提交 `d_snapshot`，保留各读者原始前缀及执行结果引用。 |
| `fault_receipts` | 原始 FaultReceipt JSONL，保留每条提交、重投、未中和拒绝观察。 |

规范化仅把三个 EventRecord FileRef 或三个 FaultReceipt FileRef 投影为已重验的内容 SHA-256。逻辑 PID、virtual/reader/public 时刻、交易位置、原始 protobuf/交易/前缀内容均保留。Runner 和 RS05 仍比较整个具名 EventRecord 流。N64 另比较实际冻结前缀的原始 FileRef。壁钟回执、过程 PID 诊断与磁盘统计单列。如果缺某类真实记录或只有单个 D 读者，pair 报所缺流。
