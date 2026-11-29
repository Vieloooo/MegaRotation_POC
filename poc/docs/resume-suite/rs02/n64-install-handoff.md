# N64 worker 安装编码交接

## RS01 接口

叶模块 `m1_smoke/resume_suite/install_codec.rs`，由 RS01 注册 `pub(crate) mod install_codec;`。N64 调用签名如下。

```rust
pub(crate) fn encode(legacy_json: &[u8], frame_prefix_len: usize)
    -> Result<std::borrow::Cow<'_, [u8]>, CodecError>;
pub(crate) fn decode(wire_body: &[u8], frame_prefix_len: usize)
    -> Result<std::borrow::Cow<'_, [u8]>, CodecError>;
```

冷 Launch 的 `frame_prefix_len` 为 0。热 Install 为 `37 + grant.encode_to_vec().len()`，使用实际 Grant 长度并保留原前缀。外层 4 B 长度字段照旧在 4 MiB 计量之外。N64 热帧在 Grant 已构造且长度已知后编码；超过该帧剩余空间才转换成带版本的压缩正文。解码严格约束收到的总长度，输出原 JSON 字节。N28、普通 worker 帧及 IdleRetire 继续走现有路径。冷端先按原逻辑判 idle，随后仅在 `expected_long` 分支解码；热端仅在 `long_install` 分支的 `FORCE_INSTALL/DriveReady` 正文解码。外层 Grant/Ack 路径、原生 JSON 和 ReadyMaterial 验证顺序由 RS01 接续。

线格式为 ASCII `N64I`、1 B 版本（v1=1）、4 B BE 解压长度、32 B 未压缩 SHA-256、单一 zstd 帧。原件与原安装摘要按解压得到的 JSON 保留，实际派送帧按原样进入 journal。错误版、长度、摘要、无效压缩帧和尾随字节均拒绝。原始 JSON 允许前导 JSON 空白，正文及空白逐字保留。64 MiB 是 v1 未压缩正文上限，只适用于本次固定 N64 输入。独立审阅以 2,048 行填满 cut、lineage 也均取 2,048 行/步、所有整数及字节取最大 JSON 宽度、固定整个 Launch 材料另计，保守量级约 33.3 MB。解码先核对帧内声明大小，再给单次 zstd 解码提供同尺寸的输出上限。

接线以运行配置决定 N64 资格。冷端使用现有 `expected_long`，热端使用已绑定的 `long_install`。hub 对 `CodecError::FrameTooLarge { actual }` 可映射现有 `LongInstallCapacity`。`install.json`、`install-<cid>.json` 及当前 RS05 读取的 `install-grant-<cid>.json` 宜保持旧 JSON；根日志中的 `m1_dispatch.frame` 留真实的压缩 IPC，安装摘要仍对解码得到的旧原字节取值。独立 checker 要对热帧尾部解码后再验原安装摘要，并核对前缀、Grant 和 Ack。现有通用 recovery loader 拒绝所有 M1 dispatch，独立 journal 重放由 RS05 按原 M1 路径核对。

## 命名提交

- 输入基线 `613165af3defd802e46acae84f5d72325d1cd181`。
- 独立依赖 `a9a0a8ab7f957693653fa66d2ed6085002910b2d`，仅使 `poc-native-runtime` 显式使用现有锁定 `zstd=0.13.4`。
- 编码叶及边界用例 `4ab150b035e2141eab7f47c9ca0513dc2809e95a`。单重锁下 4 项通过，日志 `J/rs02/n64-install-evidence.38sX1l/cargo.log`。
- 具名原件、真实切面和 lineage 测试 `2df96486fc8bda40f6ea3c491d835a061136c6c6`。

## 源原件

工作区 `/home/jy/.codex/worktrees/41bf/megaroation_poc`。数据根 `J=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130`。短真实原件位于 `J/rs06/formal-b813a51-E2-20261129T213827356533502Z-002`，固定 N64 DEP/L1 位于 `J/rs06/long-prepare-001/materials`。DEP SHA-256 为 `432f3161df20e07ce6ad090e999489a9cc123aebfde9e24cc2b186af4a6bc245`，L1 fixture SHA-256 为 `1e7fc59313c9ac2ddc48c38cba6aee39a01b0eaf01161dd9ca65ad779e5bcb28`。

b813 h68 冷启动实际 Launch 为 868,475 B，取 `runtime/worker-10/install.json`，SHA-256 `24d92a4a537060641aa130f9784ce68d4489776a35a9f61c142603e75f9bf143`。带 h68 切面、D/G 接续到 h78 的实际热安装取 worker-0 的 root-step 序号 2144（Grant event 86641），全帧 339,050 B，含 37 B 固定前缀、158 B 原 Grant、338,855 B Install。二者均直接兼容旧格式。热全帧 SHA-256 `a5dba62f6b5c8967f85bd491a28501b5d83da939c24d8181ae8a8886be54d747`。独立核对同次 worker-2 的热全帧为 339,054 B，包含 162 B 原 Grant。

