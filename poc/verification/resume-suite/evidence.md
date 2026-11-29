# RS05 原始证据与报告约定

给 RS01/06 的交接按下表验收。字段名示意，等协调者冻结实际采集编码。原始包应能离线从真实位置重新验证每笔控制及每批交付。每个必需流说明记录覆盖范围、完整性边界及停止/排空原因。候选的派生状态、理由、结论和 UI 投影进入比较列；独立预期从冻结输入和原始证据产生。

## 原始证据交付表

| 组 / 生产者 | 请求的最小可核验资料 | 缺失时的影响 |
|---|---|---|
| **A 输入与封存** / RS01、RS06 | run/case/arm、profile 与输入 schema 版本、configRef、genesis/native 状态、公钥/注册映射、角色/实例身份、N、全部种子、DEP 和 L1 头输入及可用日程；候选/合同/归一化版本、dirty/构建状态、工具/二进制/lockfile、运行和重放的 cwd/argv/有效配置、逐工件长度和 SHA-256，固定相对路径。计划故障与实际 fault receipts（目标、tick、命中点、效果、解除）、观察终点及停止原因、退出/重开原实例与同一持久目录的证据。 | 无法绑定运行版本，或区分实际退出、扣消息与未命中。 |
| **B 区域执行** / RS01 | 原始 frames、native Final 及证书验证所需的完整 context/公钥/PoP/成员顺序、descriptor/branch/session/cid、精确 subject/domain/parent/anchor；独立的 durable Grant/Ack 提交流水关联输出字节、签名生成位置、持久化、重试和实际释放；各 worker 的 Clock 样本与 lease、Create/Ready/Enter/Build/NotBefore/Close/terminal 与 journal/restart。首次接收时间、本地钟、Hub tick、公开键、wall 分列。 | 缺单条 Ack 时定位受影响的签名或输出；完整流水证实绕过提交时可判 FAIL。 |
| **C 发布与公共顺序** / RS02、RS01 | `(cid,block_hash)` 的耐久入队、提交尝试、实际 finalized 收录与重试；每 q 规范内容、证明/正文/物理祖先对象原位置、θ、提议/最终化时刻、各 reader 实收与可验证前缀；重放事件的 pc/Tail、G 采纳位置和前后 G、Plan 材料。实际目标区发布路径能力探针与逐 signer 交付单列。 | 无法重算 q_avail、完整 watermark、历史合格扩展、成因或待发布能力。 |
| **D L1/Inbox** / RS01、RS03、RS04 | 单 Anvil driver，从共同前缀到停止的规范头及连续块、实际原始交易/回执/status/log/emitters、finalized 与交付位置；原始 RPC log index 及 tx 内 index 两者；Authority/Inbox 配置与 ABI、序号、prev/next cursor、CursorAdvanced/Set 和 ResumeRecorded 配对；未决批次、证明上界/对账及重复尝试。保存真实 b31/b61 全块收据与块末界。 | 不能证实零有效控制、配对切面、迟批还是缺批；只有头或最终 cursor 不补足收据范围。 |
| **E 独立 D 与 cut** / RS03、RS01 | 每个 D 与 signer reader 已收的 L1、实际打开承诺的 DA 字节、批次帧/签名/commitment、取回失败历史、配置绑定 DEP/状态；每条输入的来源与实收位置；派生输出的 parent、逐高 origin/DEP/Kept/hash/root、源位置、完整输入 frontier 和原因；每条 cut 的配对位置、锚、历史状态及摘要；激活前、后两份 G 和 G′ 的真实来源。允许底层内容按 digest 去重，读者实收索引须独立。 | 错把 G 对象复制成 D，即使 hash 一致也无法验独立派生。cut 只能消耗其位置之前已处理的输入。 |
| **F 治理** / RS04 | 每名 signer 实收 Clock、完整 q/θ 和重放 pc、L1/DA 输入、各区同轮原始响应和候选状态；当前分歧 hash 见证或公共 HALT/冻结高度；Publisher→Espresso、Batcher、Certifier、DA、L1、状态可备的具体能力及实收、失效边界；H_guard 各输入与增量来源、区间、policy/caller/configRef、选高、首次合格/拒签；同一请求、逐人资格和签名、发送前复查、原始 tx/nonce/hash、持久与释放、对账。 | 无逐人输入时不能用全局 tip、另一 signer 资料或调度真值替代。 |
| **G 终点与配对** / RS06、RS01 | 完整观察区间、待办/停止/排空 frontier、每轮实到注入与覆盖见证、1,800 秒的 G 位置/分支/整段摘要及 1,860 秒双 D 前缀；基准与 650ms 配对的同输入摘要、暂停实际回执，原始证据、规范化规则及参与比较的数据。 | 只能给已核前缀、未命中、覆盖不足或提前截止；首块和完成提示不证明整窗。 |

