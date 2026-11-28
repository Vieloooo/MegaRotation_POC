# FS04：首条 K3 封存原包独立接入

沿已冻fs04-g3-k3-prefix-handoff.md和已验prefix9f/Final959。原FS05首条实际K3已封存，未改输入或SUT。producer b431a1e815967582a464a2898a055995e93c708a，binary438f0748b8f9133f28287b869b626fa575d8f1f0f03cde51fb1faa99c8c45491。根目录 /mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-b431a1e/k3-001。

- bundle SHA8585802f2e424a43d0be0ce0071b5856d205fdb2fd037267e208d0da72addc15；outer28fa6e090e99fa4c2cbf0b7b9d087f90a549047a83f7661b5d8344fe9b7e2d4c。协调直接复算，outer COMPLETED/exit0，最后51.510250s/seq54447。
- frozen H*=20、gpos00010000000001ca5fc0040000000000000052；through seq19824/tick30.041、linehash7590e1863b3bacf3e01185192fe18db70af2cda7d91acb37f34ccba72df8dd0f；frozen-rows hash5a88a2206937e7b79d8792dbea584b1988f826d3de291e0fc4b7014af0d79b85。全部字段仍独立按原record/position/Append/refs复算，不把这些已见值硬编码当验证。

此原包明确未命中K3 B h14/β1r2，真实第一Force为sourceB/targetC、anchorh1/β1r1；原FS01只读诊断确定首Build误取h11而非当前slot14。不得改实际状态或数据追覆盖；该实际零贡献Force可合法，覆盖缺失与协议正确性/外部前提分列。第二链上Force b22/act54须保留，原终点51.510250尚未到act54，授权收录/已应用/未来在途次数分别独立核，不凭queue记录或预测算激活。

按原同一checker/API适配此唯一新输入：完整h0…H* G原件及native/padding metadata、真实physical Final、两D各自Inbox/L1/DA/DEP执行和父链/Kept/postroot，G2 frozen cut/双D终态、slow reader真实WAIT/27.200原b8恢复/同完整位置的投影一致及一次transition；时间/service/N64按条件实测。G诊断行不代替record，比较snapshot时刻不代替权威activation时刻。其余未闭合H3 digest/wave或G准入/治理规则应精确列缺口，不造genericoracle/全snapshot，也不调用生产GFR/Merge/D作expected。

仍原FS04单writer/actual_g1自有路径，不逐case复制程序；旧报告/tool/pins/source均保持。最少新增负例/直接旧兼容、同SHA独立复核/Tester后交真实report/API/pins/能判与不能判，报告必须显式关键覆盖未达。没有新SUT/worker/无关矩阵重放；G4另由FS01在source租约解除后修，勿因新源码改变此原包解释。重资源仍取原锁，证据数据盘独立目录。
