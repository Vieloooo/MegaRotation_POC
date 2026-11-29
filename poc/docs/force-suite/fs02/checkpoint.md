# FS02-C 可消费交付

经静态复核与正式运行的源码候选：`adf96aa687f737ba36135dd5aecf24de2c13fdc2`。分支 `codex/fs02-force-governance`，工作树 `/home/jy/.codex/worktrees/force-fs02/megaroation_poc`。后续报告提交只增加文档；验收的完整 SHA 仍为上述候选。没有更新 main、推送、创建第二个 worktree 或修改 Regional BFT。

## 基线和冻结输入

- 起点 `82fc03a2fd3140dcc7605204319bce8827a3fd89`。FS01-I `a0ce12ba328a6a83c39b447d8e84b627b5088609`，公共合同 SHA-256 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。
- FS01-R1 原提交 `899e7698e3a99a86063fc08b51c139c2ffdf6946`，本分支无冲突消费为 `f0afd2c9806f53786f9e572f1b7033b783b328b2`；共享 DTO/模块登记仍归 FS01，未另造公共类型。
- [小合同](task-contract.md) 在编码前冻结：SHA-256 `cbf84683634edf7329d6fa016a9cf32eec515e8e49b88c68e6b344fa6f3ee1e8`，提交 `ad747ef12ada72d59abe993723a34c93ea6da9a7`。
- 独立来源预期提交 `513d7de76de6dee2c8ddcb1c8469cc4a6738dcac`：[source-expectations.md](../../../verification/force-suite/independent/fs02/source-expectations.md) SHA-256 `47028f49c29a82f2d128216d209e1384b40a3cd9f754d4810508687c3aaf6b91`，[vectors.json](../../../verification/force-suite/independent/fs02/vectors.json) SHA-256 `bd829996226e2cdda87defab1c18119cb11fc8f9e8711039e3d36ed095039b54`。

## 内容与接线

FS02 写入 `poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/{probe,governance,policy,request}.rs`，以及获准的 `poc/prototypes/i1b-runtime/tests/fs02_component.rs`；Python 写入 `poc/scenarios/force-suite/{governance_port,test_governance_port}.py`。未改旧 M3 governance.rs 的 2s/旧 mask 默认行为、Hub、统一 l1.py、ABI、proto、manifest 或 lock。基线外共享文件仅来自上述 FS01-R1 的原样消费。

认证探测、独立地区状态、合格 G 公共进展、历史授权候选、严格预算、PENDING/HALT、2/3 同 payload、未广播期限/换号、原交易持久对账与治理离线快照均通过同一 `State::step`；共享端口调用 `State::reduce`，其内部仍调用这个 step。真实签名/交易准备复用 M3 codec/Authority；Rust 规则夹具的 AuthorityCodec 为确定性 fixture，不能冒充真实签名证据。

[接线 API](api.md) 给出四模块登记、ProbeRequest/Reply、逐 signer 引用解析、AuthorityCodec、稳定动作 ID、state+pending 先 durable 再 Ack、L1 统一入队及离线 checkpoint/restore。FS01 仍需登记四模块并接入真实公共读者、Grant/Ack、AuthorityCodec 和 receipt/GFR 回送。

## 复核与运行结论

Python 两项输入格式/导入隔离发现已修复并独立复验；Rust 四项来源边界发现已修复。[最终独立静态复核](../../../verification/force-suite/independent/fs02/recheck/candidate-adf96aa.md) 结论为 `static scope accepted, execution pending`。首轮独立角色生成本地 Rust 复放时被宿主内容过滤中断。用户随后授权的一次最小独立角色复放已完成：五条现有组件向量 PASS，其余七条被精确过滤，详见[补记](independent-replay-once.md)。该结果不扩大完整 C2 §11 或 F1 的运行覆盖。

Tester 在同一 clean 候选完成：组件 **12/12**、Python port **5/5**、历史 Plan **12/12**；真实 Authority **37 条收据**（门槛 2 为 28、门槛 1 为 9）；新 port 两请求实际各收录一次 Force、原 raw 重投保持 hash/无额外交易、重载两记录和 A/B finalized 一致。初次本地 socket 被沙箱 EPERM 拒绝，原证据保留；仅两项 localhost Anvil 获工具审批后重试通过，未重复已通过的构建/规则测试。详见 [Tester 报告](test-report.md)。这些已执行范围为 PASS；完整 F1 为 INCONCLUSIVE。

证据根：`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/`。初跑索引 `tester/runs/adf96aa-01/manifest.json`；真实链重试索引 `tester/runs/adf96aa-local-anvil-02/retry-index.json`。命令、工具/二进制与 lock 哈希、stdout/stderr、raw tx/receipt、A/B 数据、墙钟耗时和源码清洁状态分别在索引中。全部重任务用 `flock /tmp/megaroation-poc-heavy.lock`、`CARGO_BUILD_JOBS=2`；新 target/cache/大型证据均在数据盘。输入为固定组件和链 fixture，无 F1 日程或长跑 seeds 的执行结果；虚拟时间、受控 L1 timestamp 与本地墙钟分列。

## 未完成范围

完整身份 32768 掩码与 64 转移/排列、K1–K4、650ms 对照、1800s+60s 长跑及覆盖、真实 reader/Grant-Ack、全流创世/治理快照重放和完整 G/G′/D 前缀仍待集成 gate。组件运行未覆盖的逐个来源子边界在 Tester 报告列明。实际 Plan/控制激活与首实体块恢复仍由唯一 GFR 处理，port/合同收录不替代生产恢复。

## 实际模型与设置

保存的线程/turn context 确认主线程 gpt-6.1-sol/ultra；Docer gpt-6.2-astra/high；Builder、Tester gpt-6.2-sol/high；原和接替的独立 Verifier 均 gpt-6.2-sol/xhigh，无模型降级。线程 ID 见数据盘 `delivery-record.json`。项目配置为 `service_tier=default`，Fast 关闭；主线程由协调者启动前设置（用户确认）。可见保存记录未暴露实际 service tier/Fast 字段，因此未把配置当作运行遥测。