公共位置需能表述 `(key, kind, index)`。L1 位置至少 `(block_number, block_hash, tx_index, tx_hash, tx_log_index, rpc_log_index)`；Espresso 公布位置至少 `(q, message_index)` 与 θ，区域至少 `(cid, height, block_hash, view)`。另记 Hub tick、同 tick 事件序号/稳定 event ID、读者 ID、当地钟和 wall elapsed。一个流的高位记录不能跨越另一个流未证完整的范围。原始字节与提交流水优先于末端摘要。可引用同一原始文件的行、交易哈希、字节范围或结构路径，但保留各读者的实际交付关联。

复用已核定的公开解析和验签工具，适配器绑定其实际版本。参考 [Force 原始证据核对](../force-suite/actual_g1)、[M4 独立 D](../m4-resume/derive_oracle.py)、[M5 EIP-712/治理核对](../m5-auto-resume/governance.py)与[时间线](../m5-auto-resume/timeline.py)。从原始帧验 4 个不同注册 BLS signer、成员权重与 subject/domain，从原始 EIP-712 签名验严格排序且不同的 2 人，从原始 DA 打开 commitment。使用的转换、验签和规范字节属于共享工具；GFR、D 派生预期、恢复触发及目标求解按本目录规则独立重放。N4 或首块终止的历史规则不能继承为本轮通过证据。

## 判定和首个位置

[report.schema.json](report.schema.json) 给出单个 case/arm 的结构化报告建议，另由同一输出生成中文摘要。provenance 应列冻结规范/预期 SHA、候选 SHA、各实用二进制 SHA-256、checker SHA/文件 SHA-256、输入和证据 manifest SHA-256、原 argv。期待值摘要可用按相对路径排序的关联文件 SHA-256 清单再取 SHA-256；随报告留清单，编码和选择按实际封存记录。纯算术或合成组件没有受测候选时，候选可用 null，二进制映射与采集命令可为空。

- **PASS / verified** 要求该 case 自己的终点、指定故障及全部必要证据。正确 WAIT、拒绝或有意迟批重分歧按其自己的正/负断言通过。零控制必须有完整观察区间、出站/请求槽及规范 Authority/Inbox 收据。
- **FAIL / contradiction** 指已取得适用规则的证据并可证违反，即使运行其后截断也保留。输出最先可证的差异，包含规则、所期待的状态/动作、实际值、原始位置和证据引用。
- **INCONCLUSIVE** 区分 `missing_evidence`（缺档）、`fault_not_hit`（指定注入未命中）、`coverage_insufficient`（运行已完成而配额未达）、`truncated`（墙钟/事件/虚拟时间提前截止）和 `infrastructure_error`（非脚本化环境故障）。保留 `first_gap` 和最后已验证前缀。
- **NOT_RUN** 用于本候选没有执行的用例。历史材料只作为限制或覆盖来源说明。
- `first_difference` 以反例所在流的因果/公共次序给最早可证位置。跨流首先用同一 Hub 顺序因果定位；只有独立位置时保持各自坐标、报告并列边界。较早的缺档单列 `first_gap`，不把未知事态变成差异。既有早期反例在其后的缺证条件下仍为 FAIL。
- 中文摘要列 case/arm、层级、状态、判据、首个差异或缺项、SHA、命令、工件位置及限制。逐高页至少提供期望/实际 parent、origin、source、DEP 执行次数、普通交易、native hash、执行后 root 和收录/派生理由。

## 最小格式样例

