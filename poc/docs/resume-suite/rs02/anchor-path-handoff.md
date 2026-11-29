# RS02 锚准备路径

按委员会规范 §12 检查预计获选地区当前能取得并核验状态。E2 使用该 signer 自己当前的 D 锚材料。最终锚由实际收录位置的切面产生，Ready/Enter 仍在激活后取证。

## 给 RS01 的调用面

- `host.plan_anchor_path(at, reader, region, branch, named_da_delivery)` 从该 signer 已收到的 RS03 `DeliveryView` 固定 L1 基础和当前 D 结果。缺材料返回 `None`。当前头来自已接纳批次时，提供与该头对应的同读者 RS03 原始 DA 交付凭据。E2 的 deposit-only fallback 可以直接使用当前 D 材料。
- 将请求引用和其中声明的材料交付候选区的只读状态服务。在该地区实际处置受控工作时调用 `anchor_path::retrieve_at_region(&request, pid, work_delivery, &region_bytes)`。保存返回的实际服务回复字节，在 Hub 提交后交给 `host.finish_anchor_path(at, &request, &work, &committed_reply_ref)`。验证并绑定同区现有认证闭轮，随后由 Hub 独立投递返回的 `SignerInput::AnchorPath`。
- 缺材料、路径断开或工作超预算时，`host.withdraw_anchor_path(at, reader, region, branch)` 产生撤回证据。已有正证据须通过正常的逐 signer 释放链路撤回。Host 不从其他 signer 的前缀补材料。

先对该 signer 调用既有 `observe`，再以同读者的 `PublicReplayState.branch` 发起路径检查。请求保留这次实际 GFR 引用。若提交时已换分支，证据保持未就绪。若 `finish_anchor_path` 返回 `None` 源于实际失效或超时，像取回失败一样调度撤回。过期旧工作也可直接忽略，并等待新一轮实际观测。

## 分波调用

```rust
// Named signer/event scope, after its actual RS03 view is visible.
let Some(request) = host.plan_anchor_path(ask, reader, region, branch, named_da_delivery)?
else { return Ok(None); };

// In the distinct regional service grant, after delivering request.reference()
// and request.materials() to the regional byte reader.
let Some(work) = anchor_path::retrieve_at_region(&request, member, grant, &region_bytes)?
else { return Ok(None); };
let reply_bytes = work.reply_bytes()?;

// After Hub durably commits the service reply under committed_reply_ref.
let Some(output) = host.finish_anchor_path(commit, &request, &work, &committed_reply_ref)?
else { return Ok(None); };
// At the separately scheduled recipient event.
host.receive(actual_signer_delivery, reader, output)?;
```

上述代码仅展示三个返回 `Some` 的分支。三个方法的返回类型分别为 `PortResult<Option<Request>>`、`PortResult<Option<Work>>` 和 `PortResult<Option<SignerInput>>`。可编译的完整分支示例为叶测试中的 `rs01_call_example`。Hub 使用真实已提交回复给 `committed_reply_ref` 赋值，同一 signer 的现有 Force 认证闭轮从 `receive(ClosedProbe)` 进入 Host。取回成员须在该区的现有闭轮中有一条已认证回复。委员会的 ONLINE 门槛仍为原有 4/5。

E2 可以在 b31 产生恢复理由前对最新可见的 h1 发起工作。证明绑定发起时的 D/L1 依据，同一分支上该具名 L1 祖先仍可核验时可继续使用新鲜证据。也可在 b31 后对实际回退后的 D 头发起，按真实完成和送达时间计算最早可签时刻。当前行是 fallback 时核验同一读者的完整窗口前沿。当前行来自已接纳批次时，传入 RS03 实际 `live-da-delivery` 证据和由它引用的正文。区域服务检查请求、D 状态和所需 DA 的原始字节，核对 native hash 和执行后状态根。Hub 微秒时间从发起到服务实际提交的间隔须在现行 500 ms 准备预算内。后续投递不延长旧证据。撤回时刻晚于实际完成的取回优先于其迟到结果。

临时覆盖的 Cargo 检查和测试用原共享重任务锁运行。完整 E2 由 RS01 的真实区域服务调度和逐 signer 投递验收。
