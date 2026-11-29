# RS02 上游组件

以公共接口冻结点 `14ee0fd71fb82bf1bf6d256780cebb4b4e93e91a` 工作。RS01 接口为 `6078652e6f44a7442894497990311e7d4aa5e33e`，独立预期为 `051f1867ad92ead813f64b30ce45e0b4e54ab656`。接口和专项分别冻结端口、受控输出及验收时间。 [接口 v1](../../contracts/resume-suite-v1.md) · [RESUME 专项](../../milestones/RESUME专项测试规范.md#3-上游公开中断短停长停断续停机)

## RS01 接线

- 在 `resume_suite/mod.rs` 注册一行 `pub mod upstream;`。用 run 根、绑定的公共配置、验证 profile、GFR 参数和 Espresso source 新建 `upstream::Upstream`。首次 Poll 由 Hub 调度。
- 每次受控交付调用 `upstream.port(delivered_bytes, &bridge_inputs, &stops).step(at, input)`。为 `BridgeInputs` 提供 Publisher 实收的公开验证材料。为 `StopLedger` 提供经验证的公开生命周期投影，独立 Publisher 读者标识见 `Upstream::publisher_reader_id()`。
- 区域引用使用 `BridgeResult::encode_store()` 作为 ancestry_ref，封装 descriptor、物理祖先和锚证据。final_ref 是原始 Final，body_ref 是目标 canonical block，ack_ref 是原始已提交 Native Ack。Hub 凭 Grant/Ack 核对同一 pid/cid/hash/body 并发放读权。组件复核四项摘要、结果键、高度与正文/Final 字节一致性，再用既有 Publisher 原生验证器验证入队。
- 发布真实 `Queued` 回执后先匹配 `publisher_before_submit`。停服及同 tick 的定时故障先于提交 Poll 生效。同一端口、同 tick 的 Wake 可以合并。同一逻辑事件重投保持 event_id 和 producer_seq。
- `Finalized` 引用规范 PELG，由 Hub 按具名读者独立送达。 `PublisherPath` 使用 `region/0` 至 `region/2` 作为 PublisherPath stream 的 object_key，按成员分别送达、扣留和应用撤回。接收者用事件坐标和 evidence_ref 绑定收到的证据。

## 证据与测试

`raw/upstream/events` 保存队列入列、控制服务停启、提交、首完整公开和排除依据，`raw/upstream/espresso` 保存每个 finalized q 的 PELG，`raw/upstream/endpoint` 保存提交与路径探针的入站凭据。队列使用 `raw/upstream/publisher` 的同一持久 store。停启在受控服务边界执行，生命周期行记录重开时的 store generation、任务号、阶段、尝试计数及结果摘要。排序不依赖 Publisher 处理心跳。探针在同一提交端校验和持久化定向挑战，通过后可提前取得路径证据。新区块公开由含真实证明和正文的 finalized 结果另行取证。

独立测试入口由 Cargo 自动发现。测试 target 直接接入 RS02 模块，RS01 可独立注册父模块。组件以真实 Commonware 4/5 Final、测试锚和 Native Ack 引用夹具驱动。真实 Ack、GFR 采纳、治理和链上交易由集成运行提供。

```sh
flock /tmp/megaroation-poc-heavy.lock cargo test --locked --offline \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --test rs02_upstream -- --nocapture
```

在已有目录设置 `RS02_EVIDENCE_DIR` 可保留每个组件臂的原始产物。测试密钥和运行种子固定，虚拟时间由测试调度输入传递。
