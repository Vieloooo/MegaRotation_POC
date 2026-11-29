# T11 定向状态机交接

专项 §5 的已授权预设控制。候选从 main `3c6fe0d382731f1aa6d108b0c5c9dbd7d212e797`
起步。用同一注册测试委员会的 2/3 签名端口和 Rust 唯一 L1 driver。每个独立 arm
新建一条链，两个 arm 串行，每次仅一个 Anvil。测试 h1 含注册区域成员的 4/5 fixture Final
且由真实 GFR 采用，h1 使用测试签名的有效 BS-FRAME 在真实 Inbox 交付。测试层级为实际
L1 与 M4 独立 D + 提交的 GFR 状态机，授权与区域前缀是定向夹具。

实际身份在每臂 `l1/bootstrap.json`。L1 chain 31337，D 原始读者 `d-a`，
GFR 原始读者 `public-a`，Authority 归档的签名使用成员索引 0、1。
N=28，配置与创世使用仓库 canonical RESUME inputs。命令
`bash poc/verification/rs03-t11/run.sh <新的 RS03 产物目录>`。Forge/Rust/运行由
`/tmp/megaroation-poc-heavy.lock` 串行。

## RS05 消费点

- `run/{late,equality}/case.json` 含独立 case_id、prepared/release tick、收录 b、
  目标、域摘要和交易 hash。 `block.json` 与 `receipt.json` 是原始 gateway
  规范化区块和 EVM 收据。 `pair.json` 与 `cut.json` 绑定同块、同交易及精确日志。
- `replay.jsonl` 每行实际应用一个位置，包含 `ordinal,gpos,position,record_id,
  event_ids,events,effects,before,after`。 `cut-wait.json` 是缺本地切面时的等待证据，
  `final-public.json` 是终点。 `espresso-*.bin` 保留已交付的排序材料。
  `l1/*-command.json` 和 `*-rpc.json` 保留实际 L1 driver 命令、具名读取及原始 RPC。
- `authority-request.json` 是固定的请求原件，`authority-transaction.bin` 是原始
  RLP，`authority-outbox.json` 是签名端口的原始持久文件。 `h1-da.bin` 与
  `runtime/{config,genesis,dep,registry,l1}.bin` 提供独立检查对象。
- late 还保留 `revert-b42.json`、`revert-b43.json`，分别把目标设为实际 cursor
  和 cursor−1，以两个独立合法签署请求核对状态 0、无日志、cursor/seq 保留。

## 预期

| arm | 判据 |
| --- | --- |
| h68/b41 | 原请求在 63.531 秒准备签名，按原 RLP 到 b41 收录，act92。Expire(h69)=91 严格已过期。先对齐 h68、发 Resumed，再在该条控制内进入 HALT，无 SessionAssigned。 |
| h67/b40 | act90 与 Expire(h68)=90 等号。先处理同键控制，有合法 Plan 和 SessionAssigned，再处理同键独立 Expire，最后 HALT。 |

RS06 的预签原件在 `t11-prepared/rs06-t11-bindings.json` 索引，来自相同 canonical
配置、确定的 fixture Authority/caller 和现有注册签名端口。原始请求文件采用最终
`L1Enqueue.request_or_job_ref` 的精确字节，RLP 则绑定 `raw_tx_ref`。
原件状态为 PREPARED，运行后以相同交易 hash 核对真实收录。

## 已完成的实跑

候选 `66b6edce34150aec468317ff2df866cd17a4c8e7` 在本分支合入了
`b6fda6db9b1663092ef5c1e6cf7074af9e133464`。锁内两臂测试通过。
数据目录为 `t11-66b6edc-r4`，固定显式槽位，前缀材料沿用冻结的 workload seed 42。
`inputs.sha256`、`test-binary.sha256`、`revision.txt` 绑定 Rust 测试二进制、
Solidity Authority 产物及 canonical 材料。直接复现可执行：

