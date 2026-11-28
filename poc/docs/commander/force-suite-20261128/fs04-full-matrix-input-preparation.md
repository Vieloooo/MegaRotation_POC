# FS04：复用既有 oracle 准备完整快速矩阵输入（不执行）

原FS04已完成b2a的50a有界intake/lease释放。本阶段只在data盘准备完整语料和独立预期，可与FS01 G5修复并行；不占heavy，不运行实际State::step/SUT、不编译、不更改actual_g1/P1/P2源码或HEAD。读根data盘 `coordinator/matrix-readiness.md`（295312c9a3ba584de27a6c98696d2529b6b963a5c95073e555f37b5dda8771dd）及其指明的现有入口/完整SHA/工件哈希，不重新造框架/协议oracle。

复用P1 recompute/source-recomputation（d8f3745，结果01cc6805…）和已验oracle/rules.py、quick_driver.py、rule-preflight-341/prepared/generator.py的make_case/mask_expectation/reachability_paths，先核既有pins。基础32768身份掩码预期6144 A继续、4992 B、4056 C、17576等待；六种真实地区/PID映射含默认共196608标签行（避免重复计一份默认）。每个独立静态case重置逻辑State，但执行时仍是同一actual carrier程序；输入只含身份/时序/公共事实/合法fixture_order等已支持字段，预期完全分离，不塞expected结果给SUT。

64旧→新可达性转换中，复用已有原子路径、全部逐区交付次序与no-op。相同转换所有steps保持同一case行/State，不拆成互不相关的静态case。输出每步预期/观测字段与明确执行前置。305的fixture_order实际换incumbent/physical region/registered PID，不能只换标签文字；现有192路径标签与40case预检不算完整执行。物理原子FaultBatch计划可引用已有Hub接口，但仅准备计划；共同报告单次评估缺现成carrier入口，必须在manifest明确BLOCKED/未执行，不用同tick逐条报告冒充原子共同评估。不扩PENDING/HALT、真实治理/Authority/Final或1632上下文矩阵。

输出仅data盘 `fs04/matrix-full-preparation/`：一个薄materialize脚本（复用现有函数，不复制协议逻辑）、确定性输入JSONL、独立预期JSONL/逐步对账、manifest/checkpoint（完整来源/生成器/输入/hash、case数/去重、支持/未支持路径、执行命令骨架、资源测量范围）。可分整case块流式写，保留失败尝试不覆盖。10~几十个小样本仅对数据/schema/独立预期做轻量验证，所有actual State::step/SUT/签名/广播/EVM/有效控制执行计数仍0。不要运行旧305 binary或重跑旧预检来凑数字。

原FS02已验305单文件fixture_order补丁尚未纳入FS01统一候选，协调另派受控集成；当前不要写105f、cherry-pick、构建或改其Git index。若生成器/载体确有最小新缺口，只写精确接口需求、待原FS02自有工作树补充；别在这里实现第二个载体。真实执行等统一SHA/实际binary/hash及heavy窗口另派，不能将prepared/Oracle结果记成F1 PASS。

source-first独立Verifier核已有oracle/语料覆盖与期望分离，唯一preparer只写本data目录；不回滚他人改动。lead Ultra/default、内部6.2对应effort，Fast关闭。新G5 sealed输入到达时协调可调整先后，保留本准备checkpoint，不抢重锁、不新建聊天/程序。交一份可消费数据交接即可，未支持共同评估如实单列。
