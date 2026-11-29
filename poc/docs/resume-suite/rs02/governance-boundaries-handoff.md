# RS02 治理边界组件

基线为本地 main `7a9dc7b`，取 `boundary-coverage.json` 中 T02/T03/T04/T05/X04/X06 的 `required_layer=component` 且 `PARTIAL` 项。RS02 测试通过 test-only 子模块复用原 RS04 Fixture、`Committee::step`、具名输入归档、请求槽和 EIP-712 端口。生产 reducer 和共享 Hub 保持原样。所有 Rust 向量使用固定 run ID 字节 42、N=28 和规约 fixture 注册键。Anvil 负例使用真实 Authority 字节码、单一 L1 driver，输入沿用原 h68 请求并仅构造三种签名包错误。

| 条目 | 新验证的条件与预期 |
| --- | --- |
| T02 | 冻结 G=h1，D=0、1 时真实决策无理由且请求槽无记录。D=2 时为 `HALTED_D_ADVANCED`，同一初始输入经两名成员给 h68。 |
| T03 | 分别向三个具名成员送实际 Clock 材料。负本地年龄 −1 µs 与上界 1,000,001 µs 保留 `ORDERING_STALE` 持久观察。lease 的右端点无效，须清空排序观察。 |
| T04 | 保持同一轮的认证报告，2.300 秒等号有候选，+1 µs 及零应答无候选。拒绝反向、非槽对齐及时间/推进量溢出。验证 [64,66] 的两侧时间等号和 H_guard=67/68。原生请求 guard 核对重复成员和异序号摘要；实际 RESUME 错门槛、重复成员、不同序号签名包在独立 Anvil 试验中另记回滚。 |
| T05 | 旧请求两签后，一位成员在发送时水位失鲜，或其 R2 报告到期后转选已验证的 R1。旧请求保留两份签名但销记和零放行。恢复后另用更大的 request ID 和 seq，两签、实际准备字节与组件回执关联。 |
| X04 | 三个测试签名服务是独立 Python codec 子进程，按实测 PID 停掉一员或两员。仅活跃成员收到观察并负责自己的签名。两人停机观察段零放行。单人停机的原请求在重开 reducer 后按原 ID、摘要、nonce、hash 和原字节对账。 |
| X06 | 已释放 RESUME 的 R2 探测从 4 降到下一真实闭轮的 3 时，保持原已签 policy 和唯一交易。另用封存 R2 h69 原始 subject 验原有四票 Final、同 subject 的三票拒绝和原 q275 的 PELG。整机参与 3→4、实际 Ready/Enter、公开截止与过期恢复另行验收。 |

## 已有实证与复现

- RS04 定向向量 `5d14911b7c828e1fc2d17a0dcd2aca4201a6f989` 的 `port-run06` 已封存。其 compatible NEXT、零/单增长和冻结、lease gap、排序年龄 1 秒等号、缺批次界、无整数及撤回子臂沿用原件。封存索引 SHA-256 为 `b08868425b54c6cac69a699c599a03e175b4e1432fea357fab1fd71936a0b317`。
- 历史阈值与回滚源为 `7f4ade983ea78ebdff73d17b3cefc31609e7b507`（Force）。已有真实合法 RESUME 同请求早/晚收录源为 `a76a4297c7e053823a20824ec412c68e0a8da311`；沿用其 h68 请求文件 SHA-256 `1c737c2bb64ac4119b69549c3157ed797f2b7e4d784bd75b6a6243c59cc672f3`。探测四个不同回复与 exact close/+1 原实证为 `341341fbff10c333180dd66184e9d9db148d131a`。
- 已封存的 R2 h69 原件来自 `40b9f96b820248492f7f86049e670a8fdd65077e`，PELG q275 SHA-256 `882c7ecb9e7eab9c00120335ad977671160b7b00222386cf95da85e02ea46292`。历史 Force K4 公开 HALT 源为 `41d3ff20e098189b9aac6ee1aa8c92a225f441e4`。RS05 对 release 整机普通 stagger 的实证见 `e53fc6a`，其 3→4 入场与实际 Final 属于原健康进度，X06 的签后故障场景仍独立。
- 原件 FileRef、现有命令及层级以 `boundary-coverage.json` 为准。上述六组引用已逐项核对原件 SHA。此次结果留在 RS02 数据盘，供 RS05 更新 52 项表。

```sh
flock --close /tmp/megaroation-poc-heavy.lock cargo test --locked --offline \\
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --lib rs02_boundary_ -- --nocapture
```

归档测试另用 `-- --ignored --nocapture` 仅执行 `rs02_boundary_x06_native_final_subject_from_archive` 并给出 `RS02_R2_ORIGINAL`。Rust 持久观察及 outbox 由 `RS04_EVIDENCE` 绑定为新目录，Python codec 使用 `RS04_PYTHON`。独立合约负测命令及固定输入放在同一数据目录的运行脚本。每次试验保留实际 stdout/stderr、首个失败信息或明确通过、自动摘要和原件路径。
