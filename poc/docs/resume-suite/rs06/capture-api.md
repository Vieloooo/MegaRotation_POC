# RS06 formal capture API

接口基于 `a4228978efdfc8cc7e4f41d2f49c78d079f07f33`。RS06 持有 `m1_smoke/resume_suite/capture.rs`。RS01 在父 `mod.rs` 注册 `pub(crate) mod capture;`，在已提交的 Hub 路径使用下列 Rust API。输入采用冻结的 v1 `api::{EventRecord, FaultReceipt, FileRef}`。每个 FileRef 相对 runner 的 ATTEMPT，保持原字节与小写 SHA-256。

```rust
pub(crate) struct Capture { /* private */ }

impl Capture {
    pub(crate) fn open(attempt: &Path, run_id: &str) -> PortResult<Self>;
    pub(crate) fn bind_final_inputs(
        &mut self,
        profile: &config::Profile,
        genesis: &api::FileRef,
    ) -> PortResult<()>;
    pub(crate) fn append(&mut self, event: &api::EventRecord) -> PortResult<()>;
    pub(crate) fn fault_receipt(&mut self, receipt: &api::FaultReceipt) -> PortResult<()>;
    pub(crate) fn checkpoint(&self) -> PortResult<()>;
    pub(crate) fn finalize(self, end: CaptureEnd) -> PortResult<api::FileRef>;
}

pub(crate) enum Termination { Complete, Truncated, InfrastructureError }

pub(crate) struct CaptureEnd {
    pub termination: Termination,
    pub stop_reason: String,
    pub last_tick_us: u64,
    pub last_public_positions: BTreeMap<String, serde_json::Value>,
    pub artifacts: CaptureArtifacts,
}

#[derive(Default)]
pub(crate) struct CaptureArtifacts {
    pub native_roots: BTreeMap<u8, NativeRoot>,
    pub derivation_inputs: Option<DerivationInputs>,
    pub frozen_prefix: Option<api::FileRef>,
    pub wall_pause_receipt: Option<api::FileRef>,
    pub pair_streams: BTreeMap<String, api::FileRef>,
}

pub(crate) struct NativeRoot { pub body: api::FileRef, pub head: api::FileRef }
pub(crate) struct DerivationInputs {
    pub committee_artifact: api::FileRef,
    pub genesis: api::FileRef,
    pub l1_bundle: Option<api::FileRef>,
    pub driver_trace: Option<api::FileRef>,
}
```

- 在 ATTEMPT 和 ATTEMPT/runtime 已创建之后调用 `open`。独占创建 `runtime/events.jsonl` 和 `runtime/fault-receipts.jsonl`。Append 原样保存已提交/WAIT/REJECT/REPLAY 的真实 v1 record。Hub 拥有事件顺序、因果波、读者和 outcome。捕获器只检查 envelope 版本、逻辑 run ID、严格递增的事件 seq 和写盘状态。
- Fault receipt 单独写入，Hub 提供触发、命中/未中、实际 tick 和引用。流按原序追加。每行直接写入文件。`checkpoint` 把两条流同步到盘，终点自动同步。中断后原始流可读，Runner 仅独立封存完整 JSONL 前缀。失败写入后的捕获器禁止封终点。
- 用已绑定 Profile 和独立原生 genesis FileRef 调用 `bind_final_inputs`。按 `PublicConfig`、`RegistryRecord` 和 `ExecutionAnchor` 的规范字节解码并重验，使用与 Force 相同的区域 signer index 生成 `force-registry-v1` 和 `force-public-v1` 角色 JSON。角色的 FileRef 先写入 `runtime/final-inputs.json`，供中断包使用；正常结束同时写入 `capture.json.final_inputs`。
- Hub 在确认实际停止时调用 `finalize`，提供真实原因、最后已提交的虚拟 tick 和各 reader 的实际最后公共位置。完整终点至少有一笔已提交的实际事件和一处具名位置。断点保留前缀；进程突然退出时由 runner 从流保全。`runtime/capture.json` 在证据流和引用已同步、摘要已绑定后原子发布，包含 `schema_version=1,run_id,events,fault_receipts,termination,stop_reason,last_tick_us,last_public_positions` 及已提供的附加引用。
- RS05 的 `final_inputs`、`native_roots` 和 `derivation_inputs` 字段形状按 checker.md，Runner 透传。其余附加字段只填确有原件的记录。最小 E2 先接具名 EventRecord、真实 FaultReceipt 和 Hub 停点。正式完整判定仍来自 RS05。[RS05 checker](../../../verification/resume-suite/checker.md) · [冻结 v1](../../contracts/resume-suite-v1.md)

## 验证与 E2 接线

叶模块检查覆盖先见 JSONL 再见终点、重复事件序号、空流无完整终点，以及错误绑定摘要、configRef 和有效编码但错误的创世状态根。RS06 runner 保留中断的完整事件及故障行，另存半行原始文件。失效的 Final 清单仍允许 RS05 定位此前已封存的事件。

用叶模块从 E2 profile 的原生字节生成两个投影后，已审计 FS04 Final 助手实际验证了归档 E2 的 h1/h2。返回的五份输入 SHA-256 逐项匹配，configRef 为 `f4152209ec3e5da897bb720c4d5e0d0103e703b5afb2d88f5a75ccb9c34190be`，签署 PID 为 4、3、1、0。改动创世账户余额、配置 byte limit、signer 索引分别得到 `GENESIS_ANCHOR_MISMATCH`、`PACKAGE_BYTES_MISMATCH`、`PACKAGE_SIGNER_MAP_MISMATCH`。这是原始 Final 的验证。先前 E2 探针的完整案判定仍缺 v1 具名事件。

RS01 接好父模块后可在共享锁下运行以下叶检查。正式 E2 仍由 RS01 负责实际 Hub 交付和停止封口。

```sh
flock -n /tmp/megaroation-poc-heavy.lock cargo test --offline --locked \
  --manifest-path poc/prototypes/i1b-runtime/Cargo.toml --lib rs06_capture
python3 -B -m unittest discover -s poc/scenarios/resume-suite -v
python3 -B -m unittest discover -s poc/verification/resume-suite -v
```
