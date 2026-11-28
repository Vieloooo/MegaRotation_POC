# 首批派发与巡检记录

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
