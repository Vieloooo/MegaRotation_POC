# G1 nonce 最小只读依赖提案（已批准）

本提案于 c9c1070 先行交付。协调者随后明确授权原 FS03 owner 加只读 getter；
冻结命名与例外范围见 [g1-nonce-contract.md](g1-nonce-contract.md)。下文保留提案依据。

用户已明确 WAIT 不等于未占 nonce。现有 `Delivery::prepare` 在
`delivery.rs:167` 起先 `save_plan(Plan { terms, ... })`，随后才可能因 Certifier
精确 pc/cursor、DA 或服务未到返回 WAIT。`save_plan` 先原子写 active.json，再更新
`self.plan`；`open` 会加载它。因此只看 `Result::Wait` 或本次新传入 terms 无法给
FS01 报告真实保留值。原计划私有，现有公开只读方法不暴露 terms。

所需唯一额外生产路径：
`poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/delivery.rs`。
原提案请求协调者指定该路径的唯一 writer，新增以下 accessor；随后已获得上述明确授权。
`LegacyTerms` 是既有 Copy 类型，不引入 DTO、依赖或序列化格式：

```rust
/// Terms held by the durable active FIFO selection, including a pending WAIT.
pub(crate) fn reserved_terms(&self) -> Option<LegacyTerms> {
    self.plan.as_ref().map(|plan| plan.terms)
}
```

leaf 随后只增加同名只读转发。FS01 在报价/入队前和每次 prepare 后查询：
idle 无 active plan 为 None；已选计划的 WAIT/重试/重新 open 仍返回原 Some(terms)，
不会因后来报价变化而换 nonce。仅原有终态/失效计划清理逻辑可使它回到 None。
None 不代表全局 nonce 可用；唯一队列仍需考虑治理、已广播交易及真实链上 nonce。

访问器不写磁盘、不签名、不释放、不清 plan/job/历史，也不改原 prepare/reconcile
算法。leaf 不解析私有 active.json 作为生产 API，不用更晚 pc 预检。最小验证复用
已有真实 seal 小 fixture：idle None；缺精确 Certifier pc 的 WAIT 为 Some；重开和
同一 job 的 raw/hash/nonce 稳定；报价不得覆盖原 terms。完整治理/批次并发报价与
Grant/Ack 后实际释放由 FS01 集成验证。
