# RESUME 阶段标记独立复核

先冻结来源预期，再检查新增阶段字段。详细回放 HTML SHA-256 `2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1`，完整来源索引 SHA-256 `d59956f0fa59725ca512cc5546188b918f95c387ff5b7c965e4f51354df4a58c`。当前总览数据 154,387 字节，SHA-256 `bc4bd16bdc4c6a4773641e7ef13cfcb5444eac8cbbaaa95279cc41327eba80ec`。[合同](milestone-markers-contract-v1.md) · [逐案例原始坐标](milestone-markers-independent-expectations.md)

- 删除各运行新增的 `milestones` 后，候选与已验 `e605074a…` 基线全部既有 JSON 字段严格相同。原四条曲线、事件、报告、终点和配对字段均保留。该基线完整 SHA 对应 140,239 字节。
- 15 个运行的 72 条标记全部对照冻结数据的实际 tick、源 seq、kind、读者、目标高度、交易哈希和已给定位置。12 个实际广播另外以 JSON pointer 核回原 RPC 文件的长度、SHA、`eth_sendRawTransaction` 方法与请求返回的交易哈希。收录和最终确定各只有原始 block/tx 坐标。L1 切面的 log index 只见于激活或应用原记录。E1、E3a、B1-batcher-b31 无阶段标记。
- 夹具中缺 RPC 原件或缺返回值的发送行都不形成广播。无公开键保留实际激活记录，其公开键字段缺省。两个控制及各自两位读者的应用均保留。收录和最终确定原件缺 log 时，展示位置同样缺 log。[阶段投影](../../verification/resume-replay/project_overview.py:188)
- 在 Node DOM/Canvas 夹具运行实际 `overview.js`。E2 上，公共键绿色虚线落在 `74.000000` 秒，两个真实应用实线落在 `74.001000`、`74.006000` 秒。第一个实际应用刻度上 G-A 指示到达、G-B 仍淡化并显示尚未到达，四链读数保持旧前缀。公开键卡的时间按钮跳到它的实际记录刻度 74.001000 秒。E2 的 65.500000 秒 finalized 仅使该阶段到达，G-A/B 应用仍待后续。回退至零时无未来事件行，读者仍为未知，未来参考卡和参考线淡化。E2、E2-pause 以及 b61 中选定的阶段链接带本臂 `case` 和确切原 seq。[曲线标记](../../web/resume-overview/overview.js:72) · [阶段卡和介面前缀](../../web/resume-overview/overview.js:96)

## 可复现命令

从仓库根目录执行。下列测试夹具位于 `/tmp`。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-marker-verifier-source.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-marker-verifier-check.py poc/web/resume-overview/data.js
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-marker-verifier-negative.py
node /tmp/resume-marker-verifier-ui.cjs poc/web/resume-overview
```

## 托管候选

托管清单 SHA-256 `52cd78c1eceedec063e8e600ded4a9ee423125d5e7553365eb52e8b6e95ce5f1`。44 个文件共 70,740,707 字节，大小均不超过 4 MiB。与 `markers/dist-before-markers-20261201` 逐字节比较，变化仅为四个总览文件和托管清单，四个总览文件与本地候选相同。既有 24 个分块及根入口均原字节保留。重新核对冻结详细 HTML 和来源索引的 SHA，仍与上方一致。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-marker-verifier-dist.py .build/commander-jobs/resume-replay-20261130/https-site/dist .build/commander-jobs/resume-replay-20261130/markers/dist-before-markers-20261201
```

独立结论为 **PASS_WITH_LIMITS**，未发现阻断项。390 px 布局、真实浏览器操作、Site 发布和访问权限单列。本轮核对冻结显示事实与选定 RPC 原件。仿真、签名核验、协议 checker 和活跃 N64 均不在此次复核范围。
