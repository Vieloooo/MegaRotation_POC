# RS04 治理端口

`m1_smoke::governance::resume::Committee` 实现冻结的 `GovernancePort`。调用方用本轮 `PublicConfig`、N、run ID、注册委员会和 Authority 域打开专属证据根。端口按 signer 保存 Clock 租约、q/θ 序列、发布路径、批次视图及闭轮探测。恢复理由与签署资格分开记录。两个不同 signer 签名后等待广播时点，逐人复核后才返回 `Submit`。Hub 在同 tick 的读者输入之后交付广播 `Poll`，负责实际放行和 `release_seq`。

## 接线

- `Host::read_signer` 只解析该读者已收到并验证的材料。大小写和摘要沿用 `FileRef`，RS04 校验字节 SHA-256。Clock 的 JSON 形状为 `ClockMaterial`。节点号为 `100 + signer_id`，域与 profile 绑定。以原有 `signer-{id}` 交付名和原始 event ID、序号、产生及送达 tick 对齐 `Delivery`。
- `tail_ref` 解析为 `TailMaterial`，含 duty、重放 pc 和已公开处理的 HALT 位置。`g_head_ref` 解析为 `NativePrefix` v1，含创世高、连续 native hashes 和实际重放证据 `source_ref`。`DeliveryView.d.prefix_ref` 读取 RS03 的链式 `DerivedPrefix`，逐段校验 reader、摘要、前链、创世及 native/physical 父哈希，核对 tip 高度、hash、执行后根和同读者已验证 L1 中的 origin。审计保留原 D 引用。`history_policy_ref` 读 `HistoryMaterial`，含同一重放边界及 finalized L1 处的授权、候选启动证据和请求对账信息。上述类型位于治理叶模块 `policy.rs`。
- `DeliveryView.pending_advance_bound` 是已知在途批次能推进到的绝对高度上界，`pending_bound_through_block` 必须覆盖预算上端对应块。四类交付服务分别持有就绪证据。RS02 的 `PublisherPath` 独立送达三个读者，通过原 Publisher/endpoint 身份绑定就绪与撤回。接口承载的是组件核验过的证据，适配层负责核实原始 GFR、D、排序和服务能力再构造输入。
- 已认证的闭轮报告沿用 Force `ProbeReport`。只读已闭合的轮次，校验每个注册身份、challenge、回覆时点和签名。单份 `ProbeReply` 无法独立授权。RS01 可以沿用 Force 的探测调度和按 signer 交付闭轮报告。
- `ports/governance.py::GovernancePort` 由统一 L1 端口使用实际部署的域和注册密钥实例化。它复用 Force 的地址排序与原交易持久化、M5 的 RESUME 摘要与 calldata。通过 `reply(port, command)` 提供 identity/digest/sign/verify/prepare/get。Rust 只在统一 driver 给出可用 nonce 后预备交易。
- `Host::control_position` 可调用 `resume::driver::control_position`，传入同一 driver 已校验的规范块。助手校对交易及配对日志的位置、request/seq、目标、signed origin、policy 和实际 act。收录、最终化和公开应用分别送达。已释放的原交易按同一 nonce 和字节对账，GFR 应用前保留请求槽。实际锚块 origin 和首个 G/D 由 RS01/RS03 的切面及派生证据提供。

## Force 与 RESUME 共用请求槽

新 profile 使用 `Committee` 的同一个 `Requests<ControlIntent>`。统一 Hub 把 Force 观察交给旧 reducer 的 `observe_for_shared_slot`，再通过 `Host::force_assessment` 调用 `assess_for_shared_slot`。被动入口只维护验证证据，没有签署或提交权限。RESUME 与 Force 都在同 tick 的实际交付处理结束后由 `Poll` 仲裁。已验证的恢复理由优先于新 Force。任一类型已有预留、已签、释放未知或 finalized 未应用时占同一持久槽。

`Host::control_replay` 返回绑定准确位置的 `ControlReplay`。`applied` 区分 GFR 应用和已处理的 NOOP，两者均释放相应请求。接到已验证的新分支后同步维护 Force 被动观察者的 `advance_shared_branch_floor`。已应用控制的公共位置会持久化。两类提案均只消费覆盖该位置的 signer 观察。旧 Force 专项仍用其原入口。

## 复现

在当前 managed worktree 内用 Rust 1.95.0、锁定离线依赖和带 coincurve 的 Python。设置 `RS04_EVIDENCE` 为每次运行新建的专属目录，`RS04_PYTHON` 为解释器路径。

```bash
flock /tmp/megaroation-poc-heavy.lock cargo test --locked --offline \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --lib rs04_ -- --nocapture
python3 -B -m unittest discover -s poc/scenarios/force-suite -p test_governance_port.py
```

Rust 向量经过同一个 `GovernancePort::step`，使用具名逐 signer 交付、认证探测和实际 EIP-712 签名。输入前缀和重启对账收据为受控夹具。独立 Anvil 对照另保存原始 RPC 和 driver 记录。在命名的集成候选上仍须运行实际 P1/E3b/B1 与恢复后 G/D 路径。
