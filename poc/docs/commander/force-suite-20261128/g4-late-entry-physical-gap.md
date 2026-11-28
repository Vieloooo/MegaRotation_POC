# G4：迟入选槽与稀疏物理链最小修订（等待当前source lease解除）

来源：F1 K3、v10 Session Build规则（02_session_program_zh_v0_1.md:196–200）及已完成只读诊断fs01/k3-h14-triage/triage.md，SHA-256 55c6dce71cf7d5fe09d2a95ad1b0ef3c1f9ae56224568ccc2ab8265149031970。当前case仍用b431/438运行；原105f源码/HEAD必须保持不变，尚未授权在live lease期间写入或构建。以下修订只在FS05执行/封包结束、协调明确释放source hold后续派原FS01实施。

真实首断点：B24.0025 Enter，24.0075首次work按h_min11构造，未通过本地槽位窗检查，无正文/Sign/Send；当时slot(c_start)应为14。24.250 production=false仅挡25.5205的后续work，未见已形成h14被删。不得混淆本地槽窗与公共Expire；Force在实际B零贡献前态取h1/r1本身可正确，K3 h14/r2覆盖仍未命中。

- normal adapter从真实安全physical parent与Build开始的有效本地时钟选固定window内slot，固定该work的高度/subject；保留clock/lease/stop/CID与实际签名域，早到/缺材料WAIT，过窗/终止不签。不按case_id或固定h14分支，不强行改Simplex view/伪造Final。
- 按既有Merge/metadata/DEP从经验证父执行状态补齐目标h−1的虚拟缺高，再构造h；保留实际physical锚与digest祖先，不伪造中间physical块/证书、不直接塞pre-root，也不提前把本地候选padding冒充公共G已提交。首physical与后继physical gap同一规则。
- 一起覆盖native_application.rs首/后继+1假设、profile.rs padding前态与Hub按数值取physical链；真实physical digest链严格递增、在固定窗内，缺真实祖先WAIT，错parent/DEP/pre-root拒绝。publication bridge已允许此类gap，不改GFR/Force选区/输入来迎合旧连续假设。

原FS01唯一writer新增明确路径poc/prototypes/i1b-runtime/src/native_application.rs，以及原m1_smoke/profile.rs、hub.rs必要适配/inline或既有自有harness。若需其他共享路径先给精确缺口；不改core Merge/metadata规则、RegionalBFT submodule、Cargo/lock、schema/ABI或其他owner算法。先local短合同/源先行独立预期再Builder，新具名候选独立复核与最少必要回归：迟入首physical、同窗后继gap、错误parent/DEP/pre-root、Build跨槽/stop、cut前有效body跨cut继续Finalize/Publish。再用原K3输入真实重放核h14和r2。

修后预算/首view是否成功仍以真实原件验证，不能从五人Enter推定。24.250 cut/原K3.json故障保持不变；若真需要新height-gate表达，应单独提源证据/接口合同，不能移动时刻或改物理目标追覆盖。沿同一程序/原managed工作树/原重锁，不扩在线snapshot/通用恢复/BFT实现。原失败轨迹与诊断永久保留。

## 新候选的有界构建选择

已封原debug K3为51.510250虚拟秒、2945.16秒墙钟。新G4源修订后可固定release构建作为后续同版suite的唯一SUT binary（--release --locked --offline，保持现有overflow-checks）；直接测试/工具链/flags/binary hash如实记录。不得为墙钟改协议参数、密码学检查或故障，不需要性能框架；收益未经实跑测量不得承诺。原debug数据保持原hash，不能重绑到release或混用同一四case/配对的binary。先修必要语义，再用短实际运行校准资源，长跑仍在四case之后。
