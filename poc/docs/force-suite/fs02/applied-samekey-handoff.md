# FS02 F15 同键 APPLIED 修复交付

源码候选 `b500678742aedde471a260374326dcb88d4a4369`，基线 `ddd613e88b2a5583693891b24b69b9760536009a`，分支 `codex/fs02-force-governance`。冻结合同提交 `34e5dcee710a254cee5d46362a6d4f42171e9074`，原文来自源 checkout 的 `poc/docs/commander/force-suite-20261128/fs02-applied-samekey.md`，SHA-256 `d312c54c370fb96a8241c813cd248b3e37d47eb4574117aa520b3a81a9f820cd`。[原字节合同](applied-samekey-contract.md)

## 已交付与 API

唯一生产差异是 `governance.rs:1168` 中 `activation.deadline_us <= at.key_us` 改为 `<`。目标 branch、原请求、FINALIZED 状态、Force kind、实际激活键及完整 L1 位置检查继续沿原 request::resolve 执行。发送预算与首块接纳的严格截止不变。原 `State::step` / `Input::Resolution` / `Activation` 字段、共享 schema 和模块登记均未改。[现有组件 API](api.md)

除上述行外，仅在 `tests/fs02_component.rs` 复用提交 helper 并增加一个目标回归。没有变更 G1 Hub/events、FS03、Core、其他生产模块、Cargo/lock、proto 或子模块。先前载体与矩阵报告的 `adf96aa` 是其原受验来源；本修复不是宣称与 adf 全字节相同，而是明确的一行生产修订。

## 已能判与未能判

**APPLIED guard 修复 PASS。** 三值固定合法整秒 Force `a=42,000,000µs`，L1 `p=(16,0,1)`、timestamp=32s、公告10s；只调整夹具 Expire `d=42,000,001 /42,000,000 /41,999,999µs`。截止前与同键 APPLIED 完成对账、释放原槽；过界伪 APPLIED 拒绝并保留 FINALIZED，随后接受读者夹具给定的 NOOP 并释放原槽。四个精确筛选目标均退出0；独立复核新增目标与正式 Tester 的七条诊断逐行一致。

**另一个监视问题已复现且保持未修。** 同键 `F=(42,000,000,Force,L1(p))` Resolution 后 Waiting；同一 F 的 branch1/NEXT 观察提前变为 `BudgetExceeded(F)`。后续 `E=(42,000,000,Expire,Height(2))` 的 HALT 观察仍保留 F。所有轨迹均无 RECOVERED。四个目标退出0不代表监视位置符合规范，也不表示完整 F15/F1 PASS。[独立结论](../../../verification/force-suite/independent/fs02/applied-samekey/review-b500678.md) · [正式测试报告](applied-samekey-test-report.md)

[监视最小合同修订建议](applied-samekey-monitor-revision-proposal.md) 为 **PROPOSED、待协调者确认**，不属于本轮已批准实现。它仅为逐位置 F15 提议保持 F/NEXT 的 WAIT_FIRST_G、在 E/HALT 当步记完整 BUDGET_EXCEEDED(E)。SessionEnd、失效定时器和赶超读者切面的统一规则仍待明确；本轮没有另造时间监视系统或改 Activation 接口。

本向量的 G head、Tail、NEXT、APPLIED/NOOP 裁决和收据来自读者夹具，不能证明真实 GFR 控制裁决、实际 β+1 开出或 G 不变。Authority、真实恢复首块、完整 F15/F1、正式案例及长跑未运行。当前 K4 不触发该边界，修复不是 G1/FS03 首条纵向路径的前置。

## 证据

任务盘根 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/`。目标为 `finalized_force_resolution_at_expire_boundary`、`strict_budget_and_administration_checks`、`prepared_transaction_is_stable_across_unknown_and_reorg`、`pending_recovery_and_halt_use_public_duty`。命令、时序、fixture seed、可执行文件、输入及 stdout/stderr 哈希见正式报告和 `tester/run-b500678-01/manifest.json`。

- 正式 manifest SHA-256：`c0ab8812ee9d4a438a5a309cfe0f09776d0940540913abe414b8340a0cc3fd10`。
- 新目标原始 stdout SHA-256：`38a11b0e98c9b744236ba047a4f2227831cda5d0cbfc18176d3fec462ea9aaa3`。
- 候选测试 binary SHA-256：`894b26045367e863f1f7612f1c7d4249d25b1b7261c69c53fc6fd9631d4718c5`。

Rust1.95.0 locked/offline、jobs2、非阻塞共享 heavy lock。target/TMPDIR 与证据在任务数据盘，旧二进制/报告保留。本阶段实际配置为 lead gpt-6.1-sol/ultra/default，独立 Verifier gpt-6.2-sol/xhigh/default，Builder/Tester gpt-6.2-sol/high/default，补充 Docer gpt-6.2-astra/high/default；保存配置摘录由各角色和交付索引记录。原首版回归误把 FINALIZED 的 CONTROL_IN_FLIGHT 判为错误，已只修夹具断言并保留失败日志；生产改动仍是上述一行。
