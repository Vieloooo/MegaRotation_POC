# Force 与 RESUME 批次积压复测报告

**20 个短测运行臂全部完成，同输入独立对照 20/20。** 15 个 RESUME 运行臂均通过 RS05。5 个 Force 运行臂通过原始 L1 收据、DA、控制事件和双 D 终点复核。两组墙钟暂停配对的虚拟执行证据一致。

K1 的双 D 覆盖同一冻结目标 h60 提前 **18 个虚拟秒**。及时 B1 在同一个截止块 b31 把单笔交付从 2 高扩到 50 高。下文的链上与派生时刻均为 Hub 虚拟秒。

[从 K1 开始的同步回放](http://127.0.0.1:35305/short-suite-complete.html?case=K1) · [完整离线回放](../../../../.build/batch-catchup/k1-frontend-20261205/pages/short-suite-complete.html) · [Firefox 验收](../../../../.build/batch-catchup/short-rerun-20261205-recovery/browser-final-acceptance.json)

## 1. 现象与修复

G 是全局规则已接纳的 L2 链。D 要等批次进 L1 Inbox、L1 最终确认且 DA 可读，再从自己的父状态逐块执行。Force 补位和 Batcher 停机都可能累积待交付高度。旧版满载时每 2 秒交付 2 高，刚好只够跟上 G 的正常产出。只要 G 继续按这个速度增长，Batcher 恢复后也缺少额外容量消化积压。

新版从 Batcher 已读到的 finalized Inbox cursor 后一高开始，选取已提交 G 快照中可以独立认证的最长连续前缀，每个可用 L1 槽提交一笔，单笔上限为 **256 高和 1 MiB 完整 payload**。只有 1–2 高也立即按原格式发。完整批次放 DA，由 Certifier 独立核验，L1 收录承诺与 cursor 更新。组包后才进 G 的块留给后续批次。[新版交付合同](../../contracts/batch-catchup-v2.md)

D 按每个高度的原生派生窗口判断能否采纳。晚 B1 的 h2 错过截止后，G 和 D 的同高哈希发生分歧。RESUME 以 D 的历史切面替换冲突的旧 G 后缀，已经确定的 D 高度继续按原派生规则处理。[RESUME 实验设计](../RESUME专项测试规范.md)

## 2. 怎么复跑和对照

- 新版受测提交为 `e19ce8e2c6200a59cd33f20cc611a430f1c8c746`。续跑队列于上海时间 2026-12-05 17:01:14 开始，2026-12-05 21:31:46 完成，保留此前已有效封存的 K2 和及时 B1。其余用例在固定该提交的隔离工作树串行重跑。K1 初次运行因工作区出现未跟踪文件而被拒绝封存，表中采用干净工作树的重跑。
- Force 旧版封存使用 `41d3ff2`。RESUME 从既有短测档案取同输入对照，各案旧版提交见原始证据。调度和负载种子均为 `42`，故障种子分别为 Force `20261128` 和 RESUME `20261130`。[Force 旧版报告](Force四个短场景测试报告.md) · [RESUME 旧版封存索引](../../resume-replay/independent-expectations.md)
- 每组先核对场景、profile、种子和有关物料，再从成功的 L1 收据核对位置、打开 DA 承诺，并与 Batcher 选中的 G 快照对应。最后逐高核对两名 D 读者的原生哈希及各自终点。20 组在共有高度的两份 D 哈希一致。[独立对照清单与命令](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit-status.json)

## 3. 20 个运行臂的结果

终点双 D 是各轮实际结束时读到的高度。判断追赶速度使用同一个固定目标，或同一虚拟时刻的实际高度。批宽按成功收录的单笔最大批次统计。

| 用例 | 验收 | 最大批宽 旧 → 新 | 终点 D-A/D-B 旧 → 新 | 结束时刻 旧 → 新（秒） | 独立对照 |
| --- | --- | --- | --- | --- | --- |
| K1 | Force 原始证据复核 | 2 → 23 | h60/h60 → h63/h63 | 93.510250 → 75.510250 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K1.json) |
| K2 | Force 原始证据复核 | 2 → 21 | h41/h41 → h40/h40 | 73.510250 → 53.510250 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K2.json) |
| K3 | Force 原始证据复核 | 2 → 13 | h21/h21 → h20/h20 | 45.510250 → 33.510250 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K3.json) |
| K4 | Force 原始证据复核 | 1 → 1 | h1/h1 → h1/h1 | 46.000000 → 46.000000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K4.json) |
| K2-pause | Force 原始证据复核 | 2 → 21 | h41/h41 → h40/h40 | 73.510250 → 53.510250 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K2-pause.json) |
| E1 | RS05 PASS | 2 → 2 | h3/h3 → h3/h3 | 16.000000 → 16.000000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E1.json) |
| E2 | RS05 PASS | 2 → 2 | h79/h79 → h79/h79 | 91.510000 → 91.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2.json) |
| E2-pause | RS05 PASS | 2 → 2 | h79/h79 → h79/h79 | 91.510000 → 91.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-pause.json) |
| E3a | RS05 PASS | 2 → 3 | h6/h6 → h7/h7 | 20.000000 → 20.000000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E3a.json) |
| E3b | RS05 PASS | 2 → 2 | h85/h85 → h85/h85 | 97.510000 → 97.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E3b.json) |
| P1 | RS05 PASS | 2 → 2 | h79/h79 → h79/h79 | 91.510000 → 91.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/P1.json) |
| P1-path-late | RS05 PASS | 2 → 2 | h81/h81 → h81/h81 | 93.510000 → 93.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/P1-path-late.json) |
| B1 | RS05 PASS | 2 → 2 | h81/h81 → h81/h81 | 93.510000 → 93.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/B1.json) |
| B1-batcher-b31 | RS05 PASS | 2 → 50 | h7/h7 → h55/h55 | 68.000000 → 68.000000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/B1-batcher-b31.json) |
| B1-certifier-b32 | RS05 PASS | 2 → 2 | h81/h81 → h81/h81 | 93.510000 → 93.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/B1-certifier-b32.json) |
| B1-recovery-b61 | RS05 PASS · 重封 | 2 → 42 | h81/h81 → h113/h113 | 133.510000 → 125.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/B1-recovery-b61-resealed.json) |
| E2-E-first | RS05 PASS | 2 → 2 | h81/h81 → h81/h81 | 93.510000 → 93.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-E-first.json) |
| E2-B-first | RS05 PASS | 2 → 2 | h81/h81 → h81/h81 | 93.510000 → 93.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-B-first.json) |
| E2-fourth-enter | RS05 PASS | 2 → 3 | h80/h80 → h79/h79 | 93.510000 → 91.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-fourth-enter.json) |
| E2-first-slot-miss | RS05 PASS | 2 → 3 | h80/h80 → h79/h79 | 93.510000 → 91.510000 | [JSON](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-first-slot-miss.json) |

