# FS05 · G4 同程序、原输入唯一 K3

本轮只运行原 K3 一次。SUT/caller `50a72e8b28fbb0d860163eec4f3ea43aa2b85f7b`，归档 release binary SHA-256 `cb5f37185fa805dc93e657f8ad9af62671e9af5ddc986e5d5fb98d4a88f38905`，按 recipe 使用 release/opt3/overflow-checks=true；未重编、热改、改输入或重跑。Recipe SHA-256 `a58387b01a866ff3a7a8cf2f2d82f155c4af7c5a03cb3bea50218c5fec9b4801`；原 K3 SHA-256 `8e8f09ebbfd7d45e1f527336fb91640c6da6970c46096666aea475e769ce6bc3` 与 b431 原件相同，grace3、seed `20261128/42/42`、24.250 cut 和27.200恢复不变。原 b431 与准备组件报告保留。

独立来源预期先于执行冻结于提交 `940f9b67323d87c992118db8e267137d64733741`，文件 SHA-256 `b7fb0a8ffa991fdb36ef86b226a908786a758e598ac1be08cc18ef7d64a1f895`。

## 实际结果与首差

**G4 仍未覆盖 K3 要求的实体 h14 G 与 β1/r2。** 本次 Build 已有效构造 h14，与 b431 的过期 h11 Build 失败不同。Pid5 在24.007500秒成功完成并持久化 h14，digest `c513a121467fd464351f61a3c6a286be637fc02b15c78619ef2e598642d688f8`，实际签署并向正文/协议通道释放。

独立原帧解码仅有 pid5/6/7 三名不同 view1 notarize signer，未达4/5。领袖提案在24.011500秒到 pid8，先于同tick的 Start/Enter；该入口未转给 active engine。Pid9 在匹配配置可用前，正文及初始票被 withheld。Force前未再投递领袖提案；view2新 Build 完成则受原 production cut 抑制。这是本条受控错时启动/ingress 的覆盖缺口。领袖view1开始早于第四名同cid Enter，未满足成功视图前提，不据此宣称 BFT5/Commonware 活性违例。[阶段首差、原帧 hash/偏移与 source pins](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/independent/provisional-prefix-finding.md)

- Act26：26.001秒实际 Tail 为 B 零贡献，正确保留锚 h1、选 C、得到 `(β1,r1)` 和 `[20,29]`。Force前未观察到 B Final、完整交付或 h14 G 接纳。
- 慢端：24.256秒 WAIT 缺 b8；27.200秒补原件，在同一 key26/b8.tx0.log0 位置各转移一次，独立比较原投影一致，对应实际 h1/β1r1。
- G2：30.041秒、trace seq19888固定整次提交 H*=20、gpos `00010000000001ca5fc0040000000000000052`。h14 为 padding、h20 为 C 实体块。两 D 的 genesis 和 h1–h20 在 native/virtual block、父链、post-root/state、DEP、Kept 上逐行匹配；40条非创世行均联到真实成功收据、各自 finalized/可读/DA 原件及 N64 边界。
- 末端：d-a/d-b 于51.500250/51.510250秒完成 h20；最后 seq54511，`END_CONDITION`、exit0、error=null，G头h29、Inbox和两D头h21，冻结H20不变。b8/b22有两笔成功授权收录，观察段内仅b8激活；b22 act54仍在未来。

以上实际读件结果不覆盖 K3 缺失分支。原 outer 的 `suite_verdict=INCONCLUSIVE` 不改写；完整 FS04 密码学与其余必测仍待协调安排。未追加其他case、pair、矩阵、长跑或旧单测。

## 原件、资源与释放

| 原件 | SHA-256 |
| --- | --- |
| [完整 bundle](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/k3-001/evidence-bundle.json) | `128cdf18d2570565eae915a97f5d09832fdb86a1ceed363a101f54189efcbac9` |
| [Outer](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/k3-001/manifest.json) | `2f8305fd7c9a7ff65f66675c5b61551c135b7310b6481ca323f3d72f9f670d0a` |
| [冻结行索引](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/k3-001/runtime/frozen-rows.json) | `a74c6e910cdc28c02963a551129affdfcd9a520bfc706f4f164cd852e88c5b04` |

墙钟685.750852秒、user/sys 179.182809/87.262466秒；最大已回收子进程 peak RSS 85076 KiB，非15进程总和。Attempt 83727个常规文件路径、570135058 apparent bytes；outer indexed preparation payload 73149115 bytes，二者计数范围不同。独立校验66840个唯一引用文件、54511行有序trace、13411 Grant与13411 Ack帧；已观察服务准备到释放21–95ms、服务边界检查无违例，冻结行最慢G→finalized为21.459秒、G→慢D为21.469250秒。未据单次测量声明长跑资源校准完成。

Recorder/runner与必要源码后检均结束，运行前后 caller 为干净50a、source/runtime pins全匹配，15/15 worker有正常退出记录。原heavy锁经非阻塞探针取得并立即释放。**Caller source lease 与 heavy 已明确交回协调者**；之后仅做FS05数据盘读件/索引，不再读取105f当前源码。观察者 `/proc` 不同PID namespace，不据其空结果推断进程已不存在。[退出与锁原件](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/tester/cleanup.json)

[交付总索引/精确命令](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/checkpoint.json) · [Tester报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/tester/report.md) · [独立读件报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-50a72e8/independent/review.md)
