# FS05：G5 同程序、原输入 K3 重跑交接

本合同供原 FS05 聊天、原 managed 工作树使用。协调者确认 G5 独立验收、执行 recipe 和依赖哈希已交付，且本次 build/封包进程及 heavy 锁已释放后才派发；本文件存在不代表已授权启动。沿用 [首条 K3 合同](fs05-g3-live-k3.md) 的 F1/C2/v10 源预期和归档要求，本次执行绑定如下。

- SUT/caller：原 FS01 工作树 `/home/jy/.codex/worktrees/105f/megaroation_poc`，HEAD 严格 `21cee98d5342a8888ed59498fe4351a751186c92` 且 clean。只读使用同一 `run.py` 和已构建 release binary，不修改、checkout 或重建 caller。
- Binary：SHA-256 `262ae2a168fcfc6119a9502944e21f52e6802cf07707482f2a454552ec95630a`；release/opt3/overflow-checks=true。具体可执行路径、命令/env、19 项依赖清单和 recipe 哈希，以协调派发前填入 `state.jobs.FS01.g5_execution_recipe` 的已验交付为准。禁止使用其他版本的 recipe、混合 binary 或开发绕过参数。
- 输入：原 FS05 `poc/scenarios/force-suite/cases/K3.json`，SHA-256 `8e8f09ebbfd7d45e1f527336fb91640c6da6970c46096666aea475e769ce6bc3`。协调已确认与首次封存 `live-b431a1e/k3-001/inputs/case.json` 字节一致。grace3、故障/延迟/身份/seed/24.250 cut/27.200 恢复和 end/hard100 保持；运行时路径、候选和 binary 身份按本次 recipe 绑定。
- 新证据目录：数据盘 `fs05/live-21cee98/k3-001`，必须新建独占；已存在则保留并向协调报告，不覆盖重用。自己的工作树只保存专属测试交接；源码 owner 仍为 FS01。

先由独立 Verifier 从 F1/C2/v10 准备本次预期，再由 Tester 持原 `/tmp/megaroation-poc-heavy.lock` 执行唯一一次 K3。锁占用则留证等待，不 spin、绕锁或停止其他任务。lead 6.1-sol/ultra/default；Docer 6.2-astra/high、Verifier 6.2-sol/xhigh、Tester 6.2-sol/high，Fast 关闭，保存配置及实际可核范围如实记录。

重点按真实原件核 B regular 接班后的实体 h14、生产切断前正文及后续真实 Final/完整交付/G 接纳、act26 的实际 Tail 与 C/β1r2、慢读者缺 b8 的 WAIT 与 27.200 原位补件/同完整公共位置仅一次转移。G 首次覆盖 h20 时固定 p*/H*/完整 Append；两 D 用各自实际 Inbox/DA 输入独立执行，逐行覆盖冻结前缀后按原 end 停止。实际未命中与政策合法性、两笔授权收录/应用/未来在途、各时间轴及服务边界分列，不能由 Enter、退出码或 equal 标签推通过。

G5 的5项直接回归及6项受影响G4回归仅为组件/接缝验收；本次真实 h14/r2 仍须实跑。保留b431和50a两次未命中案例及全部新prefix。失败、WAIT 或资源界限时先完成必要安全封包，报告最早分歧，不改输入追 pass、不自行追加其他 case/650ms pair/矩阵/长跑，不热修正在执行的 caller，不编写另一套 case 协议或通用 runner。

交付完整 bundle/outer hash、实际 invocation/binary/输入与依赖哈希、trace 终点、冻结 index/两 D/慢端定位、命令/seed/stdout/stderr、墙钟和资源测量范围。明确所有子进程退出、heavy 锁与 caller lease 释放时间，之后才允许协调交原 FS04 独立 intake 或安排下一测试。整套 F1 在规定证据齐备前仍为 INCONCLUSIVE。

本次Source差异重点：Pid8首收在Start之前必须保留真实合格pair时刻，Pid9缺matching-config时只能保管原义务，真正后续交付才有worker首收。核原bytes/身份/step→四distinct真实Final→完整交付/G，不把缓冲/重投标签或同一人重复投票当第4签。原故障/Enter/24.250 cut/27.200 slow恢复不动。所需recipe/hash及新binary归档须由协调实算后显式续派；文件存在或build通过不代表已授权执行。