```sh
RS03_T11_EXERCISE_D_REOPEN=1 bash poc/verification/rs03-t11/run.sh <新目录>
```

| arm | 真实位置 | 实际结果 |
| --- | --- | --- |
| late | CursorSet `(41,0,0)`，ResumeRecorded `(41,0,1)` | h68 实际 origin b39。act92 的原生 Resume 先对齐并发 Resumed，直接关闭新会话进入 HALT。无 Assign。 |
| equality | CursorSet `(40,0,0)`，ResumeRecorded `(40,0,1)` | h67 实际 origin b38。key90 的原生 Resume 先完成合法 Plan 和 SessionAssigned，随后独立的同键 Expire(h68) 关闭分支。key91 的排序水位已用 b41 覆盖，HALT 保持。 |

late 的 b42、b43 回滚实测分别覆盖目标等于 68 和小于 68。两条请求签署顺序与账户
nonce 有效，实际收据为状态 0、零日志。已有 cursor 写入 `(41,0,0)` 和 Authority seq 1
保持。新的两个实跑原件与早先预签文件逐字节相同。RS06 可直接读
`t11-66b6edc-r4/rs06-t11-bindings.json` 中的原始请求和交易文件及两项 SHA-256。

SessionEnd 的独立严格过期守卫另有已封存 M4 向量
`past_session_end_still_adopts_d_before_new_expiry_margin`，见
`m4-resume/artifacts/replay-vectors-prep-02/stdout-stderr.log`。属定向重放层。
本轮两个实际 L1 臂还核对了关分支后对应 SessionEnd 的不适用。

首轮 `t11-46a5d46-r1` 保留旧库测签名的构建失败。第二轮 `t11-d806b23-r2`
已实跑初始 h1 至 b31，保留夹具重复拆 Authority 返回的失败。第三轮
`t11-c0816a4-r3` 保留 late 完整个案和 equality 的 key90 实际记录，附 key91
所需 b41 尚未交付的真实 WAIT。第四轮补足该水位。

## X05 的 RS03 读者钩子

`LiveDelivery::finalized_before_cut(at, sealed_block, commands, set)` 验证具名的
配对 CursorSet 并让 D 在原位置前停止。`reader_recovering(reader)` 为实际收件调度提供
暂停守卫。RS01 可用 `reader_recovery_context(reader, |slot, config, genesis, dep, inputs| ...)`
将原 `Option<Derivation>` 与该读者已验证的输入直接交给 RS02 的
`prepare_d/retire_d/reopen_d`。checkpoint 一致时才装回。重开完成后由受控事件调用
`resume_reader_after_cut_boundary(at, reader)`，释放原位置上的 cut。停止期间的已排输入
由 Hub 继续排队；收到 WAIT 的原始材料尚待正式消费。

第四轮两臂的 `x05-d-hook.json` 都记录 D_A 停在同一个实际 CursorSet、暂停时输入
保持 WAIT、从磁盘按原具名源重装同一 checkpoint，恢复后仅产出一份 cut。此夹具测了
具名 D 钩子及位置接续。RS02 另有已封存的 N4 GFR after-apply 原件重开对照。
完整 B1 的 D_B/GFR 三个定位重开仍由 RS01 的 Hub 接线验证。

## RS05 独立判定

`independent-verifier/t11/rs05-late-66b6edc.json` 和
`rs05-equality-66b6edc.json` 均为已按 RS05 v1 schema 核验的组件报告。
完整独立审计在 `live-{late,equality}-66b6edc-complete.json`，
复算了原始 EIP-155/EIP-712、实际 Authority 阈值、真实收据、完整 D 逐高切面及
实际 GFR 记录。它确认有效 Plan 选中 R2，采用 h67 的实际 b38。X05 的两个 fixture
checkpoint 停在实际 Set，late 为 action101/H16，equality 为 action97/H14。
实测测试二进制 SHA-256 为
`80a1e3b1a2107cef2afe5e952ed4bb6d2b05e00ec2d7d4140b45103e7641f0a0`。