组件命令使用封存源码的临时验证副本和单重锁。

```bash
job=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130
bash "$job/rs02/recheck-n64-install.sh" 2df96486fc8bda40f6ea3c491d835a061136c6c6
```

完整用例默认 `RS02_N64_L1_BOUNDARY=aligned`。第一条具名 L1/D 路径在 b33 收录 h68，第二条在 b793 和 b1023 收录 h1588、h2048。两条都止于 b1024。测试绑定实际 N64 profile/run ID，组件的 SuiteRun cutoff 单设为 2090 s 以容纳 DEP 终点。直接测试用现有 Authority 收录真实签名交易，再由具名 D 从原始 finalized 区块生成切面，原生准备器独立校验。最长 lineage 用固定材料可接受的 G 物理贡献至 h2044，带普通转账、填充和由四个固定成员在测试中聚合、并经过相同原生验证的 Final 证明。正式 1800 s Hub、RS01 接线与 RS05 整机重放不在该测试命令。


## 通过结果

精确候选 `2df96486fc8bda40f6ea3c491d835a061136c6c6` 运行退出 0，5 项通过。真实输入用例对每个旧正文前后各走一次原生准备校验，并要求编码确定、解码逐字相等、descriptor 和 execution anchor 一致。下表的热载荷含实际 37 B 前缀与编码后的 protobuf Grant，管道含外层 4 B 长度字，总字节为载荷加 4。旧 JSON 列仅计正文。

| 输入 | 格式 | 热旧 JSON B | 热载荷 B | 冷旧 JSON B | 冷载荷 B |
| --- | --- | ---: | ---: | ---: | ---: |
| b813 封存 h68（热臂 anchor h78） | legacy | 338,855 | 339,050 | 868,475 | 868,475 |
| 真实 h68 cut 至 h2044，198 个会话 | legacy | 1,935,040 | 1,935,241 | 2,472,729 | 2,472,729 |
| 真实 h1588 cut | v1 | 8,097,954 | 625,921 | 8,635,643 | 698,200 |
| 真实 h1588 cut 至 h2044，46 个会话 | v1 | 8,469,941 | 692,980 | 9,007,630 | 765,123 |
| 真实 h2048 cut，固定 DEP 终点 | v1 | 10,416,239 | 802,397 | 10,953,928 | 874,551 |

h68 长 lineage 含 1,976 个展开高度、1,975 个物理块。h1588 长 lineage 含 456 个展开高度、455 个物理块。两条均有一个原生填充高度，物理块含固定工作负载的普通转账，计划依据使用具名读者的实际 L1 头。h2048 切面含全部 2,048 行固定 DEP，原生派生出现 1,768 条 fallback，余下由实际 CursorSet 路径生成。固定 DEP 到 h2048，因此这个末端 cut 没有正向后续 lineage。最高实测全帧载荷是 h68 长 lineage 冷臂的 2,472,729 B。高位 cut 按 v1 传输，保留原来的 4 MiB 界。

实测原件、签名、Authority 原交易、隔离 L1 命令与收据、具名 D cut、旧正文和带实际长度字的 IPC 均位于 `J/rs02/n64-install-evidence.yKKJ0W/originals`。组件输出 `cargo.log` 的 SHA-256 为 `1d2bba4b65f3e84bd46511cccddcc71fe099f8af9e92ca2722a16ccc6eff2b8c`。另用系统 libzstd 对留存的十个 IPC 帧逐字复验，结果为同目录 `ipc-audit.json`。这项离线字节检查供 RS05 使用，整机 Grant/Ack 和 journal 的独立复核仍由 RS05 负责。

```bash
job=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130
python3 "$job/rs02/n64-install-ipc-audit.py" "$job/rs02/n64-install-evidence.yKKJ0W"
```
字节复验报告 SHA-256 为 `7a1c4e3195e291804fd6603a8b4302f715e7754f8daf747b0d08d7d39a3e86f9`。三份实际切面摘要如下。

- `originals/directed-l1-h68/h68-cut.json` 的 SHA-256 为 `9151b1e31247ceaf8a5c5e682b4155f8296bebc35d999da0ee361d9c5b130150`。
- `originals/directed-l1-late/h1588-cut.json` 的 SHA-256 为 `68d34e5dd7c9521a181dca5eef68d15a47dbecf3fd99fd87dbdc79dcbc78168a`。
- `originals/directed-l1-late/h2048-cut.json` 的 SHA-256 为 `7b41be2bf4111e10091475cb7ea3c36cc2e3f00707631ca4341aaf9a8e7230e7`。

RS01 可依前述接口接真实 Hub、worker 和 journal。RS02 的可验证提交仅包含新叶、测试和独立依赖行。没有启动 1800 s 正式长跑。
