# X05 具名读者重开

RS01 在其父模块注册 `pub mod reader_recovery;`，并将调用接到同一次 B1 的真实交付。RS06 将三个外部计划绑定名称、目标读者和实际触发点。以下为叶模块调用面。

- `stop_gfr(root, at, point, &mut Option<ReplayState>, &inputs)` 持久化该读者真实公开位置、checkpoint 声明和已释放源，再取走旧 GFR。保持该具名 dispatch 槽暂停。 `reopen_gfr(root, at, &stopped, restored: GfrInputs, genesis: GfrInputs)` 以这位读者重建的具名输入运行 `InitInput::Checkpoint`，另起 genesis 重放到同一 pc。每个 `GfrInputs` 借用该具名读者的 `ReplayReads` 和现有 `ReplayServices`。成功后用返回的新 ReplayState 放回实际读者。RS01 可从同名 PELG、L1 和切面交付重建输入侧，或移动已经隔离的原具名只读输入侧。
- RS03 最小访问口建议 `LiveDelivery::reader_recovery_context<T>(&mut self, reader: ReaderId, f: impl FnOnce(&mut Option<Derivation>, &DerivationConfig, &ExecutionAnchor, &ValidatedDepFixture, &VerifiedInputs<'_>) -> PortResult<T>) -> PortResult<T>`。转发到选定 `Reader.d`、`config`、`genesis`、`dep` 及 `source.inputs()`。此入口只来自同一具名 reader。外层不调用普通 `Reader::step` 自动创建空 D，直到成功安装新的 D。 `stop_d` 保存原生 Serde checkpoint 并取走旧实例。 `reopen_d` 从磁盘读回并调用 `Derivation::restore`，另起 D 从 genesis 走到同一 action count，核对完整 checkpoint 和历史切面。
- `RecoveryPoint` 由实际触发构造，包含 restart stage、目标 ReaderId、实际 RESUME replay position、第三臂首个恢复批次的事实、以及原始触发引用。`ReleasedInput` 的 reader、实际 Delivery 和原始 FileRef 从现有 Hub 已释放收件账取。GFR 账仅含 PELG、L1、切面。D 账仅含 L1、DA。暂停期间的输入继续排队，按同一具名输入路径恢复送达。
- cut 前在目标 GFR 为该 RESUME 位点等切面时执行。D 已产出、G 尚未收到的情况要分别保留两个记录。应用后使用目标具名 GFR 的同一位置实际提交，记录 pc 恰为该 RESUME。首批后用首个恢复高度实际批次的具名最终化和 DA。完成后由 Hub 另投原输入的逻辑重投，调用叶检查函数核对实际重投前后状态及同一切面仅应用一次。

## 最小试验与归档

`materialize_stopped_gfr(root, at, stop_ref, &genesis_input, GfrInputs)` 可从已持久的声明及具名原件重新物化 GFR 的原生 checkpoint。该核心 checkpoint 没有字节编解码器。磁盘保存全声明的摘要、逐高投影和源账，重建的原生 checkpoint 再用 `InitInput::Checkpoint` 验证。`materialize_stopped_d(root, stop_ref)` 重新打开 D 的封存票据，`reopen_d(root, at, &stopped, &mut Option<Derivation>, DInputs)` 使用盘上原生 D checkpoint 和该名读者的 `VerifiedInputs`。外层可给 checkpoint 路径和 genesis 对照分别重建独立只读句柄。两条重放都停在同一已保存公开位置或 D action count。

GFR 切换期的公开 reader 继续使用原名。RS01 的最小公开读者桥可用 `DeliveryPublicReader::recovery_context<T>(&self, public: &Public, f: impl FnOnce(&ReplayState, &ReplayReads<'_>, &ReplayServices<'_>) -> PortResult<T>) -> PortResult<T>` 复用现有区域元数据和原生 proof verifier。暂停时从实际 dispatch 槽取走旧引擎。重开时可用真实 PELG 的现有 PERS snapshot 重新读入时间与消息状态，按具名 L1/cut 的原始交付重建读者，或暂存同名已释放只读输入侧。重装时恢复原收件队列顺序，禁止把历史重放输出重新广播。

