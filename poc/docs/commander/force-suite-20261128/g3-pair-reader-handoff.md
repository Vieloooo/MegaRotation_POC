# G3：配对依赖绑定与真实 K3 慢读者最小接线

前置G2代码642a1dde533aba1d894f887f98211a1404851538，docs c172c4845d4607b4c47ca6cedf451ba8aa2cd1b2；独立窄复核接受，G2目标3/3与lockedoffline构建通过，binary SHA527fd154171b775de8e99388cacddb1c5767e24d59aa9b42b4cc19adfd5ab721。尚无G2实跑bundle/正式F1通过。原009包保留。

只读Explorer对642源码核两项确切缺口，来源F1§1 K3/四case配对与§4长跑配对、现有runner严格输入绑定合同。原FS01 shared writer负责最小修复；当前无需新协议程序或改case故障输入。

## 1. 已执行基线的配对 binding

run.py prepare阶段314–323先算binding/ensure_pair；execute346–387随后追加binary_anvil/python/l1_port/其他runtime依赖files。ensure_pair176–212对已完成旧manifest完整files重算，protocol_binding142–153未排除这些新增依赖，导致同SHA/同输入的第二次启动前报paired manifest cached binding disagrees with its archived inputs。

用一种统一时点/规则绑定两边真正runtime依赖，保证已执行baseline可供650ms paired执行，candidate/binary/角色材料/故障/工作负载/协议参数/工具hash仍严格相同，仅允许原合同规定的墙钟暂停和归档上下文差异。不能取消原件复算/直接相信cached binding、用未执行prepared假基线过关，或把不同binary/依赖静默当同输入。原642/009/旧报告不改绑，新具名版本后新跑配对。最小回归必须模拟执行阶段依赖已追加的baseline，以及依赖/seed篡改拒绝；fixture明确标记，不冒充真实SUT。沿已有manifest/API，除有必要metadata字段不新建通用runner框架。

## 2. K3 的真实独立读者

固定K3.json暂扣slow-gfr-control的L1 b8直到27.200，原生产源码未注册此名字。现Hub gate只路由public-a、signer-{n}、batcher/certifier/d-a/d-b；故障回执不等于读者实际WAIT/追赶。

复用已有独立GFR/public/L1/PELG读者代码，将该输入声明绑定一个真实独立观察者（可复用既有独立reader，但不能换标签冒充或把健康权威G挡住）。用原同一程序/配置，不以case_id写算法，不改K3输入指向其他角色追覆盖。该读者真实b8缺失时在其公共位置WAIT；27.200补交原完整b8/必要前缀后按原公共全序只转移一次，在同一公共位置与健康读者同锚h14、policy、G。保存独立前缀/WAIT/恢复/transition原件，不能复制健康reader seal/state。若有乱序到达则仅保留这条链路必需的现有FIFO/前缀约束，不造无缺口coverage或丢失暂扣原件。

642另有已确认q缺口：signer/batcher/certifier一次q交付被挡后丢弃，解封无补送；固定K2/long不含这种故障，K3固定挡L1而非q。本G3不扩修全通道q恢复；保留明确能力限界，若上述真实慢读者所必需才给最小具体依赖，不借机建设通用恢复/订阅/缓存引擎。

## 路径、验收与交付

原105f managed工作树/集成分支继续，保留c172/642及既有数据。FS01独占run.py、Hub/public/G1/必要角色注册等已有分配路径；不改FS02/3算法、root Cargo/lock/schema/ABI或子模块。650ms before-first-controlled-grant和K3 grace3已真实接通，不重写。先local小合同和来源先行独立预期，再唯一Builder；新具名候选独立窄复核与最少直接回归/构建。正式案例重放等统一已验candidate后交原FS05，首次真实K3还须证明实际WAIT/追赶和G2冻结/双D/封包，不以unit或编译替代。

配对恢复一个已执行基线、差异拒绝和真实observer两位置是必要范围，不追加全案例/旧Authority/矩阵重跑。按原heavy锁与数据盘路径，保存命令/源文件/依赖/结果hash，先可消费checkpoint，不能把范围限定变成F1 PASS。
