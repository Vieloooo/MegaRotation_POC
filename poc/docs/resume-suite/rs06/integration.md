# RS06 正式运行接线

输入起点为 `afcb41ad68ef38ce88122904c9258cbba021471e`，首次交付 `0d40addc615d6b06dcbb81b37d37223f5b04f79e`。RS06 复用 Force 的归档、严格 JSON、候选摘要和固定工作负载，单重锁路径与 Force、RS01–05 共用。运行数据留在源 checkout 的专属 `.build/commander-jobs/resume-suite-20261130/rs06`。源 main 的已跟踪文件和其他 owner 的文件由协调者集成。

## 运行卡

`--review-card` 和 `--review-card-sha256` 来自协调者。JSON 的 `status` 为 `VERIFIED`，`candidate_commit` 为全量 Git SHA，`m1_smoke_sha256` 为正式二进制 SHA-256。`checker_sha256` 使用 RS05 报告的同一 Python 源文件指纹。`runtime_capture_v1` 表示该候选已接通下述归档协议。`verified_adapters` 逐项登记语料的 `required_adapters`。`runtime_tools` 可按 `RESUME_SUITE_*` 或 `FORCE_SUITE_*` 的环境变量名绑定本地依赖文件，各项含绝对 `path` 和 `sha256`。原生 Final 助手的独立 `final_helper` 绑定使用相同两个字段。

N64 卡加入 `short_acceptance`，按 case ID 列每份已通过的 N28 包和报告，分别写 `manifest`、`manifest_sha256`、`report`、`report_sha256`。E2 的暂停包和独立报告用同样字段放入 `e2_pause`。主要短测以及实际 Hub 边界需要同 revision、同二进制、同 RS05 指纹的端到端 PASS。T11 需要各具名 N28 状态机臂的组件层 PASS，绑定其各自 producer 与相同 RS05 指纹。P1 单独路径延迟和 Certifier 替代臂可以提交对应的具名组件 PASS。运行器会对照 E2 实际暂停回执和完整规范流。`long_resource_calibration.short_case` 指向实测端到端短包，`projections` 包含 `estimated_events`、`estimated_evidence_bytes`、`free_floor_bytes` 与 `host_wall_limit_s`。现有输入的 N64 上限是 1000 万事件与 16 GiB，预留空间另计。

## 运行端发给封包器的字段

启动命令为 `m1-smoke --resume-suite --scenario cases/CASE.json --input-root ATTEMPT --output ATTEMPT/runtime`。材料按相对 `ATTEMPT` 的 v1 FileRef 保持原始路径和摘要。`RESUME_SUITE_INVOCATION` 指向归档的启动记录，含 run ID、绑定好的材料、可选壁钟暂停和 [定向端口计划](../../../scenarios/resume-suite/port-plan.json)。定向计划以现场事件选择输入对象，实际未命中也须留回执。RS01 继续独占 Hub、协议和 L1 driver。

建议冻结的 `runtime/capture.json` 字段由 RS06 输入端验证。所有 FileRef 都相对 ATTEMPT，字节保持原样。运行端需记录实际落地位置。

| 字段 | 原始来源 |
|---|---|
| `schema_version=1, run_id, termination, stop_reason, last_tick_us` | Hub 确认提交的逻辑身份、停止原因和已排空到的 tick。有限观察到达终点为 `complete`，预算/限时为 `truncated`，基础设施异常为 `infrastructure_error`。 |
| `events` | v1 EventRecord JSONL，默认 `runtime/events.jsonl`。每条 raw/Ack/outcome 保持原始代码路径、实际读者 delivery、公共键、原生 Position 和本地 Clock。原始 PELG、H3RS、Grant/Ack、签署、RPC 区块/完整交易/日志、DA bytes、切面、旧/新 G 与逐读者 D 留独立对象。 |
| `fault_receipts`, `last_public_positions`, `frozen_prefix` | v1 FaultReceipt JSONL 含命中、未命中和实际 resolved tick。runner 另外生成 `fault-timing.json`，分列预期和实际。终点记录各 reader 最后公开位置；N64 保存 1800 秒 p*、分支及哈希，1860 秒双 D 读者的实际覆盖由 RS05 验。 |
| `final_inputs`, `native_roots`, `derivation_inputs` | 透传 RS05 checker.md 的原始 FileRef，包括独立 Final 验证使用的配置、各 PID root-step/head、实际委员会编译产物和原始 ExecutionAnchor。 |
| `wall_pause_receipt`, `pair_streams` | 暂停回执写逻辑 run_id、grant_boundary、duration_us、单调墙钟 elapsed_us。规范流键为 frames、controls、batches、g_rows、d_rows、fault_receipts，其内容保留协议坐标和原始证据指纹。墙钟、OS PID 和绝对目录单独归档。 |

缺少最终索引时 envelope 从已存在的原始 JSONL 封存可读前缀。半行、完整原始文件及失败进程输出会保留。RS05 另给经独立验证的坐标。退出 0 本身不授予完成状态。

## 当前具体缺项

- RS01 的 `2c93b79` 已接 native probe、L1 driver 和公开重放入口，正式 `--resume-suite` 及运行索引尚未交付。本分支的材料满足冻结 v1 文件绑定。该 RS01 装载函数读取 `public_config` JSON `{config,genesis}`，RS05 当前从同一 FileRef 解码 canonical binary。共同 configRef 为 `f4152209ec3e5da897bb720c4d5e0d0103e703b5afb2d88f5a75ccb9c34190be`。RS06 封存原始 config、原始 ExecutionAnchor 及同来源的 [JSON 投影](../../../scenarios/resume-suite/materials/public-config.projection.json)。协调意见待冻结，改动由 RS01/RS05 各自持有。
- E3b 的单空心跳、实际交易延后一块、恢复首批 b60/b61/b62、精确崩溃与部分材料按 [边界矩阵](../../../scenarios/resume-suite/boundary-matrix.json) 逐项等待运行或定向重放。计划只约束外部交付。
- RS05 当前 case checker 在 `suite/required-terminal` 明确报告缺项，完整资格、真实命中、整窗和长跑判断尚待实际包。当前接口 PASS 属于合成封套与公共顺序，所有正式 N28/N64 均为 NOT_RUN。
