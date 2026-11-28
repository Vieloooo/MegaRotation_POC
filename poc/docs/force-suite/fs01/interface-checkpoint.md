# FS01-I 接口审查 checkpoint — 2026-11-28

状态：**内部接口审查完成，待协调者冻结**。本提交只交公共合同、JSON Schema 与 synthetic 样例，不包含运行时实现，也不代表 FS01-R、FS04 oracle、R01–R08、K1–K4 或长跑通过。

## 基线、模型与所有权

- 工作树：`/home/jy/.codex/worktrees/105f/megaroation_poc`，分支 `codex/fs01-force-suite-interface`；复用应用分配的工作树，未另建工作树。
- 精确基线：`64cf3edb88275b9bb62c617c7b5c427471b807b1`。Regional BFT gitlink 和只读源 checkout 均为 `691cfc14daaa53c1a08cbd87dd3fe0cd60a214e6`，Commonware `2026.10.0`；子模块及既有源码未改。
- 实际会话 `turn_context`：lead `gpt-6.1-sol/ultra`，唯一文档 writer `bft_spec gpt-6.2-astra/high`，独立 verifier `gpt-6.2-sol/xhigh`。本阶段没有启动 Builder 或 Tester。
- FS01 是公共合同/schema、未来 Hub/CLI/统一 L1 接线的 owner；FS02 提供治理组件，FS03 提供交付组件，FS04 拥有 oracle/CheckReport。精确路径及端口见[合同](../../contracts/force-suite-v1.md)。公共 types/proto/lock/ABI 或额外 native 路径仍须协调者分配。
- FS02/03 组件 SHA 尚未交付，当前接口草案不依赖它们；FS04 来源预期/报告材料尚未收到，未视为其认可。

## 可消费的五个文件

| 相对 checkout 路径 | SHA-256 |
| --- | --- |
| `poc/docs/contracts/force-suite-v1.md` | `177561c8b383de0663665020b952af9e4ed60ebd7afe0d19d7215eb17dfd893b` |
| `poc/scenarios/force-suite/schema.json` | `c59e833e36b8e2e9bd60e552f7a485569eab71ef9c5b005b09ef82ae78f566c9` |
| `poc/scenarios/force-suite/evidence-schema.json` | `4eb0df2d120a85d36c2e5be0de5bfa1f9de5448980907c5dfbf775aeb090712d` |
| `poc/scenarios/force-suite/examples/scenario.synthetic.json` | `cda377e4b9760402a9e9757c083f2055e90b8ef9e3c9066a79029d5176e82060` |
| `poc/scenarios/force-suite/examples/bundle.synthetic.json` | `31dcf8843369007cdb607ce702e5bcd1e6df896ec60581a83229abf8607c529e` |

ScenarioInput 封存 profile、稳定 run_id、三个 seed、故障批次与停止条件；attempt/墙钟暂停单列。合同明确 RegionPort、逐 signer 观察/动作、精确 gpos 的 committed-G、L1 预算与双 lane 端口、独立 D、EvidenceBundle 和六组组件快照引用。原对象沿用现有 codec，新增流以少量语义 DTO 对接，不引入通用 schema 框架。

两个示例均为 synthetic，摘要和引用对象是占位；它们可验证接口形状，正式 loader 必须拒绝当作运行输入或真实证据。

## 独立审查与校验

本地 verifier 在读取草案前冻结九组来源预期。其原件及初稿、修订复核分别归档，未写 FS04 的独立夹具路径。

| 证据 | SHA-256 |
| --- | --- |
| `independent/source-expectations.md` | `14a398218d18f04e6bfc77b7f3ed5cb25e0c00d054cf6e1d2f9fe429c09ba77e` |
| `independent/review.md`（初稿四项问题） | `913e0f44e75aed9b485ce8ae015e7e25fcdc742f4a2ef3283a848b219403e2ff` |
| `independent/final-review.md`（修订稿无阻塞） | `e2a66f3f9b36ac1f09883fd23a5b965ba4502f271b65e2f0357b5e7a24519e7e` |
| `schema-checks.json`（27 项结构校验） | `cdf617f04d2a8daa4f24c4e6a35c83afd178cc50697b8df183443200d14cb951` |
| `source-SHA256SUMS`（21 份来源） | `2914eeee34a58ce3989e77c4abc567478bd54535ec9813a6d06a9b7af0b4185f` |

四项修订已闭合：逐 signer 可见的收录预算及签署/广播前复查、明确的观察与原交易键名、本地 ClockUnsafe/Close 与 BranchClosed 作用域、trace.seq/source_seq 和 COMMITTED 快照切点及含 LF 的原行 hash。预算轻量向量区分 `40.75s < 42s` 与 `42.75s > 42s`；恢复向量保留 cut 后的 WAIT/REPLAY 事件。

实际轻量命令（工作目录为本工作树）：

```sh
python3 -B /tmp/fs01-independent-20261128/semantic-probes.py
python3 -B /tmp/fs01-independent-20261128/delta-probes.py
python3 -B /tmp/fs01-i-checkpoint-20261128/validate_schema.py /home/jy/.codex/worktrees/105f/megaroation_poc
git diff --cached --check
```

Python `3.12.8`、jsonschema `4.23.0`。两份 Draft 2020-12 metaschema、两个样例、快照/冻结前缀/报告链接形状和非法输入边界共 27 项通过。负例包含未知/预期字段、attempt 混入协议输入、N28、错误后端/钟差/grace、掩码/身份越界、非整数微秒、u64 溢出、路径越界、缺 frames 声明、不完整快照和错误 gpos 形状。该结果只验证结构与明确的来源边界，不验证真实签名、引用字节存在性、原生运行或服务承诺。

证据目录：`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs01/interface-checkpoint-20261128/`。包含上述脚本/报告、输入指纹、最终候选 SHA 的 `checkpoint.json` 与完整 `SHA256SUMS`；脚本副本可从该目录重跑。没有 Rust build、重仿真或协议进程，无大型产物写入 `/home`。

## 待协调

协调者需审查并登记本稿的合同 SHA/hash；FS04 后续提供其独立预期与报告格式，当前仅通过不透明 FileRef 关联，避免循环 hash。随后才进入 FS01-R 的可编译接口与运行时阶段。真实 driver 收录承诺、多 cid 持久性、组件回接及全部运行验收仍待同一命名集成 revision 验证。
