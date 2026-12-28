# Docker Aria2 配置指南

[返回快速开始](../README.md#快速开始) · [镜像与升级](#镜像与升级) · [环境变量](#环境变量) · [文件整理与回收站](#文件整理与回收站) · [下载核心](#下载核心) · [Tracker 代理](#tracker-代理) · [群晖权限](#群晖权限)

下文的容器路径 `/config` 和 `/downloads` 分别对应快速开始中的 `./config` 和 `./downloads`。

## 镜像与升级

[Docker Hub](https://hub.docker.com/r/superng6/aria2) 的 `superng6/aria2` 和 GHCR 的 `ghcr.io/superng6/aria2` 共用以下标签，支持 x86-64、ARM64 和 ARMv7。

| 变体 | 开发版 | 稳定版 |
| --- | --- | --- |
| 标准版 | `dev-webui` | `latest` |
| 含 aria2b | `dev-aria2b` | `a2b-latest` |

默认使用 s6-overlay v2。使用 v3 时在标签末尾加 `-s6v3`，例如 `dev-webui-s6v3`。稳定版也可用 UTC 发布日期替代 `latest`，格式为 `YY-MM-DD`。

升级前备份 `./config`，保留原来的两个目录挂载。在 Compose 文件所在目录执行：

```bash
docker compose pull
docker compose up -d
docker compose logs aria2
```

升级会沿用已有的 `aria2.conf`。要启用新版默认参数，参见[下载核心](#下载核心)。启动日志会列出组件版本、端口和功能开关，RPC 密钥只显示安全状态。请在 AriaNg 中确认连接成功。

使用自定义脚本时，四个 `/aria2/scripts/*.sh` 事件入口已改为指向 `aria2-helper` 的链接，请直接执行，勿用 `bash` 或 `source` 加载。旧版 `lib/*.sh` 不再随镜像提供。手动更新 Tracker 可用 `aria2-helper tracker rpc`，写入配置用 `aria2-helper tracker file`。如有扩展依赖 jq 或 GNU findutils，请自行提供。

### aria2b

[aria2b](https://github.com/SuperNG6/aria2b) 通过 RPC 识别 BT 客户端，用 iptables 和 ipset 封禁符合规则的 Peer。使用 `dev-aria2b` 或 `a2b-latest`，为服务添加 `cap_add: [NET_ADMIN]`，并在现有 `volumes` 中追加 `/lib/modules:/lib/modules:ro`。扫描间隔和封禁时长等 `ab-` 参数写入 `/config/aria2.conf`。

仓库的 [docker-compose.yml](../docker-compose.yml) 是开发版 aria2b（`dev-aria2b`）的 **host 网络**示例。它直接使用主机端口，部署前请更换公开密钥、核对目录权限，并限制对管理端口的访问。

### Docker CLI

不用 Compose 时，可以在 Linux 普通用户的终端运行以下命令。启动后用 `printf '%s\n' "$SECRET"` 查看本次生成的密钥，填入 AriaNg。

```bash
SECRET="$(openssl rand -hex 32)" &&
docker run -d --name aria2 --restart unless-stopped \
  -e PUID="$(id -u)" -e PGID="$(id -g)" -e SECRET="$SECRET" \
  -p 127.0.0.1:8080:8080 -p 127.0.0.1:6800:6800 \
  -p 32516:32516/tcp -p 32516:32516/udp \
  -v "$PWD/config:/config" -v "$PWD/downloads:/downloads" \
  superng6/aria2:dev-webui
```

## 环境变量

修改 Compose 的 `environment` 后执行 `docker compose up -d`。修改端口时同步调整 `ports` 的映射，BT 和 DHT 共用端口号，分别使用 TCP 和 UDP。

| 变量 | 默认值 | 用途 |
| --- | --- | --- |
| `PUID` / `PGID` | `1026` / `100` | 下载用户和组，需对两个挂载目录有读写权限 |
| `TZ` | `Asia/Shanghai` | 容器时区 |
| `SECRET` | `yourtoken` | RPC 密钥，务必替换。空值会取消命令行密钥 |
| `PORT` / `BTPORT` | `6800` / `32516` | RPC 和 BT/DHT 监听端口 |
| `WEBUI` / `WEBUI_PORT` | `true` / `8080` | 启用 AriaNg 及其监听端口 |
| `CACHE` / `FA` | `128M` / `falloc` | 磁盘缓存和预分配方式，后者也支持 `none`、`trunc`、`prealloc` |
| `QUIET` | `true` | 调试时设为 `false` 查看 aria2c 输出 |
| `SMD` | `true` | 将磁力链接的元数据保存为种子 |
| `UT` / `RUT` | 均为 `true` | 启动时更新 Tracker 列表并写入配置 / 每天 05:00 经 RPC 更新 |
| `CTU` | 未设置 | 自定义 Tracker 列表地址，多个 URL 用英文逗号分隔 |
| `BT_TRACKER_PROXY` | 沿用配置 | [专用 SOCKS5 地址](#tracker-代理)，显式留空禁用 |
| `BT_TRACKER_PROXY_REMOTE_DNS` / `BT_TRACKER_PROXY_UDP` | 均为 `true` | 由代理解析域名 / 代理 UDP Tracker，后者关闭时 UDP Tracker 直连 |
| `A2B` | a2b 版为 `true` | 启用 aria2b，仅 a2b 版可用 |
| `A2B_DISABLE_LOG` / `CRA2B` | `false` / `2h` | 关闭 aria2b 日志 / 定时重启间隔，间隔设为 `false` 可禁用重启 |

启动时会重设 `on-download-*`，并按环境变量写入 `rpc-listen-port`、`dht-listen-port`、`listen-port`、`bt-save-metadata` 和 `file-allocation`。启用 `UT` 时也会更新 `bt-tracker`。请通过对应变量修改这些设置。

### RPC 加密

默认关闭 TLS。先将证书和私钥放入 `/config/ssl/`，再在 `/config/aria2.conf` 中取消 `rpc-secure`、`rpc-certificate` 和 `rpc-private-key` 的注释，核对路径后重启容器。证书缺失可能导致启动失败。AriaNg 的 RPC 协议也要切换为 HTTPS 或 WSS。

## 文件整理与回收站

编辑 [`/config/setting.conf`](../root/aria2/conf/setting.conf) 中已有的选项。下一次任务事件会读取新值，无需重启。这些选项不能用环境变量设置。请使用 UTF-8 保存，支持 CRLF 行尾。每个选项只写一行。重复的已知选项会导致配置升级失败并保留原文件，事件处理暂停，修正后下一次事件重新读取。

| 选项和默认值 | 如何使用 |
| --- | --- |
| `move-task=false` | 设为 `true` 后按原目录结构移入 `/downloads/completed`。选 `dmof` 可跳过下载根目录下的单文件任务。 |
| `remove-task=rmaria` | 默认仅清理控制文件并保留下载内容。`recycle` 移入 `/downloads/recycle`，`delete` 永久删除内容。 |
| `remove-repeat-task=true` | 若完成目录中已有同名文件夹，清理新任务文件并尝试取消新任务。子目录中的单文件 BT 任务也参与检测。 |
| `move-paused-task=false` | 开启后，暂停 30 秒仍未恢复就按完成任务整理，即使 `move-task=false` 也会移动。文件可能不完整，即使移动失败也会清理控制文件和匹配分片，原路径可能无法续传。 |
| `handle-torrent=backup-rename` | 默认重命名并备份磁力生成的种子到 `/config/backup-torrent`。也可选 `retain`、`delete`、`backup` 或 `rename`。需启用 `SMD`，不处理上传的种子。 |
| `content-filter=false` | 开启后在移动过程中按规则删除文件。 |
| `delete-empty-dir=true` | 在内容过滤后清理空目录。 |

**回收站只对正在下载的任务生效。** 删除已暂停的任务或移除已完成、已停止的记录时，aria2 不会触发删除事件，文件仍在原处。

### 文件筛选

- **下载前**，在 AriaNg 新建 BT 或磁力任务时按大小筛选，也可以在任务列表展开目录逐个勾选。
- **下载后**，先编辑 [`/config/文件过滤.conf`](../root/aria2/conf/文件过滤.conf)，再开启 `move-task=true` 和 `content-filter=true`。例如 `exclude-file=html|url|lnk` 会删除对应扩展名的文件。还可按大小、关键词或正则筛选。

需要移动且源目录实际包含多个文件时，先按原路径过滤，再检查目标盘空间并移动剩余内容。完整路径正则匹配移动前的路径。如果同一规则（包括 `min-size`）填写了多个非空值，或规则会删光任务文件，本次过滤和空目录清理都会跳过。暂停后移动也会触发过滤。

## 下载核心

镜像使用 [SuperNG6/aria2](https://github.com/SuperNG6/aria2/releases/latest) 的 Linux 静态版。启动日志显示实际发布标签、架构、提交、BT 即时清理和 Tracker 代理状态。查看容器中 `/aria2/build-info.json` 可核对依赖版本及二进制 SHA-256。

启动时可用 `docker compose logs aria2` 查看「BT 取消选择即时清理」和「Tracker SOCKS5」。横幅读取已有的 `/config/aria2.conf`，首次启动读取默认模板。两项均支持等号两侧的空格、制表符和 Windows 换行，同一项重复时以最后一条未注释的设置为准。`BT_TRACKER_PROXY` 环境变量优先，显式留空会禁用代理。横幅只显示开关状态，不显示代理地址或凭据。启动后通过 RPC 修改的设置请在 AriaNg 中查看。

新安装使用下表的默认值。已有用户可对照 [aria2.conf.default](../root/aria2/conf/aria2.conf.default) 修改 `/config/aria2.conf` 的对应行，重启容器后生效。修改分片大小前建议先完成已有的 HTTP 任务，以免旧控制文件与新分片长度不兼容。

| 功能 | 新安装默认值 | 使用说明 |
| --- | --- | --- |
| BT 文件选择 | `bt-remove-unselected-file-immediately=true`，`bt-remove-unselected-file=false` | 在 AriaNg 中取消勾选多文件种子或已获取元数据的磁力任务中的文件，核心立即清理本次进程为该任务新建的未完成文件。已完成、预先存在或重启前创建的文件保留。重新勾选会补下缺失数据。 |
| 并发 | `max-concurrent-downloads=10`，`split=32`，`max-connection-per-server=32` | 最多同时运行 10 个任务。单任务最多 32 路连接，实际连接数受文件大小和服务器 Range 支持影响。 |
| 分片 | `min-split-size=1M`，`piece-length=256K` | 两项最低支持 1K。小分片会增加内存开销。BT 使用种子指定的分片长度。 |
| HTTP 重试 | `max-tries=10`，`retry-wait=10`，四个 `retry-on-*` 开关均开启 | 400、403、406、429 等响应触发延迟重试，含首次请求最多尝试 10 次。若希望永久拒绝尽快失败，关闭对应开关并关闭 `retry-on-unknown`。 |
| HTTP 请求头 | `http-want-digest=false` | 默认不主动发送 Want-Digest。 |

**下载和做种期间请保留同级的 `<任务名>.aria2.parts/`。** 其中的共享分片用于续传、校验和做种。默认停止策略 `rmaria` 保留这些分片。完成（做种结束）或暂停整理时，无论移动是否成功，都会清理原处的 `.aria2` 和匹配分片，并按配置处理种子。若 `completed` 和 `move-failed` 均无法接收任务，剩余下载内容留在原处，已过滤删除的文件不会恢复。回收或删除任务时，程序只处理与当前种子匹配的分片。目标重名或移动失败时，原分片会保留并记录警告。即时清理的文件保护范围仅限核心的取消勾选操作，用户开启的内容过滤和删除任务仍按 `setting.conf` 执行。

开发版配合 [AriaNg 2.3.0](https://github.com/SuperNG6/AriaNg/releases/tag/2.3.0) 或更新版本，可在「BitTorrent 设置」中为新任务选择保留文件、完成后删除或取消选择时立即清理。小文件过滤沿用任务的清理模式。全局变更只影响之后创建的任务。新建任务时也可以单独填写 Tracker 代理地址。HTTP 设置支持超过 16 路连接、`256K` 分片和扩展重试。

## Tracker 代理

代理环境变量只覆盖本次运行，不写回配置文件。

将下面的地址换成容器能访问的 SOCKS5 地址，按下例添加到 Compose 服务中并重建容器。也可以在 `/config/aria2.conf` 中配置 `bt-tracker-proxy`。需要认证时，在配置文件中同时设置 `bt-tracker-proxy-user` 和 `bt-tracker-proxy-passwd`，不要把凭据写入 URL。切换代理时同时核对原有凭据。

```yaml
environment:
  BT_TRACKER_PROXY: socks5://192.168.1.1:7890
  BT_TRACKER_PROXY_REMOTE_DNS: "true"
  BT_TRACKER_PROXY_UDP: "true"
```

未指定地址时默认直连。设置后 HTTP(S) 和 UDP Tracker 走专用代理，失败不会自动回退直连。UDP 需要代理支持 UDP ASSOCIATE。Peer 仍可看到你的出口 IP。DHT、PEX、普通下载及 `UT`、`RUT` 获取列表的 curl 请求不受此设置影响。已有任务不支持热切换代理，建议在添加任务前配置。

## 群晖权限

通过 SSH 登录群晖，执行 `id 用户名`，将输出中的 uid 和 gid 分别填入 `PUID` 和 `PGID`。在 DSM 中为这个用户授予配置目录和下载目录的读写权限。

[查看权限设置示例](https://cdn.jsdelivr.net/gh/SuperNG6/pic@master/uPic/r4dsfV.jpg) · [NAS 使用 SSD 作临时下载盘](https://sleele.com/2021/09/04/nas-ssd-aria2-qbittorrent/)

## 本地构建

`./build.sh [standard|a2b|all] [s6v2|s6v3|all]` 默认构建 `standard` 的 v2 镜像。第二个参数优先于环境变量 `S6_VERSION`。本地脚本只生成最新标签，开发版标签由 dev 发布工作流生成。

```bash
./build.sh all                # v2 的两个变体
./build.sh a2b s6v3          # 仅构建 a2b-latest-s6v3
./build.sh all all            # 四个镜像
docker build --build-arg S6_VERSION=s6v3 -t superng6/aria2:latest-s6v3 .
```

更多信息见[开发说明](DEVELOPMENT_SPEC.md)和[测试指南](../tests/README.md)。
