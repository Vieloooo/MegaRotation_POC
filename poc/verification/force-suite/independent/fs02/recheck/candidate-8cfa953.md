# FS02 独立静态复核 · 8cfa953

候选 `8cfa953350060bd40b08b1bba750151261b74835`。先保存 [来源期望](source-first.md)，后用 `git show <SHA>:<path>` 读取候选和组件夹具。下列行号属此 Git 对象。`governance.rs`、`request.rs`、`probe.rs` 均位于 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/`。状态为四项静态不符合。下列输入推演供复放，旧候选未执行 Rust，未重跑 port。

| 结论 | 来源与候选位置 | 最小输入与静态影响 |
| --- | --- | --- |
| B02 · 本人 budget 引用缺失仍可取得资格 | 公共合同 §§3–4，FS02-C §3，冻结 B02。`governance.rs:460–489,504–538` 将 `observed.budget` 直接安装，完整 tip 只依赖通用 `missing` 等条件。`:257–259,339–350` 只把 `submission_budget_ref` 写日志，实际守卫只读解析对象。 | 交付三个连续、有效、已追齐的 q/θ 观测，R0 停产至 14s、已授权 R1 有新鲜四应答轮，预算预计最迟 24s 收录，观察 `missing=[]` 且 `submission_budget_ref=None`。守卫可产生 `STALL_ELIGIBLE`、日志 `budget_ref=None`，由 `:1372–1389` 预留提案。两个同类 signer 的后续签名/提交守卫共用该资格函数。该输入覆盖交付引用与解析对象不相符的拒绝边界。 |
| J01 · 已准备但可证明未发的原交易无法保存在请求历史 | C2 §§7、11，FS02-C §§3–4，公共合同 §5，P1 §§1–3。`request.rs:135–155,179–185` 仅允许在转为 `SubmittedUnknown` 时保存 tx，快照校验甚至要求 `prepared.is_some() == released`。`governance.rs:1310–1344,1444–1461` 先撤销失资格提案，后处理 `Prepared`；撤销后无单独留档路径。 | 两签齐备后，沿当前请求交付合法 `Prepared` 原交易并制造预广播取消。若先让 `Prepared` 通过，两动作合并，同步占用原交易的 `SubmittedUnknown` 槽，即使外部证明尚无广播，本步入口也没有可表达该状态的路径。若 `Prepared` 与等号到期或 payload 改变同次处理，旧请求先 `ABANDONED`，快照序列化 `State`（`:836–847`）时历史只有签名、序号等字段，原 tx/hash/nonce 未装入。保留 request 预留记录不足以重建完整审计。 |
| P04 · ClockUnsafe 保持地区旧状态与连续失败数 | C2 §4，FS02-C §3，冻结 P04、G04。`governance.rs:45–59,958–968,1240–1257` 识别不安全 Clock 后只清公共 tips，地区 TTL 分开处理。`probe.rs:231–266,270–291` 只在过期或不可用调用中打断失败计数。 | 某 signer 在 1.300s 收 R1 三回复轮→SUSPECT/1，1.400s 用 `Poll` 到该 signer lease 等号，仍在探测 TTL，随后恢复该 signer Clock，2.300s 收相邻三回复轮。旧候选租约等号无 UNKNOWN 记录，第二轮变 UNREACHABLE/2。应本步 UNKNOWN，复钟后第一完整轮 SUSPECT/1。 |
| R01/R05/S02 · 较晚重投旧事件用上个唯一事件时刻核准动作 | C2 §§3.1、7–8，FS02-C §§2–3，公共合同 §§3、5，P1 §1。`governance.rs:923–944` 在记录重投尝试时间或复查前返回缓存 `Step`。`:747–786` 对 propose/sign 只看旧 `ticks_us`、储存/槽位与 payload，对 `Submit`/`Reconcile` 只看同一 UNKNOWN 交易。 | 14.000s 提案并输出未释放 Sign，令当前唯一事件仍在 15.000s 之前。15.000s 用新的 trace.seq、原 event_id/source_seq/原内容重投，不插入 Poll。旧候选保留原回执是正确的，但 `reduce` 可将到期 Sign 再列为 pending。也可令重投仅跨租约或预算有效期且年龄未到 1s，当前资格同样无检查。材料只表明组件返回过期的 pending，并无实际对外签名或广播证据。 |

不依赖 Builder 解释即可确认上述控制流。作用范围为单一确定性治理组件。FS01 的 Ack 和交易 driver、真实 Authority、历史 Plan、公开 reader、全局恢复，以及 F1 K1–K4 和长跑需要独立的同版运行证据。
