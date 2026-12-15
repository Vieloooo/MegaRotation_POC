# v11 v0.2　独立核验记录

2026-12-08。本次核验对象为协议文本、代数推导及可复现的有限轨迹。独立 verifier 在阅读本轮候选前，从 v10 的时钟/区域契约、GFR 公共顺序、Variant 1b 和宽限期选择说明推导验收结果。另由规格审查者对照元组、虚拟执行和反向映射。两人均只读审查候选；算例与规范作者的编辑分开完成。

| 被检查的文件 | SHA-256 |
| --- | --- |
| [00 架构](00_arch_zh_v0_1.md) | `325e53b1d63b087a42f4dabf9bce9dfeb7bf6e5490114b1b083d8203a0a83e48` |
| [02 区域性质](02_session_program_zh_v0_1.md) | `ce22e63ac21bac9d253b891dfaf7e93fccc941d8e586417aef8092e9d589510a` |
| [11 全局安全与交接](11_global_chain_safety_liveness_zh_v0_1.md) | `3f0505d26efeb63395fa45aa653aee788d1a6353138e26fb758081299cabc501` |
| [修订对照](revision_diff_zh.md) | `1ea4e5334ad72c12da186b614ec24361ba1ed56c7228c58c6cadb58102744a74` |
| [独立算例](checks/independent_rules.py) | `b496b6fae1f382a4095514626b0f0752c92a39ef27e93dbfeed67f7c60ef2f30` |

## 修正后复核的边界

- 物理元组只给普通候选交易。首份实际 mini（含单份封口）执行该高度的 DEP 一次，空格不重加；整 EVM 高度补位与真实封口分别定义。反向 Strip 的前提需固定原 descriptor、位置、实际采样及类型，否则甚至可以因换 cid 得到不同的封口值。
- Build 的两个入口共用 Enter、start、stop、时钟与关闭守卫。ApproveSealed 继承共同的 $os=\omega_A(h)$ 检查。只验证一个自洽的封口值，即便重算出的 EVM 根正确，也不足以发现提案把自己的 $os$ 填错。
- 对 G 的时限只在当前负责 cid 和完整公开等前提下使用。先公开、后选定的候选可能还在等前驱 SessionEnd 和下一次可接纳事件。计划 stop 的触发界与提前 Close 分开。高 anchor 迟到时被替换的是低 anchor 候选的快速尾部，无 RESUME 的 G 始终只追加。

## 复跑

从仓库根目录运行，无额外依赖、无随机种子。

```sh
python3 -B formalization_v11/checks/independent_rules.py
```

| 已运行的五组检查 | 结果 |
| --- | --- |
| 稀疏物理 mini 虚拟加入首份 DEP、逐前缀投影、单份 Sealed、整高补位、Plain 末格预留 | PASS |
| 封口值自洽但声明 origin 错误 | PASS（拒绝错误输入） |
| $\delta_G=50$ ms、$\Delta_G=100$ ms。10,000 个微秒相位 × 两端 leader 偏移 × 两端 voter 偏移 × 两端传输延迟；另查首收与决定界、门槛与 stop | PASS |
| 1b 的短、等、长截止，最后一份正文同键，P90 保留未完整样本，2 s Publisher 的强预算等号失败 | PASS |
| 候选在公开后仍等待选锚，构成套用已选 cid 快路径时限的反例 | PASS |

脚本使用合成输入与简化承诺。协议证明还依赖区域 BFT-1…7、时钟偏移界、L1/Espresso/DA 及就绪前提；上述检查不测量其生产部署上界。Commonware/EVM 端到端执行和按地区方向实测末封口的最佳 $T_{\rm grace}$ 仍待验证。
