# 实验回放入口

优先使用 [私有 HTTPS 站点](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site)，以同一账号登录即可从其他设备访问，无需 SSH。站点的 RESUME 入口先到 [总览](https://sequencer-rotation-replay-20261130.vielooo.chatgpt.site/resume-overview/index.html?case=E2)，再进入详细回放。它提供内嵌证据与完整来源索引下载，原始档案不随网站公开。[托管与维护](../hosting/replay-site/README.md)

[Force 四场景总览](force-overview/index.html) 可离线切换 K1–K4、K2 墙钟暂停对照和长测的已记录前缀。拖动虚拟时间滑块或点选事件时刻，可对照 G、D-A 与 D-B 高度。长测在虚拟 179.805250 秒按用户指令暂停。通过文件方式直接打开时，事件序号和判定链接可定位本机数据盘原件。总览数据由 `python3 -B poc/web/force-overview/project.py` 从同一候选的封存记录投影。

总览中各短场景的“逐事件回放”打开 [FS06 详细页面](force-overview/details.html)，其中也可切换 K2 配对并查看两次运行的证据。详细页面通过相对符号链接指向本机数据盘上的独立 HTML 导出；跨机器复制时，复制该链接指向的 HTML 内容。

[RESUME 总览](resume-overview/index.html) 提供 14 个用例与 E2 暂停运行。切换场景或拖动虚拟时间滑块，比较 G-A、G-B、D-A、D-B 的记录高度。事件行按原始序号进入 [详细回放](resume-replay.html)，可查看精确事件、切面、哈希和执行后状态根。总览可用 `?case=E2` 打开对应场景。[导出命令与证据说明](../verification/resume-replay/README.md)

总览中的彩色竖线和时间卡标出广播、L1 收录、Finalized 与激活。绿色虚线是明确记录的公共激活键，实线是实际记录时刻；G-A/G-B 的实际应用分别列出。时间卡可跳到记录时刻，原始序号可进入详情；回退时尚未到达的阶段会淡显。三个零控制案例不生成阶段时间。[时间标记验收](../docs/resume-replay/milestone-markers-delivery.md)

本地详细页和来源索引是指向 `.build/` 封存导出的符号链接，版本库不包含其大文件目标。新 clone 可直接查看小型总览；本地详细回放需恢复封存目录或复制已导出的 HTML/JSON。重新导出和索引检查见 [导出说明](../verification/resume-replay/README.md)。

在浏览器打开 `index.html`，即可查看 M1–M5 的封存轨迹。五个回放页面均可独立离线打开。时间轴上的实心点标记新增或替换区块，M4 和 M5 还可按高度对照 G、G′、D，并查看区域 Final 的父子关系。[回放入口](index.html) · [回放证据索引](m1-gfr-replay/README.md)

如需通过 SSH 浏览服务器本地副本，可在 Mac 终端运行（需要已有 `xuelab_direct` SSH 配置和服务器上的 Python 3；直连可用性须由 Mac 实际确认）：

```sh
ssh -tt -o ExitOnForwardFailure=yes -L 127.0.0.1:18762:127.0.0.1:18762 xuelab_direct \
  'cd /mnt/reth/jy/megaroation_poc/poc/web && python3 -m http.server 18762 --bind 127.0.0.1'
```

保持命令运行，在 Mac 浏览器打开 <http://127.0.0.1:18762/>；结束时按 Ctrl+C。若端口被占用，可更换本地和服务器的端口，并相应修改 URL。服务只监听服务器 loopback，隧道只对当前 SSH 会话有效。
