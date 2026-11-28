# FS02 四个持久状态边界的独立预期

依据 [FS02-C v1](../../../../../docs/force-suite/fs02/task-contract.md) §§2–5、[公共合同 v1-r2](../../../../../docs/contracts/force-suite-v1.md) §§3–5、[F1](../../../../../docs/milestones/Force专项测试规范.md) §§2–3、[C2](../../../../../docs/milestones/多签委员会轮换状态机规范.md) §§3–5、7–8、11、[P1](../../../../../docs/commander/force-suite-20261128/interface-decisions.md) §§1–3 与 [冻结向量](../vectors.json)。以下期望先于候选实现读取。

| 边界 | 最小输入 | 核对结果 |
| --- | --- | --- |
| B02/S02 · 本人 budget 引用 | 当前 NEXT 的合格停滞、备选和有效 Clock 均齐，交付一个内容有效的解析预算对象，删除 signer 观察中的 `submission_budget_ref`。另测引用不匹配、有本人合法引用的对照。 | 缺失或不匹配时保留明确缺口，零新提案、签署和首次广播。已有未广播动作失去资格；已释放或不能证明未释放的请求仍按原交易对账。合法引用对照可以继续。依据公共合同 §§3–4、FS02-C §3 和 F1 §3。 |
| R03–R05/J01–J02 · 准备后的原交易 | 建立已有两份有效签名的未广播请求，准备并持久记录 raw tx、ref、nonce、hash。封存一次，随后在可证明未广播时使提案到期或更改规范 payload，再封存一次。另以已释放或无法证明未释放作对照。 | 两份快照均含请求、签名、原字节引用、hash 与 nonce，含稳定动作索引和预留序号。取消后旧动作无释放资格，记录仍可审计。快照恢复后，旧号仍已预留，原字节能分别与创世重放结果核对；已释放/不确定的请求始终对账同一原交易。依据 C2 §§7、11、FS02-C §§3–4、公共合同 §5、P1 §§1–3。 |
| P04 · ClockUnsafe 中断地区失败序列 | 每个 signer 单独消费时钟。任一区合法闭轮但仅三份及时回复，随后在报告 TTL 以内检测 ClockUnsafe（租约等号即失效）。恢复有效时钟，交付下一完整相邻三份回复轮，再交付一轮同样不足。 | 钟失效本步记录 UNKNOWN 并中断失败连续性，后两轮为 SUSPECT（1）、UNREACHABLE（2）。旧 ONLINE 同样即刻转 UNKNOWN。时钟恢复后以新完整有效轮重建，其他 signer 的私有状态独立。依据 C2 §4、FS02-C §3 及冻结 P04、G04。 |
| R01/R05/S02 · 同一事件较晚重投 | 最初交付一个产生未释放动作的事件；同身份、同事件 ID 及内容在较晚时刻重投，尝试位置单独递增。使用仍合格的对照及已到期限、lease 等号、budget 过期或当前输入失效的变体。 | 原决定回执与稳定动作身份保持幂等；重投不会重新消费旧观察、刷新期限、追加签名或产生第二次效果。尚未释放 propose/sign/submit 的资格在重投交付时按当前时间和当前守卫核对，失资格或已销记时不能再次暴露为当前可释放。已广播/不能证明未广播时，仅沿用原 hash 的对账路径。依据 C2 §§3.1、7–8、FS02-C §§2–3、公共合同 §§3、5 及 P1。 |

固定 Regional BFT gitlink `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6` 的 DESIGN §3.1 可从本地参考仓库 Git 对象读取。Commonware `2026.10.0` 的 Simplex certification/finalization 和 `N3f1` profile 给出 PoC 五人地区的四签门槛，独立于四份探测应答与治理 2/3。这里只检查治理组件转移及其持久状态。

本复核线程 `01a221b1-eeb2-7380-96e8-6bedbed7c95d` 的保存 turn context 显示 `gpt-6.2-sol/xhigh`。项目 `.codex/config.toml` 配置 `service_tier = "default"`。保存的 session meta 和 turn context 缺少服务档/Fast 字段，实际服务档未由该记录确认。
