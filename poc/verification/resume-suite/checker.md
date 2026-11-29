# RS05 最小检查器候选

RS06 从仓库根传入一次尝试的封存目录，并指定新的报告路径。依赖 Python 3.12 和 `jsonschema`。读取已封存证据走离线入口，原生 Final 助手只使用已构建、独立固定摘要的二进制。

```sh
python -B poc/verification/resume-suite/check.py \
  --bundle ATTEMPT_DIR --manifest-sha256 MANIFEST_SHA256 --report NEW_REPORT.json
python -B -m unittest discover -s poc/verification/resume-suite -v
```

默认 `--scope case` 输出 [RS05 报告](report.schema.json)，先保留可证的差异及已核位置。本候选仍需真实封存包接通整体验收，阶段子检查可以通过，整案为 FAIL 或 INCONCLUSIVE。`--scope interface` 可用于冻结的合成形状，检查文件摘要、v1 事件、公共顺序和切面配对；这个层级的 PASS 仅度量这些检查。退出码 0 为 PASS，1 为 FAIL，2 为 INCONCLUSIVE，4 为入口、基线材料或报告写入错误。报告路径必须是新文件。

## Runner 封存入口

根目录 `manifest.json` 含以下入口。原始接口仍使用[冻结 v1](../../docs/contracts/resume-suite-v1.md)。封存布局使用本页的最小映射；文件路径相对根，FileRef 包含 `path` 和小写原字节 `sha256`。

| 字段 | 说明 |
|---|---|
| `schema_version,scenario,events` | 版本整数 1，scenario 与 EventRecord JSONL 的 FileRef。scenario 的 profile 和 materials 也逐一按 FileRef 查验。 |
| `candidate_commit,binary_sha256,capture_argv,layer` | 完整候选提交、按角色列二进制摘要、运行命令 argv、证据层级。合成输入可用 null 和空映射。 |
| `termination,last_tick_us` | complete、truncated 或 infrastructure_error，另记最后已提交的虚拟 tick。 |
| `final_inputs` | 可选 `package_registry,package_config` FileRef。原生 registry 和 config 从 profile.materials 读取，并检查 profile.config_ref。用 `--final-helper` 和 `--final-helper-sha256` 一并传受审计 FS04 Final 工具。 |
| `native_roots` | 可选以 PID 字符串为键的 `body,head` FileRef，指原始 root-step 与相邻的 root-step.head。 |
| `derivation_inputs` | 可选 `committee_artifact,genesis` FileRef，分别指实际 Authority 合约编译产物和原始 ExecutionAnchor。 |

## 本切片读取的原始对象

EventRecord 只是一笔具名交付。相同内容可重用 FileRef，各角色仍需不同的交付位置。下面是当前 checker 消费的记录约定。无法解析实际编码时用报告缺项定位待接适配器。

| 事件 | 原始材料及本次检查 |
|---|---|
| `gfr_resume / g_replace` | 公共位置 hex 按 v1 编解码，outcome_ref 为位置化切面投影，含 `position,cursor_set,cursor_set_rpc_log_index,resume_rpc_log_index,target_height,actual_origin,native_hash,post_state_root`。检查切面绑定、act、公共全序和低目标；D 侧同位置有独立输出时比较锚状态。 |
| 任意有原始 PELG 的交付 | 用原始 PELG/GFRP 读出 q、θ、证明、正文和公开位置。GFR 逐读者按连续已收到的公开前缀计算本文支持的已验签结果的首次完整位置。 |
| `regional_result,native_grant,native_ack,g_append` | raw_ref 为不可变 H3RS 或原始原生 protobuf。regional_result 的 committed_ack_ref 引用释放该结果的 Ack。验证原始 Grant/Ack、签名审计、持久记录、BLS Final，并关联原始公开的证明/正文及物理祖先。`g_append` 的 outcome_ref 投影包含 `physical_hash,first_complete_q`。 |
| `clock_sample,publisher_path,governance_release` | 每名 signer 的实收钟样本含 `reader,sample_seq,uncertainty_us,lease_end_tick_us`，发布路径观测含 `reader,region,ready`。发布请求投影含 `region,digest,approvals`，每个 approval 含 `reader,digest,sample_seq,local_us`。由原始 PELG 重算各人的连续推进和鲜度，并检查对应读者实收的发布路径。可选 closed_queue_budget 用于已清账公式的数值交叉检查，原始能力探针、候选、完整资格与签署前进度界留待实包绑定。 |
| `d_l1_prefix,d_da,d_snapshot` | raw_ref 分别指该 reader 实收的原始 RPC bundle 或原始 DA bytes。D 快照 outcome_ref 为 `through_block,blocks,cuts`（blocks 用 M4 原生 DerivedItem JSON，cuts 可空）。独立验 Authority/Inbox/签名和 DA 承诺，使用本次配置的 N 从 genesis 派生，按源位置、每高执行数据和根核对。未开口的已接纳 DA 会阻塞此读者的核验，保留此前已核前缀。 |

合成顺序样本可以组装为 `--scope interface` 的最小包，测试使用 RS01 样本和薄封装。整窗、N64、墙钟配对、完整治理资格及生产归档的真实编码要在实包上继续验收。缺任一项时给已核前缀和精确证据位置；截断前已证实的矛盾仍为 FAIL。
