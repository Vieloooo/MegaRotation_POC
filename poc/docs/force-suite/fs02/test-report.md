# FS02 Tester 验收记录

本报告保留首轮正式运行结果；后续单次独立角色的五条 Rust 向量复放及宿主中断来源见[补记](independent-replay-once.md)。

**组件及约定复用向量 PASS。完整 F1 集成仍为 INCONCLUSIVE。** 被测候选为 `adf96aa687f737ba36135dd5aecf24de2c13fdc2`，分支 `codex/fs02-force-governance`。各正式命令执行前后均核对完整 SHA 和 clean 工作树。Regional BFT gitlink 为 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，运行时锁定 Commonware `2026.10.0`。

[FS02-C v1](task-contract.md) SHA-256 为 `cbf84683634edf7329d6fa016a9cf32eec515e8e49b88c68e6b344fa6f3ee1e8`。它消费的 [FS01-I r2](../../contracts/force-suite-v1.md) SHA-256 为 `8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b`。[独立来源预期](../../../verification/force-suite/independent/fs02/source-expectations.md) 与 [向量](../../../verification/force-suite/independent/fs02/vectors.json) 由 `513d7de76de6dee2c8ddcb1c8469cc4a6738dcac` 冻结，SHA-256 分别为 `47028f49c29a82f2d128216d209e1384b40a3cd9f754d4810508687c3aaf6b91`、`bd829996226e2cdda87defab1c18119cb11fc8f9e8711039e3d36ed095039b54`。Verifier 对该候选的四个修复边界给出 `static scope accepted, execution pending`。Verifier 的独立 Rust 复放因宿主中断未执行。其静态报告封存在 `fs02/verifier-recheck/candidate-adf96aa.md`，SHA-256 `36e800afbb15d88b188f77440f8e993238599f69a1a3e3f42cbbf4386e388dbe`。

## 执行结果

| 用例 | 判定与观察 | 本地墙钟 |
| --- | --- | ---: |
| FS02 `fs02_component` | **PASS，12/12。** 使用共享 R1 types 调用候选治理组件。探测使用固定 Ed25519 身份。治理多签、原交易和公共输入使用确定性夹具。 | 2.272 s |
| `test_governance_port.py` | **PASS，5/5。** 真实 EIP-712 签名、重开后读取两笔原交易、请求冲突/损坏、缓存命中仍验签、journal 字段与导入隔离。 | 1.173 s |
| 历史 Plan `plan-vectors` | **PASS，12/12。** 生产 GFR 与 authorization 入口接受确定性公共夹具，覆盖 mask/order、缺历史原位 WAIT、PENDING/HALT、watermark、同块顺序及 stale branch、历史 CID、两读者不同送达顺序同位置一致。区域见证为夹具。 | 124.394 s，含离线构建 |
| L1 driver、Forge 合约与 ABI | **PASS。** 从该候选构建 Rust `l1-adapter` 和实际 `CommitteeControlAuthority`。导出 ABI 检查通过。 | 20.137 / 1.520 / 0.062 s |
| 真实 Authority M3 向量 | **PASS，37 条 EVM 收据。** 2/3 门槛 28 条，其中 23 条预期回滚。1/3 对照 9 条，其中 4 条预期回滚。核对原始收据、签名域/成员/规范形式、同请求原签及可替换签名重试、缓存命中坏签、冲突和旧序号。每个部署都得到两条各自预期的有效 Force，并核对实际 L1 位置及两读者可见记录。 | 1.71 s，回环重试 |
| FS02 port 接同一真实 Authority driver | **PASS。** 两笔事务均由候选 `GovernancePort.prepare` 写入持久记录并生成原字节。私有 Anvil 收到部署与两笔 Force，共 3 条成功收据。重开端口后第一笔按原字节使用新 Submit 命令 ID 重试，driver 返回原 hash，未再发 `eth_sendRawTransaction`，重试块 4 无交易。第二笔后仍可读取第一笔。读者 A/B 收到相同 finalized 记录。 | 1.02 s，回环重试 |

新端口检查的两笔有效记录如下。目标 branch、控制号、mask、nonce 和历史返回值均由夹具预先给出。原交易进实际 driver 后，从原始区块与收据核对这些值。

| 请求 | 控制序号 | nonce | 目标 branch | mask | `(block,tx,log)` | 交易 hash |
| --- | ---: | ---: | ---: | ---: | --- | --- |
| 1 | 7 | 1 | 0 | 2 | `(3,0,0)` | `0x17747cefc1eda836107f19020e83dbbc8eb9c93fde843e700f136372ecabdde3` |
| 2 | 8 | 2 | 1 | 1 | `(5,0,0)` | `0x596b63d188ae8b6d07d6bbaadc1a97dcadcc79f6826a934d5c935f0d85526e5e` |

首轮两项真实 Authority 执行在 `socket.socket()` 被默认沙箱以 `EPERM` 拒绝，Anvil 尚未启动。首轮保留为环境中止。仅这两项使用获批的本机回环权限重试。复用同一候选产物，核对 SHA-256 后分别启动临时 `127.0.0.1` Anvil。全部约定用例均完成，未发生锁等待超时或墙钟超时。

## 可复现证据

