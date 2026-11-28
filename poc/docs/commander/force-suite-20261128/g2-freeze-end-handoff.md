# G2：统一冻结前缀与结束条件最小接线

G1 009dc2ff8c07ba3442190c181402690b7f7d1517已完成真实K4开发smoke到46s，原包996602404c7f16ec7ff9ab3ce36ce4f3ddfe463358126f275c4b10c87c4519ce，outer c3574699510fd45d0346bc4830bebc10a436b725a1954d7a631938e984d466d8。COMPLETED/INCONCLUSIVE，原包/源版本不改绑。

只读入口核对发现：现case的end只透传hard_end_us，frozen_prefix恒null；K1/K2/K3所需冻结和双D排空停止尚未实现。F1§1、§3–4及已验FS05配置为来源；650ms before-first-controlled-grant已真实接入，无需重写。

- 同一CLI/Hub读取现有EndCondition，不按case_id写协议。K1/K2/K3的first_g_covering分别60/40/20，stop=both_d_cover_frozen_prefix，hard_end=120/100/100s。第一次权威G实际覆盖目标时固定真实p*/H*/完整前缀refs和native/执行后状态摘要；以后G继续前进也不漂移、不伪造中间位置。两个独立D实际覆盖冻结前缀后才按配置停止；保存各自覆盖/执行原件，独立checker仍验内容，单一高度计数不是F1 PASS。
- long同一路径在at_tick1800s锁定截至该时刻已提交的权威G p*/H*，记录同tick因果位置；同一系统/身份/journal/生产/服务/治理/regular继续到1860s，不能在D达标或冻结时退出/重置。p*应最迟1840.5验证，记录实到是否超限，不把1860硬终点当通过。固定种子日程与故障目标不改，长跑还须同版本650ms命名Grant配对。
- K4 freeze=none/at_hard_end46不受新停止条件提前打断，HALT后继续观察恢复心跳。硬截止未满足冻结/排空时给真实停止原因/未满足项，不伪称目标已完成。
- 用已有R1 EndCondition/frozen_prefix字段和原件/journal refs，FS01独占G1/Hub/events/evidence/必要types/runner最小透传。若共享schema或跨owner真缺字段，先给最小接口缺口；不建全系统在线Snapshot/恢复/存储框架，不改GFR/D算法或让D收到G。

先按已验FS02源代码链b500678742aedde471a260374326dcb88d4a4369→20ade159a857ce78eda30e481ea6923f04b7b8d4集成APPLIED/同键监视修复（必要测试fixture依赖核对，不带无关矩阵），再完成上述共用接线。已有签名/terminal/交付plan历史保留。先local小合同/来源先行独立预期，再唯一Builder；新具名候选独立复核和最少必要边界测试/lockedoffline编译。验证冻结只捕获一次、双D分别达标、不提前硬终点成功、long冻结后继续的边界，不能为测试复制协议。

仍用原FS01 managed工作树/集成分支，不新建聊天。重任务取原锁、让已安排FS06唯一静态浏览器先收口；先代码/可消费接口交付，正式四case/暂停配对仍待统一已验revision后由原排程执行。固定长跑必须在四case之后，先做真实资源校准；不因默认资源阈值触界删证据追PASS。
