# FS01-R1 / R2a 检查点 — 2026-11-28

R1 共享编译接口和 R2a 原生 worker 边界检查点已交付。**完整 FS01、Hub 多窗口回接及 F1 运行验收仍开放。** 本记录只追加证据，不改绑原候选或重写测试结果。

| 切片 | 精确代码提交 | 结果 |
| --- | --- | --- |
| R1 共享 DTO/端口 | `899e7698e3a99a86063fc08b51c139c2ffdf6946` | 锁定依赖的实际编译与独立外部 Rust 消费者编译通过 |
| R2a 同身份第二次 cid | `aac7c16760125c2c5e1484364f7fa682fd9d07a0`，父为 R1 | 最终静态复核、正式 T1–T6、提前复钟、个人票密码核验与 8 项旧回归通过 |

协调冻结来源为 `82fc03a2fd3140dcc7605204319bce8827a3fd89` 的 interface-freeze.md，用户随后明确追加 driver.rs 的 normal worker witness 切换授权。A0 合同保持 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`，R1 types.rs 保持 `ea9cdbcfb833f0f58f4675e9e1997ec65efd4831f7eaea227fd13e41e148b939`；Regional BFT gitlink 保持 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware `2026.10.0`。proto、公共 crate types、manifest/lock 和 ABI 未改。

## 接口与精确路径

R1 的下游导入为 `poc_native_runtime::m1_smoke::force_suite::types`，含 ScenarioInput、地区 probe/step、逐 signer 观察与动作、L1 budget/enqueue、交付事件和治理离线快照引用。CommittedGSource 复用原 BatchSource/SourceQuery/FixtureSnapshot，Grant/Ack 及 GFR position 沿用原 codec。R1 的三个源码路径是 `m1_smoke/mod.rs`、`m1_smoke/force_suite/mod.rs`、`m1_smoke/force_suite/types.rs`。

R2a 的七个源码路径相对 `poc/prototypes/i1b-runtime/src/` 为：`driver.rs`、`native_replica.rs`、`native_step_journal.rs`、`m1_smoke/mod.rs`、`m1_smoke/worker.rs`、`m1_smoke/force_suite/mod.rs`、`m1_smoke/force_suite/runtime.rs`。native_config.rs、Hub、public.rs、profile.rs 不需要本次修改。driver.rs 的新入口仅在已提交 terminal 证明、旧 witness head 匹配且任务、permit、I/O、timer、待释放输出均静止后切换 normal-v1 的新 cid witness；物理 Driver、时钟、请求序号和根日志延续。私有帧在原 Grant/Ack 外绑定 cid 与完整输入字节，旧精确重投先查持久提交索引，冲突和迟到旧任务无新效果。旧分区、签名、terminal 和 witness 不删除。

R1 小合同 hash `04f3e10a058426589586fe8d82408f314e676535db4b5c3bb1d28ccfc99be593`；R2a 小合同 hash `3757e359b444a7f86ab35b67a3243a16f3ff2b87cca0c870286eba163af624b6`。独立来源预期先于实现，R1/R2 初始预期 hash `c10f04a7d4d15ccbb6dd61a40fe62bcf7767cc7df2c613ac92252bc7dc0168af`，R2a 补充预期 hash `966573d21d38046ebd2469f428be40bbb47229757105b8c8a27bb7c5e6f7c527`。

## 实际验证

所有构建和重运行串行取 `/tmp/megaroation-poc-heavy.lock`，`CARGO_BUILD_JOBS=2`，Rust `1.95.0`。`CARGO_HOME=/mnt/reth/jy/megaroation_poc/.build/cargo`，target 位于本任务数据盘的 `fs01/runtime-target`。首次 R1 离线解析因分散缓存缺依赖失败；复用/补齐精确锁定缓存后，`cargo check --lib --locked` 与 `--locked --offline` 均退出 0。未改版本或 lock。R2a `cargo build --bin m1-smoke --locked --offline` 通过，实际 binary SHA-256 为 `3c685150cc0db6c4310ced1490f4a4b6f3891e86c11c30d9c161726cab363f18`。

正式主命令为 `m1-smoke --force-suite-two-cid --seed 42 --output NEW_DIR` 和 `--force-suite-two-cid-lease` 同参数，每次 45s 墙钟限界。各独立切口从真实原帧重放到新目录的同一 `--force-suite-worker`，未向生产代码添加 crash 分支。

- T1/T2：各启动一个真实 OS worker。A/B 保持同一物理 Pid 0、密钥、Driver 和 Clock；根链连续 12 次提交，actor id 1–7 后续 8–14，I/O id 1–6 后续 7–12，样本/请求序号 1→2。两 cid 均真实 Ready、Enter 和产生个人 Notarize。
- T2 补测：lease 等号 `11,140,000us` 永久终止 A，重新校时后在新 lease 内、且远早于 A local stop 时投旧 Start，仍拒绝并保持盘面。
- T3/T6：未 Enter 的空 witness 仍可持久终止；真实待完成 Work 在 due 前 Close 后，原 Work 和递增 step 的同内容 Work 都拒绝，零后续签名/发送/witness。
- T4：在 terminal Ack/root head 已落盘、stdout pipe 完全填满而 Ack 字节未读出的边界，仅杀该子进程；独立从盘重算原 Ack，旧目录重启 fail-closed 且文件清单不变。
- T5：B witness head 冲突导致半安装失败，B Install 原文保留，无 B 提交/签名；A root/witness 不变，旧目录重启 fail-closed 保盘。
- 回归：`cargo test --locked --offline --test native_journal --test clock_driver`，clock_driver 7/7、native_journal 1/1；后者含 seeds 7/42/99 与 0/2ms 墙钟暂停。target、TMPDIR 均在本任务数据盘。

独立核验四份原 VOTE（两 cid 的两种票在 Close/lease 两轨迹复现）：正确 namespace 全通过，交换 namespace 和翻转 signed proposal payload 各四项全拒绝，五个 PoP 通过。注册身份排序独立得到 `[4,3,1,0,2]`，Pid 0 的 signer index 为 3。共享范围限固定 Commonware codec/crypto/Simplex 个人票验签 API，未借生产 GFR/selector 计算预期。没有区域 Final、正文交付或 G 新接纳。

Tester 首次 T5 断言错误文本和首次 native_journal 误预建输出目录两处 harness 失败均保留，在新目录修正复验；候选源码和二进制未改变。正式最终无超时或未完成项。

## 证据与限制

证据根：`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/`。

| 原件 | SHA-256 |
| --- | --- |
| `r1/SHA256SUMS` | `98846a9d1f7465b30fdefb4ea6c18fbb82b4a03851c6bc844bc2f2e2fc2ea15f` |
| R2a 最终静态复核 `/tmp/r2-final-static.md` | `4018cba8430f4ac280f7fa52faad94b58659efa20cc407a4f45f480b3d8c6fc3` |
| `r2a/verification/report.md` | `d41a8d4663c3a52221061ec87e7cd683fc6c187a4b8349251574407c2022378a` |
| `r2a/verification/SHA256SUMS`（501 原件） | `cc929000545be50e78272e4cd58c618c9e1a5692460389f5ca5d55407f4d4568` |
| `r2a/crypto-verifier/report.md` | `db00eebb6f4d99210f92a4e217e69c7d7931c9946cce5ae322bef696a6514c68` |
| `r2a/crypto-verifier/results.jsonl` | `071f1d211a89429fc7c8acf0be15f05d3ec619e434504f473753797873444605` |

这是一条可信控制器提供已验证 GFR/Manager lifecycle 的 worker 边界通路。具名历史 mask001 回 R0 是生命周期夹具；C2 自动候选排除 incumbent，故本例不能算自动 Force。worker 校验安装材料的一致性，不独立认证完整 L1 Authority 控制/水位。完整 Hub 安装绑定、15-worker 多窗口调度、FS02/03/05 回接、N64/G/D 全前缀、K1–K4/长跑仍待命名集成 revision 验收。旧目录仅验证 fail-closed 保盘，不声称 live native 在线恢复。

实际会话模型为 lead `gpt-6.1-sol/ultra`、Docer `gpt-6.2-astra/high`、Builder/Tester `gpt-6.2-sol/high`、Verifier `gpt-6.2-sol/xhigh`；项目显式 `service_tier=default`，有效 tier/Fast 未在 turn_context 暴露。本记录不把配置当运行遥测。
