# Force PoC：P1 协调决议

2026-11-28。基于FS01-I `e9ecc486263df3ffa029baebfc8227409d1f893a`、FS04独立来源预期 `32c8ef5231d38d9e4295f13c69d94314130130b3` 与P1检查点 `d8f3745f1d0e1f72cb36bf75501c1bc5589730bf`。本文件由协调者决定adapter小边界与实现优先级，不修改F1/v10协议规则。接口最终冻结仍以修订候选与独立复核记录为准。

1. **未广播提案期限。** PoC明确采用半开有效区间：自持久提案起 `age < 1_000_000us` 有效，等号及以后到期。已广播请求不因此释放槽位；无法证明未广播仍按UNKNOWN对账。旧签名与所有预留requestId/controlSeq保留，重提使用更高序号。此等号解释是本次adapter决议，不冒充C2原文已指定。
2. **广播前候选变化。** 发送前复查若导致规范payload任何字段变化（包括候选纯扩张使完整mask变化），销记已确认未广播的旧提案，保留审计并以新requestId/controlSeq重提；不得原位改payload或混旧签名。只有不影响payload且其全部守卫仍成立的观察更新允许沿用。广播后不改原交易/名单，按原哈希对账，激活仍按真实Tail/history/Ref处理。
3. **快照范围。** C2§11优先实现完整治理持久快照与同一已交付事件流的创世/快照重放比较；复用已有逐身份journal、公共日志和交付状态引用。不把新增Hub/native engine/Anvil/DA/D的通用原子在线全系统snapshot/restore设为本PoC前置。接口的组件refs可以引用实际已有证据/重放位置；不能据此虚构已支持的在线恢复能力，或删除应保留的terminal/签名状态。任何确实被必测路径触达的持久边界仍须验证。
4. **覆盖与实现顺序。** F1规定的32768身份掩码、64有向地区转移及同时/逐区顺序、明确边界、K1–K4、长跑与重放保持必测。FS04自行展开的每个控制上下文×全部64的1632路径不是新增的首条纵向通路前置；可保留为便宜规则层扩展，先交能检查真实短轨迹的最小checker。不为了通用框架或全面状态笛卡尔积推迟接线。
5. **接口先行。** FS01修订小合同/schema后交独立提交；FS04只读复核。协调者接受后FS01先交最小可编译共享接口/types，再贯通同身份第二次cid安装。FS02/03/05可按已冻结DTO独立编写模块，不等待完整FS01结束，也不各自重写公共类型/编码。
6. **执行偏好。** 所有后续功能/集成聊天Ultra、Fast关闭（standard/default）；子agent保持6.2模型与既有角色effort。`6a701b2a1ec5229ccca173b4b3b1ffa08300a859`含标准速度项目配置与更新提示词，可由现有功能分支显式消费；不把配置文件当作实际运行遥测。

本轮根checkout只保存协调材料；共享接口修订与后续Hub/L1写入仍归FS01唯一writer，独立检查归FS04。组件准备提交不计完整feature或F1通过。

## 2026-11-29T00:48 FS06：仅 provenance 的已批准 revision pair

读取FS04 `_checker()`及git diff后，允许唯一 b353受验代码/da9767当前纯文档HEAD pair 的 checker.revision 显式投影。原始复算与正式report都原样保存，全部代码/shared/Final工具及输入pins、clean和精确四文档差异先后核实；只在复算本地副本投影这一个身份字段，其他完整JSON逐值逐类型相等。页面/审计同时显示raw HEAD和受验revision，禁止任意祖先容错或忽略协议字段。此决定不修改FS04/原报告，不建新checkout/伪装git身份。独立复核和相应最少拒绝负例收口。

## 2026-11-29T01:21 G5：两种早到消息的最小受控接入

根Docer source2ed14790…/pins9284e339…先于实测对照冻结并已实算。已在worker ingress的Pid8必须保留原合格header/body本地首收；Pid9只有Hub custody，后续真实worker交付才可产生first_received。H1允许有界保管/重投原义务，v10不要求通用raw可靠邮箱，不能提前Start、改外部时刻、重标cid或降低4/5。根合同g5-staggered-ingress-minimal-repair.md只授原FS01 native_replica.rs/hub.rs，在triage/独立方案/本地合同后放行唯一writer；超范围先给缺口，不自跑新SUT。FS04仅注册精确新50a sealed输入/来源账本，同checker/API和旧绑定不变。

## 2026-11-29T01:28 G5 v1.1：追加单一必要 normal application 路径

已核只读triage180d147…/proposalff88231afee2df3f0fd6f23909c6c05a9ebb3d1398e19fcd8934ffcb8f5c0f33，追加native_application.rs给原FS01唯一writer。只补normal共享lane的完整pair-key/原首收、无dispatch-clock fallback与最小HeldLocalReject-vs-content-Invalid分类，不新增case特判/协议、不动legacy/recovery/Certify，不扩H1矩阵。根合同新hashff8e3b5e3d6ede0e1036b53d86798df99e3c6151ef2033e2a1f6b48f506d2d8d，原v1原字节留data；三路径本地合同/独立预期后即可Builder，不再让routine范围确认占下一20分钟周期，新的共享缺口仍须精确报告。