Hub 将停机、恢复成功、恢复 WAIT 和实际重复送达记录分别引用 `reader-recovery/{stopped,reopened,restore-wait,duplicate}/` 下的不可变文件。停机记录绑定计划名、真实事件坐标、读者、checkpoint 和原始已释放输入。重开记录保留独立 genesis 账本；GFR 归档 pc/branch/cid、逐高 DEP/原生哈希、实际切面和 reset 数，D 归档 action count、已完成 L1 前沿、逐高执行及全部位置切面。第三臂额外提供原始成功 RPC receipt，核对同名最终化块内的确切 `cursor_advanced` 位置和首高。真实重投后用 `verify_gfr_redelivery` / `verify_d_redelivery` 核对实际当前引擎，分别传该次操作前抓取的原生 checkpoint。

N4 的既有真实资料可单独运行叶的归档对照，范围为应用后 GFR 重开。D 的历史原件对照使用 RS05 现成的 `historical-reopen`。B1 三个现场重开仍由同一 Hub 真正触发并封存。

```sh
export RS02_X05_ARCHIVE=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs01/native-probe-2c93b79/runtime
export RS02_X05_EVIDENCE=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs02/x05-archive-attempt
flock --close /tmp/megaroation-poc-heavy.lock cargo test --locked --offline \
  --manifest-path "$X05_OVERLAY/poc/prototypes/i1b-runtime/Cargo.toml" \
  --lib rs02_x05_real_originals -- --ignored --nocapture
```

`X05_OVERLAY` 来自基线加叶和单行父模块注册。指向每次未使用的证据目录。预期输出为重建原生 GFR checkpoint 后通过 `InitInput::Checkpoint`，并与同名 genesis 重放逐项相等。

RS01 需从真正的槽拿走旧引擎。GFR 可在 `DeliveryPublicReader` 所在文件增加消耗式 `into_recovery_parts(self)`（原 replay、具名 L1/PELG 输入侧和覆盖坐标），重开后用新 replay 重组槽。只读 recovery callback 用于给叶提供重放环境。旁路克隆不会形成现场重开。GfrA 使用实际 Publisher reader ID，GfrB 与 signer 使用现有具名 ID。

GFR 的 L1 源账接收当前 `{reader,commands,block}` 或 `{gateway_reader,height,verified_block}` 封装。Cut 源账只在目标 GFR 真正取得并附着切面后写入。D 账使用 `rs03/live-da-delivery/<sha>.json`，绑定同读者原始 finalized acceptance、承诺和实际正文。重复送达保持原 event ID、producer sequence 与生产时刻，仅更新实际送达时刻和因果波。重投检查接收本次成功重开的引用和当前已提交的具名账本。GFR 可用幂等的实际切面重投，D 可复用现有具名位置幂等；只有授权收件方确实处理后才能记录比较。

## 接 RS06 的已定位计划

兼容 RS06 的 `RestartPoint` / `Restarted`。先用 `prepare_gfr` 或 `prepare_d` 对实际运行中的引擎落盘，把 `PreparedGfr::checkpoint_ref()` / `PreparedD::checkpoint_ref()` 交给 `RestartPoint`。仅在选择器返回本次目标 `RestartRequest` 时调用 `retire_gfr` / `retire_d`，取走原实例；此时仍须为刚落盘的同一状态。重开成功后，`Restarted.loaded_checkpoint` 使用同一个 checkpoint ref，`raw_ref` 使用 `Reopened::Ready.evidence`。已由外层选择的事件可直接用 `stop_gfr` / `stop_d` 简化。停机证据分别保存做 checkpoint 与真正停机的两组坐标。

为 `B1-x05-before-cut`，RS03 在 D_B 真正接收并验证了配对 L1 收据后、原生 D 生成该切面前提供上述具名 context，保留原 (block,tx,log)。若当前 `advance` 一次消耗整块，需要在现有原生 `step` 的这个前沿让出调度点。重开的 D_B 消费后续真实输入后，用 `verify_d_continued` 对同一具名前沿比较生成的唯一历史切面。 `B1-x05-after-apply` 使用 GfrB 刚提交的同位置 pc。 `B1-x05-after-first-batch` 使用 D_B 实读恢复首批的原始成功 RPC 收据，已取得所需 DA 并执行首个恢复高度后封存。
