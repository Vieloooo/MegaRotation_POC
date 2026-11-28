# 首批派发与巡检记录

## 五功能并行波次

组件开发基线为 `82fc03a2fd3140dcc7605204319bce8827a3fd89`，汇入已审查接口/schema和来源预期，未改变旧运行逻辑。接口冻结记录见[interface-freeze.md](interface-freeze.md)。FS01/FS04已续派；新增三项使用native工具创建的managed worktree，以及同一本机服务的thread/start、settings/update和原生消息队列启动。旧MCP写入桥失败不再阻塞派发。

| 功能 | 实际thread ID | 工作树 / 当前责任 |
| --- | --- | --- |
| FS01 | `01a22171-5933-70a3-a912-f927d0c9fc88` | 原105f；R1共享DTO/types优先，随后最小多cid运行基础 |
| FS02 | `01a22199-c728-7fc1-a882-3e76ce8c2ced` | `/home/jy/.codex/worktrees/force-fs02/megaroation_poc`；探测/治理组件 |
| FS03 | `01a22199-d2df-7ad0-93d6-9e8746587999` | `/home/jy/.codex/worktrees/force-fs03/megaroation_poc`；连续批次/独立D组件 |
| FS04 | `01a22171-748f-70e0-b3a9-f7ed0d554f1c` | 原fce4；最小checker与a0接口只读复核 |
| FS05 | `01a2219b-2ad5-7191-8515-136464fe99aa` | `/home/jy/.codex/worktrees/force-fs05/megaroation_poc`；统一loader/case/manifest开发checkpoint |

五项保存的thread元数据均已核对 `gpt-6.1-sol/ultra`；标准速度档在新chat启动前显式设置，并由settings/update ACK。内部agent按6.2角色配置/既有effort，不能把主聊天Ultra扩为所有角色Ultra。FS06未创建，等首个组件任务释放活跃槽再启动；正式K1–K4/长跑仍未执行。

原生服务中的项目ID对现有聊天同样为null，桌面前端project UUID不可直接作为本机projectId；本轮按正确managed工作树/共同Git仓库绑定，不另造项目、不重复创建未知结果。新chat实际ID与模型/配置/队列回执记入数据盘各功能dispatch-result.json及本目录state.json。协调聊天cwd已恢复原checkout，后续轮次保存为Ultra/default。

巡检PID以state.json和数据盘heartbeat.pid的当前值为准，早期PID记录为历史。180秒循环只读取本轮登记ID；协调聊天空闲/卸载且最后轮次正常完成时唤醒管理，最后轮次interrupted/failed则停止。CLI/native方法均由已安装版本实际schema与回执确认，未安装cron、未重启全局daemon。模型设置ACK是保存配置的证据，不重写历史in-flight遥测。

## 最新恢复情况

用户重连后，native `wait_threads`状态查询恢复，确认FS01/FS04原P1轮次正常completed/idle，按已授权下一阶段继续；不是恢复用户停止的聊天。旧MCP消息桥仍引用失效地址，因此续派改用本机受支持的 `codex queue --resume`，两项入队成功且新active轮次已观察到。无需重复创建已有聊天。

已确认本机control socket使用WebSocket，使用受支持的 `thread/read` / `thread/settings/update` 获得保存配置：FS01、FS04均为 `gpt-6.1-sol/ultra`；两者后续轮次的 `serviceTier=default` 更新均已ACK。协调聊天保存配置也统一为Ultra/default；配置更新不重写正在执行的轮次遥测。

本轮专用heartbeat已实际启动（PID `2106292`，间隔180秒），位于数据盘 `.build/commander-jobs/force-suite-20261128/coordinator/heartbeat.py`。只检查state登记的Force聊天；协调聊天空闲时通过原生队列唤醒管理；协调聊天最后轮次若interrupted/failed则停止，不自动恢复用户停止的会话。首次日志已记录正确的两个active轮次。通过state的monitor.enabled可以关闭，本轮完成后关闭。它不是系统级cron或PoC产品监控系统。

