# FS02 独立预期 · F15 同键 Force 对账

基线 `ddd613e88b2a5583693891b24b69b9760536009a`。预期依据冻结合同和来源，先于候选检查。

前态为真实 L1 位置 `p=(block,tx,log)` 已核验的 FINALIZED 请求、当前未关闭的目标 β、NEXT、完整公共覆盖与控制材料。令 `h` 为持续缺失的下一高度，`d` 为其 Expire 键，`a` 为实际 Force 键。新 Plan 合格，SessionEnd 晚于 `d`，轨迹在该期限前无中间控制或新实体块。

| 公共重放位置 | 预期 |
| --- | --- |
| `(d−1, FORCE, p)` | APPLIED，原请求槽释放，β+1 开出并以原 G head 为锚，恢复监视进入 WAIT_FIRST_G。 |
| `(d, FORCE, p)` | APPLIED，原槽释放，β+1 开出，G 保留，监视进入 WAIT_FIRST_G。 |
| `(d, EXPIRE, h)` 紧接同键 Force | 在新分支关闭 β+1，Tail 变 HALT，G 保留。在此位置记录 BUDGET_EXCEEDED。两位置均无 RECOVERED。 |
| `(d+1, FORCE, p)`，先处理 `(d, EXPIRE, h)` | 原分支已经 HALT，真实 Force 为 NOOP，原槽释放，G 和已安装 policy 保留。伪称 APPLIED 拒绝并保留未决请求。 |

错 L1 位置/请求身份以及 stale branch 守卫继续适用。发送前首块完成预算与实际 G 接纳仍用严格截止。向量固定合法整秒 L1 收录所导出的 `a`，改变夹具截止 `d`，以已 FINALIZED 控制作为公共竞态输入。逐位置采集恢复阶段及输出，确认有无在 Force 位置提前记录 BUDGET_EXCEEDED。若由读者夹具提供 G 与 HALT，只据此核对治理对账与监视器。

依据为 v10 GFR 116–117、269–272、282、290、319–324，C2 113、133–135、162–187、192，F1 63、89。此向量只覆盖 F15 的控制/过期边界及治理对账。
