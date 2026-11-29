# FS03 G1 delivery leaf — frozen v1

2026-11-28。编码前由 lead 冻结，直接落实 FS01 的
[`g1-delivery-handoff.md`](../fs01/g1-delivery-handoff.md)，精确提交
`4ee5bc8256931133ca3ad565ad11fa21b8f14f1d`，原件 SHA-256
`ea434e097589d0b413efa311c6fe4d5a8c5457b56049090dbf29bd31036f3a9c`。
基线含 `273e6f760e3ea362ebf693b79fdad6a5bd23ecfa` 的 G1 和 a952 受验 FS03。
同一 managed worktree 新分支 `codex/force-fs03-g1-delivery`；原分支/证据保留。

唯一生产 writer 为 Builder，唯一生产路径为
`poc/prototypes/i1b-runtime/src/m1_smoke/force_suite/g1_delivery.rs`。
可在已有 `tests/fs03_component.rs` 加最小 path/真实 fixture 接点；不改旧测试语义。
`delivery.rs`、`delivery_source.rs`、shared mod/types、Hub、Gateway、driver、ABI、
manifest/lock 均不在写范围。文档归本目录，独立期望归原 independent/fs03/g1-leaf。

冻结私有 crate API 名为 `G1Delivery`、`BatchSourceSide::{Batcher, Certifier}`、
`DReaderSide::{A, B}`。`open` 参数完全沿 FS01 合同，内部仅两个来源、一个 Delivery、
两个 DeliveryReader 和原 run 路径。固定真实角色名为 batcher/certifier/d-a/d-b。
`capture`、`prepare`、`observe_inclusion`、`observe_finality`、`reconcile`、
`retrieve_da` 与三个 availability setter 直接转发已有 API；D 的 `receive_block`、
`offer_da`、`step`、`head` 加显式 DReaderSide。返回原 PreparedBatch、DeliveryEvent、
ReaderProgress 等类型，不另造公共协议对象。只有 Batcher capture 调原 record_g。

精确 pc 缺失 WAIT；不代用更新 source。每角色只能消费自己的真实 sealed 前缀。
原 raw/hash/nonce 保持幂等。leaf 只回 prepared，绝不调用 submit/enqueue/mine，
不产生 release_seq。FS01 持久 Grant/Ack 后释放，独占源停点/原件、四 reader 投递、
nonce/序号/总证据和模块登记。D 的推进不接 G、期望答案或 case_id，停产仍由 L1/DA 驱动。

小验证仅覆盖构造/side、精确位置 WAIT、真实 sealed 回执入口和 prepared release shape。
私有 seal 由原真实 Anvil harness/gateway 取得，禁止 JSON 假 seal。独立期望先于候选；
具名候选经独立复核后 Tester 同 SHA 运行。不要全面复跑旧组件/Authority 或四 case/长跑。
真实 K4 h1 Inbox 和双 D h1 留 FS01 同 binary 集成；leaf 通过不等于 F1 PASS。

所有 build/重仿真取 `/tmp/megaroation-poc-heavy.lock`、`CARGO_BUILD_JOBS=2`，让 G1
优先；target、TMPDIR、证据放数据盘 `force-suite-20261128/fs03/g1-leaf/`。
