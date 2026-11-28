# G2 最小冻结与结束接线检查点

可消费代码 `642a1dde533aba1d894f887f98211a1404851538`，在原 `105f` managed 工作树、`codex/force-suite-g1-integration` 分支。完整 EndCondition 已进入同一 Hub；首次跨高取权威 ReplayRecord 的整次 p*/H*/前缀，定时冻结等同 tick 因果队列排尽。双 D 分别连续逐行匹配 native hash、状态根和父链后，才按配置提前结束。硬截止未冻结或未排空封存 `WAIT_AT_END`；`at_hard_end` 继续到配置硬终点，K4 保留原观察期。

## 来源与精确依赖

- 根只读冻结交接 `poc/docs/commander/force-suite-20261128/g2-freeze-end-handoff.md` 原字节 SHA-256 `dae2abe78d7fded339fdc069a8e29f8f28921621f18d2b134b1248eae40e3910`。
- [本地小合同](g2-freeze-end-contract.md) SHA-256 `4e7a082387960a8104ffeaa4bcffd6dbb6cb8dcdc20b88c747565237c17ecc52`，提交 `b2875a4096f4008cbdeef03dc80fd322c7d61035`。来源先行独立预期 SHA-256 `a197039d2440d563e15b74368a27886ab64a3b62d24f61ed8232b6520654b365`。
- FS02 受验代码仍绑定 `20ade159a857ce78eda30e481ea6923f04b7b8d4`，最终 docs `d86a90033bdde5ae7a24b795e7b332d1db911000`。仅精确消费下表必要代码链，不合并 main 或协调登记；原五目标结论没有改绑到本检查点。

| FS02 原提交 | 本分支 cherry-pick |
| --- | --- |
| `341341fbff10c333180dd66184e9d9db148d131a` | `5b18d2925cc44fe18279b9145afe2852abd81f54` |
| `bce46c6ac80375a9d11180d46f2a7c546d27e530` | `0e4e776990b4a7ddf5e073a3dce7e114511b9019` |
| `b500678742aedde471a260374326dcb88d4a4369` | `a381493f64573f673e224437cb47af57bcf8a08d` |
| `20ade159a857ce78eda30e481ea6923f04b7b8d4` | `0330d9909ecc26f8c9a4aaf7a23a9a491bebb72f` |

`341341f` 提供后续直接回归必需的 `tests/common/fs02_fixture.rs`。`governance.rs`、`fs02_component.rs` 和该 fixture 与受验 20ade 原文件字节相同；独立的 `3056617` fixture-order batch 入口增补未包含，本检查点不声称交付其行为。精确文件哈希见数据盘 `source-freeze/fs02-intake.json`，SHA-256 `62362c3554654fb0488dc1bbc6d4bb8aaba4ad978c4825c9092359c3edffcbde`。

## 产品路径与原件 locator

G2 仅改 `poc/prototypes/i1b-runtime/src/m1_smoke/hub.rs`、`force_suite/{g1,evidence}.rs` 和 `poc/scenarios/force-suite/run.py`。沿用现有 schema、Grant/Ack 与 650 ms hook；未改其他 owner 的算法、ABI、proto、lock 或子模块。

- `frozen_prefix` 沿用 `{through,gpos,height,rows}`。`rows` 指向 `runtime/frozen-rows.json`，有序 FileRef 数组先列原 `runtime/genesis.bin`，再列 h1…H* 的 `runtime/g-accepted/<六位高度>.json`。逐高文件保留 native/virtual block、执行后 state、物理来源与发布引用；均绑定原字节哈希。
- `through` 是实际 `FrozenPrefix` trace 行的 EventPoint，行哈希包含 LF；marker 原件含真实 record sequence/id、目标、wave 与因果事件。`gpos` 是 canonical `encode_position(p*)` 的小写 hex。
- 旧 Hub 在一次 advance 中先写全部 GAccepted/GPadding 诊断，再逐条处理 RecordDelivery。marker 前可能已有后来 record 的诊断。消费端按原 record sequence/id/position、整次 Append 与 frozen rows 定界，不能按 marker 前全部诊断行计 H*。
- D0 来自各自实际 leaf 初始化 head 的 `DGenesisObserved` 原件，或首条持久 D1 的实际 parent；D1…H* 来自 `delivery/raw/d-executed-d-{a,b}-<h>.json`。冻结只用于观察比较，不输入 D 派生。
- 终端 `ForceRuntimeStopped` trace 原件的 `detail.end_state` 保留完整 end、冻结/停止时刻、各 reader 连续匹配高度、实际时刻、原件引用和缺口；同时保存待办数量。outer 按原 sealed bundle 透传 stop_reason、last、streams 与 frozen_prefix，并保留 bundle 字节哈希。
- long 的 1800/1860 由原配置驱动。1840.5 s 是 F1/checker 的内容及实到时间门槛，已有 EndCondition 没有 40.5 s 预算字段；本切片保留真实时刻供复核，无共享 schema 缺口。

## 窄校验与限界

在精确 clean 代码 SHA 下，Rust 1.95.0、`CARGO_BUILD_JOBS=2`、数据盘 target/TMPDIR、原 heavy 锁串行执行：

```text
cargo test --lib --test fs02_component g2_ --locked --offline -- --nocapture
cargo build --bin m1-smoke --locked --offline
```

G2 三个生产守卫单元 3/3 通过，24 个 lib 目标过滤；FS02 本轮只编译，执行 0、过滤 14，没有重跑原五目标。另有 Python AST 和 `git diff --check` 通过。独立 Verifier 来源先行复核未见五份严格输入的 G2 接线阻塞；单元未穿实际 Hub dispatch、Evidence seal 或 outer runner。

所有材料根为 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/g2/`：

| 材料 | SHA-256 |
| --- | --- |
| `checks-642a1dd.json` | `e8543ef3ff499d88b6f46cae8ad2b378f3c6f842b4b1ce49797a1a9cb1dc1c31` |
| `review-642a1dd.md` | `f24856d6cd4516011a5eedbd002cf983a60619c5fe230e982ef84904ba78099f` |
| `bin-642a1dd/m1-smoke` | `527fd154171b775de8e99388cacddb1c5767e24d59aa9b42b4cc19adfd5ab721` |

**剩余项。** 尚无此候选的新 G2 实跑 bundle，首次实际 frozen refs/record/双 D 原件 join 与封包透传仍需后续最小端到端验证。同 SHA 四 case、650 ms 配对和资源校准后的正式长跑未执行，F1 内容和 1840.5 s 服务期限没有 PASS 结论。原 G1 已知的 paired binding/q 恢复限界仍按原交接保留，本切片不扩大处理。

原 009 bundle `996602404c7f16ec7ff9ab3ce36ce4f3ddfe463358126f275c4b10c87c4519ce` 与 outer `c3574699510fd45d0346bc4830bebc10a436b725a1954d7a631938e984d466d8` 已只读复算，不改旧包或结论。heavy 锁已释放。主线程保存 `gpt-6.1-sol/ultra/default`，角色按既有 6.2 effort；有效 tier 无独立遥测。