## 4. 手动复核时间点

回放的两栏使用相同横轴和纵轴。点 L1 块号可定位实际收录时刻，并查看批次范围、交易哈希、DA 承诺和两个读者的派生时刻。超过一轮终点后该轮停止显示读数。

| 用例 | 同一个 L1 槽 | 双 D 对照 |
| --- | --- | --- |
| K1 | b37 从 `h41–h42` 扩到 `h41–h63` | 覆盖同一 h60 提前 **18 秒** |
| K2 | b17 从 `h2–h3` 扩到 `h2–h22` | 覆盖同一 h40 提前 **20 秒** |
| K3 | b13 从 `h2–h3` 扩到 `h2–h14` | 覆盖同一 h20 提前 **12 秒** |
| B1-batcher-b31 | b31 从 `h2–h3` 扩到 `h2–h51` | 同一 68 秒截止，双 D 从 h7/h7 到 h55/h55 |
| B1-recovery-b61 | b62 从 `h72–h73` 扩到 `h72–h113` | 覆盖同一 h81 提前 **8 秒** |

- **K1** 两版均在 66.001 s 以 h40 为锚从 B 切到 C。b37 在 74 s 收录，最终确认前两版 D 都在 h40。到 75.510250 s，两版 G 均为 h65，双 D 分别在 h42 和 h63。
- **K3** 先 regular，再以实际 h14 为锚处理在途 Force。慢读者补齐 b8 后，在同一个公共位置与正常读者一致。共有观察区间内的控制收据一致。旧版在 44 s 额外收录一笔激活键为 54 s 的 Force，新版已在 33.510250 s 达到固定终点。
- **晚 B1 和 b61**。晚 B1 在 b32 清账原迟批，在 b33 收录一笔 RESUME，双 D 覆盖 h81 的时刻与旧版相同。b61 边界臂在两版都只放行预先签好的 h71，批次加宽发生在 b62。
- **正常／暂停**。K2 在首个受控 Grant 前配置暂停 650 ms，经核对受控轨迹和所列原始证据一致。E2 的同一边界实测暂停 651.442 ms，六条规范流一致。 [K2 配对](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/K2-pair.log) · [E2 配对](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit/E2-pair.json) · [E2 暂停回执](../../../../.build/commander-jobs/resume-suite-20261130/rs06/short-rerun-20261205-recovery/E2-pause/runtime/wall-pause-receipt.json)

