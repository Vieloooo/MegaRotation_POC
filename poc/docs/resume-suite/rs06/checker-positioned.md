# RS06 具名定向输入与独立判定

[专项 §5 第 169 行](../../milestones/RESUME专项测试规范.md#L169)把 h68/b41 与 h67/b40 的预设控制单列为状态机验证。两臂运行本地实际注册的测试委员会和 Authority/Inbox，使用委员会按定向输入已产生的有效签名。自动治理的目标求解仍属于 E2/B1 主线。定向签署、实际 L1 入链与收据由 RS03 提供，唯一 Hub driver 与读者交付继续由 RS01 管理。

## Runner 绑定

RS03 在具名输入旁提供 JSON。FileRef 路径相对该文件的目录。

| 字段 | 来源 |
|---|---|
| `schema_version` | 整数 1 |
| `case_id,run_id,scenario_sha256` | 冻结的对应 Scenario 原字节与身份 |
| `raw_tx_ref,request_ref` | 同一实际已验证的原始交易和具名请求的 FileRef，各含 `path,sha256` |

Runner 默认读取 `INPUT_ROOT/directed/CASE_ID.json`，也接受 `--directed-input PATH` 指向同一具名原件。Runner 核对 frozen scenario 与两份原件摘要，原字节封存，直接将这对 SHA-256 写入现有 Boundary 的 `directed_authorization`。没有额外授权字段或额外审批单。正式运行的公共候选卡继续只确认运行环境和核验范围。缺具名原件时在启动前报告缺项。

`RESUME_SUITE_INVOCATION` 与 runner manifest 同时携带 `directed_resume={input,raw_tx_ref,request_ref}`。RS01 使用该输入的原始交易和请求，在正常验签/入链路径调用既有 `TxClass::VerifiedResume { target_height }`。`boundary_plan_ref` 内的两份摘要与发送前实际 `TxIntent` 匹配。选择器保留原签名、nonce、交易身份与请求原件引用。实际授权及收录只由正常合约和独立 checker 判定。本次对接沿用已有 Boundary API。Runner 同时把 `directed_authorization={raw_tx_sha256,request_sha256,request_ref}` 封入外层 manifest，供 RS05 定位同一原件。实际原件已在目标槽交给 driver 时直接放行，记录命中，无需人为先扣留一次。真实状态机终点可以在 Scenario 硬上限之前封存，RS05 验证所需生命周期和终点。

```sh
python3 -B poc/scenarios/resume-suite/run.py prepare \
  --case poc/scenarios/resume-suite/cases/E2-t11-expire-equality.json \
  --directed-input "$RS03_NAMED_INPUT" --output "$RS06_DATA/t11-equality-prepare-001"
```

## 七个 ID 的报告契约

标准入口为 `python3 -B poc/verification/resume-suite/check.py --bundle ATTEMPT --manifest-sha256 SHA --report NEW_REPORT`。原始报告保留同一 `case_id,run_id,layer`，provenance 绑定 `candidate_commit,binary_sha256,evidence_manifest_sha256,checker_sha256`。按 `verification_scope` 分派 T11 的状态机谓词，避免套用普通恢复窗口。

| case ID | `layer` | 最小的独立判定 |
|---|---|---|
| `E2-t11-late-expired` | `component`，`verification_scope=state_machine` | 已注册本地委员会 2/3 对同一原请求的有效授权，经真实 b41 收录形成配对收据和切面，act=92 秒，先对齐再 HALT，无可运行分配。 |
| `E2-t11-expire-equality` | `component`，`verification_scope=state_machine` | 同样复核授权和实际 b40 收录，act=Expire=90 秒。真实 tx/log 的同键控制和可运行分配在其后 Expire 前发生。 |
| `B1-x05-before-cut` | `end_to_end` | 实际切面前具名 checkpoint 重开，与独立 genesis 重放及同读者 L1/DA 一致。 |
| `B1-x05-after-apply` | `end_to_end` | 实际持久应用后具名重开，pc、branch、锚和 CID 一致，同一控制仅应用一次。 |
| `B1-x05-after-first-batch` | `end_to_end` | 实际新锚首批成功收录后具名重开，依据原 L1/DA 重放，独立 D/DEP/native/root 一致。 |
| `B1-t14-fill-wait` | `end_to_end` | 具名 h′ 依赖缺失时在原位置整步 WAIT，补齐后原子应用，保留其他读者的实际进展。 |
| `B1-t14-first-child-wait` | `end_to_end` | h′ 已对齐，具名 h′+1 材料缺失时只有目标路径等待。A 的正常预算及四个实际合格参与者的 Final 仍验，B 的故意延迟按其实际回执与恢复检查。 |

N64 的端到端短测仍要求当前受测提交、同一运行二进制与独立 case PASS。两臂 T11 用其具名状态机 proof producer 的 commit 和二进制摘要、已封存原件及同一 RS05 指纹。P1 发布路径与 Certifier 替代臂按对应具名组件或端到端层级接纳。E2 650 ms 配对与 15-worker 实测资源校准继续使用同一受测候选。旧 N4 或只完成一段切面的报告保留自身层级和范围。

当前 RS05 主线还未注册上述七个判据。RS05 工作树已有 T11 分派与原交易检查，接入时应允许 `component/state_machine` 在真实终态封口，硬上限只约束最大 tick。RS03 定向组件没有执行的自动治理路径或 E2 主线停序回执不作为 T11 通过条件。源包通过预检仍是 `NOT_RUN`，并由原始 `case_id` 保持后续对接。RS05 保持其目录与最终 verdict 所有权。
