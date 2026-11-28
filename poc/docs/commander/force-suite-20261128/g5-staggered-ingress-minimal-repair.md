# G5：错峰 Enter 前原提案的最小受控接入修订

根来源Docer已在读取原件前冻结 `fs01/g5-staggered-ingress/spec/source-expectations.md`（SHA256 2ed14790ff7743415b82f1db68cf8d76bf2e2127626d048f5f7fd0e3a7f33040）及source-pins.json（9284e3398952e4505c453bb7d2a49935d09e040129d2ecfb4db1d5196f85a174）。按v10 Session/Manager、H1 P-INGRESS/Q-ADMIT及context admission、pinned Commonware2026.10.0，不以三份notarize宣称BFT5违例。

原50a K3已完整归档/进程、caller、heavy释放。B h14有效Build/outbound24.0075，Pid8的真实header/body在24.0115进入worker后才同tick Start/Enter，Pid9当时只有Hub扣留而无matching config，只有3 distinct notarize，没有Final/G；原24.250 production cut阻挡后继view完成，26.001实际h1/r1本身可合法，正例仍未命中。两份旧失败案例均永久保留。

## 只修这两个接缝

1. **已安装匹配cid、真实worker ingress、尚未Enter。** 在现有受控入口保留原合格leader header/body、来源和本地收包证据；暂存不授予运行/签名资格。真实Start/Enter及network ready后，将仍适用的原提案交入同一native实例，恰一次，保留first_received。对Pid8本次原件是本地24.012000；通常按H1合格header/body较晚的原worker读钟、所有合格配对最早者计算，不因Start/重投/认证完成改写。仍由现有verify/native/持久签名guard判定，不制造原生票或直接结果。
2. **原授权发送、目标尚无匹配配置。** 只在既有Hub合法投递义务中有界保管/待配置或重投原字节与逻辑身份，不能提前worker callback/Enter、预装未来descriptor或把旧cid当前实例当目标。实际验证安装后，在原因果Grant/Ack路径交付，记录真正worker local ingress；Pid9原Hub due/withhold不是worker first_received。保持原route attempt及后续实际attempt位置，原payload/source/event义务可追溯，不伪造更早送达或新signer。

当前原FS01为唯一writer，授权 `poc/prototypes/i1b-runtime/src/native_replica.rs`（新增明确owner路径）和原 `src/m1_smoke/hub.rs`，以及其中inline/原自有测试。不得修改Shared schema/proto/ABI、Cargo/lock、GFR/Force/Core、Commonware子模块或他人owner。不建通用邮箱/恢复/网络重传系统；缺matching-config这类准备边界与仍生效的真实reachability/participation/production故障分开，不能补投已被合法物理故障丢弃的所有流量。

所有重试/唤醒仍需准确cid、来源、当前view/parent、实际配置、生命周期、NodeClock/lease/stop、原native锁/持久签名规则；Close/Terminated/unsafe不恢复签名，不清历史。重复相同帧/Grant不得额外变成一票，同逻辑ID异内容拒绝。保留受控sender Ack持久校验→释放→接收Grant→Ack验证的链，保留已有原件/输入journal；不为本轮扩完整crash recovery，原不丢terminal/已签历史要求不降。

## 开工门及有限验收

根现在单独授权：原FS01先完成数据盘triage，独立Verifier核上述两个接缝的最小方案与本合同一致，冻结本地短合同/预期后，可自行放行唯一Builder在两授权文件内实施，无须等下一次根巡检。若需其他共享路径、变接口/配置、来源仍不明确或只能改外部时刻，先给根精确缺口，不擅扩。

最小直接验收：已装配置的header/body-before-Enter与逆序对照，Enter前零新票/签名、后在guard满足时真实native notarize一次；缺配置扣留→真实安装→交付，原字节/消息身份与真正首收可核；重复/错cid、stop/terminal/时钟unsafe不绕过。原first_received与误用重投时间能产生不同判定的边界必须有一项。仅测触及路径，header/body/clock/lease等已有不变边界可复用既有测试，不全盘重写H1套件。新具名SHA独立源码复核、同SHA Tester按原重锁跑必要直接测试及受影响的既有G4守卫；通过后一次release/locked/offline构建，保留overflowchecks，归档新binary与完整执行recipe/依赖哈希。不得复用旧cb5二进制或重绑旧报告。

本任务不自动授权新SUT/改K3输入/额外跨cut场景/矩阵/长跑。具名候选、有限测试、binary/recipe可消费后由协调派原FS05执行不变K3一次，实际核四签Final、完整交付、G接纳、h14/β1r2、slow恢复和完整D前缀。旧G4六回归和跨cut保留原绑定，新版本的实际覆盖须实跑；不保证第一个view必成功、不降低4/5或成功view前提。全F1仍INCONCLUSIVE。

数据盘 `fs01/g5-staggered-ingress/` 保存triage/来源、旧新候选、负例、命令/env/工具链、binary/recipe、锁/进程及限界。lead Ultra/default，内部6.2对应角色effort、Fast关闭；不回滚他人改动、不恢复用户停止/HUMAN_REVIEW任务。
