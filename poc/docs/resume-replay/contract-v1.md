# RESUME 封存回放合同 v1（冻结）

基线：`e918ead18cd8567ba539aa0bd5ecfaf8ae4d99d7`。范围仅离线观察；不重跑仿真，不修改协议或 regional_BFT_sim，不改用户的 formalization_v10/ 与 poc/docs/v10-RESUME-* 材料。

## 来源与场景

以 `poc/docs/milestones/Force与RESUME故障处理工程指南.md` §7–8 和 commander/resume-suite/验收.md 的原件链接为准，原件只读。14 个通过用例：E1、E2、E3a、E3b、P1、B1、B1-batcher-b31、E2-fourth-enter、E2-first-slot-miss、B1-certifier-b32、E2-E-first、E2-B-first、B1-recovery-b61、P1-path-late；另加 E2-pause，共 15 个可选运行。E2 两臂必须来自 rs06/n64-f60f4a0/E2-pair-six-streams.json；B1 以 formal-e7f4d00-B1-named-rs05-d39f1b2.json 追溯；第四人晚到以 rs05/fourth-enter-b348c8e/evidence-index.json 追溯；B-first 仅用通过的 e2-b-first-rerun；b61 用 b61-resealed-e7f4d00-001。保留各自报告，配对结论单列；旧失败、样本、活跃 N64 不入目录。

## 实现边界与接口

复用 poc/web/force-suite 的现有播放器、通用 trace 导入、时间轴、分页及证据检查交互。新导出器可把封存原始 trace/位置事件/证据流投影为现有模型，扩展 RESUME 面板；协议结论仅引用绑定的独立报告，不按案例名称生成。原始 runtime/trace.jsonl 仍可直接通用导入，RESUME 记录的显示映射应可复用。

版本库仅保留脚本、读取投影、必要小型索引、测试与使用说明。大 HTML/JSON/压缩数据放 `.build/commander-jobs/resume-replay-20261130/`，poc/web 入口可链接此导出。必须直接 file:// 打开，无远程依赖；多运行可按需解压，避免 b61 原始 GiB 包进入浏览器。输出带版本与源文件 SHA-256、大小、run/manifest/report 绑定，拒绝越界和摘要不符。逐事件记录保留原 seq、tick 与源字节/JSON pointer；裁剪详情须明确标记，完整原件仍可定位。流事件的实际时间/位置以自身记录或关联 runtime 事件为准，缺时间不得虚构精确事件点。

## 显示与语义

按已记录事实展示实际故障、治理观察/等待、签署/广播、L1 inclusion/finality、公共 HALT、位置绑定历史切面与激活、Enter、实体/补位块、双 G/双 D、下一 regular。游标只反映所选前缀；回退及切场景应清除未来状态。区分虚拟时间、公共键、本地钟、墙钟暂停。缺失输入标为未知/未记录。

有记录时可按共同高度比较原生哈希和执行后状态根，展示切面的实际 L1 block/tx/log 位置，并给出证据定位。不能用共同高度相等代替哈希相等，不能将任意 D lag 判为冲突。E1/E3a 零控制须来自报告/记录；fourth-enter 的首实体 h70 与 h69 补位不能改成 h69 实体；b61 仅 h71、h72 在 b62，不声称两高度同批。保持 Force K1–K4/K2 pause、M4/M5 页面和入口可用。

## 验证与所有权

Lead：合同、集成、最终验收记录与浏览器检查；Builder 是唯一实现 writer，拥有 poc/web/ 和 poc/verification/resume-replay/ 下实现及定向测试、相关使用说明（不写 review 文件）。Verifier 先从来源推导期望，再只读审查候选，独占 poc/docs/resume-replay/independent-*.md。一个 writer；无需新 worktree。禁止写其他任务路径。任何接口/范围变动先回到 lead。

验收：导出 15 个运行并列来源/报告；离线浏览器实际加载、切换、seek/回退、关键恢复事件及 b61 大包；原始导入测试；摘要/顺序错误拒绝测试；Force 回归与 M4/M5 可达。记录精确命令、候选文件摘要/版本、耗时及证据限制。此工作只复核回放投影，不重新颁发协议 PASS。

### 同刻度展示顺序澄清

2026-11-30 集成审查：两源没有记录可证明的完整全序时，合并时间轴可明确采用同 tick 的 runtime 行在前、位置行在后；这只是展示顺序，不声称跨源因果。状态随该合并展示前缀前进，不能在进入同 tick 后方的位置行时丢弃已显示的 runtime 事实。各源自身 seq 保序，因此 E2 raw 54105 不得提前获得 raw 54111/54112 的状态；完整末端须包含两源已封存的终点。可追溯的 prefix SHA 关联允许在对应原行取得其确实引用的完整 D 证据。
