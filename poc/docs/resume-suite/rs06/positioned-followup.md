# RS06 X05、T11、T14 定向输入

本切片接续 E3b 对账与配对提交 `a2a6185bf8cf121e78c57bb4d849fd70729f7526`。新增七个 Scenario，以命名 B1/E2 输入派生，沿用原种子、材料绑定和服务停启。此前 36 份 Scenario 原文件逐字节保留。X03 与 X06 继续复用已登记的具名场景。

## 真实输入与 RS05 判据

| 用例 | Selector 的实际触发和匹配 | RS05 需保留的判据 |
|---|---|---|
| `B1-x05-before-cut` | D B 已实收 RESUME 配对收据，在生成该切面之前的真实持久 checkpoint。 | 从该 checkpoint 开启同一读者，输入只能来自本人的 L1/DA。切面生成后和 genesis 独立重放逐项一致。 |
| `B1-x05-after-apply` | GFR B 已持久应用同位置 RESUME 后的真实 checkpoint。 | 同一 pc、分支、G、锚与 CID，重投控制仅产生原有一次应用。 |
| `B1-x05-after-first-batch` | 同一次实际新锚上首个从 `target+1` 开始的原批次成功收录后，D B 的真实 checkpoint。 | 用真实 Inbox/DA 原件恢复该读者，逐高 D/DEP、origin、native hash 与根同 genesis 独立重放。 |
| `E2-t11-late-expired` | 把具名本地测试委员会已经授权的 h68 原交易放至 b41。 | 实际成功时，act=92 秒、h69 Expire=91 秒。先关闭旧分支并对齐，然后 HALT，无可运行分配。原交易回滚或缺相应收据则按实记。 |
| `E2-t11-expire-equality` | 消费具名本地测试委员会已经授权的 h67 原交易，外部放行槽 b40。Selector 使用同一具名输入中已验证的 raw/request 摘要。 | 实际成功时 act=Expire(h68)=90 秒，真实 tx/log 顺序内先控制和分配，再处理同键 Expire。仅看最后 HALT 无法区分该臂和过期臂。 |
| `B1-t14-fill-wait` | GFR B 实际等待同一切面 h′ 的逐高必需原件，原件保持至 77.200 秒。 | B 在原位置整步 WAIT，原有分支与 pc 保留，补齐后原子应用。A 的原件和进展另记。 |
| `B1-t14-first-child-wait` | GFR B 已持久应用同一切面 h′ 后，只扣自己的 h′+1 必需原件至 86.200 秒。 | B 的 h′ 对齐及合法分配仍在，首子块的具名 WAIT 和原位恢复另验。其他读者或实际四名可参与节点仍可进展。 |

T11 的 h68/b41 和 h67/b40 均为 §5 第 169 行规定的单独状态机验证。主线自动治理仍用自己的目标选择。定向臂消费本地注册测试委员会实际授权的原件，保留同一个合约收录、验签、nonce 和 cut。两臂在缺 raw 或 request 摘要时保留缺项。directed_only 启用时，runner 从具名原件直接生成 directed_authorization，包含 raw_tx_sha256 和 request_sha256，无需另签或人工授权。cursor 以下和等号回滚、SessionEnd，以及 T14 的 D 超目标和错锚，继续采用各自原有定向验证。[§5 定向状态机验收](../../milestones/RESUME专项测试规范.md#L169) · [具名输入与 checker 对接](checker-positioned.md)

## Hub 调用

这些是 [已有 Boundary API](boundary-api.md) 的追加类型。父模块和实际调度仍由 RS01 持有。

```rust
// 新 TxClass。target_height 来自实际已授权、已释放的请求原件。
VerifiedResume { target_height: u64 }

// Decision 增加 restart: Option<RestartRequest>。
// 新 Observation。
RestartPoint {
    reader: ReaderId, phase: RestartPhase, pair: &'a ResumePair,
    checkpoint: &'a FileRef, recovered: Option<&'a RecoveredBatch>,
},
Restarted {
    request: &'a RestartRequest, loaded_checkpoint: &'a FileRef, raw_ref: &'a FileRef,
},
ReaderResumeApplied { reader: ReaderId, pair: &'a ResumePair, application_ref: &'a FileRef },

// 新 ReaderObject。只有真实逐高验证依赖才可传入。
ResumeDependency {
    position: L1Position, tx_hash: Hash32, height: u64, phase: MaterialPhase,
}
```

`RestartPhase::{BeforeCut,AfterApply,AfterFirstBatch}`。最后一臂的 `RecoveredBatch { accepted: AcceptedBatch, branch: u64, parent_native_hash: Hash32 }` 取实际成功 receipt 和真实批次父锚。三臂均先通知 `ResumeFinalized`，应用后臂先提供 B 自己的 `ReaderResumeApplied` 原始引用。最后一臂另通知 `ResumeActivated`。实际 checkpoint 写盘后调用 `RestartPoint`。Hub 调 RS02 的真实重开入口，再将同一个 `RestartRequest`、重开载入的原 checkpoint FileRef 和真实 restart 证据传回 `Restarted`。重复相同请求无第二次动作。实际身份、公用输入和 checkpoint 后重放由 RS02/RS05 各自核对。

`MaterialPhase::{Fill,FirstChild}`。先通知 `ResumeFinalized`。首子臂在 B 自己应用同切面之后调用 `ReaderResumeApplied`。传 `ReaderOffer` 和新的 `ReaderObject` 时，交付对象必须是原件的真实 FileRef。Hold 在读取权限实际释放之前生效。预绑定的完整 DEP 或配置 bytes 保持原样。若 Hub 仍缺逐高分送接口，标记未命中或未运行。禁止以扣整份切面代替首子块缺项。

仍使用既有 `run.py execute --case ...` 和独立 review card 命令，详见 [串行矩阵](../../../scenarios/resume-suite/boundary-matrix-serial.json)。当前七臂均为 `PREPARED / NOT_RUN`。
