# FS05 · 首次真实 G3 K3 记录

只执行原 K3 一次，SUT `b431a1e815967582a464a2898a055995e93c708a`，binary SHA-256 `438f0748b8f9133f28287b869b626fa575d8f1f0f03cde51fb1faa99c8c45491`。使用原 105f 入口和 recipe 材料；仅 output/TMPDIR 改到 FS05 数据目录。未改故障、身份、seed 或 grace3，未编译、热改、重跑或启动其他 case。

来源预期在运行前提交 `15802aac10ed6b993890af09c4542f7c6530cda2`，SHA-256 `341cd2930833eaf171c2bb1e33655a991b4b1b2d1df4760ca75be55332acae62`。本文件只新增 FS05 记录，原准备组件与旧报告保留。

## 结果

- **K3 必测分支未命中。** B 在 key24 regular 后 Enter，但首次 Build 在当前 slot14 尝试已过期的 h11，24.007500 秒完成为无效且无正文。24.250 秒固定停产前没有 B h14 Final/交付/G 接纳。v10 Session §3.7 要求按当前 slot 构造并执行中间 padding。实际零贡献 Tail 下，26.001 秒的 Force 正确保留 h1、选 C、保持 `(β1,r1)`，没有得到要求的 h14/`(β1,r2)`。原始 Grant/Ack、源码摘要和首差重读命令已封存于[独立首差记录](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/independent/provisional-prefix-finding.md)。
- **实际慢读者链路有原件支持。** 24.256 秒 WAIT，缺 L1Header8；27.200 秒补原 b8，在原 key26、b8.tx0.log0 位置各应用一次，与健康端原件投影相同。对应的是实际 h1/C/β1r1 轨迹。
- **实际 G2 冻结全前缀已独立比对。** 30.041 秒、trace seq19824 冻结 H*=20，gpos `00010000000001ca5fc0040000000000000052`。h14 为 padding、h20 为 C 实体块。两 D 的 genesis 及 h1–h20 与冻结 G 的 native/virtual block、父链、post-root、state、DEP、Kept 一致；40 条非创世 D 行均联到真实成功收据、各自 finalized/可读/DA 原件及 N64 边界。d-a 于 51.500250 秒、d-b 于 51.510250 秒完成。
- **正常按原终止条件结束，不能据 exit0 宣称 K3 通过。** 51.510250 秒、seq54447，`END_CONDITION`、exit0、error=null；移动 G=h29、Inbox/两 D 头=h21，冻结 H*=20 不变。b8/b22 两笔链上控制成功收录，只有 b8 在观察段内激活；b22 的 act54 尚未到达。

原 outer `suite_verdict=INCONCLUSIVE` 和全部原件保留。独立复核未重验所有 Final/签名/journal 对象的完整密码学语义；FS04 及剩余必测仍待后续安排。K3 的 Build 偏差不会被成功排空覆盖。

## 封包、资源与释放

| 原件 | SHA-256 |
| --- | --- |
| [完整 bundle](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001/evidence-bundle.json) | `8585802f2e424a43d0be0ce0071b5856d205fdb2fd037267e208d0da72addc15` |
| [Outer manifest](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001/manifest.json) | `28fa6e090e99fa4c2cbf0b7b9d087f90a549047a83f7661b5d8344fe9b7e2d4c` |
| [冻结行索引](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001/runtime/frozen-rows.json) | `5a88a2206937e7b79d8792dbea584b1988f826d3de291e0fc4b7014af0d79b85` |

本地墙钟 2945.161703 秒，user/sys 2424.026107/81.386686 秒；最大已回收子进程 peak RSS 144752 KiB（非全进程合计）。原 attempt 共 83653 个常规文件路径、668079501 apparent bytes；outer indexed preparation payload 171716323 bytes，二者计数范围不同。独立复核校验 66776 个唯一引用文件、54447 行 trace、13395 Grant 与13395 Ack 帧定位。实测准备就绪到释放 21–95 ms，已观察服务曲线无违例；不据此声称长跑校准完成。

Runner、封包及必要 caller 源码读取均已结束，15/15 worker 正常退出，原 heavy 锁无持有者。运行后最后一次源码快照为干净 b431、19 项依赖未变；**source lease/heavy 已明确交还协调者**。此后只读 FS05 数据原件，不再查询或依赖 105f 当前源码状态，供 G4 原 owner 继续。

[交付索引与精确命令](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/checkpoint.json) · [Tester 报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/tester/report.md) · [独立复核及离线重读命令](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/independent/review.md)
