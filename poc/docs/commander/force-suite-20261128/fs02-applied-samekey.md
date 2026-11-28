# FS02：F15 同键 APPLIED 最小修复合同

来源先行独立核对：bft_spec（6.2-astra/high）已确认。当前治理生产owner仍FS02；G1不改该文件。

- v10 `formalization_v10/09_finality_rules_zh_v0_1.md:116–117,269–272,282,290`：同键先处理真实L1位置的控制，再Expire。
- C2 `poc/docs/milestones/多签委员会轮换状态机规范.md:162–187`：真实控制位置FINALIZED→APPLIED并释放原请求槽；首合格实体入G前不得RECOVERED。
- F1 `poc/docs/milestones/Force专项测试规范.md:63` 的F15包含同键向量。当前K2/K3/K4固定轨迹不触发此边界，不阻塞G1首条纵向路径。

## 已确认缺陷与预期

原受验 `adf96aa687f737ba36135dd5aecf24de2c13fdc2` 的governance.rs约1167–1175，用 `deadline_us <= at.key_us` 误拒有效同键APPLIED，提前返回WRONG_APPLIED_DUTY，未完成request.rs原对账。只将不合法的过界条件收敛为 `<`；branch、实际L1位置、请求身份、发送前预算和首块严格截止全部保留。

设公共Force键a、缺高Expire键d。前态：匹配L1位置的FINALIZED请求，目标β开放，Tail NEXT，公开覆盖/材料齐，无中间控制，新SessionEnd晚于d。a=d−1µs时记APPLIED/释放槽/首块观察；a=d时先在Force完整重放位置APPLIED/释放槽/开β+1，再在同键有效Expire完整位置HALT；G保留、不得RECOVERED。a=d+1µs且缺高一直未填，Expire已HALT，实际Force应NOOP；伪称APPLIED继续拒绝。

恢复监视的 `pc.key_us>=deadline_us` 是否在Force位置过早记BUDGET_EXCEEDED仅为未复现线索；用同一等键最小回归区分两个完整位置并报告，不凭静态线索改另一套时间/监视系统。若发现实测违约，先给来源/实际输出与最小修订合同。

## 路径与交付

原FS02聊天/managed工作树继续，先保持原分支及证据；源代码唯一writer为Builder，限governance.rs上述最小guard及已有tests/fs02_component.rs必要目标回归（或自有inline tests），专属docs/independent路径正常。不得改G1 Hub/events、其他生产模块、shared schema/mod/Cargo/lock/子模块。来源独立预期先于实现，具名候选独立复核，再同SHA Tester只跑本边界与直接相关旧目标。不重跑整套Authority/矩阵/端到端。build取heavy lock让G1/FS03优先，数据盘单独目录。交完整SHA/API、命令/输入/输出/hash和边界；不把组件向量当完整F15/F1通过。

## 修订 v2：已复现的同键恢复监视（2026-11-28）

原b500 APPLIED guard及四个直接目标已由独立复核/同SHA Tester通过，原报告/合同pin不改绑。新增实测：在F=(d,Force,L1(p)) APPLIED并释放槽后，匹配β/cid的NEXT观察仍未到有效同键Expire，却因key>=d提前记BudgetExceeded(F)。独立6.2-astra/high再次源优先核对v10§3.3/C2§7和真实Tester日志，确认该行为违约；协调接受原FS02的applied-samekey-monitor-revision-proposal.md逐事件v1建议。

新候选仅改governance.rs::progress_recovery及原fs02_component直接回归：同键F观察保持Waiting；随后适用E=(d,Expire,Height(next_missing))且同branch HALT/G未变时，在该步记BudgetExceeded(E)，比较完整位置。两步请求始终Applied(F)、槽空、无Recovered。不得只把>=改成>而错过E当步；不得按case_id或固定42s/height2分支。使用已有pc/branch/duty/next_height和已有公共全序；原发送预算、及时首G严格界、过键判定和已有SessionEnd合法行为不降级。

逐事件向量无需新增Activation/shared DTO/时间引擎。读者跳过截止点时，过键pc只能证明已过键，不能冒充精确生效的截止位置；失效timer/更早SessionEnd等若现有材料不足，明确能力边界与最小接口缺口，不补造位置或扩大系统。若无法保持已有行为而需跨owner/API变化，交协调后再修订，不能自行放宽。

原工作树/同一活跃FS02 turn继续，先冻结local v2来源预期再Builder唯一writer；新具名commit（不amend b500），独立复核和少量同SHA Tester仅重放这条完整位置回归与直接受影响目标。G1 K4不触发此边界、不抢其重锁、不热替运行中的binary；修复待后续同版本集成。组件F15仍不冒充端到端全F1通过。
