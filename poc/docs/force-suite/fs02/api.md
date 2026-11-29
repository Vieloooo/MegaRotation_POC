# FS02 接线说明 · FS01-R1

共享 DTO 取自 FS01-R1 `899e7698e3a99a86063fc08b51c139c2ffdf6946`，本分支对应 `f0afd2c9806f53786f9e572f1b7033b783b328b2`。以下 Rust 调用对应已编译并完成独立静态复核的候选 `adf96aa687f737ba36135dd5aecf24de2c13fdc2`。Python port 同属该候选；约定组件与实际 Authority 运行范围见 [测试报告](test-report.md)。行为与边界见 [FS02-C v1](task-contract.md)。

## 在 Hub 内安装

共享路径为 `poc_native_runtime::m1_smoke::force_suite::types`。FS01 使用 `pub(crate) mod governance; pub(crate) mod policy; pub(crate) mod probe; pub(crate) mod request;` 在同一 crate 的 `m1_smoke/force_suite/mod.rs` 登记 `governance`、`policy`、`probe`、`request` 四个同级模块，使 Hub 可在 crate 内调用。每次运行以 `State::new(run_id, config_hash)` 建一个治理状态，内含三份独立 signer 状态与一个请求槽。`Config { public, expiry_us, grace_us }` 取本次公开 profile。快速向量和 Hub 共用 `State::step`；受控调用走 `State::reduce(self, &cfg, &codec, event, archive)`，其内部调用同一个 step。[R1 类型](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/types.rs) · [组件入口](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/governance.rs)

| 已交付材料 | 构造一个组件事件 |
| --- | --- |
| 地区探测 | 对每个固定 pid 用 `probe::challenge(run_id, config_hash, pid, round, origin_us)` 生成 R1 ProbeRequest。RegionPort.probe 由对应身份用注册 Ed25519 私钥在探测域签原 challenge 字节；保留真实收到的 ProbeReply 与 received_us。闭轮时归档 ProbeReport 的 region、round、五份 requests 与 replies 原序；各 signer 按各自收讫顺序调用 `state.probe_event(envelope, signer, origin_us, region, round, &registry, report_bytes)`。函数校验 raw_ref 摘要、挑战及 RegistryRecord.identity_key 并逐份验签。Final 使用单独的区域 BLS 材料。[探测实现](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/probe.rs) |
| 公共读者 | `Event::observation(SignerObservation, Observed)` 接受该 signer 的已交付 DTO 和从其引用解出的事实。接线方核验 FileRef 路径、内容、来源与位置，用该读者自己的已验证公共前缀/GFR 得到职责、NoEligiblePlan/source、下一缺高、行政/分支 policy、历史 proposer/floor 与链上号，用已交付 ClockSample 及收到时刻提供钟证据。函数核对 NEXT cid、两组 tip 匹配和 Espresso pc 等条件。只有真正提交的 G physical 追加可形成 Physical，保留 result、native hash、q_avail 与接纳位置。G′ 逐高材料与 D/优先恢复理由取相应读者的真实记录。尚缺的输入保留 missing/None。 |
| 预算与异步回报 | FS01 逐人交付 `L1Port::submission_budget(signer_id)` 的当前承诺；用 `Observed.budget = Some((原 SignerObservation.submission_budget_ref.clone(), 从该 FileRef 核验解出的 SubmissionBudget))` 传入；组件要求原引用存在且完全匹配，接线方验证原字节与 commitment_ref 对应本治理 lane。其余输入走 `Event::delivered(envelope, signer, Input::…)`，包括 Poll、SignDue/Signed、Prepared、Receipt/Removed、Resolution、Delivery、Reload 和存储缺口。收录回报绑定原 hash、规范 block/tx/log 与是否 finalized。Resolution 单独来自 GFR 实际处理的位置与生效结果。 |

## 准备、持久提交与释放

1. 通过 `governance::AuthorityCodec` 的 digest/sign/verify_signature/verify_prepared 接真实密码边界。Python `GovernancePort(output, config_ref=…, authority=…, caller_key=…, member_keys=…, chain_id=…)` 使用实际 Authority 域及三名成员。其 `request_digest`、`sign_request`、`verify_signature` 处理生产 payload 与恢复地址；`prepare(request, signers, nonce)` 使用 driver 给定 nonce 生成规范 calldata 和原 tx，持久保存在 `governance-transactions/<16位十六进制request_id>.json`，`get(request_id, digest)` 校验并取回。接线方实现 Rust 与该 port 的调用/转换，核验 PreparedTx 的签名集合、caller、nonce、原字节和 Ethereum hash，再交 Prepared 事件。[Python port](../../../scenarios/force-suite/governance_port.py)
2. `reduce` 的 archive 回调按真实材料返回 `ActionRefs { payload, proof, actor, raw_transaction }`，内部经 `Effect::materialize` 得到 R1 GovernanceAction。sign 引用个人签名；submit/reconcile 必带原 raw tx 引用、nonce 和 hash。一次持久提交 `SignerStepOutput { new_state, decision_log, pending_actions }`、输入身份及稳定动作 ID；失败时从上次持久状态重试。核实 Grant/Ack 与 journal 后，按 pending_actions 顺序释放。原始 `Step.actions` 还用于审计；释放采用当前状态过滤后的 pending_actions。
3. `Effect::action_id()` 对 propose、各 signer 的 sign 各自稳定，submit/reconcile 共用 `gov/{request_id}/submit`。已知未广播的废弃/过期提案销记其未释放动作并保留旧签名；重放旧日志不能释放旧签。已释放或状态未知时，以原 ID/hash 查询或原样重发。首次广播交唯一 driver 的 `L1Port::enqueue(L1Enqueue)`，含 governance lane、action_id、raw_tx_ref、tx_hash、nonce、request_or_job_ref、release_seq。逐笔回送真实 receipt 和 GFR 结果。

## 离线切面与接线状态

在最近治理 COMMITTED 行调用 `state.checkpoint(&through, trace_line)`。保留含末尾 LF 的原始 trace 行；在 R1 Snapshot 中引用所得治理字节、region_journals 与 public_readers。恢复用 `State::restore(&snapshot, run_id, config_hash, trace_line, read)`，read 按受限归档路径返回原字节。自 through.seq+1 按实际交付顺序重放相同事件、比较动作与创世重放，离线期间不向 L1 释放。

本说明覆盖组件函数、R1 DTO 和交易准备 port。live Hub 的 Grant/Ack 释放、读者解引用、真实 AuthorityCodec 桥与 Anvil 收录回送、FS03 的 G′/D 数据均待集成候选接线验证。
