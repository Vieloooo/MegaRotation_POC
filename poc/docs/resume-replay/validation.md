# RESUME 封存回放交付与验收

下述初版验收记录的 checkout 基线为 `e918ead18cd8567ba539aa0bd5ecfaf8ae4d99d7`，验收时源码尚未提交；这些历史产物与运行结果不因后续源码提交而改变。入口复用 `poc/web/index.html`，新增 `poc/web/resume-replay.html` 相对符号链接。浏览器可直接打开，也可沿原来的 `poc/web` HTTP 根入口访问。跨机器复制时，需复制链接指向的 HTML 内容和来源清单；原件链接仍指向归档所在机器。[回放入口](../../web/index.html) · [导出与定向检查](../../verification/resume-replay/README.md)

## 固定候选

输出目录：`.build/commander-jobs/resume-replay-20261130/`。`index.html` 为 24,435,830 字节，SHA-256 为 `2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1`；`provenance.json` 为 41,219,133 字节，SHA-256 为 `d59956f0fa59725ca512cc5546188b918f95c387ff5b7c965e4f51354df4a58c`。清单固定 12 个导出器、读取器、播放器与来源目录文件的 SHA 和字节数。集成核对记录在输出目录的 `lead/integrated-candidate.json`。

15 个可选运行是 14 个用例和 E2 暂停臂。每项 manifest、原始来源、独立报告和限制见[来源真值表](independent-expectations.md)。每项的 `PASS` 来自其已封存报告，本次工作只验证回放投影。E2 两臂共享 run_id，按不同 manifest SHA 绑定各自报告；六条归一化流 MATCH 与两份不同的原始 runtime trace 摘要分别保留。

## 已执行检查

所有命令从仓库根运行，均未重跑仿真。

```sh
python3 -B poc/verification/resume-replay/export_replay.py
python3 -B -m unittest discover -s poc/verification/resume-replay -p 'test_*.py'
node poc/verification/resume-replay/test_replay.js .build/commander-jobs/resume-replay-20261130/index.html
node poc/verification/force-suite/replay/test_trace_input.js
```

全量导出 15/15，首次完整功能包耗时 142.72 秒，峰值 RSS 282,224 KiB。来源标签修正后的最终重导耗时 134.94 秒，15 个压缩数据片段逐字节不变。Python 6/6、Node 15 个运行与原 trace 导入/逆序拒绝、Force 通用导入回归均通过。Node 15 案检查耗时 5.24 秒，峰值 RSS 715,824 KiB。`git diff --check` 通过。

独立核对为 `PASS_WITH_LIMITS`，无阻断项。覆盖 15 个 gzip、15 对 manifest/首独立报告、30 个原事件文件的全摘要、486 条双主流精确原始行坐标和 26 条边界流全行，共 512 条。16 项归档负例及 3 项导入负例均按预期拒绝，含报告错配、真实 E2 两臂报告交换、源字节篡改、越界链接、重复 seq、tick 倒序、缺失时间，以及次级报告和可点原件绑定。真实 E2 单文件导入载入 54,147 项，HALT、切面、激活、终点的原 seq/tick/字节位置一致，保持未提供独立判定。[独立复核](independent-review.md)

输出保留 1,024,806 条 runtime 行的坐标，从 839,378 条位置日志原行中投影 3,435 条关键行。b61 浏览器投影片段 3,283,343 字节，原运行日志 189,785 行、位置日志 140,627 行。

## 浏览器验收

最终结论为 `PASS_BROWSER_PRESENTATION`。Firefox 161.0 / geckodriver 0.37.1 在只有 loopback 且无 IPv4/IPv6 外部路由的独立网络环境运行。采用同一最终 HTML 摘要；12 个源码指纹和两份产物摘要在两会话前后均一致。汇总记录为 [`tester/browser-acceptance.json`](../../../.build/commander-jobs/resume-replay-20261130/tester/browser-acceptance.json)，SHA-256 `bc8d7a532bd8f749d60bb5b13e6bfeb1cc702dc55ecb4a116fcd3c4a4445aebb`，含精确重放命令、逐项结果、截图摘要、环境和资源测量。