证据根为 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/tester/`。以下路径相对于该目录。通过后复核了 manifest 和其引用的日志及原件哈希。

| 文件 | SHA-256 |
| --- | --- |
| `runs/adf96aa-01/manifest.json`，首轮每项精确命令、输出和环境 | `ae109323482d179271f2f152de81842c11a85c40ee2ee4da0a517a7014e74481` |
| `runs/adf96aa-local-anvil-02/retry-index.json`，逐项回环重试外层命令、退出码及工件 | `bc0d888a7caa5cc13f1ea998b878bc02e62de1862a85f5d9749639a01454b590` |
| `runs/adf96aa-local-anvil-02/l1-vectors/manifest.json`，实际区块、收据和两种门槛 | `662b305ec13a5984ddece14334ebeb9f64a497a582fa0c271cebf892619c0007` |
| `runs/adf96aa-local-anvil-02/port-authority/manifest.json`，新端口与真实 driver | `aba5bdee091a519f50e4219033e8f6c3b45a7eea249510d2fd774bda3a4b208e` |
| `run_candidate.py`，顺序捕获组件、Plan、Authority 并归档日志 | `b72b061ab6e4a05694675a647a3ad1549f2ba59910d489f522bc0d677cc04dc7` |
| `check_port_authority.py`，将新端口生成的原交易交给现有 M3 fixture driver | `b959b2385209e2b5345d2c0d0acf2036bf3395f34b911fbf11b4ff7670d7a565` |

关键产物 SHA-256 为组件测试二进制 `14708bcfce21dd16e3f6fa8ff7d0045733291c6e464c491967f037fe7b0dbcf2`、L1 driver `3a3cda467fefb0403c4d8b06e99db0aa5c4bf04fcf6974077543fd8cf496cc53`、Forge Authority artifact `8a20178a83b5a1b7ba362bad7d84c4e4a9eee57588a617c6c66ceb7b8b6e23ae`。使用 Rust/Cargo 1.95.0、Foundry 1.0.0、solc 0.8.20 和 Python 3.12.8/coincurve 20.0.0。工具实际路径、哈希和版本在首轮 manifest 中。组件编译复用了 FS02 的 `runtime-cargo` 和 `runtime-target`。Plan/L1 使用独立 Tester 缓存。重型命令统一持有 `/tmp/megaroation-poc-heavy.lock`，锁等待最多 900 秒，单项运行最长 1,800 秒，`CARGO_BUILD_JOBS=2`。

在工作树 checkout 完整候选，保持 clean。允许私有本机回环的环境可直接用顺序 runner 重放全部约定用例，输出选择尚不存在的目录。默认沙箱拒绝回环时，重试的精确命令及环境见 `retry-index.json`。

```sh
cd /home/jy/.codex/worktrees/force-fs02/megaroation_poc
FS02_TESTER=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/tester
/home/jy/miniconda3/bin/python3 -B "$FS02_TESTER/run_candidate.py" \
  --candidate adf96aa687f737ba36135dd5aecf24de2c13fdc2 \
  --out "$FS02_TESTER/runs/adf96aa-replay"
```

组件使用 `force-f1-n64-v1` 的治理参数与固定测试身份。历史 Plan 沿用 M3 固定夹具。真实 Authority 由 Rust driver 控制私有 Anvil 的两秒 L1 槽和十秒公告余量，并保存区块 timestamp、控制 act 及读者交付位置。各向量使用显式输入，无随机调度种子。墙钟数据以进程耗时计，可能含锁等待和编译时间。虚拟时刻取自各自夹具与轨迹。真实网络性能未测量。

## 实际覆盖与尚缺的证据

- 候选 `State::step` 覆盖 4/5 认证探测、300 ms 截止/+1 µs、重复身份、TTL 等号/+1 µs、ClockUnsafe 中断失败连续。覆盖 3 s 停滞门槛、三点排序、重复 tip、冻结、观测年龄和 lease 边界。其余身份和无效挑战变体、全故障组合、日志时限仍待完整矩阵。
- 候选夹具覆盖预算引用缺失/不匹配、关键严格预算、行政授权及部分 PENDING/HALT、过期签名不释放、原字节对账、准备交易留审计、非终局重组和 finalized 矛盾、广播前后候选变化。真实 Authority 证明链上验签及幂等。实际逐 signer 数据来源、Rust/真实签名 port 桥、统一队列和 Grant/Ack 仍待接线执行。
- 治理快照通过带 LF 的切面校验、状态恢复及固定短后缀比较，并拒绝损坏切面。C2 §11 的完整创世/快照同流比较及跨真实读者、journal、逐高 G′ 和恢复首块的证据待补。
- 完整 32,768 个身份掩码、64 个有向地区转移及各变化顺序、K1–K4 和 K2 的 650 ms 墙钟暂停对照均未运行。固定种子 `20261128`、调度与负载 `42`/`42` 的 1,800 s 长跑、60 s 收尾及暂停对照未运行。`native-15`/`region-model` 的真实 G、G′、独立 D、实际生效和首块恢复，仍待具名集成候选。

Tester 保存的 turn 显示 `gpt-6.2-sol/high`。项目配置为 `service_tier=default`。实际服务档及 Fast 状态没有可见运行遥测。
