# RESUME 定向边界独立复核

冻结口径为 [T01–T14 / X01–X06](boundaries.md)。[机器覆盖索引](boundary-coverage.json)登记 20 类、52 个分项，每项列规定层级、可证事实和缺项，引用的证据条目保存原候选 SHA、原件 SHA-256、离线命令及运行范围。33 项在所列层级有证据，14 项部分覆盖，5 项缺对应实包。

`f3c2446` 退出现行端到端验收的 `E2-one-signer` 和 `E2-one-offline` 后，短案余项为 37 个，其中 19 个可按独立队列运行，18 个仍依赖 B1。52 个定向分项保持原层级和统计，X04 的组件覆盖与 T04 的少签、重复成员、异摘要原件继续有效。 [现行验收范围](checker.md#现行短案范围)

| 判据 | 可复用的检查结果 | 统一版本须补的证据 |
|---|---|---|
| T01–T04 | RS02 新组件原件补齐 D 落后/等于/刚越过、三名 signer 的 Clock 和年龄边界、候选 TTL 与整数/溢出边界。实际 RESUME b32/b33/b34 的少签、重复成员与异摘要分别回滚，无日志且原 cursor 保留。 | 实际旧结果与同键 RESUME 同跑，两名读者各自扣原始前缀及补齐。 |
| T05–T06 | 原 EIP-712 两签后撤回有原始持久记录。新 T05 组件复跑补齐水位失鲜、R2→R1 换候选、原签署保留与后继 r2 独立签发，后继收录回馈来自组件夹具。治理重开按原交易对账。 | 同次正式 Hub 的具名撤回及同跑真实丢答、重开与应用。 |
| T07–T09 | 初始 h2 的 b30、b31、b32 均有实际收据。b31 等号执行普通批，b32 保持此前回退。缺 b7 DA 原位等待，个别读者补齐后可先推进。M4 定向 GFR 验证 WAIT 原子性。 | 同跑治理及 N28 B 读者到 77.200 秒的精确水位/切面迟到。 |
| T10–T12 | RS03 b9 tx0/tx2 分别重建切面，tx1 的 h4 普通批只进后切面。交换原切面被拒。T11 已独立复跑 N28 两个定向臂。h68/b41 在 92 秒对齐后直接 HALT，h67/b40 在 90 秒先 Assign，再处理独立同键 Expire。真实 b42/b43 的等目标和低目标都回滚。独立严格 SessionEnd 沿用 M4 定向向量。 | 同跑相同 pair 重交，第四人迟到和首槽缺料后补齐。 |
| T13–T14 | 真正 b60/b61 收录时，双 D 采用普通 h71。b62 虽被 Inbox 接纳，仍保留 b61 决定的 deposit-only h71。旧切面重放保持 D 高于目标时的历史锚。 | 用本轮真实恢复 G/Final 复现三种首批收录，分别扣 h′ 与 h′+1 并验生命周期。 |
| X01–X03 | RS03 X02 在 b30/b31/b32 三个组件链各复跑六段实际退出和重开。已完成 DA 正文未发表回执时 WAIT，实际成功未记账时退出，后续用同一 nonce2、原交易和收据接纳一次。b30/b31 普通 h2 与 b32 保持 b31 仅存款 h2 均由双 D 验证。 | 同次正式三/四人对照、物理部分 DA 写入、X02 与同跑 Hub 自动治理/Final 的整案，以及分别阻断 L1 出块、最终化与送达。 |
| X04–X06 | RS02 实际签署子进程补齐 X04 的一/两人缺席及重开。X06 补充已释放原 nonce/policy、三票组件拒绝和历史 h69 四票归档。X06 维持部分覆盖。 | N28 具名切面前/应用后/首批后各读者重开，同次正式 R2 三到四人及过期后的新恢复依据。 |

新增 [离线原件检查器](boundary_replay.py)可重跑上述截止臂、同块两切面、错切面/错读者、发送前撤回及历史重开。索引对每一臂给出完整参数。示例从仓库根执行。

```sh
job=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130
python -B poc/verification/resume-suite/boundary_replay.py --arm same-block \
  --bundle "$job/rs03/independent-verifier/matrix-dfb967a5-r1/same-block-n28"
python -B poc/verification/resume-suite/boundary_replay.py --arm withdrawal \
  --bundle "$job/rs04/port-run06/n28"
```

协调者可直接按索引中的 `producer_commit`、`observed_layer` 和每项缺口核对统一版本的适用范围。正式整机结果仍以同次真实封存包判定。此次复核使用已有原件和已构建向量，无新仿真或共用健康基线重跑。

## T11 组件报告绑定

两臂保留 RS03 实际生产者 `66b6edc` 与原测试二进制，以逐臂的 `ARCHIVED_EXISTING/component/state_machine` manifest、冻结场景、原交易和请求组成绑定。完整 runner gate 已用校验器实际模块 SHA-256 `7a865beae44c9574e1f08248f343a9463a7320e2b59b0379b804aeadfc19eaab` 验证。消费时要求 runner 的 checker 指纹与报告一致。 [short_acceptance 条目](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs05/t11-66b6edc-r4/short_acceptance.json)
