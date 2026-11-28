# FS04：G3真实K3冻结前缀独立检查

前置95989f224fb02d807ef23bfa77b048508110e61b已完成原009 h1 Final正例/7负例/同SHA独立+Tester；docs688301a5f5f6e2695f64a4d55192b679c01dabf6仅封存。旧009报告b0f9eb5b75d9d216d87366e54a1e71edd8763a7f3c558b8ace709754651d10a8、旧3aa/8b/630保持，不改原件。仅h1 crypto关闭，不代表G准入/治理重放/整个F1。

新SUT候选b431a1e815967582a464a2898a055995e93c708a/binary438f0748b8f9133f28287b869b626fa575d8f1f0f03cde51fb1faa99c8c45491；FS05正在数据盘fs05/live-b431a1e/k3-001实际执行，当前未封存。现可并行从F1 K3、C2、v10与G2/G3真实数据接点先做来源预期/最小公共codec适配；最终验收/不存在性判断必须等sealed bundle/hash，不把mutable prefix作已验输入。原FS04同checker/API、同路径单writer，不逐case复制program。

1. 必要公开规则：原K3 grace3/故障输入不变，regular先到B、实际h14，Force在真实Tail中对β0生效并保留prefix，β1r2/C/[20,29]，首C h20及时；raw L1/两签/payload/队列/治理守卫按实际输入重算，参考微秒不是伪造实测的目标。准备Source-first清单，区分F1此有界trace必需检查与全状态通用oracle，复用已有M2/M3原件向量，不因“全G/治理尚未复算”就新建完整模拟器，也不能盲信SUT标签。
2. 复用已验Final helper，独立校验当前trace实际各physical块的registry/descriptor/config/CID/subject/Final（多地区/不同CID），padding按v10已有metadata/gap规则独立核；遍历真实冻结h0…H*的native hash、parent、强制前缀、ordinary Kept/post-root与两D各自L1/Inbox/DA/DEP推导。不得把G输入D，不调用生产GFR/Merge/D做expected oracle。unsupported字段/规则要给具体原件/来源/接口缺口，不能用相同输出相同hash冒充准入正确。
3. slow-gfr-control真实b8暂扣/WAIT、27.200补实际RPC原件与连续前缀、只一次transition；按相同完整公共位置对健康和慢端的锚/policy/有序G，而非按相同wall tick。G3 SlowGfrWait/Delivered、IndependentGfrCommitted、SamePositionGfrComparison沿现有trace/raw refs。healthy comparison committed_us是Batcher捕获时刻，不当权威任命时刻。
4. G2 frozen_prefix.through为实际marker EventPoint，gpos为encode_position(p*)hex，rows引用genesis+逐高g-accepted原字节；按真实record id/sequence/position及整次Append界定H*，不能数marker前所有GAccepted诊断。两D各自D0初始化或D1实际parent，后续D_EXECUTED逐行连续及native/post-root/父链匹配；硬终点WAIT_AT_END不作成功，实际排空时刻/40s服务与原生N64逐高验证条件分列。

先source-first短合同、唯一writer做必要共用prefix/metadata检查，等待完整K3后交最小可消费报告+缺口。只做新增项少量rehashed negatives与直接旧兼容，不复跑整个旧矩阵/Authority；不改SUT、schema、旧helper/rootCargo/submodule，不引入通用恢复/在线Snapshot/BFT实现。重build/大检查仍取原锁；当前FS05首K3不被打断，不能为本验证重启另一个SUT。工具/源/code/input/report hashes与限界同SHA窄复核/Tester记录。没有完整新包时只报preparation。