日志：`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/coordinator/heartbeat.jsonl`。本机辅助control.py同时支持精确turn/interrupt，只有明确off-track且先登记证据时才调用。后续新chat如旧create_thread桥仍失败，使用native managed-worktree工具及同一本机服务的thread API，逐项登记实际ID并核验Ultra/default；不能重复创建不明结果的任务。

以下保留首次断连时的历史记录，不再代表当前阻塞状态。

2026-11-28。协调者已实际创建两个managed-worktree聊天，创建请求均为 `gpt-6.1-sol/ultra`。源基线为 `64cf3edb88275b9bb62c617c7b5c427471b807b1`。创建完成后取得真实thread IDs并成功读取过初始紧凑状态；后续聊天管理连接失败，不能将文件状态当作实时聊天状态。

| 功能 | 实际聊天/工作树 | 可审查检查点 |
| --- | --- | --- |
| FS01 | `01a22171-5933-70a3-a912-f927d0c9fc88`；`/home/jy/.codex/worktrees/105f/megaroation_poc` | `e9ecc486263df3ffa029baebfc8227409d1f893a`，公共合同/schema草案，待冻结 |
| FS04 | `01a22171-748f-70e0-b3a9-f7ed0d554f1c`；`/home/jy/.codex/worktrees/fce4/megaroation_poc` | 首个来源预期 `32c8ef5`；当前 `d8f3745f1d0e1f72cb36bf75501c1bc5589730bf`，覆盖/证据要求/来源先行审查及后续入口定位 |

两项均只获派P1小检查点：FS01先公共合同/schema，FS04先独立期望/覆盖/报告最小格式，提交后结束本回合等待协调续派。未宣称FS01运行时、FS04完整checker或F1案例已通过。后续FS02/03/05/06尚未创建，未超过五job限制。

## PoC范围审查

FS04材料保持来源推导与候选实测分开；源算术/日程hash不是协议通过证据。FS01草案的全系统快照表述需收敛：先满足治理持久快照与现有journal/原事件流重放，不把新增整个Hub/native engine/Anvil/DA/D全系统原子在线快照作为PoC前置。其余接口审查及1s提案期限/广播前候选变化等少量adapter决议待协调冻结；不得据草案直接进入大范围runtime实现。

这项提醒曾尝试发送给FS01，但返回明确transport错误，不能声称对方已收到或已经HALT。本轮没有证据表明功能聊天已经擅自进入全面系统实现；P1提交可读，仍按待冻结处理。

## 速度档与监控限制

用户随后要求后续聊天关闭Fast。源checkout `.codex/config.toml`已显式 `service_tier = "default"`；六份交付提示词、AGENTS和本轮派发文档同步该要求，Ultra/角色effort保持。现有聊天/子agent的实际速度档遥测不可用，不声称已在运行中切换。

`wait_threads`在初次成功后连续超时；`list_threads`也超时。消息接口随后明确报错：`codex_app/send_message_to_thread` 向 `http://127.0.0.1:50761/mcp` 发送HTTP失败。此时后续派发与停止动作均无法可靠确认，不能重复创建或把未知发送当成功。

本机control proxy的只读初始化未成功；未建立后台定时机制，临时helper已移除，未修改全局服务/代理、未重启daemon、未安装cron。本轮已完成会话内巡检及文件检查点保存。监控状态当前标为连接阻塞，恢复后先读取现有thread真实状态/cursor，再决定续派和scope提醒，不自动重建这两个聊天。

恢复步骤：桌面端恢复该远端项目的聊天管理连接；读取本轮state.json登记的两个thread；核对Ultra与标准档；完成接口/独立预期协调；按原排程继续FS01-R及FS02/03/05，首个释放槽再补FS06。此后目标巡检周期仍为3分钟，明确off-track才HALT并交用户介入，正常等待/最小修复不误判。
