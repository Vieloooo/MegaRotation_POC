# G1 reserved terms — 冻结 owner 例外 v1

2026-11-28。协调者已明确批准原 FS03 owner 给原 `delivery.rs` 加非 mutating
getter，无需再等批准；这是对原写路径限制的唯一新增例外。依据为用户确认的
真实路径：Plan 私有 terms，prepare 可能先 save_plan 再 WAIT。

冻结 API（两个方法同名、同返回值）：

```rust
// delivery::Delivery
pub(crate) fn reserved_terms(&self) -> Option<LegacyTerms> {
    self.plan.as_ref().map(|plan| plan.terms)
}
// g1_delivery::G1Delivery
pub(crate) fn reserved_terms(&self) -> Option<LegacyTerms> {
    self.delivery.reserved_terms()
}
```

LegacyTerms 为已有 Copy 类型；不改任何写逻辑、编码、plan/job/签名历史或存储。
无 plan（包括 idle 和选定前 WAIT）返回 None；一旦原方法选定并持久化 plan，
后续 WAIT、重复读取、不同新报价和 reopen 均保留原 Some(terms)。仅既有清理规则
决定何时取消 plan。Hub 不把 WAIT 当成 nonce 未占用；None 也不是全局 nonce 报价。

Builder 唯一新增写权限是 `delivery.rs` 该 getter；leaf 同名转发及已有小 harness
验证归原分配路径。只验证 WAIT/重复/重开及 prepared 原 nonce，不全面复跑旧组件。
新候选/报告明确这项与 a952 受验字节的差异，旧报告不重绑。FS01 拥有统一队列、
nonce 分配、持久 Grant/Ack 后释放；leaf 不 enqueue 或产生 release_seq。
