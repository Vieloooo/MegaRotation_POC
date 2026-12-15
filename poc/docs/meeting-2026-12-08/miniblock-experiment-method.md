# 实验口径与复现

本实验考察单个健康委员会。在轮换系统里，这对应当前区域履职时的共识路径。每个输入 mini 在封口时进入实验，连续 K 个 mini 共用一个提案；交易到达 sequencer 后等待执行与 mini 封口的时间需另计。所有网络、排队和决策时间均为虚拟时间。

## 比较对象

Simplex 使用 Commonware `N3f1` 等权门槛。当前块取得 Notarization 且应用认证成功后，replica 可进入下一 view 并发送 Finalize 票；独立的 Finalization 证明和本地完整正文用于交付。Kudzu 采用仓库的 full-block 变体。leader 发送带签名提案与完整正文；在目标 slot、匹配已完整 parent 且正文合法时发送带 First 与 Notar 份额的票。取得 NotarCert 并拥有可验证的数据及完整 parent 后可推进并发送 Final；完整链另须 FirstCert 或 FinalCert 才可交付。论文原生的纠删码路径允许先查分片再投 First，成本结构不同。[项目设计](../../../regional_BFT_sim/DESIGN.md) · [Kudzu 状态机](../../../regional_BFT_sim/src/backends/kudzu/full/state.rs) · [Kudzu v2](https://arxiv.org/html/2505.08771v2) · [Simplex](https://eprint.iacr.org/2023/463)

| n | f | Kudzu p | Simplex Notar / Final | Kudzu Notar / Final | Kudzu First |
|---:|---:|---:|---:|---:|---:|
| 9 | 2 | 1 | 7 | 6 | 8 |
| 15 | 4 | 1 | 11 | 10 | 14 |
| 21 | 6 | 1 | 15 | 14 | 20 |

对 Kudzu 选取 `n=3f+2p+1` 的配置。First 门槛为 `n−p`，Notar/Final 门槛为 `n−f−p`。同一 n 两种变体使用相同等权成员、输入、链路与轮值次序，保留各自的门槛。

## 负载和指标

- `observed` 重复主网 EVM 块 33,557,053 的 100 个连续 mini 的字节序列。总计 36,293 B（20,451 B 交易编码 + 15,842 B mini header 与签名），86 个为空。它是当时采到的三个完整块中交易编码总量最大的一个。选择该块是为了给轻载提供可回放输入。其他配置每份 mini 固定 4、32 或 128 KiB，持续发送非空大小的正文，用于独立观察忙时效应。合成负载的字节数解释为签名 mini header 加交易编码，没有从 gas 推断字节，也没有加入 RPC JSON 收据或状态订阅。[固定输入](../../experiments/miniblock-consensus/mini_sizes.csv) · [本机保存的原始采样](../../artifacts/megaeth-miniblocks-20261204T031421Z.csv)
- 定速输入从虚拟时间零开始每 10 ms 封一个 mini。记录每份 mini 到全部成员交付的 p50/p95/p99，包含凑批和等待前一 view 的时间。满载模式令输入始终就绪，测量流水线可持续处理速率。100 mini/s 是供需界线；刚高于 100 的零抖动结果仅有有限余量。对超载的定速行，样本分位数随观测长度增长，须同时读满载速率与积压趋势。
- 网络参数为单程传播时间。`low` 为 0.25 ms 同域敏感性，`local2` 为单区 2 ms；`split` 按节点编号奇偶分两区，区内 2 ms，east-1 → east-2 为 7 ms，反向 8 ms。在 15 人配置下是 8+7。每个节点各自有 1 或 10 Gbit/s 的发送与接收预算，共享给并发链路。AWS-QUICK 的时延来自 Commonware 内置 CloudPing 快照，区内对角线无法区分 AZ；10 Gbit/s 是带宽假设。[链路来源](../../../regional_BFT_sim/fixtures/aws-quick/README.md)
- 验证参数为每台 replica 核验**一份 mini** 的增量时间。一个 K-mini 批占用同一条本地验证队列 `K × v` ms；不同节点可以并行。一份 body 在同一 replica 只收一次该成本。0 ms 用来同原生引擎的虚拟时间做对照；0.25、1、4 和 12 ms 用来观察不同实现的代价。这些是假设输入，未用主网 EVM、secp256k1 或 BLS 墙钟测量标定。验证在成批可用后启动；提前逐 mini 执行的设计需要另一种参数化。
- 节点数、NIC、正文大小、传播和验证都按场景配对改变。[场景定义](../../experiments/miniblock-consensus/matrix.py) 规定交互和预热窗口，所有对比都标明配置。[固定实验合同](../../experiments/miniblock-consensus/contract.md)

## 运行与独立检查

在项目根目录执行以下命令。模型需要 Python 3、C++20 编译器及标准库。绘图另需 matplotlib。`--output` 指向新的目录；源文件、编译器版本和参数决定缓存中的可执行文件。完整矩阵在每个配置先预热一个 leader 周期，随后观察至少三个完整周期；主网样本同时覆盖整数个输入周期。定速/满载使用同一批大小和成员轮值相位。满载速率按预热最后一批与测量最后一批全员交付的时间差计算。

```bash
study=poc/experiments/miniblock-consensus
python3 -B "$study/run_matrix.py" --output poc/artifacts/miniblock-consensus-repro
cmp "$study/results.csv" poc/artifacts/miniblock-consensus-repro/results.csv
g++ -O3 -std=c++20 "$study/model_engine.cc" -o /tmp/miniblock-consensus-check
python3 -B "$study/verification/model_audit.py" /tmp/miniblock-consensus-check
python3 -B "$study/verification/wrapper_audit.py" "$study"
python3 -B "$study/small_committee.py" /tmp/mini-small-committees.csv
cmp "$study/small_committees.csv" /tmp/mini-small-committees.csv
python3 -B "$study/stages.py" /tmp/mini-stages.csv
cmp "$study/stages.csv" /tmp/mini-stages.csv
python3 -B "$study/tables.py"
python3 -B "$study/plot.py"
```

独立审查在读模型前从协议推导了理想网络下的阈值与传播时序。在模型轨迹上重算了 25,776 份逐接收方报文的带宽分配，检查区分签名者、完整 parent、无提前放行、正文缺失时延迟交付与各节点串行验证；独立复算了 52 个选中模式。另将完整 536 次模型运行全部重放，CSV 与逐行原始 JSON 均逐字节一致。正式检查覆盖 268 行摘要与 536 次原始输出，另将 20 个定速 Simplex 原生场景对齐到相同输入窗口和分位数算法。模型表采用线性插值分位数，已有原生回放采用 nearest rank。用相同的 nearest rank 对齐后，20 个配置的 p95 最大差约 1.05 µs。将观测窗口加倍的边界检验见验证脚本。[正式运行与 SHA-256](../../experiments/miniblock-consensus/model_manifest.json) · [完整性审计](../../experiments/miniblock-consensus/verification/formal_audit.py)

网络采用逐事件、按同时进行的传输分配发送端和接收端容量的 max-min 公平模型。消息字节在 15 节点与归档 trace 校对，包括 80 B 共识正文外层 header 与每条传输 29 B 封装。默认没有请求重试。模型可用 `--repair` 对 Simplex 加入一次性补取敏感性；它不等价于完整原生 resolver。测试的 1 MB 单区 Simplex 对照中，加入该补取模型使满载速率从 8.61 降到 8.06 批/s。额外验证在 leader 发布前和跟随者投票前各有一次本地完整体校验，同一节点缓存结果。故障、真实抖动、时钟失效、恶意签名、超时退出和新区域就绪不在这套健康事件模型内。

原生编码档案的复算命令为 `python3 -B poc/experiments/miniblock-consensus/extract_coded.py /mnt/reth/jy/regional_BFT_sim/artifacts/simulation/aws-quick /tmp/native-coded.csv`。档案服务器提供逐笔原始 trace，仓库内的 `native_coded.csv` 和 `native_fixed_body.csv` 保存各行数值、版本和 trace 标识。

## 新原生批大小对照的复现

[原生实验包](native_harness.tar.gz) 包含原始引擎上的测量补丁、输入和收集器。原生收集器使用 Python 3.11 或更高版本。保持 Regional BFT 子模块在 `f5eb72437edbec19c5702e3c440b22da58a681d3`，使用 Rust 1.95.0 与锁定的 Commonware 2026.10.0 依赖缓存。选择一个新目录。机器工具路径不同可设置 `MINIBLOCK_RUST_BIN` 和 `MINIBLOCK_CARGO_CACHE`。

```bash
study=poc/experiments/miniblock-consensus
out=poc/artifacts/miniblock-native-repro
mkdir "$out"
tar -xzf "$study/native_harness.tar.gz" -C "$out"
bash "$out/build.sh"
python3 -B "$out/run.py" --output "$out/runs"
python3 -B "$out/extract.py" --local "$out/runs"
```

原生实验每组连续运行 17 个高度、真实取证并让所有 15 个副本交付；容量按高度 2→17 的完整 15-leader 周期计算，即 `15 × K / (交付时刻[h17]−交付时刻[h2])`。时延使用高度 2–17 的 16 个提案，nearest-rank p95 和 p99 在这个窗口里均为样本最大值。满载试验不给输入限速。K 对应应用 payload 的平均字节数由 100 个实测 mini 分组后取整，K=1/2/5/10 分别为 363/726/1815/3629 B。每个高度使用该 K 对应的固定尺寸，保留共识和数据传输路径。Kudzu 的原生 full-block 接口要求每个 context 固定承诺长度；可变尺寸负向对照明确拒绝了承诺不匹配的正文。主网字节时序的不均匀性由参数化模型和已有原生 Simplex 回放覆盖。

固定均值组的合成正文按 mini 编号顺序写入 8 B 标记，其余字节填零。K=10 时 17 批共 170 个合成编号；实际样本只提供 100 个 mini 的大小依据。原生补充用例中没有 170 份真实交易正文。

独立审查额外复核了 16 个新原生配置的 run/check 命令、退出码、可执行文件和输入哈希、272 份打包的 canonical 正文、4,080 个逐副本交付事件及其已验证证明。干净导出的固定 Git revision 加两份补丁，重建的源码与实际测试源码逐字节一致。