- `final-003`：15/15 场景切换及各自 manifest/报告、封存标签、时间轴实际点选/原 seq/关键事件、E2 同 tick 前缀及回退、双 G/双 D 原生哈希和执行后根、第四人 h69/h70、b61 原样暂扣与放行、播放中切换/导入清除旧定时器均通过。
- 同会话由当前源码重新导出 Force 页面，K1–K4、K2 暂停与配对、通用空入口、压缩数据篡改拒绝、旧 M4/M5 和 `poc/web` HTTP 根的 symlink 入口均通过。两个 HTTP 页面返回 200。
- `final-004`：真实 E2 原始 38,189,528 字节、54,147 行导入，通过四个关键 seq/kind/tick/字节定位、本地导入标签、无独立结论、时间轴无障碍标签、重复 seq 和 tick 倒序拒绝。

汇总结论使用 `final-003` 的通过组和 `final-004` 的原始导入组。`final-003/result.json` 保留原导入探针 FAIL：它误要求时间轴的 `innerText` 含原生标签，实际标签在 `aria-label/title`；修正探针后只重跑相应组。`final-001` 的过严压缩桶/导入等待探针和 `final-002` 的 SIGTERM partial 均原样保留，不计为产品失败，也不声称这些历史记录为全项通过。

最终完整矩阵会话耗时 75.333 秒，初次首场景 mount 279.5 ms；b61 两次切换 3.104 / 1.483 秒。原始导入复验会话 9.356 秒，文件导入 3.328 秒。两会话的浏览器进程组合计 RSS 采样峰值为 2,365,168 / 1,451,324 KiB，包含共享页重复统计，不能当作单页独占内存或 b61 单案占用。

应用 JavaScript 异常、控制台错误、页面 fetch 失败、外部页面请求及残留任务进程均为 0。HTTP 下 Firefox 自动请求 favicon 触发一条 CSP 诊断，独立列示，不归入应用异常。时间轴值来自封存的虚拟/公共/本地时间；上述秒数仅是本机浏览器墙钟耗时，不是协议延迟。

重放命令在汇总记录的 `replay_commands` 中。以下命令使用同一已准备环境，结果目录须选择新目录；末尾可加 `resume_raw_import` 只复验原始导入：

```sh
REPLAY_JOB=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-replay-20261130
"$REPLAY_JOB/tester/run-browser.sh" resume-replay-v1@e918ead-2f7e2fd7 \
  2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1 \
  "$REPLAY_JOB/index.html" \
  "$REPLAY_JOB/tester/force-export-001/current-force.html" \
  "$REPLAY_JOB/tester/force-export-001/current-force-generic.html" \
  "$REPLAY_JOB/tester/recheck-new" loopback-only
```

便携源检查使用 Python 3.12.8、Node v22.19.0。浏览器脚本复用本机已准备的 Firefox 封装，具体路径及版本在结果中；复制仓库不等于复制该浏览器环境。

## 事实和限制

- 第四人晚到：h69 补位，h70 首实体；两者在同 tick 仍按原 runtime 序分别可见。
- b61：81.150 秒暂扣原交易、122 秒原样放行；b61 首批仅 h71，b62 邻批为 h72–h73。专项指定 h71/h72 同批进 b61 的输入仍未覆盖。
- 同 tick 的跨源次序明示为展示顺序，不声称跨源因果；各源内部严格保序，游标前缀不提前取得后续原行。
- 非关键 runtime 行只内置原坐标，部分详情预览裁剪。完整原件保留 SHA、字节范围或 JSON pointer。未提供的事实显示未记录。
- 原协议独立 checker、密码学签名验证、仿真及活跃 N64 不在本次重跑范围。Force/M4/M5 的回归验证单列为页面和交互检查。

本任务未写入用户的 `formalization_v10/`、`poc/docs/v10-RESUME-*` 材料和 `regional_BFT_sim`。保护核对期间观察到 `formalization_v10/12_fault_tolerance_zh_v0_1.md` 的并行变化，保留当前内容，未恢复或纳入本任务。其余两项用户材料摘要和 submodule HEAD 与开始记录一致。

执行设置的可见事实：主聊天保存为 `gpt-6.1-sol / ultra`，用户随后要求不开 Ultra；当前工具不能修改该聊天档位，已明确告知。Builder、Verifier、Tester 的模型/推理档位符合角色规定。仓库速度配置为 `default`，全局配置为 `priority`；可见线程元数据无 service_tier 字段，调度工具无 tier 参数，因此未声称已经独立确认运行速度。详细记录见输出目录 `lead/execution-context.json`。
