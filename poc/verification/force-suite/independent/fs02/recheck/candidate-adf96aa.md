# FS02 修复候选的独立静态复核

`adf96aa687f737ba36135dd5aecf24de2c13fdc2` · **static scope accepted, execution pending**。本轮仅从具名 Git 对象核对以下四个边界。独立 Rust 复放未执行，运行判定由 Tester 对此 SHA 提供。依据 [来源期望](source-first.md) 与 [旧候选发现](candidate-8cfa953.md)。下列行号均指此 SHA，文件位于 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/`。

| 边界 | 只读复核结果 |
| --- | --- |
| B02 · signer 本人预算 | `governance.rs:469–503` 仅安装来源 `FileRef` 与该 signer 的 `submission_budget_ref` 完全相等的解析对象。单有解析预算或来源不匹配时，资格计算拿不到预算。`:123–132,348–361` 继续核有效区间、收录范围、发送截止及严格恢复预算。对应公共合同 §§3–4、FS02-C §3、F1 §3。对象来源、承诺内容和适用条件仍须由实际 driver/adapter 解析验证。 |
| J01 · 准备交易跨取消保存 | `governance.rs:1238–1253,1371–1408,1506–1521` 先验两签和原交易，再把 `PreparedTx` 写入对应历史请求，然后处理到期/资格变化或首次提交。`request.rs:135–169,182–204,248–255` 允许保留未释放及取消请求的原 tx，并继续保留预留号和签名。快照序列化完整 `State`，恢复验证请求结构。在同次 `Prepared` 恰好到期、取消后合法 `Prepared` 晚到，以及先提交 durable 后进入 UNKNOWN 的路径中，原字节、hash 和 nonce 各自有保存路径。对应 C2 §§7、11、FS02-C §§3–4、公共合同 §5、P1 §§1–3。首次 `Prepared`/`Submit` 的两名 signer 资格均按当步重查。 |
| P04 · ClockUnsafe 中断失败序列 | `governance.rs:45–57,980–990,1091–1097,1264–1299` 发现某 signer 租约到期即把其已知地区转为 UNKNOWN，拒将不安全时钟下收到的轮当作有效。`probe.rs:231–266,270–280` 清除连续失败计数。用新的唯一 Poll 检测到 lease 等号后，有效续钟下相邻的三回复轮重新从 SUSPECT 起算。仅公共 θ 陈旧与该 signer 时钟无效分开判断。对应 C2 §4、FS02-C §3、G04/P04。 |
| R01/R05/S02 · 较晚重投的待释放动作 | `governance.rs:760–809,945–959` 保留同事件原决定回执，独立用重投时间与当前状态筛选 propose/sign，检查提案年龄、存储、当前 slot/payload 及各动作 signer 的当前资格。已到等号或该 signer 的当前租约/预算失效时，不再返回其未释放动作。已 durable 转为 `SubmittedUnknown` 的同一原交易继续绑定稳定动作身份、原 hash 和 nonce。此路径以 Ack/driver 保证同一效果幂等为前提。对应 C2 §§3.1、7–8、FS02-C §§2–3、公共合同 §§3、5、P1 §1。 |

未发现上述静态范围的阻塞项。检查覆盖已解析事件和组件持久状态。实际 Ack 释放、原交易对账、治理创世/快照同流比较、真实 Authority/Plan、公共同键重放、K1–K4 和长跑结果仍需各自的同版证据。
