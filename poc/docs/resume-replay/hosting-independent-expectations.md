# HTTPS 回放托管独立验收预期

依据冻结合同和上一轮验收成品推导。以下在查看托管实现前记录。站点应复用原来可回放的入口和内容，另提供 HTTPS 访问与托管原件提示。已封存的源页与证据归档保持原字节。[托管合同](hosting-contract-v1.md) · [冻结回放复核](independent-review.md#最终标签修正版)

## 源文件白名单

以下共九个现有页面、三个 Force 总览依赖和一个完整来源索引。路径相对于 `poc/web/`，字节和 SHA-256 按既有符号链接解析后的文件计算。构建站点所需的封装清单、加载器、导航适配器和拆分包可作为附加发布文件。页面仅从已验的封存目标和本表相对路径读取。只有 `resume-replay.html`、`resume-replay-provenance.json`、`force-overview/details.html` 是已知来源软链接，分别解析到 RESUME 最终标签版 HTML、该版 provenance 和 Force FS06 详细页。线上文件为普通文件。

| 源路径 | 字节 | SHA-256 |
| --- | ---: | --- |
| `index.html` | 3,114 | `65f6ec5e2f3ad3b79251d0a91cc3460b0b96105762976e3215bbfc04df047fbc` |
| `resume-replay.html` | 24,435,830 | `2f7e2fd7d359451d18b7b1c9f3909d2f431a653f3cd21f4f4973eee1eb5cbec1` |
| `resume-replay-provenance.json` | 41,219,133 | `d59956f0fa59725ca512cc5546188b918f95c387ff5b7c965e4f51354df4a58c` |
| `force-overview/index.html` | 1,919 | `ea94df204d16869c0ff5e5576f91a07c52e1c21bf84a3f5e9061568e7934dd5c` |
| `force-overview/details.html` | 54,819,483 | `8fb09a69afac137e71d81a045bb7eb80272ea270eccc16c2241aeec9a98f2d08` |
| `force-overview/overview.css` | 2,587 | `62285c11539141a8f07b7281d39da86817f99e9488b3e7478e4d0dbad4be83cb` |
| `force-overview/data.js` | 27,479 | `9f186188827c1d44124b8729f4303f167a43cd02b65898027729336fe3404302` |
| `force-overview/overview.js` | 8,979 | `ea01e25ab2af11548b47e215089459b7e4781ee32b421826135f3db3e0d703f3` |
| `m1-gfr-replay/index.html` | 182,178 | `340f359af3a876f7c1fb1b8f6e2087a0ab73ed0a5bb10da855d2588e83fc4cb5` |
| `m1-gfr-replay/force.html` | 150,570 | `bc7876eba2b1ba6ad74fc1548b15117ffc1191ae25c65312368ee77b12ed1dc3` |
| `m1-gfr-replay/auto-force.html` | 673,437 | `a47f7e2521f7847bf9c1e24306721bd0edfa3ff9bf653838146571bd0fb66c55` |
| `m1-gfr-replay/resume.html` | 4,911,222 | `6b5f5f9510f06d7cc0e3581d87b6689bb437c54b42cd6b467750498f24066919` |
| `m1-gfr-replay/auto-resume.html` | 5,884,574 | `ce8d0ba9d968356c73284fb17e198464dbcf2a9a29fe67aa105117502115ec92` |

`poc/web/index.html` 链接 RESUME、Force 总览和 M1–M5。Force 总览另外链接细节页，并请求其相对目录中的三个小资源。当前 M1–M5、Force 细节页和 RESUME 快照页面均已内嵌自身 CSS、JS 和回放数据。预期发布物没有模板、样本、生成脚本、Git 元数据、注册和认证文件、自由路径到磁盘的通用映射或原始运行包。原封存页及索引包含已知 `file://` 引用和源坐标，它们作为来源标记保留。导航适配拒绝把这些 URI 当作已托管 URL。[原入口](../../web/index.html) · [Force 总览入口](../../web/force-overview/index.html)

## 确定性检查

1. 根据独立白名单列举成品及嵌入数据。对普通复制文件比原字节，核对清单内路径、原文件与发布文件的 SHA-256 和大小。逐发布文件核实大小至多 4 MiB。产物实际清单与承诺文件闭合，确认没有软链接、路径逃逸、凭据及归档材料。可读来源页提供 15 份正确绑定的最小摘要，E2 两臂的原始 run_id 一样，manifest SHA 各自独立。完整来源下载解压后 SHA-256 必须是冻结的索引值。
2. 对拆分对象按源清单的确切顺序重组，复算整体压缩长度、SHA-256 和完整解压后长度、SHA-256。解压内容逐字节比已验原 HTML。RESUME 15 个内嵌 gzip 和报告数据因此逐字节保留。检查 gzip 头和生成器确定性。至少对一个暂存小样更改一个分片字节，确认加载器拒绝安装页面。路径/匹配检查只用测试私有副本。
3. 本地真实 Firefox 由静态 HTTP 以回环安全上下文加载。到 `/` 后应能打开 RESUME、Force 总览/详细页以及 M1–M5。直开 `/resume-replay.html?case=E2&seq=54111` 并保留查询和片段。D-B 在同 tick 此原 seq 已到 h79，仍未出现封存恢复终点。向前到 raw 54112 出现终点，raw 54105 回看仍为 h77。切到第四人晚到验证 h69 补位、h70 首实体，切到 b61 验证 b61 仅 h71 和下一批 b62。Force 详细页检查至少一个 K 选择；M4/M5 打开后确认实际控件和数据已挂载。证据原件的 `file://` 链接点选给出不可用提示，原网页无文件 URL 跳转。来源页有 15 项，完整压缩包可下载并核对原索引。HTTP 请求和实际导航仅涉及站点发布路径。
4. 已核的站点产物、Sites 源 checkout 和实际部署归档对应同一保存提交。发布由 lead 通过原生 Sites 工作流完成。独立托管复核记录部署前输入和限制。最终交付的 HTTPS 链接由 Sites 实际返回，访问配置为 owner-private。目标设备须登录该授权的站点账号。

源指纹复现从仓库根目录执行。独立夹具放在 `/tmp`。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-hosting-verifier-inputs.py
```
