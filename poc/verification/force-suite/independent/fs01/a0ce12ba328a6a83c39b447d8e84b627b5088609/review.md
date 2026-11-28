# FS04 只读复核：FS01-I 协调修订 r2

结论：**接口可消费；FS02/03/05 可按此精确提交的语义开始组件开发，无语义阻塞。** 这是共享接口接受，不是运行时、完整 checker 或 F1 通过。

- 精确目标：`a0ce12ba328a6a83c39b447d8e84b627b5088609`。
- 合同 SHA-256：`8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。
- evidence schema SHA-256：`7bbd5e52152143fc6573a373f41926954ac3cadaa99b779f2ed1dd1128feeb01`；ScenarioInput schema 未变：`c59e833e36b8e2e9bd60e552f7a485569eab71ef9c5b005b09ef82ae78f566c9`。

本次从 P1 独立预期 `32c8ef5231d38d9e4295f13c69d94314130130b3` 与具名协调决议出发，使用 `git show`/精确 diff 复核 r2；原 e9 的记录在相邻目录保留。没有 cherry-pick/编辑 FS01 文件，没有改其他聊天登记；当前唯一代码 writer 继续工作。

确认三项 delta：

1. 合同第56、91行：已知未广播提案 `age_us<1000000` 有效，等号起到期，重放/续租不重置起点；payload 任何变化（含完整候选 mask 扩张）弃旧并用高于全部预留/接纳序号的新号，保留原字节/签名/审计。已广播或未知保持原 tx/hash/槽位对账。
2. 合同第79–80、92行：`scope=governance-replay` 绑定完整治理持久状态及 COMMITTED 切点，从原事件流 through.seq+1 离线重放，不重新释放网络/L1 输出。旧 terminal/签名/journal 守卫保持。所需引用仅治理、既有 region_journals、public_readers；其他 refs 可选且不承诺在线 restore。
3. 其余原始生产/观察/预算/激活守卫与 ScenarioInput schema 未削弱。外层 EvidenceBundle 的唯一 schema delta 是明确 scope 和收窄必需组件 refs；不是降低真实治理快照完整性或实际触达的持久边界要求。

本地12项轻量结构/差异检查见 `schema-checks.json`。独立 Docer 还用完整 synthetic 示例的三引用快照验证通过，逐一删除任何必需引用即拒绝。仅接口形状/来源复核，SUT runs=0。

后续真实适配缺口（**不阻塞 FS02/03/05 开工**）：实际使用的原始帧/签名 kind codec、gpos/journal record locator，以及 trace→Grant/Ack→durable journal/receipt 的交叉定位和完整性见证。FS04 当前薄读取器可先消费绑定元数据与有序 trace；缺解码/签名/完整前缀时明确 INCONCLUSIVE，不合成结果，不宣称 F1 通过。

模型设置请求仍为 lead `gpt-6.1-sol/ultra`、Docer `gpt-6.2-astra/high`、Verifier `gpt-6.2-sol/xhigh`，项目 `service_tier=default`。实际运行时 tier/Fast 遥测未暴露，不把配置当遥测。
