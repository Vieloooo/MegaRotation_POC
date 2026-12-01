# 打开新的离线 trace

打开详细回放页，选择 **打开本地 trace**。文件在浏览器内读取。无需为新的 run、seed 或 case 修改页面。轻量入口 `open-trace.html` 只包含播放器。含正式短运行的 `index.html` 也支持同一文件选择器。

支持每行一个 JSON 对象的受控 trace（`runtime/controlled-trace.jsonl`）、带 `detail` 的原始事件日志（`runtime/trace.jsonl`）、JSON 事件数组，以及下面的版本化文件。点击“下一个关键事件”可查看同刻度的下一条记录。每个状态字段可追溯到写入它的 seq。快退时，状态恢复到所选记录处理完毕的前缀。

```json
{
  "version": "fs06-replay-v1",
  "title": "读取者延迟样例",
  "run_id": "demo",
  "initial_state": {"reader": "准备"},
  "events": [
    {"seq": 10, "tick_us": 12000000, "kind": "Wait", "lane": "读者", "label": "等待 L1 材料", "state": {"reader": "WAIT"}},
    {"seq": 15, "tick_us": 12000000, "kind": "MaterialDelivered", "lane": "读者", "label": "材料送达", "state": {"reader": "READY"}}
  ]
}
```

| 字段 | 约定 |
| --- | --- |
| `kind` | 非空事件名。新类型也会出现在事件表与泳道。 |
| `delivered_us` 或 `tick_us` | 已记录的虚拟微秒，非负整数，可用十进制字符串传递。按文件顺序非递减。 |
| `seq` | 原序号，严格递增，可不连续。省略时用从 1 开始的文件顺序。相同微秒由 seq 区分。 |
| `source, recipient, source_seq, event_id, outcome, produced_us` | 有记录时原样展示。JSONL 检查器显示原文件摘要和选中行的准确 UTF-8 字节范围及摘要。数组/版本化文件的定位用 JSON pointer。 |
| `lane, label` | 可选，用于指定泳道和事件标题。 |
| `state` | 可选的显示状态增量。按顶层键替换，缺省保留原值，null 清除。使用任意有业务含义的字段名。 |
| `detail, payload, raw_ref` | 支持内联事件及其内容。只有裸 FileRef 时可以浏览原始事件和引用。文件选择器只能读取选中的文件。 |
| `region, pid, cid, request_id, height` | 可选筛选维度。 |
| `initial_state, title, run_id, attempt_id` | 版本化文件的可选元数据。一个文件应对应一个逻辑运行。 |

标准解析器按记录的 GFR Append/SessionAssigned、Hub 状态、探测交付、Inbox 和 D 执行更新面板。其他协议可将已记录的状态转移映射为 `lane/label/state`。例如将某个已归档的 RESUME 切面、职责或 G 高度作为状态值传入。回放器不会仅由事件名称推算 RESUME 成功、重放治理规则或给本地轨迹颁发 FS04 判定。未提供的事实保持未知。对更大的新输入，容量取决于浏览器内存；正式封包的实测规模记录在验收报告。

原始 RESUME `runtime/trace.jsonl` 也支持通用导入。播放器使用相同的已记录事件映射展示公共 HALT、历史切面、激活、Enter、实体与补位。仅选中一个 runtime 文件时，位置日志及独立报告仍需打开归档原件。[RESUME 封存播放器说明](../../verification/resume-replay/README.md)

若已有 trace 依赖 `raw_ref` 指向的封包原件，可以先把这些有摘要的 JSON 原件装入可携文件：

```sh
python3 -B poc/verification/force-suite/replay/pack_trace.py \
  --trace /path/to/run/runtime/controlled-trace.jsonl \
  --archive /path/to/run --output /tmp/my-run.replay.json
```

再在页面打开 `my-run.replay.json`。`--archive` 是 FileRef 的根。打包时会核对子文件的原始 SHA-256，拒绝越界路径、跨 run 和乱序。输出保留原始行的源字节定位和摘要。文件中携带的 verdict 是输入内容。正式判定仅在内置归档通过绑定检查后显示。

从仓库根生成轻量播放器或正式详细入口（输出文件必须是新的）：

```sh
python3 -B poc/verification/force-suite/replay/export_short_suite.py --empty --output /tmp/open-trace.html
python3 -B poc/verification/force-suite/replay/export_short_suite.py --output /tmp/short-suite.html
```