## 5. 封存与结论范围

- b61 的原生运行完成，证据索引负载为 1,336,243,410 字节。外层第一次封存超出 1 GiB 上限，随后按旧版同用例的 2 GiB 归档预算重封原件。运行与场景字节、运行时索引均保留，重封包通过 RS05。 [重封回执](../../../../.build/batch-catchup/short-rerun-20261205-recovery/b61-archive-reseal.json)
- Force 的逐案结论由收据、DA、双 D 和场景终点支持。候选 manifest 的通用 FS04 正式判定仍为 `INCONCLUSIVE`。
- 结果支持单槽清理本轮符合容量和时限的积压。256 高与 1 MiB 是实现上限，本轮短测覆盖实际录得的负载。长跑吞吐和大负载的墙钟时延仍需各自的实测。

## 6. 证据入口

原始运行包位于实验服务器的 `.build`。表中每份 JSON 都带旧版与新版 manifest 的 SHA-256 和输入绑定。离线回放将全部 20 项投影内嵌在同一个 HTML 中。

- [原始运行清单](../../../../.build/batch-catchup/short-rerun-20261205-recovery/status.json) · [独立对照命令与状态](../../../../.build/batch-catchup/short-rerun-20261205-recovery/audit-status.json) · [独立复核脚本](../../../../.build/batch-catchup/short-rerun-20261205-recovery/provenance/review-tools/compare.py) · [预先写下的验收判据](../../../../.build/batch-catchup/short-rerun-20261205-recovery/provenance/review-tools/expectations.md)
- [归档复跑脚本](../../../../.build/batch-catchup/short-rerun-20261205-recovery/provenance/run.py) · [Force 运行脚本](../../../../.build/batch-catchup/short-rerun-20261205-recovery/provenance/force-run.sh) · [b61 归档脚本](../../../../.build/batch-catchup/short-rerun-20261205-recovery/provenance/frontend/reseal_b61.py)
- 离线回放 SHA-256 为 `ef9dcafbbdb2c6cd9b25843ed91a5443a89c2a45b33dc2a73366c99a11fdc497`。 [回放摘要](../../../../.build/batch-catchup/short-rerun-20261205-recovery/frontend-final.json) · [Firefox 20 项验收](../../../../.build/batch-catchup/short-rerun-20261205-recovery/browser-final-acceptance.json)

以 K1 为例，可从仓库根目录用原件重做独立对照。

```sh
evidence=.build/batch-catchup/short-rerun-20261205-recovery
force=.build/commander-jobs/force-suite-20261128/fs05
python3 -B "$evidence/provenance/review-tools/compare.py" \
  "$force/live-41d3ff2/k1-001" "$force/short-rerun-20261205-recovery/K1" \
  --worktree "$PWD"
```
