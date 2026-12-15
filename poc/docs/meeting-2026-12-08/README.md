# Sequencer Rotation 汇报材料索引

2026 年 12 月 8 日

## Batcher 积压与回放

> K1 的双 D 覆盖同一冻结目标 h60 提前 **18 个虚拟秒**。及时 B1 在同一个截止块 b31 把单笔交付从 2 高扩到 50 高。

[复测报告](batcher-report.md) · [K1 新旧版对照回放](batcher-k1-replay.html) · [排查 Batcher 积压推送延迟](codex://threads/01a23f02-08a3-70c3-a748-ce81c55bf2fe?hostId=remote-ssh-discovered%3Axuelab_ec)


## Shorter grace time

[报告](shorter-grace-time.md) · [分析 Variant 1b 晚到证书重组](codex://threads/01a24a72-f540-7b11-9fd0-89affa2b7f8c?hostId=remote-ssh-discovered%3Axuelab_ec)

## Mini-block design with clock skew. 

- **Mini-block 级 BFT 的性能。** [Simplex 与 Kudzu 可行性报告](miniblock-bft-report.md) · [容量与延迟图](miniblock-capacity-latency.png) · [实验结果](miniblock-experiment-report.md) · [原生实验复现包](native_harness.tar.gz) · [复现方法](miniblock-experiment-method.md) · [评估10ms miniblock轮换设计](codex://threads/01a23f09-2530-7262-af62-0c1555de6a80?hostId=remote-ssh-discovered%3Axuelab_ec)
- **Clock skew。** [10 ms mini 时钟规则与同步误差](miniblock-clock-skew.md) · [v10 到 v11 修订对照](v10-to-v11.md) · [Revise clock drift bound](codex://threads/01a24a6a-b721-7a03-99a6-d36822975618?hostId=remote-ssh-discovered%3Axuelab_ec)
- **Transaction validity 与 next state root。** [封口 mini 的数据结构、批准规则与执行后根](seal-mini-approval.md) · [Revise clock drift bound (2)](codex://threads/01a25378-f563-7dc3-bc00-893d0da569b6?hostId=remote-ssh-discovered%3Axuelab_ec)



## RESUME 条件

[U2 两个用例的实测报告](resume-u2-report.md) · [解释这个 issue](codex://threads/01a24a7e-7179-71b3-8d89-a42bd6a216a1?hostId=remote-ssh-discovered%3Axuelab_ec)

## Transaction log 能否跳过无效交易

[Issue #1 报告原文](issue-1-transaction-validity.md) · [审查 Issue #1 交易准入规则](codex://threads/01a24957-2d56-77e0-840f-e3773a7208e9?hostId=local) 