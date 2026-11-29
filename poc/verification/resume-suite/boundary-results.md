# RESUME 定向边界独立复核

冻结口径为 [T01–T14 / X01–X06](boundaries.md)。[机器覆盖索引](boundary-coverage.json)登记 20 类、52 个分项，每项列规定层级、可证事实和缺项，引用的证据条目保存原候选 SHA、原件 SHA-256、离线命令及运行范围。27 项在所列层级有证据，20 项部分覆盖，5 项缺对应实包。

| 判据 | 可复用的检查结果 | 统一版本须补的证据 |
|---|---|---|
| T01–T04 | RS02 保留在途结果原键，RS01 复核 E2/P1 的 key 24 及不同时刻。RS04 原始端口覆盖排序、签署求解和部分等待。旧 GFR/Force 补结构截止和认证探针边界。 | 实际旧结果与真实 RESUME 同键、两名读者各自缺前缀、部分时钟和门槛负例。 |
| T05–T06 | 两个原始 EIP-712 签名绑定同一请求。63.525 秒撤回，63.531 秒复查销记，持久记录保留两签，零释放。治理重开按原交易对账；另有独立真实 b32/b33 收录。 | 同一已签臂的水位失鲜、候选变化和新请求，以及同一次真实丢答、重开与应用。 |
| T07–T09 | 初始 h2 的 b30、b31、b32 均有实际收据。b31 等号执行普通批，b32 保持此前回退。缺 b7 DA 原位等待，个别读者补齐后可先推进。M4 定向 GFR 验证 WAIT 原子性。 | 同跑治理及 N28 B 读者到 77.200 秒的精确水位/切面迟到。 |
| T10–T12 | RS03 b9 tx0/tx2 分别重建切面，tx1 的 h4 普通批只进后切面。交换原切面被拒。T11 已独立复跑 N28 两个定向臂。h68/b41 在 92 秒对齐后直接 HALT，h67/b40 在 90 秒先 Assign，再处理独立同键 Expire。真实 b42/b43 的等目标和低目标都回滚。独立严格 SessionEnd 沿用 M4 定向向量。 | 同跑相同 pair 重交，第四人迟到和首槽缺料后补齐。 |
| T13–T14 | 真正 b60/b61 收录时，双 D 采用普通 h71。b62 虽被 Inbox 接纳，仍保留 b61 决定的 deposit-only h71。旧切面重放保持 D 高于目标时的历史锚。 | 用本轮真实恢复 G/Final 复现三种首批收录，分别扣 h′ 与 h′+1 并验生命周期。 |
| X01–X03 | 旧原生/GFR 支持证明先到、缺祖先和 lease 边界。RS03 六次 SIGKILL 后以同目录和原 nonce 对账，旧 M2 另含发送后、响应前 SIGKILL。旧具名读者复核传递/收录等待。 | 同次正式三/四人对照、部分 DA 写入与成功后未记账精准退出，以及 RESUME 释放后分别阻断 L1 出块、最终化与送达。 |
| X04–X06 | RS04 重开对账；实际旧 Stage A 的 D 重开与独立连续重放一致。新增 RS03 离线对照验证同读者可读原前缀、换到其他读者即拒。旧 Force K4 保留签后失去参与者的原名单和 HALT。 | 真实治理成员关停两臂、N28 切面前/应用后/首批后各读者重开、原 R2 三到四人及过期后恢复。 |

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
