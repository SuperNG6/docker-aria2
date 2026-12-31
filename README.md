# Docker Aria2 的最佳实践

[快速开始](#快速开始) · [配置指南](docs/configuration.md) · [更新记录](CHANGELOG.md) · [Docker Hub](https://hub.docker.com/r/superng6/aria2) · [教程](https://superng6.github.io/docker-aria2/) · [项目博客](https://sleele.com/2019/09/27/docker-aria2的最佳实践/)

> **开发版升级提示**　`dev-webui` 和 `dev-aria2b` 及其 `-s6v3` 版本使用 Rust 程序 `aria2-helper` 管理启动、配置和下载事件。`dev-aria2b` 已改用 Rust 版 aria2b，默认关闭定时重启。旧 Compose 中的 `CRA2B=2h` 仍然生效。升级前请查看[配置与自定义脚本迁移说明](docs/configuration.md#镜像与升级)。

## 为什么要做这个镜像？

> 在茫茫多的 Docker Aria2 镜像中，一直找不到符合我需求的镜像。

我想屏蔽迅雷这类只下载不上传的客户端，想自己指定下载文件的 UID 和 GID，也想让 NAS 把下载完的文件自动整理好。

比如我想用 SSD 做临时下载盘，少听点机械硬盘读写的声音。下载时选好“电影”还是“电视剧”，下完就自动转存到机械硬盘，原来的目录结构也得保留。要是每次还得自己挪一遍文件，那多麻烦。

还有一种情况，下载 BT 的时候经常碰到。**任务卡在 99%，正片早就下完了，偏偏有个小文件一直没人做种。** 能不能暂停任务，把已经下到的文件先整理出来？这就是我加「暂停后移动」的原因。这个功能默认关闭。开启后，暂停 30 秒仍未恢复就会按完成任务整理。文件可能不完整，清理控制文件后原路径也可能无法续传。

这些需求一个个攒起来，就有了这个镜像。

## 在 NAS 上用起来，有哪些地方不一样？

### 下载前，选好要下的文件

内置的 [AriaNg 增强版](https://github.com/SuperNG6/AriaNg) 可以直接在任务列表里展开目录树，看每个文件的大小和进度。新建种子或磁力任务时，按大小就能筛掉一批不想下的小文件。

使用支持 `bt-min-file-size` 的核心和新版 AriaNg 时，等页面确认提交成功就可以关闭浏览器，NAS 会在取得文件列表后继续筛选。要让所有客户端默认跳过小于 100 MB 的文件，可以设置 `BT_MIN_FILE_SIZE=100MB`。默认关闭，详见[BT 小文件过滤与版本要求](docs/configuration.md#bt-小文件过滤)。

开发版使用的 [Aria2 下载核心](https://github.com/SuperNG6/aria2) 还解决了一个麻烦。下载到一半才发现多选了几集，取消勾选后，默认会立即清理本次运行中新建且没下完的文件。已经下完的、原来就在硬盘上的文件都会保留。

### 下载中，管好 BT 连接

- **屏蔽吸血客户端。** 遇到迅雷等只下载不上传的客户端，可以用 [aria2b 版](docs/configuration.md#aria2b) 按客户端特征和传输行为识别、封禁 Peer。感谢 [@makeding](https://github.com/makeding/aria2b) 的原始项目。
- **自己选监听端口。** 除了 RPC，BT 和 DHT 的 TCP、UDP 端口也能映射。网络限制了常用的 6881 端口，就换一个。
- **自动更新 Tracker。** 开发版还可以[只让 Tracker 走 SOCKS5](docs/configuration.md#tracker-代理)，Peer 和普通下载仍然直连。

### 下载结束，少做几次手工清理

- **自动归档。** 可以保留目录结构转存到 `completed`，移动时按扩展名、大小、关键词或正则清理不需要的文件。想分盘存放，可以参考[我的 NAS 双盘配置](https://sleele.com/2021/09/04/nas-ssd-aria2-qbittorrent/)。
- **删错了能找回。** 删除正在下载的任务时，默认只清理 `.aria2` 控制文件，保留下载内容。也可以开启回收站，把文件移到 `recycle`。**回收失败可能转为永久删除**，详见[文件整理与回收站](docs/configuration.md#文件整理与回收站)。
- **重启后也能查重。** 开始或恢复文件夹任务时，默认检查 `completed` 对应位置。发现同名目录就清理新任务文件并尝试取消任务。若不同任务经常同名，可设 `remove-repeat-task=false`。
- **种子有个看得懂的名字。** 磁力链接保存下来的 `.torrent` 文件可以自动重命名并备份，找种子时不用再对着一串哈希值猜。
- **文件权限自己定。** 用 `PUID` 和 `PGID` 指定下载文件的所有者，方便在群晖等 NAS 上用自己的账号管理文件。

## 快速开始

下面使用 **开发版** `dev-webui`。日常使用稳定版可把镜像标签换成 `latest`。需要屏蔽特定 BT 客户端时，参见 [aria2b 部署](docs/configuration.md#aria2b)。

### 1. 启动容器

在一个空目录中将以下内容保存为 `compose.yaml`。用 `id` 查看下载用户的 UID 和 GID，替换示例中的 `1026` 和 `100`。把 `SECRET` 换成长随机字符串，可用 `openssl rand -hex 32` 生成。

```yaml
services:
  aria2:
    image: superng6/aria2:dev-webui
    restart: unless-stopped
    environment:
      PUID: "1026"
      PGID: "100"
      SECRET: "请替换为随机密钥"
    volumes:
      - ./config:/config
      - ./downloads:/downloads
    ports:
      - "127.0.0.1:8080:8080"
      - "127.0.0.1:6800:6800"
      - "32516:32516/tcp"
      - "32516:32516/udp"
```

**在另一台设备上访问 NAS？** 将上面两处 `127.0.0.1` 换成 NAS 的局域网 IP。请勿将 WebUI 和 RPC 端口直接暴露到公网。

```bash
docker compose up -d
```

### 2. 连接 AriaNg

1. 打开 [http://127.0.0.1:8080](http://127.0.0.1:8080)。访问 NAS 时使用它的局域网 IP。
2. 在「AriaNg 设置」的 RPC 页面中，主机填浏览器地址栏中的 IP，端口填 `6800`，路径为 `/jsonrpc`，密钥填上面的 `SECRET` 值。
3. 确认 Aria2 状态为「已连接」，点击「新建」添加任务。文件默认下载到 `compose.yaml` 旁的 `downloads/` 目录。

能打开页面却连不上？检查浏览器能否访问主机的 `6800` 端口、密钥是否一致，再用 `docker compose logs aria2` 查看启动日志。

## 下载完成后怎么整理？

默认情况下，文件留在原目录。要自动归档，打开 `./config/setting.conf`，把 `move-task=false` 改为 `move-task=true`。下一次下载完成时就会生效，无需重启。

例如，`downloads/电影/示例.mkv` 会移到 `downloads/completed/电影/示例.mkv`。BT 任务会等做种结束再整理。移动在后台进行，实际落点可查 `./config/logs/move.log`，主目标失败时还会尝试 `downloads/move-failed/`。

本分支的 [`setting.conf`](root/aria2/conf/setting.conf) 把每项默认值列在最前。拼错某个值时，只有该项回到默认值。例如 `move-task=flase` 仍会保留下载内容，`remove-repeat-task=flase` 仍会启用去重。请按日志中的键名修正配置。

| 我想… | 去哪里设置 |
| --- | --- |
| 删除下载中的任务时把文件放进回收站 | [文件整理与回收站](docs/configuration.md#文件整理与回收站) |
| 跳过小文件，或下载后清理广告文件 | [文件筛选](docs/configuration.md#文件筛选) |
| 调整端口、缓存或 Tracker 列表 | [环境变量](docs/configuration.md#环境变量) |
| 只让 BT Tracker 走 SOCKS5 | [Tracker 代理](docs/configuration.md#tracker-代理) |
| 查找移动、删除、回收和过滤记录 | [日志位置](docs/LOGGING_PRD.md#3-去哪里查) |
| 切换镜像、升级或本地构建 | [镜像与升级](docs/configuration.md#镜像与升级) · [本地构建](docs/configuration.md#本地构建) |
| 参与开发 | [贡献指南](AGENTS.md) · [Rust 开发规范](docs/RUST_DEVELOPMENT.md) · [行为回归测试](tests/README.md) |
