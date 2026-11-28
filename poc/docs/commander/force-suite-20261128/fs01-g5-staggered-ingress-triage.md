# FS01：G5 staggered Enter ingress 只读定位

原105f工作树/原聊天，基线50a72e8b28fbb0d860163eec4f3ea43aa2b85f7b。FS05本次唯一K3已sealed，bundle128cdf18d2570565eae915a97f5d09832fdb86a1ceed363a101f54189efcbac9、outer2f8305fd7c9a7ff65f66675c5b61551c135b7310b6481ca323f3d72f9f670d0a，末54511/51.510250，进程/caller/heavy显式释放。协调已实算24份checkpoint工件；没有live热修问题，但本阶段仍只读，不写源码/HEAD/文档，不build/新SUT/改时刻。

从已封原件finding `fs05/live-50a72e8/independent/provisional-prefix-finding.md`（2f77780d2eeb9e5a0401bb5209a17e8de4988465dcc5b2536944b08356e93482）核对消息、Start/Enter/config的精确同tick次序和守卫：B h14有效Build24.0075，leader原proposal24.0115到Pid8在同tick Start/Enter前；Pid9缺matching config时这次body/vote被withhold且无重投；首view3 distinct notarize、没有Final/G，后继view原24.250生产门阻挡，26.001仍合法h1/r1。不同于旧h11过期Build，不把Enter人数推成成功view前提，不宣称Commonware活性违例。

沿原native_replica.rs Start/ingress、Hub matching-config交付分支及必要既有Manager/driver只读查最小缺口：原BODY与leader vote是否已留存、first_received何时记、Start/网络就绪时为何未交ingress、缺配置交付何时能继续；当前cid/stop/terminal/签名/租约守卫。给出最小同程序修复选项和精确拟写路径、必须保留的负例/实际K3判据，不预设新框架/通用恢复队列，不修改子模块/Cargo/schema/ABI或故障/安装时刻来凑4票。

根协调另有6.2-astra/high的来源Docer在并行推导v10/Manager/BFT5义务，输出 `fs01/g5-staggered-ingress/spec/`；此处不要重复另起Docer或写实现。可复用自己的Verifier/Explorer读源，但只写数据盘 `fs01/g5-staggered-ingress/triage.md` 及定位附件，不与source Docer文件抢写。来源/原件/代码定位分列，明确哪些是假设而非规范强制；root收拢短合同后再单独授权唯一writer。
