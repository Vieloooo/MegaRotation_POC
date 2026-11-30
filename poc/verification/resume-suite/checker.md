# RS05 离线检查器

RS06 从仓库根传入一次尝试的封存目录，并指定新的报告路径。依赖 Python 3.12 和 `jsonschema`。读取已封存证据走离线入口，原生 Final 助手只使用已构建、独立固定摘要的二进制。

```sh
python -B poc/verification/resume-suite/check.py \
  --bundle ATTEMPT_DIR --manifest-sha256 MANIFEST_SHA256 --report NEW_REPORT.json
python -B -m unittest discover -s poc/verification/resume-suite -v
```

默认 `--scope case` 输出 [RS05 报告](report.schema.json)，保留首个可证差异、缺项及已核位置。完整窗口、实际运行和终点由独立子检查共同判定。正式整案通过需要真实同次集成包。旧组件归档即使所有适用子检查通过，仍以实际层级和终点判定。`--scope interface` 核对冻结的合成封套和公共顺序。退出码 0 为 PASS，1 为 FAIL，2 为 INCONCLUSIVE 或 NOT_RUN，4 为入口、基线材料或报告写入错误。报告路径必须是新文件。

## Runner 封存入口

根目录 `manifest.json` 含以下入口。原始接口仍使用[冻结 v1](../../docs/contracts/resume-suite-v1.md)。封存布局使用本页的最小映射；文件路径相对根，FileRef 包含 `path` 和小写原字节 `sha256`。

| 字段 | 说明 |
|---|---|
| `schema_version,scenario,events` | 版本整数 1，scenario 与 EventRecord JSONL 的 FileRef。scenario 的 profile 和 materials 也逐一按 FileRef 查验。 |
| `candidate_commit,binary_sha256,capture_argv,layer` | 完整候选提交、按角色列二进制摘要、运行命令 argv、证据层级。合成输入可用 null 和空映射。 |
| `termination,last_tick_us` | complete、truncated 或 infrastructure_error，另记最后已提交的虚拟 tick。 |
| `final_inputs` | 可选 `package_registry,package_config` FileRef。原生 registry 和 config 从 profile.materials 读取，并检查 profile.config_ref。用 `--final-helper` 和 `--final-helper-sha256` 一并传受审计 FS04 Final 工具。 |
| `native_roots` | 可选以 PID 字符串为键的 `body,head` FileRef，指原始 root-step 与相邻的 root-step.head。 |
| `derivation_inputs` | `committee_artifact,genesis` 分别指实际 Authority 合约编译产物和原始 ExecutionAnchor。整案再提供 `l1_bundle,driver_trace`，以审计真实交易、出块、最终化和各读者的读操作。 |
| `runtime_capture,fault_receipts,frozen_prefix` | 核对完整原生终点、原始故障日程实中和 N64 冻结位置。墙钟对照使用 `wall_pause_receipt,paired_baseline,pair_streams`，按实际原始事件和规范流定位第一处不同。 |

## 本切片读取的原始对象

EventRecord 只是一笔具名交付。相同内容可重用 FileRef，各角色仍需不同的交付位置。下面是当前 checker 消费的记录约定。无法解析实际编码时用报告缺项定位待接适配器。

| 事件 | 原始材料及本次检查 |
|---|---|
| `gfr_resume / g_replace` | 公共位置 hex 按 v1 编解码，outcome_ref 为位置化切面投影，含 `position,cursor_set,cursor_set_rpc_log_index,resume_rpc_log_index,target_height,actual_origin,native_hash,post_state_root`。检查切面绑定、act、公共全序和低目标；D 侧同位置有独立输出时比较锚状态。 |
| 任意有原始 PELG 的交付 | 用原始 PELG/GFRP 读出 q、θ、证明、正文和公开位置。GFR 逐读者按连续已收到的公开前缀计算本文支持的已验签结果的首次完整位置。 |
| `regional_result,native_grant,native_ack,g_append` | raw_ref 为不可变 H3RS 或原始原生 protobuf。regional_result 的 committed_ack_ref 引用释放该结果的 Ack。验证原始 Grant/Ack、签名审计、持久记录、BLS Final，并关联原始公开的证明/正文及物理祖先。`g_append` 的 outcome_ref 投影包含 `physical_hash,first_complete_q`。 |
| `clock_sample,publisher_path,governance_release` | 每名 signer 的实收钟样本含 `reader,sample_seq,uncertainty_us,lease_end_tick_us`，发布路径观测含 `reader,region,ready`。发布请求投影含 `region,digest,approvals`，每个 approval 含 `reader,digest,sample_seq,local_us`。由原始 PELG 重算各人的连续推进和鲜度，并检查对应读者实收的发布路径。可选 closed_queue_budget 用于已清账公式的数值交叉检查，原始能力探针、候选、完整资格与签署前进度界留待实包绑定。 |
| `d_l1_prefix,d_l1_block,d_da,d_snapshot` | 旧平铺输入用具名读者实收 RPC 原件。链式输入逐 `d_l1_block` 归档具名读者原件，快照 raw_ref 指 RS03 L1 prefix，outcome_ref 指 D prefix。按前链、原始收据、打开承诺的本地 DA 和 N 独立派生。缺已接纳 DA 时，保留同块此前已提交切面和以前的完整块，停在该日志。 |
| `control_release,control_slot_checkpoint,governance_frontier` | 提供原始 TxIntent、ReleaseIntent、签名和按 signer 分送的原始观测。对照 EIP-712、原交易和独立 L1 账本。RS04 的哈希投影沿同一 reader 的 RS03 D 原链核对，其他读者与 G 的引用属于反例。用原始 RS04 持久 checkpoint 验证 Force/RESUME 共用槽、释放后保持原交易和终点 outbox 覆盖。 |

