# RS06 定向外部故障接口

基线 `153d488571b0c82490b4e85ac96b112b6b02352e`。RS06 独写 `m1_smoke/resume_suite/boundary.rs`。RS01 持有父模块、Hub、实收和唯一 L1 driver。注册 `pub(crate) mod boundary;` 后可使用以下接口。

```rust
pub(crate) struct Boundary { /* private */ }
impl Boundary {
    pub(crate) fn load(attempt: &Path, invocation: &FileRef, input: &BoundInput)
        -> PortResult<Self>;
    pub(crate) fn observe(&mut self, at: Delivery, input: Observation<'_>)
        -> PortResult<Decision>;
    pub(crate) fn finish(&mut self, tick_us: u64) -> PortResult<Vec<Receipt>>;
}
pub(crate) struct Decision {
    pub route: Route,
    pub receipts: Vec<Receipt>,
}
pub(crate) enum Route {
    Pass,
    HoldUntilBlock { block: u64 },
    HoldUntilTick { tick_us: u64 },
}
pub(crate) enum Observation<'a> {
    Tx {
        next_block: u64, origin: Delivery, intent: &'a TxIntent, class: TxClass,
    },
    ResumeFinalized { pair: &'a ResumePair, activation_us: u64 },
    ResumeActivated {
        pair: &'a ResumePair, branch: u64, anchor_height: u64,
        anchor_native_hash: Hash32, raw_ref: &'a FileRef,
    },
    BatchAccepted { batch: &'a AcceptedBatch },
    ReaderOffer {
        origin: Delivery, reader: ReaderId, object: ReaderObject, raw_ref: &'a FileRef,
    },
    OrderingOffer { origin: Delivery, empty_heartbeat: bool, raw_ref: &'a FileRef },
    OrderingFinalized {
        offer_event_id: Option<u64>, q: u64, theta_us: u64,
        message_count: usize, raw_ref: &'a FileRef,
    },
    Clock,
}
pub(crate) enum TxClass {
    Other,
    Resume,
    Batch(BatchRange),
}
pub(crate) struct BatchRange {
    pub branch: u64,
    pub first: u64,
    pub last: u64,
    pub parent_native_hash: Hash32,
}
pub(crate) struct AcceptedBatch {
    pub position: L1Position,
    pub tx_hash: Hash32,
    pub first: u64,
    pub last: u64,
    pub commitment: Hash32,
    pub raw_ref: FileRef,
}
pub(crate) enum ReaderObject {
    Cut { position: L1Position, tx_hash: Hash32 },
    L1 { block: u64, block_hash: Hash32 },
    Watermark { q: u64, theta_us: u64 },
    Da { commitment: Hash32 },
}
```

`Receipt` 实现 `Serialize`，字段为 `schema_version,run_id,case_id,plan,tick_us,delivery,status,reason,route,object`。`status` 为 `hit,release,miss`。Hub 将各原件按实际提交顺序归档，保留对应的 Gateway 提交/收录、具名实收、原始 PELG、前后队列。选择器的 release 回执表示同一物件到达放行出口，实际提交和读者执行另由原始回执证明。`finish` 给未匹配或未放行的规则一次显式缺项，重复调用返回空。

## 绑定与各交付点

- Runner 增加 `RESUME_SUITE_INVOCATION_SHA256`。调用方按实际 invocation 路径与该摘要构建相对 ATTEMPT 的 FileRef，传入已装载的同一 `BoundInput`。带定向规则的 invocation 同时绑定 `case_id`、`scenario` 和规范的 `boundary_plan_ref`。旧 `boundary_plan` 文字保留作为说明。普通 E2 无 `boundary_plan_ref`，选择器无状态效果。原始 v1 profile、seeds、旧归档和现有 service fault 继续兼容。
- `Tx` 只在已真实释放的原始 intent 进入唯一 L1 driver **之前**调用。分类来自真实签署请求或真实批任务。迟收控制只选第一笔 RESUME，区分 Force 和其他 lane。对实际 `next_block` 推后一块，保留原 action、raw bytes/hash、nonce 和请求引用。恢复首批在实际 `ResumeActivated` 后，绑定真实新分支、父锚 native hash 和 actual `first = target+1`，保留其真实 `last`。选中后只扣这笔原交易。b60/61/62 是外部放行槽，槽已过则报 miss。Gateway 继续出块，Hub 管实际 nonce 保留、排队与对账。
- `ResumeFinalized` 取已实际证实的配对收据，在目标 reader 的交付前通知。cut 只扣相同交易、同 `ResumeRecorded` 位置。L1 从该真实块起扣该 reader 的前缀。Espresso 从该 reader 首条覆盖真实 activation 的 finalized q 起扣连续前缀。DA 按实际已接纳 batch 覆盖指定高度选 commitment，分别扣指定 reader 的原始正文。Hub 对未放行的 DA 保持作用域不可读。
- `OrderingOffer` 在原物件打包、分配 q 或 finalized 之前调用，只接受真实独立空心跳候选。E3b 短窗从原 service fault 日程计算，左闭右开。每窗最多一条真实空心跳，其余待提议内容保持原样排队，直到持续恢复。既有已提议的真实物件照常最终化。若短窗出现其他 finalized 物件，记 miss 并保留原始 PELG。成功必须在同一窗确认经过放行的空心跳确实 finalized。正常恢复后复用原队列。
- Hub 对 `HoldUntil*` 保存原物件和 `origin`，到约定边界按实际同一时序再次 `observe`。重复等待维持同一边界，放行只留一次 receipt。同行为 ID 的异原件、改签后的替代交易或倒序输入按错误处理。选择器从不写 G/D、签名、治理状态或最终收录结论。

