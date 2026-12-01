# RESUME 封存回放

从 [RESUME 总览](../../web/resume-overview/index.html) 选场景、看四读者高度并按事件序号进入细节。总览只聚合截至所选虚拟刻度完成的记录。使用 `python3 -B poc/verification/resume-replay/project_overview.py` 从冻结详细导出生成总览索引，附 `--check` 可验证当前索引。

总览的阶段卡保留整场封存的广播、收录、Finalized、公共激活键和 G-A/G-B 实际应用记录。未到当前游标的阶段淡显，旧高度曲线与事件表仍按游标前缀显示。公共键与记录时刻分别保存；阶段按钮跳实际记录 tick，原始序号链接保留各自 case。[阶段标记说明](../../docs/resume-replay/milestone-markers-delivery.md)

在本地浏览器直接打开 `.build/commander-jobs/resume-replay-20261130/index.html`。页面内可选择 14 个用例与 E2 暂停运行，也可通过 `poc/web/index.html` 返回 Force 和 M1–M5 的入口。浏览器在选择运行后解压对应的投影片段。HTML 与 `provenance.json` 可一同复制，原件链接指向归档文件的本机地址。

两条 `poc/web/resume-replay*` 符号链接只保存路径，不把其大文件目标纳入 Git。新 clone 或另一台机器需要已有封存材料才能重新导出，也可以直接使用 [私有 HTTPS 站点](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site)。

从仓库根运行，输出目录中应无同名导出文件。

```sh
python3 -B poc/verification/resume-replay/export_replay.py
```

用 `--output` 选择另一个目录。可多次指定 `--case` 生成子集。默认归档根目录为 `.build/commander-jobs/resume-suite-20261130`，可用 `--source` 指定同一归档的副本。导出读取本机封存材料，使用 Python 3.11+ 标准库。

## 定位一条证据

- Runtime 原序号直接输入，如 `?case=E2&seq=54111`。位置日志原序号加 `e`，如 `?case=E2&seq=e27541`。路由回执原件没有 seq，播放器使用 `b` 加行号，并保留实际虚拟时刻、event ID 和字节范围。
- 时间轴、关键事件和分页表共用游标。跨文件同刻度依次呈现 runtime、位置日志、路由回执；各自的原序保持不变。跨文件因果关系可通过原始事件、引用或位置核对。
- 恢复面板显示当前游标之前的故障、观察、签署、位置切面和读者执行。输入高度可以分别查看 G-A、G-B、D-A、D-B 的原生哈希及执行后根。相同或不同仅描述共同高度上已记录的值。G 切面历史、补位和实体各有来源。
- 原件检查器提供完整文件的 SHA-256、长度以及行字节范围或 JSON pointer。浏览器保存所有 runtime 行的坐标、关键行的有限预览和选定的恢复、治理及位置事件。其余位置事件和完整预览可在原日志定位。
- 运行的独立判定来自该 manifest 绑定的 RS05 报告。E2 正常与暂停有独立的 manifest 绑定和报告。六流比较与实测墙钟暂停见单独的配对面板。b61 的暂扣、放行和 L1 收据来自实际路由回执与 D 派生记录。
- 选择 **打开本地 trace** 可直接读原始 `runtime/trace.jsonl` 或 [通用回放格式](../../web/force-suite/TRACE-FORMAT.md) 文件。该选项只读取所选文件，其他封存证据及独立判定标为未提供。

[冻结合同](../../docs/resume-replay/contract-v1.md) · [运行来源目录](sources.json)

## 定向检查

```sh
python3 -B -m unittest discover -s poc/verification/resume-replay -p 'test_*.py'
python3 -B poc/verification/resume-replay/project_overview.py --check
node poc/verification/resume-replay/test_replay.js \
  .build/commander-jobs/resume-replay-20261130/index.html
node poc/verification/force-suite/replay/test_trace_input.js
```
