# FS06：封存 K3 与 Final 工具的最小离线可视化交接

续派原 FS06 聊天及原 managed 工作树，不创建新任务。目标是复用同一个 generate.py/actual_companion.py/离线页面入口，消费已独立及同 SHA Tester 接受的 K3 报告，保留原 630/P2 的 pin 和事实；不新增 per-case 程序、SSE、通用报告框架或在线服务。

## 已验只读输入

- FS04 受验代码 b353fe7faba2648e075abb076892b12bf4d530b6；当前 `/home/jy/.codex/worktrees/fce4/megaroation_poc` HEAD 为 da9767a6bce1342e59119f86776e6dad535b882a，仅追加收口文档，code bytes 与 b353 一致且 clean。当前 checkout HEAD 与 report 的受验 revision 是两个各自固定的身份，不可使用任意 SHA 宽松匹配，也不 checkout/改写 FS04。
- 正式 checkpoint：该工作树 `poc/verification/force-suite/independent/k3-001/checkpoint.json`，SHA256 e6f38ec3b9ad2a1570abb555b27df95b2ce32810da4afb3f6d841f27f476e744；内列 report、工具、源码/输入/命令及独立验收 pins，协调已逐件实算。
- 正式 report：数据盘 `fs04/k3-001/tester-b353fe7/official/k3-report.json`，SHA256 4ab1e95ab4e21db57253e512316caba971674792bdda9ff13b7a973911b6a79b，62,814,836 bytes。
- 原输入：`/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001`；bundle8585802f2e424a43d0be0ce0071b5856d205fdb2fd037267e208d0da72addc15，outer28fa6e090e99fa4c2cbf0b7b9d087f90a549047a83f7661b5d8344fe9b7e2d4c。producer 是 b431，不能重绑成新 G4。
- 独立 Final 工具：checkpoint 的 final_build_record 与 final_executable；外部可信 build-record SHA1097ed17facc4737ad00030961ced4eb00d71eeb3d76d2fa631b31f64ada747c。工具已构建，不编译、不修改工具，不将工具自己的 revision 作为信任根。

## 最小实现和显示

现有 actual companion 的 isolated recompute 仅调 check_prefix(root)，需要最小地传入受信 Final build tuple/CLI 参数：`check_prefix(root, final_build=(Path(record), externally_trusted_sha))`。仍在隔离子进程完整复算、与已 pin 的正式 JSON 严格比较，并核 checker 每个代码文件、原 bundle/report/工具记录与 executable 哈希。保持显式格式与具体批准 pin；不接受 report 自报新 pin，不用 --sample 绕验，不关闭校验，不复写报告。

页面须分列 scoped FAIL（唯一 F1_K3_STIMULUS_COVERAGE）、whole F1 INCONCLUSIVE、证据完整性、运行退出。显示实际 B 零贡献后 C/h1/β1r1 与要求 B physicalh14/anchor14/r2 的差异；h14 在冻结前缀中是后来 C padding，不能冒充已贡献实体。保留冻结 h0…20、两路 D 各自执行/原件、完整认证 cursor21 与比较 cut20、两份 Final、slow b8 WAIT/27.200 补原件和同完整公共位置、2笔授权并最终化/1笔应用/1笔未来 act54。缺证范围仍显式，不能升级成全 G 准入/治理或 F1 已过。不可从行数推 case 数，不捏造缺失覆盖的事件时间；使用真实可定位行或来源说明。

唯一 writer 只改既有 FS06 replay/exporter/web 及必要自有文档/测试路径；其他 owner 同时工作，不回滚或修改他们的文件。先冻结短映射/预期，source-first 独立复核，再最少代码。沿原 actual-v1 API，允许按已验事实显式适配，禁止为每次 run 复制 renderer。旧 630/P2 合同/pin/静态页保留；旧源码完整复算若缺原精确 checkout，报告并使用现有 readonly fixture，不回退 FS04 HEAD。

## 有限验收与释放

新具名 FS06 SHA 先独立复核，再同 SHA Tester：一次真实 K3 CLI 复算/导出、必要 Final 参数/pin/绑定拒绝负例与直接受影响的旧路径兼容；沿原浏览器核真实事件/受限 DOM/原件定位、渲染 scoped FAIL 与 whole INC。只新增一个独占输出目录，记录命令/env/源码与输入工具哈希、wall/内存测量范围。涉及重离线复算遵守 `/tmp/megaroation-poc-heavy.lock`；FS05 正在跑唯一 SUT 时留证等待，不 spin/绕锁。轻量代码/浏览器准备可并行，不新建 SUT/Rust build/矩阵/长跑。

协调为本次 source-dependent CLI 暂持 fce4 当前 da9767a/clean。CLI/负例验完即明确释放源码 hold，之后 browser 只消费静态页，避免阻塞新 K3 intake。交数据盘 checkpoint/report/tool/pin/hash、页面、同 SHA 验收和释放状态。功能 lead 保持 6.1-sol/Ultra/default，内部角色按模型政策 6.2/对应 effort，Fast 关闭；不恢复用户停止或 HUMAN_REVIEW 子任务。

## 明确允许的唯一 provenance revision 投影

协调已实读 `_checker()`：revision 来自当前 Git HEAD，code/shared_primitives 则逐文件哈希。已核 b353→da9767 的差异仅4个独立验收文档：`independent/k3-001/{README.md,SHA256SUMS,checkpoint.json,source-checkpoint.json}`，不含执行代码。因此允许且仅允许已批准 pair：原报告 checker.revision=b353fe7faba2648e075abb076892b12bf4d530b6；本次原样复算值=da9767a6bce1342e59119f86776e6dad535b882a。须先后核 clean、两个固定SHA、上述精确文档差异、全部代码/shared/tool/bundle/report pins，再在复算结果的本地副本中只把该一个 provenance 字段投影到受验b353，其他完整JSON逐值逐类型严格相等。原正式报告与原始复算JSON都保存且不改写；导出审计/绑定同时列 raw checkout HEAD、受验 code revision及此投影，不能宣称原始JSON逐字节相同。不允许任何其他字段、省略键、任意祖先SHA或其他pair容错；任一代码/pin/HEAD/dirty矛盾仍拒绝。独立Verifier及最少负例须覆盖未批准pair/代码篡改/协议字段改变不能借投影通过。
