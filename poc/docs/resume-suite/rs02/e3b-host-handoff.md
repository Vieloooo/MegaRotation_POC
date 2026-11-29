# E3b 单心跳的提议前接口

RS01 在已有 upstream 调用处，以 `port.step_with_ordering_gate(at, input, |candidate| …)` 替换普通 `step`。返回 `OrderingStep { outputs, finalized }`。普通 E1/E2/P1 继续用原 `step`。

回调收到 `OrderingCandidate { offered_at, origin: Option<Delivery>, empty_heartbeat, raw_ref }`。首次候选由 Hub 在首次实际 offer 的 tick 分配唯一真实 `origin`，其 produced/delivered tick 均为该 tick，随后使用已提供的原 `origin`。以本次实际交付调用 RS06 `Observation::OrderingOffer { origin, empty_heartbeat, raw_ref: &candidate.raw_ref }` 并映射为 `OrderingDecision { origin, route: OrderingRoute::Pass | OrderingRoute::HoldUntil(u64) }`。同一个 Poll 的多个候选分别分配。此调用发生在 Publisher attempt/实际组包与 q 分配之前。

按原路径释放 `outputs`。每个已提交 `Finalized` 后，按 q 取 `finalized` 中的 `OrderingFinalization { origin, offer_ref, q, theta_us, message_count, raw_ref }`，给 Boundary 的 `OrderingFinalized` 提供 `Some(origin.event_id)`、实际 q/θ/count 和真实 PELG 引用。常规候选无绑定时为 `None`。等待到指定 tick 使用原 WakeAt。持有的候选保持原身份和原顺序，重新放行后仍重核公共截止。按同一运行归档 Boundary 的命中、未命中与收窗回执。

已提出的记录仍依既有 `SimEspresso` finalization 和 ordering mode；插入门控不会过滤在途提案。E3b-reconcile 的真实 `ResumeReleased`、`OrderingTransitionApplied` 和 `ResumeReconciled` 继续由 RS01 接到同一原交易链。

留存对象的原始候选描述和已验证 payload 摘要在实际 attempt 预备前持久化。E3b 以实际 profile 的 0 backlog delay 让待发结果经过 selector。持续恢复时，已被取走的公开职责仍先向 Boundary 重新报原候选，再按 Publisher 的公开截止退休，无虚构 q。Publisher 结果调用顺序以原任务号和原 offer 序列为准。门控批准的 Publisher 结果不能越过较早留存的 Publisher 结果；独立空心跳可继续。

组件验证用真实 SimEspresso 和发布任务运行六窗口及在途提案对照，并核对 PELG 的原始摘要、q、θ 与 offer origin。测试控制端使用定向窗口输入，正式份的 Boundary 命中和未命中仍由同一次 Hub 按实际 gate 交付确认。实际 E3b-reconcile 对账链的因果观察仍在 RS01 路径。

## 已验证候选

`3f46baff45106fd625f67de1aab45030bb74ae13` 在共享锁内通过 11 项 upstream 组件测试。六个短窗口各有一条空记录 q2–q7，提议后 1 ms 最终化；持续恢复为 q8–q10。留存 h2 的原 offer 在 68 s 重报，零尝试退休且无 q。另以同一 q 的原始 PELG 证明在途非空提案保持 12.999 s 的 θ 并于 13.000 s 最终化。独立脚本核对 29 个新 PELG 关联，并确认 12 个普通臂和旧候选的 1,290 个文件逐字节相等。数据盘 `e3b-candidate.json` 绑定命令、二进制、命中/未命中组件原件及独立报告。实际 Boundary 的同跑结果与 E3b-reconcile 的完整因果链待 Hub 封存。
