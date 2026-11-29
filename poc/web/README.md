# 实验回放入口

[Force 四场景总览](force-overview/index.html) 可离线切换 K1–K4、K2 墙钟暂停对照和长测的已记录前缀。拖动虚拟时间滑块或点选事件时刻，可对照 G、D-A 与 D-B 高度。长测在虚拟 179.805250 秒按用户指令暂停。通过文件方式直接打开时，事件序号和判定链接可定位本机数据盘原件。总览数据由 `python3 -B poc/web/force-overview/project.py` 从同一候选的封存记录投影。

总览中各短场景的“逐事件回放”打开 [FS06 详细页面](force-overview/details.html)，其中也可切换 K2 配对并查看两次运行的证据。详细页面通过相对符号链接指向本机数据盘上的独立 HTML 导出；跨机器复制时，复制该链接指向的 HTML 内容。

在浏览器打开 `index.html`，即可查看 M1–M5 的封存轨迹。五个回放页面均可独立离线打开。时间轴上的实心点标记新增或替换区块，M4 和 M5 还可按高度对照 G、G′、D，并查看区域 Final 的父子关系。[回放入口](index.html) · [回放证据索引](m1-gfr-replay/README.md)

在 Mac 终端运行（需要已有 `xuelab_direct` SSH 配置和服务器上的 Python 3；直连可用性须由 Mac 实际确认）：

```sh
ssh -tt -o ExitOnForwardFailure=yes -L 127.0.0.1:18762:127.0.0.1:18762 xuelab_direct \
  'cd /mnt/reth/jy/megaroation_poc/poc/web && python3 -m http.server 18762 --bind 127.0.0.1'
```

保持命令运行，在 Mac 浏览器打开 <http://127.0.0.1:18762/>；结束时按 Ctrl+C。若端口被占用，可更换本地和服务器的端口，并相应修改 URL。服务只监听服务器 loopback，隧道只对当前 SSH 会话有效。
