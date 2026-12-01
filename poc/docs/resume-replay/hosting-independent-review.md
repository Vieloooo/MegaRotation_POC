# HTTPS 回放托管独立复核

**部署前静态与加载器检查通过。** 候选 `https-site/dist/hosting-assets.json` 15,917 字节，SHA-256 `900b390b8ed6bb023b767d84ba775790dc9a9a90eef4b20a76b4a5b5561aecb1`。来源验收清单在查看该候选前完成。[冻结托管合同](hosting-contract-v1.md) · [独立验收预期](hosting-independent-expectations.md)

## 成品与恢复字节

- 成品实际文件集合闭合。40 个文件共 70,565,283 字节，最大文件 4,194,304 字节。九个现有页面、三个 Force 总览依赖和完整来源索引的来源均匹配独立白名单。再核对两份托管模块、托管 shell 和各包连续分块后，无孤立资产、软链接或隐藏路径。对直接复制的文件检查原字节及发布指纹。
- 九个 gzip 对象的每个分片、完整压缩体、解压体均核验长度和 SHA-256，逐字节比对原件通过。其中 Force 细节 HTML 为 54,819,483 字节，最终 RESUME 原 HTML 为 24,435,830 字节，完整出处索引为 41,219,133 字节。RESUME 的全部 15 份内嵌数据及报告结论随原 HTML 保留。各 gzip 头的 mtime 为零。复核后原文件指纹与开始时一致。
- 八个回放 shell 和来源页内嵌的包描述均与成品清单对应。来源页有 15 个运行，按原索引顺序显示 manifest、报告路径、摘要、字节数及缺项。E2 两臂的 manifest 各自独立。完整来源下载可复原冻结完整索引。
- 对 13 个来源、21 个内嵌 gzip 解压体及成品中的非分块文件，扫描了私钥 PEM、常见访问令牌、Bearer 值和部分序列化凭证字段，未命中。扫描范围限于所列模式。发布文件的路径白名单不包含原始归档树、活跃运行目录、站点注册文件及 Git 元数据。原档 URI 继续作为元数据存于冻结网页中。[白名单与构建](../../hosting/replay-site/build.py:18)

## 托管加载器

以真实 M4 发布分片运行候选模块，用 Node 的 WebCrypto 和 DecompressionStream 复原页面，在 DOM、fetch 夹具处观测状态。健康输入恰好把原始 4,911,222 字节写入页面一次，之后安装导航适配。四个坏输入分别是同长度分片改一个字节、解压后摘要不匹配、短分片、缺失分片返回 404。均给出失败提示，写页与安装适配器次数均为零。候选静态代码不改变当前 URL，保留原始 HTML 内自身查询处理，并在写页后尝试恢复片段位置。归档链接适配器在挂载后接管证据导航与提示，真实浏览器交互由 Tester 单列。[完整体校验](../../hosting/replay-site/replay-loader.js:23) · [证据导航](../../hosting/replay-site/archive-links.js:3)

## 复现

从仓库根目录执行。独立脚本和运行夹具放在 `/tmp`。完整静态核对耗时 2.71 秒，峰值 RSS 298,312 KiB。

```sh
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-hosting-verifier-inputs.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-hosting-verifier-secret-scan.py
PYTHONDONTWRITEBYTECODE=1 python3 /tmp/resume-hosting-verifier-dist.py .build/commander-jobs/resume-replay-20261130/https-site/dist
node --experimental-vm-modules /tmp/resume-hosting-verifier-loader.cjs .build/commander-jobs/resume-replay-20261130/https-site/dist
```

本页结论适用于所列成品 SHA。部署、账号访问和浏览器结果由 lead 与 Tester 另行记录。该复核未重跑签名、协议 checker 或仿真，也未读取活跃 N64 数据。