以下为 T03 排序连续性分量的合成样例。有效 Clock 已认证、每条已交付日志已完整验证，S1 依次在 Hub 500、50,000、50,500µs 实收 `(q,θ_us)=(10,0),(11,49000),(12,50000)`，实收时钟不确定性容许的最新年龄落在 [0,1s]。这一样例证明两段增长。缺项臂只移除第三条日志对 S1 的实收，S0 实收 q12 仍在包中。缺项臂 S1 只能确认到 q11，无法给 T03 分量 PASS。以下摘要值中的重复数字为格式占位。

```json
{
  "report_version": "rs05-report-v1",
  "case_id": "T03/minimal",
  "run_id": "example-obs",
  "layer": "independent_replay",
  "status": "PASS",
  "reason": "verified",
  "provenance": {
    "spec_commit": "c8a923427f7778fef7885f4af2cc53f73ab308aa",
    "expectations_commit": "1111111111111111111111111111111111111111",
    "expectations_sha256": "1111111111111111111111111111111111111111111111111111111111111111",
    "candidate_commit": null,
    "binary_sha256": {},
    "checker_commit": "2222222222222222222222222222222222222222",
    "checker_sha256": "2222222222222222222222222222222222222222222222222222222222222222",
    "input_sha256": "3333333333333333333333333333333333333333333333333333333333333333",
    "evidence_manifest_sha256": "4444444444444444444444444444444444444444444444444444444444444444",
    "capture_argv": [],
    "checker_argv": [
      "rs05-example-checker",
      "fixture"
    ]
  },
  "verified_prefix": [
    {
      "stream": "espresso",
      "through": {
        "hub_tick_us": 50500,
        "reader_id": "S1",
        "position": {
          "q": 12
        }
      }
    }
  ],
  "first_difference": null,
  "first_gap": null,
  "coverage": [
    {
      "check_id": "T03/motion",
      "status": "PASS"
    }
  ],
  "limitations": [
    "合成观察分量，未验证签署、合约或端到端恢复"
  ]
}
```

```json
{
  "report_version": "rs05-report-v1",
  "case_id": "T03/minimal",
  "run_id": "example-obs-missing",
  "layer": "independent_replay",
  "status": "INCONCLUSIVE",
  "reason": "missing_evidence",
  "provenance": {
    "spec_commit": "c8a923427f7778fef7885f4af2cc53f73ab308aa",
    "expectations_commit": "1111111111111111111111111111111111111111",
    "expectations_sha256": "1111111111111111111111111111111111111111111111111111111111111111",
    "candidate_commit": null,
    "binary_sha256": {},
    "checker_commit": "2222222222222222222222222222222222222222",
    "checker_sha256": "2222222222222222222222222222222222222222222222222222222222222222",
    "input_sha256": "3333333333333333333333333333333333333333333333333333333333333333",
    "evidence_manifest_sha256": "5555555555555555555555555555555555555555555555555555555555555555",
    "capture_argv": [],
    "checker_argv": [
      "rs05-example-checker",
      "fixture"
    ]
  },
  "verified_prefix": [
    {
      "stream": "espresso",
      "through": {
        "hub_tick_us": 50000,
        "reader_id": "S1",
        "position": {
          "q": 11
        }
      }
    }
  ],
  "first_difference": null,
  "first_gap": {
    "check_id": "T03/motion",
    "stream": "espresso",
    "rule": "委员会 §12 稳定排序",
    "expected": "S1 实收 q=12 并验证到该位置",
    "actual": null,
    "at": {
      "hub_tick_us": 50500,
      "reader_id": "S1",
      "position": {
        "q": 12
      }
    },
    "evidence": [
      {
        "artifact": "example.inputs",
        "record": "included q12, delivered only to S0"
      }
    ]
  },
  "coverage": [
    {
      "check_id": "T03/motion",
      "status": "INCONCLUSIVE"
    }
  ],
  "limitations": [
    "合成观察分量，未验证签署、合约或端到端恢复"
  ]
}
```

后续检查器用同源负样本自检。分别移除 Publisher 就绪、交换 signer 观测、错配同块另一交易的 cut、丢一个已提交 Ack 记录、用 G 来源替代 D 原始输入、截在恢复首 G、截在 1,800/1,860 秒前。证据完全时才区分实际违例；缺项时报告首个依赖、精确位置和已验证前缀。以上样例仅用于商定数据格式。
