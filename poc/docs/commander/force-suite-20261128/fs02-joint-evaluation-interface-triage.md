# FS02：共同报告一次评估的最小接口可行性（只读）

复用原FS02/原managed工作树。根read-only报告 `coordinator/matrix-joint-evaluation-gap.md`（f96bb434a3ddd1e236e3be015aefb7154a56eea3d65f3f73b6908add494eea97）已区分F1物理原子FaultBatch与FS04/C2共同报告单次评估。现有State::step、native SuiteSignerProbe及305载体均每报告一次apply/decide，SignerObservation仅引用既有轮，不能假称同tick就是一次共同评估。

现在只回答一个可审接口方案，不写实现、不编译或运行、不得改105f/index/已冻结G5。当前实际candidate21cee98已含305/F15，FS01正归档新release/recipe，随后优先原K3。本任务可与其并行，不阻塞G5。

在自身工作树源码及冻结F1/C2/FS04 coverage中核：最小test-only组输入是否能逐份复用真实probe_event认证、原Round apply，并在同一个真实State::step内只过一次freshness/decide/control。不得外部直接改State/塞mask/伪造已验证标记，不得多次step后压缩日志。必须明确cargo integration test(--test fs02_rule_batch)依赖lib默认不含cfg(test)，因此任何cfg(test)桥如何被该载体真实调用，不能交一个理论上不可链接的建议；若需换现有lib测试入口或其他最小test-only构造，指出确切路径/fixture兼容成本。不要增加Cargo feature/复制生产算法/通用批处理框架。

把规则层test-only条件覆盖与真正native signer共同交付分别声明。若要F1某条义务还需生产组输入/持久原件边界，列源规则、最小owner和依赖，不以条件测试冒充原生接线。物理原子FaultBatch已有能力不需因此重写。现有single输入/API/优先级/请求号和所有历史签名要求不变。

可用最小分辨例：A真实公共停滞、旧B/C不足；B/C共同恢复→一次B/mask6且无中间C请求；延迟C后B→保留真实中间C决策/重新检查。原件组校验签者/tick/轮次/地区互异/完整性，坏或缺员不能静默被丢弃。给出触发/前态/守卫/输出、最多一个最小方案及明确BLOCKED项即可；不补全1632上下文、长跑、完整治理或新oracle。

只写data `fs02/matrix-joint-evaluation/feasibility.md` 和source-pins.json，source-first Docer/独立Verifier可复用旧角色；不恢复用户停止/HUMAN_REVIEW、lead Ultra/default/内部6.2对应effort。根审范围后才另授权唯一writer，不把routine实现许可转交用户，不给其他用户聊天发消息。你不是唯一owner，不回滚其他人。
