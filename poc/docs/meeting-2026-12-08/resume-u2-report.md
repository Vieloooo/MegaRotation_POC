# U2　HALT 后在原生前缀相等时恢复

同样在第 30 秒修好 Publisher，旧规程到第 79 秒才让新区首块进入全局链，新规程在第 47 秒就做到了。两者相差的 32 秒来自治理何时可以启动恢复。第二个 U2 用例再问一步：如果 L1 已收下批次，但签署者还没读到正文，新规程会不会过早签字？

## 测试怎样搭起来

2026-12-06 的两次 U2 运行采用 profile v2，原生运行版本为 `f38f2980268f5c116cce9f1ded77c3650f3efa50`。对照取自旧版 profile v1 的 P1 实测。三次运行的调度、工作负载、故障种子依次为 42、42、20261130。下文均为 Hub 虚拟时间，`h` 表示 L2 高度，`b` 表示 L1 块号。

- **谁出块，谁负责恢复。** R0、R1、R2 各有 5 个等权副本，每届负责 10 个高度，同一地区需 4 票确认区块。初始由 R0 出块，共享 Publisher 把区域结果送入模拟的 Espresso。治理另有 3 名签署者，每人核对自己收到的记录，同一条 RESUME 取得 2 份签名才能广播。恢复后优先由 R2 接任。
- **测到哪一步才算恢复。** G 是读取 Espresso 和 L1 公共日志后确认的全局链。D 是用已最终确认的 L1 批次和数据可用性服务（DA）的正文独立执行出的链。Inbox cursor 表示合约已经接纳到哪个高度。h1 含一笔普通转账，签署者可用执行后的原生哈希核对自己的 D 是否真的追平 G。实验从原始收据确定恢复目标 H，再检查旧 h1 保留、新区首块 H+1 进入 G，并继续运行至两个 D 读者都验证到下一届的首块。
- **两条截止线怎样设置。** L2 每秒一个时段，h2 的预定时刻是 12 s，全局规则再给缺口 12 s，所以 h2 的过期键在 24 s。私有 Anvil 每 2 s 出一个 L1 块，模拟最终化延迟为 1.5 s。N28 表示原生排序窗口长 28 个 L1 块。h1 的 origin 是 b3，因此 D 自然补 h2 要读完 b31（62 s 出块，约 63.5 s 可读）。

## 沿时间线看三次运行

**先看三条线共有的前半段。** R0 的 h1 已进入 G。第 12.028 秒，h2 已排进 Publisher 队列，即将首次发送，此时实验停掉 Publisher。Espresso 仍发心跳，L1 仍出块，含 h1 的批次也被 Inbox 接纳。到第 24.001 秒，读者 A 按公共日志确认 h2 已过期，把 G 停在 h1。第 30 秒 Publisher 修好，此时才看出三条线的差别。

![旧版 P1、新版前缀相等和新版 cursor 超前三次实测的公开 HALT、RESUME 释放与新区首块接纳时刻](u2-before-after.png)

1. **上行 · 旧版 P1。** 第 30 秒，两链已经在 h1 对齐，但旧规程要求 D 再走一步。签署者等到约第 63.5 秒读完 b31，看见 D 自然补出 h2，才在 **63.531 s** 释放交易。L1 在 **64 s** 收录，R2 的首块 h69 在 **79.084 s** 进入 G。
2. **中行 · 新版 U2-prefix-equal。** 故障和修复时刻与上行相同。第 30 秒，签署者已经执行过 h1，知道 D 完整包含冻结的 G。发布路径一恢复，就在 **30.030 s** 释放交易，L1 在 **32 s** 收录。派生读者据此补到目标 h36，GFR A 在 **42.001 s** 对齐，R2 的首块 h37 在 **47.084 s** 进入 G。治理早约 33.5 s 发出交易，公众早 32 s 看见新区首块。
3. **下行 · 新版 U2-cursor-ahead。** 只给三名签署者额外延迟 h1 的批次正文，其他派生读者照常取数。第 30 秒他们看到 Inbox 已到 h1，但自己的 D 仍在 h0。**30–36 s 内，三人实际评估，零签名、零提交。** 第 36 秒正文送达，各自执行转账、核对哈希后才签署。交易在 **36.030 s** 释放、**38 s** 收录。GFR A 在 **48.001 s** 对齐到 h42，R2 的首块 h43 在 **53.084 s** 进入 G。这额外的 6 秒对应签署者等待验证材料的时间。

## 实测结果与独立复核

| 用例 | 发布修复后签署者所见 | 唯一 RESUME 释放、收录 | 恢复目标 H | H+1 进入 GFR A / B | 双 D 验至下一次 regular 首块 |
| --- | --- | --- | ---: | --- | --- |
| U2-prefix-equal | G、D 和 cursor 都在 h1 | 30.030003 s，b16（32 s） | 36 | h37，47.084 / 47.089 s | h47，59.510 s |
| U2-cursor-ahead | G 与 cursor 在 h1，D 在 h0；36 s 取得正文后 D 追平 | 36.030003 s，b19（38 s） | 42 | h43，53.084 / 53.089 s | h53，65.510 s |

两个 U2 的收录位置 b16、b19 均早于自然回退截止 b31。读者分别绑定收录块的 tx 0、CursorSet log 0 与 RESUME log 1，核对恢复切面保留 h1 原生哈希。cursor 超前的用例中，h1 的批次在 b6 收录，最早两份恢复签名出现在 36.010502 s 和 36.020003 s。聚焦的 Rust 测试另固定有效的待推进高度上界，单独检验 D 前缀变化对决定的影响。

**复核与复跑。** 原生运行均正常结束。首次离线检查 cursor 用例时，将签署者的紧凑十六进制重放位置当作对象读取而报错。修正后按原编码解码，仍要求与独立重放位置精确相等。两个原始封包均经修正后的 RS05 复核通过。旧 profile v1 的 P1 封包也通过兼容复核。

| 用例 | 原始 manifest SHA-256 |
| --- | --- |
| U2-prefix-equal | `f76306ebdee8aa48fa067305f406da9c37e18de87ee9d971f55dd618c49e85ec` |
| U2-cursor-ahead | `16c41a249e24a5f1cb18b63592f833ded78a7ddac946d79c00a73c9db3467382` |

在实验服务器上使用修正检查器后的版本 `ad92dba`，从 U2 worktree 根目录运行以下命令，可对同一输入独立复核。每次使用新的报告目录。完整原生执行命令见各 manifest 的 `capture_argv`，其 review card 随包保存。

```sh
runs=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/resume-suite-20261130/rs06/u2-resume-prefix.h7LDoBb3
helper=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs04/actual-g1-009/final-builder-01/target/debug/fs04-actual-g1-final
reports=$(mktemp -d)
for arm in U2-prefix-equal U2-cursor-ahead; do
  /home/jy/miniconda3/bin/python3.12 -B poc/verification/resume-suite/check.py \
    --bundle "$runs/$arm-f38f298-01" --report "$reports/$arm.json" \
    --final-helper "$helper" \
    --final-helper-sha256 aa55dbe100af6d9d3ffc864ff6c39a1616d383cac787128b4088645835cb8e06
done
```

[U2 测试输入与运行说明](../../../../../../../home/jy/.codex/worktrees/resume-prefix-docs/megaroation_poc/poc/scenarios/resume-suite/README.md) · [v10 治理规程](../../../../../../../home/jy/.codex/worktrees/resume-prefix-docs/megaroation_poc/formalization_v10/01_l1_authority_zh_v0_1.md)
