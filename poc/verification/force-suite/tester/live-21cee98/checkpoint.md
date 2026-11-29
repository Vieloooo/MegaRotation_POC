# FS05 G5 原 K3

在 clean caller `21cee98d5342a8888ed59498fe4351a751186c92` 上按具名 recipe 执行一次原 K3。FS05 的独立复核确认本次有限轨迹满足 K3。FS04 的正式 intake 单独绑定该生产版本，整套 F1 仍为 `INCONCLUSIVE`。[交付索引与精确命令](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/checkpoint.json)

| 验收节点 | 原始记录与核验结果 |
| --- | --- |
| 运行绑定 | 原 K3 字节、grace 3 秒、种子 20261128/42/42。Release binary SHA-256 为 `262ae2a168fcfc6119a9502944e21f52e6802cf07707482f2a454552ec95630a`，recipe SHA-256 为 `90c70ec2bfcae83de741a7102624d322d22f47bde5f65c40afa7d8b3b458c934`。运行前独立预期提交 `2470111ecc8096397fec6b14702aaea204971aee`。 |
| 错时 Enter | pid8 在 Start 前收到合格正文与提案并保留本地首收 24.012000 秒。pid9 的原投递义务在配置就绪后释放，真正首收的本地时间为 24.015500 秒。两个通道的完整 Envelope 均与原始发送一致。 |
| B 的 h14 | 24.029500 秒形成 Final 并完整交付，24.035500 秒进入 G，早于原 24.250 秒停产。独立 Final helper 对实际 H3RS、注册表和域重验通过。公布证书的四个 signer index 为 0、1、2、4，对应 pid 7、6、5、8。Pid9 也创建了合法路径上的投票，公布的证书取前述四位。 |
| 首个参考时差与实际激活 | h1 在 11.074 秒进入 G，较参考晚 1 ms。G5 的实体 h14 在参考 24.073 秒以前已被接纳。26.001 秒健康端在 b8.tx0.log0、公共 key26 以实际 B Tail 的 h14 为锚点选中 C，β1/r2，窗口 [20,29]。本轨迹的 Final 和交付发生在 cut 前。 |
| 慢读者 | 24.040500 秒在 q57/key24 WAIT 缺 b8。27.200 秒补原 b8 后，先接纳 q58 的 h14，再在与健康读者相同的完整公共位置应用一次 Force。锚、历史 policy、G 前缀和职责投影一致。 |
| 冻结与独立 D | 30.041 秒在 q83、seq20281 冻结 H*=20。两 D 的 genesis 和 h1–h20 均逐行核对，40 条非创世行均联到真实收据、各自 finalized/DA 原件及 N64 双边界。最大 G→慢 D 用时 15.474750 秒。 |
| 終点 | d-a 于 45.500250 秒、d-b 于 45.510250 秒达标。末 seq46066 触发 `END_CONDITION`，exit 0，移动 G=h29、Inbox 和两 D 头=h21。L1 有 b8/b22 两笔成功收录，截止终点仅 b8 生效，b22 的 act54 尚在未来。 |

墙钟 583.833855 秒，最大已回收单个子进程 RSS 90,072 KiB。原 attempt 包含 71,819 个文件路径，表观 529,941,788 字节，实际分配 768,585,728 字节。15/15 worker 正常退出，运行后 19 项依赖摘要相符，上海时间 10:38:49 确认 caller lease、heavy 锁均已释放。[运行报告](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/tester/report.md) · [独立复核](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/independent/review.md)

完整 bundle SHA-256 为 `651b2685b5698bc75dcfbf9d996021edba4ceb4a49b8949cc4d5ef99ed2c136f`，outer manifest 为 `edafe2fa1a50e70d4ec38b32de74778584c963f5710bd82f1fb4050673281e5c`。[原 bundle](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/k3-001/evidence-bundle.json) · [Outer manifest](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/k3-001/manifest.json)

后续同版套件等 FS01 容量修订后的具名候选及 recipe。21cee98 的 Espresso 位置上限 4096，固定长测仅心跳已预计约 7401 个位置。短例输入、六份角色材料、原 force-long-v1 日程与本次资源样本均已准备，最终限额须以该候选的四短实测、独立验收和机器余量重新校准。[后续输入绑定](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/intake/prospective-long-bindings.json) · [资源样本](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-21cee98/intake/resource-baseline.json)