## 已有原件的最早复现

下列命令只读已存在的封存数据，报告写入新的临时目录。第一条验证独立 RS02 上游公开和排队证据。第二条从原始收据、持久 Grant/Ack、H3RS/PELG 及执行重放 N4 的 h21–h31。第三条从真实 RS06 封包检查原始帧索引、位置索引及 E2 水位前缀。

```sh
jobs=/mnt/reth/jy/megaroation_poc/.build/commander-jobs
data="$jobs/resume-suite-20261130"
out="$(mktemp -d /tmp/rs05-slice3.XXXXXX)"
verify="$PWD/poc/verification/resume-suite"
python -B "$verify/components.py" --arm e3b \
  --bundle "$data/rs02/evidence-40b9f96/rs02-e3b-184-1" --report "$out/e3b.json"
python -B "$verify/native_probe.py" \
  --bundle "$data/rs01/native-probe-2c93b79" \
  --authority-artifact "$data/rs06/capture-N4-002/evidence-tools/CommitteeControlAuthority.sol/CommitteeControlAuthority.json" \
  --authority-sha256 8a20178a83b5a1b7ba362bad7d84c4e4a9eee57588a617c6c66ceb7b8b6e23ae \
  --final-helper "$jobs/force-suite-20261128/fs04/actual-g1-009/final-builder-01/target/debug/fs04-actual-g1-final" \
  --final-helper-sha256 aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06 \
  --report "$out/native.json"
python -B "$verify/check.py" --bundle "$data/rs06/capture-E2-002" \
  --manifest-sha256 "$(cut -d ' ' -f1 "$data/rs06/capture-E2-002/manifest.sha256")" \
  --report "$out/E2-archived.json"
```

八个 RS02 臂 `e1,e1-frozen,e2-stopped,e2-frozen,e3a,e3b,p1,p1-signer-path-h69` 的上游组件检查通过。原生 N4 探针复算 b9 → h20、28 个 G 实体块及 10,861 对原生 Grant/Ack，恢复后覆盖 R2 h21–30 和 R0 h31。其范围是预设控制的 N4 原生运行。RS06 早期 E2 封包的三个原始索引/水位检查通过，整包在 v1 具名交付流处缺项，标记 INCONCLUSIVE/truncated。E2 与 N64 的 preflight 为 NOT_RUN。

生产运行的完整签署资格、恢复窗口、正式暂停配对和长跑仍需以新集成包验收。对照运行应保存两套原始证据。旧组件包只提供属于自身阶段的覆盖。

## 现行短案范围

采用协调者提交 `f3c24466d3acac4604cad4be0f773b2106717d17` 的 catalog 和有效签卡。`E2-one-signer` 和 `E2-one-offline` 仅用于有固定旧基线的封包重放，排除出现行逐包验收、覆盖分母与 N64 短案集合。短案剩余 37 个，独立队列 19 个，B1 依赖暂停 18 个。

独立工具读取变更前后两份队列、原始与有效签卡及正式 N64 preflight 来源，输出当前名单和原始 SHA，并以封存 manifest 和 checker SHA 绑定逐包进展。N64 仍要求其 25 个短案、同版 E2 暂停配对和正式准入。E1 的零签署检查、T04 与 X04 的实际组件证据、两名不同成员对同一 EIP-712 摘要的真实签署及发送前复查保持适用。 [范围和逐包检查](tools/reconcile_short_scope.py) · [定向边界统计](boundary-results.md)
