# RS06 真实证据归档切片

代码基点为协调者指定的 `d04b6c551559c39c84044b75562d11ccbcd3843d`。RS01 的原生输入约定来自 `369ef1a28dc898c6599580500a39779fb50c990b`，实跑 E2 的入口与原始输出来自 `787a99f0ada0ff9744c4c3d79296ceafd924c276`。协调者后续在 `f78c0fc4728b6fe9bf5d0ffc5ceca570c5576fbd` 合入该 upstream 路径。本次切片保留指定代码基点。

## 归档及独立重放

数据根为 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06`。新封包保留每份原始文件的路径、大小与 SHA-256。Frame 索引引用整份原始 tape，明示 protobuf 载荷 offset、length、SHA、原 trace 行与事件号。每个 PID 的 root-step/head 使用 RS05 接受的 FileRef。`recorded-positions.jsonl` 保存原始 trace 行及其定位，RS03 的 `recorded-l1-reads.jsonl` 保存原始 driver 回复指针、读者、块高、命令号和 driver 参考时刻。工具保留源路径与实际启动路径。原始 N4 切面与 RS03 签署、原始 RPC、DA、逐读者来源索引和独立报告均随包封存。

| 包 | 实际证据 | Manifest SHA-256 |
|---|---|---|
| `capture-E2-002` | 5,782 帧，5 对持久 root-step/head。24.501 虚拟秒 G 公开 HALT 在 h1，25.500 秒结束 upstream 探针。 | `bf954a670e5318d550df24f3cea6acad06443abdf5a6095ecaa2a347ace4f9c4` |
| `capture-N4-002` | 21,722 帧，15 对 root-step/head，具名 A/B 切面原文，N4 预设探针在 41.073 秒完成至 h31。 | `fb5be4d52ea89687cab2a54d7fa3b5d1a2b399781d1f04f6ace0c1d9ce10a42d` |
| `capture-early-dfb967-1-002` | 240 条具名 L1 块回复。同一原交易早收于 b33，RS03 独立 D 实证至 h81。 | `611e90e26d91f21f9666976644eccd60c41c92dda3c564fedbb6c0af5b4e689a` |
| `capture-late-dfb967-2-002` | 240 条具名 L1 块回复。同一原交易晚收于 b34，RS03 独立 D 实证至 h81。 | `6c2d2f1bd79c9de0f2b7e3f3a4e6b0bccf050a4d44eb33f125ef5404ed01b2b6` |

RS05 对 E2 实包返回 `INCONCLUSIVE [truncated]`，首缺项是 `intake/events`。缺具名 v1 EventRecord 时 `events` 和正式 `last_tick_us` 留空，探针的 stop、原始虚拟时刻和公开位置单列。N4 与 RS03 的源 profile、Authority 模式及观测范围随原样存档。RS03 使用旧单签 Authority，ABI 在 `legacy_authority_artifact`，无同次运行的正式 v1 Scenario，因此保留此前的组件 verdict。

```sh
RS06_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130
RS06_DATA="$RS06_JOB/rs06"
RS06_E2="$RS06_DATA/capture-E2-002"
python3 -B poc/verification/resume-suite/check.py \
  --bundle "$RS06_E2" --manifest-sha256 bf954a670e5318d550df24f3cea6acad06443abdf5a6095ecaa2a347ace4f9c4 \
  --report "$RS06_DATA/e2-rs05-recheck.json"
```

## E2 最小开发命令

下列命令使用 RS01 `787a99f` 的固定归档二进制及实际工具摘要。运行器调用 `--resume-suite-upstream-probe`，复用既有 Hub 调度并独占同一重任务锁。原始 E2 切片耗时约 89 秒，封存源文件约 53 MiB。加上约 45 MiB 的固定二进制及索引，预计每次约 100–120 MiB。开发命令的墙钟上限为 180 秒，启动前按 N28 profile 检查至少 1 GiB 数据盘余量。历史 N4 探针用时约 299 秒。本次离线归档每包约 1.3–5.1 秒、35–39 MiB RSS。

```sh
RS06_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130
RS06_DATA="$RS06_JOB/rs06"
python3 -B poc/scenarios/resume-suite/run.py develop \
  --case poc/scenarios/resume-suite/cases/E2.json \
  --candidate 787a99f0ada0ff9744c4c3d79296ceafd924c276 \
  --binary "$RS06_DATA/native-preflight-with-projection-002/inputs/bin/m1-smoke" \
  --binary-sha256 4213f8dc4284321df0f53a6636c6d6020953bd6e4d239ff9674173302eba2c0b \
  --runtime-tools "$RS06_DATA/e2-dev-tools-787a99f.json" \
  --runtime-tools-sha256 09f6d5e7f6c85126c09c56d51ada2c99c45bd275ffc4ed2d4c321e6340009c21 \
  --wall-limit-s 180 --output "$RS06_DATA/e2-dev-next"
```

`native-preflight` 使用同一归档二进制完成原生材料检查。两臂均返回 `NATIVE_INPUT_BOUND`，含投影 `2b3acbb0ee50ca1fa57c00dd48a0c53882d5693b0190d443d02c63cec13eb693`，省略投影 `a2788aac88161d3ab328fff1491ed5f1b03569dee56bb5cbd463c38fdd0bb7aa`。开发启动预演 `e2-dev-003` 检出共享 target 的二进制在准备期间改变，`e2-dev-004` 使用固定副本完成工具和 invocation 绑定，遇共享重任务锁占用以退出码 3 停在 `NOT_RUN`。

`run.py --formal` 是正式 `execute` 的同义入口。两种命令保留复核卡门槛。启动记录提供经 SHA 绑定的原生 genesis、可选投影、实际工具路径以及同一组工具 SHA。Rust 按原生 config 重验 genesis、根和可选 JSON 等价性。Runner 核对 launch 路径及工具文件 SHA，Authority 以同字节封存在符合 Rust 规定布局的路径，Python、脚本、Anvil 使用逐一验证的实际路径。

## 交 RS01 和 RS05 的剩余运行字段

- RS01 Hub 提供原生 v1 EventRecord 行及实际 producer/recipient、虚拟送达和因果波、tie rank、公共与 L1 位置、Clock lease、原始对象及已提交 Ack 引用。原始 frame tape 的可定位字节已经有索引，具名 GFR/治理/D 交付仍需 Hub 记录。
- RS01 运行终点提供完整 `runtime/capture.json`，含实际停止原因、已排空到的 tick、末端具名位置、正式故障回执，以及适用时的冻结前缀与 650 ms 暂停回执。upstream probe 独立保留已有停点。
- RS05 可从 manifest 读取原生 root-step/head 与 ABI/genesis。原生 Final helper 所需的 Force package registry/config 投影、H3RS 与其真实 committed Ack 的交付关联还需提供。RS03 全局 RPC 和组件逐读者读回的 driver 时刻已索引，D 的正式实收仍等同次 Hub 的 L1/DA/切面绑定。
