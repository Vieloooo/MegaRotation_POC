# 容量候选的正式四短及 K2 暂停对照

FS04 对 `41d3ff20e098189b9aac6ee1aa8c92a225f441e4` 的 K3、K1、K2、K2 暂停、K4 及 K2 配对均给出正式 `PASS`。五次 SUT 调用绑定同一 release binary `025051e13e1055bb438eb3e7015fdb629e96fc2604b33e378ae7a0e7168a73fb`。逐例原包、outer、实际命令、清理证据、独立 gate 和报告 SHA-256 在同一交付索引中。[可机读索引](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-41d3ff2/short-suite-checkpoint.json)

| 运行 | 虚拟终点 | 本次核验的实际路径 |
| --- | ---: | --- |
| K3 | 45.510250 s | B 的实体 h14 在 cut 前进入 G，b8 以 h14 为锚选 C β1/r2。慢端在 27.200 s 补原件后同位置收敛，双 D 覆盖 h20。 |
| K1 | 93.510250 s | 三次健康 regular 后，B 的新职责停滞触发一笔 Force。C 的实体 h60 入 G，两 D 从原 cursor 连续验证至 h60。 |
| K2 | 73.510250 s | 首笔广播应答丢失后按原交易对账，b8、b18 两次真实控制。B 的 h22 早于 cut，恢复的 A 在 β2/r2 产出 h40，两 D 完成冻结前缀。 |
| K2 暂停 | 73.510250 s | 同一逻辑运行与原输入，首个受控 Grant 前登记 650 ms 宿主暂停。两包的 73,079 行原始受控 trace 相同，FS04 完整配对复核通过。 |
| K4 | 46.000000 s | B 从三份到四份探测回复后才产生首笔控制。后续停滞预算不足，h2 公开过期后保持 HALT 至原硬终点。 |

K3 最初的 checker 变量引用错误、K2 配对检查器把 schema 定义误读成文件引用，均由 FS04 在原包上修复并重查。两个首次未决报告和首次原件仍在交付目录，五次生产运行各自只执行一次。

长测固定 fault/scheduler/workload seed 为 `20261128/42/42`，1800 s 固定 p*/H*，1840.5 s 核验前缀，连续观察至 1860 s。四短校准为两份长包、checker/临时空间和安全封存建议合计预留 900 GB、1500 万 inode。治理全量状态重复编码是主要墙钟成本，两个长场的估算约 376–567 小时，需用实际进度更新。长测结论另随独立原件记录。[校准与排窗依据](/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs05/live-41d3ff2/calibration/final-calibration.md)
