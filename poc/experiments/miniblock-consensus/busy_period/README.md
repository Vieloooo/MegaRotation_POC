# 忙时压力实验复现及观测终点

从仓库根目录运行 `python3 -B poc/experiments/miniblock-consensus/busy_period/run.py /tmp/mini-busy-repro`（使用新目录）；结果可与这里的三个 CSV 比对。绘图命令为 `python3 -B poc/experiments/miniblock-consensus/busy_period/plot.py`。Python 3、g++ 的 C++20 模式与 patch 用于测量，matplotlib 仅用于绘图。变速扩展在临时目录中给冻结的引擎添加调度事件，先使用旧配额推进已经发送的字节，再用新配额重新分配剩余流量。检查包含与原引擎的恒定带宽逐批结果一致、无效应切换和对纯传输实验的分段带宽积分对照。所有输入与输出通过 manifest 绑定。

稳态每组预热 15 个批、测量 60 个批；报告中的毫秒均为虚拟时间。动态负载峰期 p95/p99 按峰期内封口的 mini 计算，部分交付会发生在峰后。峰末取下一份正常 mini 封口之前。`max_pending_through_followup` 在峰期和随后的 8 s 内按每个 mini 封口后计数；`max_pending_payload_kib` 是尚未被全员交付的唯一应用字节峰值。`baseline_overloaded` 表示正常带宽、正常尺寸下吞吐不能超过 100/s，恢复指标留空。准入实验的 p95 则分别对峰期封口的 mini 和峰期到达的 1 KiB 数据项计算。
