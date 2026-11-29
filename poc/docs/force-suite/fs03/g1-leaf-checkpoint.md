# FS03 G1 leaf：最终窄验收交接

2026-11-28。**有界 leaf 验收 PASS；K4/完整 F1 仍开放。**
受验候选为 `17d33a918493a2388ff8e640c87f0c8d05e6428f`；独立 Verifier 批准后，
Tester 在起止均干净的同一 SHA 运行唯一精确用例。本次收尾提交只增加报告文档。

## 可消费代码与 API

- 同一工作树 `/home/jy/.codex/worktrees/force-fs03/megaroation_poc`；新分支
  `codex/force-fs03-g1-delivery` 从精确 `4ee5bc8256931133ca3ad565ad11fa21b8f14f1d`
  创建，保留原 FS03 分支和证据。冻结手册的代码基线为
  `273e6f760e3ea362ebf693b79fdad6a5bd23ecfa`。
- 消费代码链：`c9c10701080a9f6f72ab57a851c017aa264734f5` →
  `17d33a918493a2388ff8e640c87f0c8d05e6428f`。前者是已编译的最小 leaf；
  后者增加明确获准的只读 nonce 接点及对应窄回归。
- 实现：[g1_delivery.rs](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/g1_delivery.rs)，
  `G1Delivery`、`BatchSourceSide::{Batcher,Certifier}`、`DReaderSide::{A,B}`。
  完整调用参数和 FS01 的单行模块登记接点见 [g1-leaf-api.md](g1-leaf-api.md)。
  leaf 不提交交易、分配 nonce/release_seq 或拥有调度/总证据出口。
- 相比 a952 的原 [delivery.rs](../../../prototypes/i1b-runtime/src/m1_smoke/force_suite/delivery.rs)，
  **仅增加 5 行 getter/doc/空行**：`reserved_terms(&self) -> Option<LegacyTerms>`。
  leaf 同名转发。原算法、plan/job/签名历史、存储格式均未改；原
  `delivery_source.rs` 字节一致。旧报告仍绑定 a952，未重绑到本候选。
- 其余代码差异仅为已批准 [fs03_component.rs](../../../prototypes/i1b-runtime/tests/fs03_component.rs)
  的 path 接点和一个 leaf 用例。
  未改 shared mod/types、Hub、GFR、L1 driver、ABI、manifest/lock 或子模块。
- `e321993d9757b2a1473a5568808b0b0c6095ad2b` 的实际 host 接点已只读核对：
  逐提交 public stop、四命名角色 seal、bootstrap keys 均可供 FS01 对接；未将其
  shared 路径拷入本分支，也未为它重编/重跑无关链。

## nonce 边界与测试结果

`None` 表示当前没有原 active plan，不是全局 nonce 报价。选定计划后的 WAIT 返回
原 `Some(terms)`，包括 nonce/gas price/gas limit；重复读取、新报价和 reopen 不换
原值。`Some` 也不代表交易已经准备或广播。FS01 的唯一队列仍需结合实际 pending
动作、治理与链上 nonce 做报价/纳入预算；不能在 WAIT 后提前释放该 nonce。

| 项目 | 窄验收结果 |
| --- | --- |
| 实际 crate 编译 | 17d Rust 1.95.0 locked/offline `--test fs03_component --no-run` 通过，12.02s。仅原 a952 getter 例外发生变化。 |
| Builder / 独立 Verifier / Tester | 各自新的私有 Anvil 运行唯一 `g1_delivery_leaf`；正式 Tester 1/1 PASS、2 个旧测试过滤，0.46s 墙钟、零超时。Tester 复用精确受验二进制，未再编译。 |
| 角色和精确来源 | 四个实际命名 reader seal，跨 D side 拒绝；Certifier 只有 p2 时选定 p1 的 prepare 仍 WAIT。重开后按 p1→零新增 p2 重放，同一 job 才继续。仅 Batcher 发一次 G_COMMITTED。 |
| 保留 terms | idle、选定前 Batcher 不可用 WAIT 均为 None；选定后的精确 pc WAIT、重复读取、不同报价、两次 reopen 均为原 terms，最终 prepared nonce=1、raw/hash 不变。 |
| 回执与 D 入口 | 21 个 Ready driver reply；真实 b1 初始化位置 `(1,0,0)`。转发原部署 inclusion/finality 无批次误归属，Batcher 前缀对账 WAIT。两个 D 各接本角色 b0–b1，保持 genesis、零 non-genesis 执行。 |
| 释放 shape | 仅测试 caller 检查原 PreparedBatch 的 `released(17)` 及零序号拒绝。prepared h1 **没有提交**，不是实际 Grant/Ack 或 K4 h1 Inbox/D 成功。 |

