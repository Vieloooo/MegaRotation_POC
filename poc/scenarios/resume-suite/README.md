# RESUME 专项输入

当前输入绑定接口冻结决定 `14ee0fd71fb82bf1bf6d256780cebb4b4e93e91a`、RS01 类型 `6078652e6f44a7442894497990311e7d4aa5e33e` 和 RS05 独立预期 `051f1867ad92ead813f64b30ce45e0b4e54ab656`。以下命令从仓库根运行，依赖 Python 3.12 和 `jsonschema`。

```sh
python3 -B poc/scenarios/resume-suite/prepare_inputs.py --check
python3 -B poc/scenarios/resume-suite/inputs.py
python3 -B poc/scenarios/resume-suite/schedule.py
```

[语料索引](catalog.json)列出预先提交的 N28 E1/E2/E3a/E3b/P1/B1、变体和 N64。N28 的上游与批次层 profile 分别设置 12/30 秒过期，硬上限 160 虚拟秒、100 万事件，按用例提前结束的观察段单列。正恢复观察整个后续区间，由离线检查器沿实际目标验到 h′+11。N64 的日程由 seed 42/42/20261130 预生成，经 §6 全部边沿的字面值核对，同时停 E 和 B 的一笔批次保持原子。1800 秒冻结，1860 秒停止。N64 的 1000 万事件和 16 GiB 是预备限额，正式运行前根据短测实测确认。所有计划状态当前为 `PREPARED / NOT_RUN`。[专项规范](../../docs/milestones/RESUME专项测试规范.md)

两种 N28 与 N64 共用完整 h1–h2048 DEP 与 b0–b1024 原生头投影，绑定实际公共 configRef `f4152209ec3e5da897bb720c4d5e0d0103e703b5afb2d88f5a75ccb9c34190be`。原生 registry、config、genesis、DEP 及头投影取自已验收 Force 候选 `41d3ff20e098189b9aac6ee1aa8c92a225f441e4` 的 `fs05/live-41d3ff2/k1-001/runtime`，clock/workload 由 Force `--force-suite-export` 生成。头投影是固定仿真时间和原生 worker 输入。Anvil 区块、交易及日志由本次运行实际产生。恢复地区顺序在 [policy 材料](materials/policy-history.json) 中声明，初始 R0 与恢复 R2→R0→R1 单列。此材料的运行装载需 RS01/RS04 接线确认。

固定时钟只指定外部操作；真实收录、公开、水位、签署和待处理状态由候选决定。P1 在 h2 的持久 Queued、首次 Submitted 前匹配，过窗仍需原始未命中回执。E3b 的 100 ms 窗口已冻结，窗口仅产生一个空心跳需要证据。逐交易迟收、恢复首批 b60/b61/b62、精准崩溃点等由实际对象触发。[边界矩阵](boundary-matrix.json)对应 RS05 的 T01–T14/X01–X06，列出可加载场景和仍需的定向端口或命中证据。输入验收仅校验字节与来源绑定，真实命中和判定另记。

## 运行与封包

`prepare` 封存输入和来源摘要，`preflight` 另调用 RS01 原生 `--resume-suite-check` 并核对 receipt，`interface` 封存 RS01 合成事件并调用实际 RS05 CLI。三种入口均无需重任务锁，执行状态保持 `NOT_RUN`。每次使用数据盘上的全新目录。

```sh
RS06_DATA=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06
RS06_CASE=poc/scenarios/resume-suite/cases/P1.json
python3 -B poc/scenarios/resume-suite/run.py prepare --case "$RS06_CASE" --output "$RS06_DATA/p1-prepare-001"
python3 -B poc/scenarios/resume-suite/run.py interface --output "$RS06_DATA/interface-002"
python3 -B poc/scenarios/resume-suite/run.py preflight --case "$RS06_CASE" \
  --candidate "$(git rev-parse HEAD)" --binary "$RS01_BINARY" --binary-sha256 "$RS01_BINARY_SHA" \
  --output "$RS06_DATA/p1-preflight-001"
python3 -B -m unittest discover -s poc/scenarios/resume-suite -v
```

正式入口 `execute` 通过协调者提供的独立复核卡绑定已审查的集成 commit、可执行文件及 RS05。使用同一候选按 E2 → P1 → B1 联调，再完成五类 N28、边界和 E2 650 ms 对照。RS05 同修订短测通过、对照一致和资源校准齐备后，仍使用该命名候选执行 `resume-long-v2.json`。仿真进程持有全局 `/tmp/megaroation-poc-heavy.lock`，构建也使用这把锁。运行器在启动前核对证据盘空间，按墙钟上限或保留空间限额终止本次拥有的进程组，保留原始日志和最后完整输入前缀。运行中 `live.json` 分列墙钟和候选最近输出的 Hub 坐标，供协调者巡检。

```sh
python3 -B poc/scenarios/resume-suite/run.py execute --case "$RS06_CASE" \
  --candidate "$RS_SHA" --binary "$RS_BINARY" --binary-sha256 "$RS_BINARY_SHA" \
  --review-card "$RS_REVIEW" --review-card-sha256 "$RS_REVIEW_SHA" --wall-limit-s "$RS_WALL_LIMIT_S" \
  --output "$RS06_DATA/p1-formal-001"

python3 -B poc/verification/resume-suite/check.py --bundle "$RS_BUNDLE" \
  --manifest-sha256 "$RS_MANIFEST_SHA" --report "$RS_NEW_REPORT"
```

RS05 默认 case 模式。封包完成状态取实际提交的停止点和证据，RS05 的 PASS、FAIL、INCONCLUSIVE 由独立报告给出。原生 Final 检查需要复核卡所绑定的 `final_helper`，直接重放时按 RS05 CLI 补传 `--final-helper` 与 `--final-helper-sha256`。[RS05 接口](../../verification/resume-suite/checker.md)

E2 和 N64 的暂停臂在相同命令上增加 `--paired-manifest "$BASE/manifest.json" --paired-manifest-sha256 "$BASE_SHA"` 并换新目录。暂停位置是首个 controlled Grant 之前，时长 650 ms。比较检查提交、二进制、精确 Scenario 字节、种子、逻辑 run ID、实际暂停回执、路径无关的虚拟事件和原始对象摘要，以及 frame、控制、批次、G、D 和故障回执的规范流。N64 另核冻结前缀。缺项返回 INCONCLUSIVE。

```sh
python3 -B poc/scenarios/resume-suite/run.py pair \
  --baseline "$BASE/manifest.json" --baseline-sha256 "$BASE_SHA" \
  --paused "$PAUSED/manifest.json" --paused-sha256 "$PAUSED_SHA" --report "$RS_PAIR_REPORT"
```

[运行卡、候选适配与缺项](../../docs/resume-suite/rs06/integration.md)
