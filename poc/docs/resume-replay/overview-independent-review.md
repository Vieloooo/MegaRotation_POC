# RESUME 总览独立复核

以先冻结的来源预期核对总览。逐项检查输入为详细回放最终标签版 HTML 和对应的 provenance，受原审核报告的有限执行范围约束。[总览合同](overview-contract-v1.md) · [来源优先预期](overview-independent-expectations.md)

## 首版数据索引

`poc/web/resume-overview/data.js` 初版 139,922 字节，SHA-256 `04f8c5f44466a039d919fd14a78fc19f4daa65e5c8430dcc60ae0b46fa40cf3d`。15 案、34 个报告引用、1,254 个曲线点及 883 个事件定位均通过源对照。独立程序对每条曲线复建每个虚拟 tick 的源头高度并比较全部高度变化。每个呈现点定位到该读者自己的源行。每个呈现事件核回其原始 tick、stream、seq、kind，路由副流用既有 `b` 行号。每个运行的 manifest、全部 reports、证据限制、终点和配对标记与原详细回放一致。[总览投影](../../verification/resume-replay/project_overview.py)

E2 和 E2-pause 各自保留不同独立报告，共用绑定的配对证据。E1、E3a、B1-batcher-b31 的零控制字段都能回到 `case/zero-controls`。已检查 12 个恢复运行的首实体、下一 regular 首块、恢复会话实际 Enter 和审核终点，包括 h69 补位/h70 实体的两案。b61 暂扣、原样放行与 b61/h71、b62/[h72,h73] 的实际收录坐标分别保留。B1 G-A、G-B 在 76.001 和 76.006 秒各自采用切面，坐标 e73051 和 e73092。

合成回归中，G-A 在 tick 1–3 的原高度为 `8→4→5`，投影保留下降和应用位置，未有来源的三个读者留空。相同长度、内容改变一个字节的冻结输入夹具被拒绝。生成器 `--check` 比对现有索引一致。

## 最终候选

`data.js` 139,922 字节，SHA-256 `e605074ad5b03ec91989a1b8fbaa7b0177b5308fe77bd4852636614ff501eb20`。独立对照重跑，15 案、34 个报告引用、1,254 个高度点和 883 个事件引用再次全部通过。最终数据另保留暂停臂的实测墙钟，用于与正常臂分开的标签。

把实际 `overview.js` 和 `data.js` 装入 Node DOM 夹具。十五个选择和全部 883 个详情 `case/seq` URL 正确。E2 在 91.510000 秒显示恢复终点，回退到 91.509999 秒时 D-B 回到 h77 且终点事件行消失。74.003000 秒读取 G-A h68、G-B h1 和两条 D 各 h68。零位置四读者均未知，7.500000 秒首次出现原件记录的 D-A h0。过滤、数值和滑块的代码按已选 tick 展示前缀。同刻度点击第四人晚到的补位行会保留该 tick 的实体行，两个详情链接各自定位 h69/h70。b61 的总览终点和最新观测 G h123 各自显示，路由及两个批次链接正确。三个零控制案只在观察窗末端显示报告的零控制结果。[前缀与详情链接](../../web/resume-overview/overview.js:80) · [报告和端点显示](../../web/resume-overview/overview.js:151)

站点清单 SHA-256 `aa3e62e28352c1593efa974e181f3172170d4811bcb540ab00458589dd5ffeb2`。成品 44 个文件，共 70,721,935 字节，最大文件 4,194,304 字节。四个新文件与总览源码逐字节一致。相对上一版现有文件只有根 `index.html` 和成品清单变化，所有 24 个旧分块逐字节相等。详细回放、完整来源下载、Force 与 M1–M5 的已托管内容指纹沿用上一版。[托管源清单](../../hosting/replay-site/build.py:18)

## 复现

以下命令从仓库根目录执行，夹具位于 `/tmp`。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-overview-verifier-source.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-overview-verifier-check.py poc/web/resume-overview/data.js
node /tmp/resume-overview-verifier-ui.cjs poc/web/resume-overview
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-overview-verifier-bundle.py .build/commander-jobs/resume-replay-20261130/https-site/dist .build/commander-jobs/resume-replay-20261130/overview/dist-before-overview-20261201
```

本次独立复核为 **PASS_WITH_LIMITS**，上述候选无阻断项。浏览器的布局、返回和前进、实际站点来源导航由 Tester 单列。Site 更新和权限由 lead 确认。该结果适用于冻结数据和本次总览投影。未重跑仿真、签名核验或协议 checker，也未读取活跃 N64。
