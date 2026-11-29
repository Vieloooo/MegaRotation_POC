# FS02 F15 同键 APPLIED / 恢复监视 v2 交付

**窄组件门通过。** 已测源码候选 `20ade159a857ce78eda30e481ea6923f04b7b8d4`，分支 `codex/fs02-force-governance`。它包含原 APPLIED guard 修复 `b500678742aedde471a260374326dcb88d4a4369` 及本次 `progress_recovery` 修复。集成应消费该完整候选；若只摘取 v2 commit，必须已具备 b500 的 guard 和直接回归前置。旧 b500 结果仍只绑定 b500，不改称已含 v2。

## 来源与范围

协调已接受逐事件 v1 建议并追加根冻结合同 v2；[本地原字节合同](applied-samekey-contract-v2.md) SHA-256 `07473b98781ed29e5f6934c54d04c5652f2f8afd8d3bb0129f78c9718b5220f5`。[来源先行独立预期](../../../verification/force-suite/independent/fs02/applied-samekey/expectations-v2.md) SHA-256 `3ba1ee43df93d7855957fa3caac291cb53d1bd0802b7f7786761b81875a6d5f3`，两者在 `85d4c256e07a0de1d6bfacaf30fdbbef7ffd7317` 编码前冻结。

相对该冻结基线，生产只改 `governance.rs::progress_recovery`；测试只改既有 `tests/fs02_component.rs` 的直接回归。没有新增 Activation/shared DTO/时间引擎，也没有改 G1 Hub/events/mod、FS03、Core、schema、Cargo/lock 或子模块。原 b500 的 APPLIED `<`、请求身份/完整 L1 位置/预算与严格首 G 截止均保留。当前 K4 不触发此边界；未热替运行中的 binary，等待 G1/FS03 后只取短锁窗口。

## 已验证行为与 API

原 `State::step` / `Input::Resolution` / `Activation` API 不变。相同时间键的控制早于计时器，同键 Force/Resume 切面不触发恢复预算完成；适用 Expire 需同分支、HALT、Height 与已有 next_height 匹配，保存实际完整 pc。合法 SessionEnd 沿已验证 frontier 保留处理；同键后序 Espresso 和过键观察保存实见位置。没有 case_id、固定 42s 或高度 2 的生产分支。

五个正式 exact 目标全部 exit0：

- `finalized_force_resolution_at_expire_boundary`：固定合法整秒 `F=(42000000,Force,L1(16,0,1))`，保留 `a=d−1µs`、`a=d`、`a=d+1µs` 对账。等键 F/NEXT 保持 Waiting，随后 `E=(42000000,Expire,Height(2))`/HALT 当步 `BudgetExceeded(E)`。两步 `Applied(F)`、槽空、零 Recovered。
- `recovery_monitor_preserves_session_end_later_pc_and_timely_first_g`：合法 SessionEnd、错误高度/NEXT/错分支 Expire、同键和更晚 Espresso 实见 pc、首实体 `<deadline` 恢复与等号不恢复。
- `strict_budget_and_administration_checks`、`prepared_transaction_is_stable_across_unknown_and_reorg`、`pending_recovery_and_halt_use_public_duty`：直接旧目标保持。

独立 Verifier 对新两目标实际复放通过，正式 Tester 对同一 clean SHA 跑上述五目标；[独立报告](../../../verification/force-suite/independent/fs02/applied-samekey/review-20ade159-v2.md)与[正式命令及输出](applied-samekey-v2-test-report.md)保留精确输入/时间/哈希。原 [b500 guard 报告](applied-samekey-test-report.md) SHA-256 仍为 `4c7ebda567047ba5aa8c960b5a24942ca1a767c38c75a6a295febd4bf3f4d9a5`，其发现日志和原 binary 均保留。

## 能力边界

读者夹具提供完整 F/E、职责、G head 与裁决；此门证明治理消费、对账与监视位置，不证明真实 GFR 开分支/HALT/G 不变、Authority、恢复出块或完整 F15/F1。没有重跑矩阵、正式案例、长跑或旧 Authority。

合法 SessionEnd 依赖已验证当前 frontier。单个后置切面没有完整前驱 session.r/cid 因果，不能独立认证所有失效 SessionEnd。读者合并/跳过截止时，保存的过键或后序 pc 是实际观察位置，不能冒充已取回的精确 Expire/SessionEnd 截止点；未补造记录或新增共享字段。旧已终结 BudgetExceeded 历史不会被本修复迁移或回写。后续集成需同版本输入/二进制。

证据根 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/applied-samekey/v2/`：正式 manifest SHA-256 `34aa1e736d00a9733c75e188431e9b09dffcbf0f5dea581017203f4ddc08d0bd`，独立边界日志 `be0720256247e1b82021c317cf8c89dff07761c717e8112bbc90c208ac635a4d`、正式边界 stdout `d9f7a47d0a6fbaa1d2bf9e619ca90705ed03ba2d225959b7f10d74edc6254566`，binary `d60a2608626e05512934baaeb2e59c15c69baf26e5e091edc432eaed2030e43b`。缓存/target/TMPDIR 与输出在数据盘，重任务共享锁、jobs2、Rust1.95.0 locked/offline；lead Ultra/default，角色保持6.2及各自effort。