实际 raw Keccak 为 `0x6af697dcc14724d17f85d54ebb211cf701af938cbe6363f6d6e1f5f8ad18b42f`，
nonce=1。正式 Tester 的 Cast 审计与 Verifier 一致，L1 trace hash 为
`f1e38bb4e48aa25f6a7d6d1a0eb0b12e5fbb6c446f170dca492f6f8d8e539b5b`。
两次 run 的 28 个文件中 27 个字节一致；唯一不同项是启动命令的临时 port/genesis 路径。

## 命令、证据与剩余边界

运行命令为受验 `fs03_component-a79c5125dfd513a6`
`--exact g1_delivery_leaf --ignored --nocapture --test-threads=1`，取全局
`/tmp/megaroation-poc-heavy.lock`。二进制 SHA-256
`aa5b820374016325d3ccb5fa3ca214aa8924f504cb5014599fa1bfafa0e30654`。
环境/输入和有界锁等待、watchdog 见 [精确脚本](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/g1-leaf/tester-17d33a9/replay.sh)。
target、TMPDIR、所有新证据均在数据盘 `force-suite-20261128/fs03/g1-leaf/`。
使用现有 Anvil/Cast 1.0.0、原 solc 0.8.20 artifact，未重编 Authority。
seed=none（显式有限 fixture）；虚拟 inclusion=2,000,000us、finality/delivery=3,500,000us；
墙钟单列，未测外网或注入 650ms 暂停。

[Tester 报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/g1-leaf/tester-17d33a9/report.md)
hash `7597f5c0b32db3f2779cfc0b8170ef47de25fda7978e12dbc1f8694c4f944668`；
[JSON](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/g1-leaf/tester-17d33a9/report.json)
hash `d5a2e78c00c5ef40b443b61a14244a0939330ec9213ba1c5207fc08a73d7834d`。
[SHA256SUMS](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs03/g1-leaf/tester-17d33a9/SHA256SUMS)
39 条经 Tester 和 lead 分别校验，索引 hash
`69f0c20e3780a39f66d5bee7c13512f278d9e41e29771dde0141be38b47f6ff8`。
[独立报告](../../../verification/force-suite/independent/fs03/g1-leaf/review-17d33a9.md)
hash `649cb96ac5b06c554841aff6fef2eb9460904575c805cf547cc7fe0a52e4b8de`。

冻结 handoff / leaf / nonce / 独立期望 SHA-256 分别为
`ea434e097589d0b413efa311c6fe4d5a8c5457b56049090dbf29bd31036f3a9c`、
`73b78824345262b5c5c6636e745bb06b2d1ccfcbec3b4398321f0ecca4508e88`、
`5fcdccbd0d3b8a8a9a68305f4ff9c35216c9134ae8364a2ffcca89d1276b6c7e`、
`4bad03c1cfc7d327dab639ab4c7575f56b9839a5c50864cca75ac58b790ddf5b`。

FS01 仍须在同 binary 验真实 K4 h1 Inbox/双 D h1、持续 reader 消费、真实 GFR 原件、
统一 nonce/队列、持久 Grant/Ack 释放及公共 deadline/持久性。没有跑正式四 case、
长跑、服务曲线或旧矩阵。一个继承的 caller 前提保持明确：source capture 后证据
持久化若失败，须停止该 live capture 路径、reopen 并按权威输入重放；不能同实例
简单重试并假定会重新发出已消费行。本用例测试正常 reopen，未注入该写失败。

保存模型设置确认 lead 6.1-sol/ultra、Verifier 6.2-sol/xhigh、Builder/Tester 6.2-sol/high；
项目请求 default/Fast 关闭，有效 per-turn tier 未暴露。未改 main、推送或新建工作树/用户聊天。
