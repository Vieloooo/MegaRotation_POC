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