物件的 hash、job、切面、读者、原始引用及最后实际位置均出自生产路径。静态 v1 的 tick 服务开关照原时序执行。由动态选择器接管的旧文字/固定键等待在同名场景中改为独立 plan 绑定，保留场景种子、时限及其他 fault。RS05 继续从已提交的 v1 记录和实际 L1/DA 原件判定。

## 首轮串行矩阵

[机器可读顺序](../../../scenarios/resume-suite/boundary-matrix-serial.json)为 E2、E2 晚一块、B1、B1 晚一块、B1 恢复首批 b60/b61/b62、三种具名控制输入等待、DA 等待、E3b。先保留未施加定向门之前的原始请求与 Gateway 位置，再对照迟收臂。各臂均从自己的 Scenario 启动，用原有种子。E3b 后执行 E3b-reconcile，第二次停序须有同次原 RESUME 的实际释放和对账证据。

在同一通过独立复核且已完成 Hub 接线的干净集成 checkout 执行。二进制、review card 和 SHA 使用协调者登记值。每次创建新的尝试目录并由 runner 持唯一重任务锁。

```sh
RS06_DATA=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06
RS06_ATTEMPT_TAG="$(date -u +%Y%m%dT%H%M%SZ)"
RS06_SCENARIOS=poc/scenarios/resume-suite
python3 -B -c 'import json,sys; print(*json.load(open(sys.argv[1]))["cases"], sep="\n")' \
  "$RS06_SCENARIOS/boundary-matrix-serial.json" |
while IFS= read -r RS06_CASE; do
  if python3 -B "$RS06_SCENARIOS/run.py" --formal \
    --case "$RS06_SCENARIOS/cases/$RS06_CASE.json" \
    --candidate "$RS_SHA" --binary "$RS_BINARY" --binary-sha256 "$RS_BINARY_SHA" \
    --review-card "$RS_REVIEW" --review-card-sha256 "$RS_REVIEW_SHA" \
    --wall-limit-s "$RS_WALL_LIMIT_S" --output "$RS06_DATA/$RS06_ATTEMPT_TAG-$RS06_CASE"; then
    RS06_EXIT=0
  else
    RS06_EXIT=$?
  fi
  printf '%s %s\n' "$RS06_CASE" "$RS06_EXIT"
  test "$RS06_EXIT" -ne 4 || break
done
```

Hub 在目标 L1 槽的 `Mine(block)` 之前重投扣留原件。重投放行后的同一逻辑投递仍由 Hub 既有幂等边界去重，共用 caller nonce 由 driver 管理。参考首次可收录块已偏移时保持实际推后一块，并留 reference miss 作为覆盖偏差。原物件第一次出现时已到等待目标则留未施加门的 miss。Hub 保存 `runtime/boundary-receipts.jsonl`，runner 绑定同 run、case 和 plan 的 FileRef、各 hold 与 release 及短窗确认。含 miss、缺放行、缺具名读者或半行的边界封包保持不完整，完整协议判定继续交 RS05。

## 已核对范围

7 项 Rust 叶检查和 10 项 runner 测试覆盖摘要绑定、原 E2 兼容、迟收原交易重投与漂移、实际新锚三槽、具名控制输入和 DA、E3b 已提议内容及停机闭端点。RS05 12 项自检与 40 份生成文件对照通过。Rust 用已构建原生 crate 的公开类型和缓存依赖在独立叶测试中验证。正式矩阵为 `NOT_RUN`。

原生输入预检另覆盖 E2、B1 具名 L1 等待、DA 等待和 E3b，状态均为 `PREPARED / NOT_RUN`。

## E3b-reconcile 的实际释放触发

`Decision` 增加 `ordering: Vec<OrderingChange>`。每项含 `mode: EspressoMode, tick_us: u64, cause: Delivery`。以下三个 `Observation` 接在实际 Hub 位置：

```rust
ResumeReleased { intent: &'a TxIntent, release_ref: &'a FileRef },
ResumeReconciled { intent: &'a TxIntent, reconcile_ref: &'a FileRef },
OrderingTransitionApplied { change: OrderingChange, raw_ref: &'a FileRef },
```

`ResumeReleased` 只消费当前运行第一笔已由 Gateway 实际发出的原始 RESUME。签名、持久 outbox 准备、排队和首次对账都保留原位。已证明实际发出的未知应答也可作为释放来源。首笔释放产生 `StopFinalized` 在 `max(68_750_000,release.tick)`，`Running` 在 `82_000_000`，同 tick 的停止安排到后续因果波。首次释放到 82 秒或之后标记未命中。第二次停序已从 v1 的定时 fault 列表移出，统计仍保留原有短窗。

Hub 调用现有排序停启入口，并用真实效果回执调用 `OrderingTransitionApplied`。同一次事务期间继续用原有 outbox 对账。实际 recheck 回调保留同一 lane、action ID、hash、nonce、原交易和请求 FileRef，再调用 `ResumeReconciled`。配对回执串联首次释放、停止、同原件实际对账和恢复。重复调用无第二次调度。不同事务、倒序恢复或改变原件会拒绝。停机中实际出现新 finalized PELG 时，保留它并记未命中。GFR 的 WAIT、原位应用、L1 交易状态和后续 D 继续由实际组件输出。
