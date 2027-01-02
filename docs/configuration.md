# Docker Aria2 配置指南

[返回快速开始](../README.md#快速开始) · [镜像与升级](#镜像与升级) · [环境变量](#环境变量) · [文件整理与回收站](#文件整理与回收站) · [下载核心](#下载核心) · [Tracker 代理](#tracker-代理) · [群晖权限](#群晖权限)

本文介绍 `dev` 开发版。稳定版从 `master` 发布，功能与默认值可能不同。下文的容器路径 `/config` 和 `/downloads` 分别对应快速开始中的 `./config` 和 `./downloads`。

## 镜像与升级

[Docker Hub](https://hub.docker.com/r/superng6/aria2) 的 `superng6/aria2` 和 GHCR 的 `ghcr.io/superng6/aria2` 共用以下标签，支持 x86-64、ARM64 和 ARMv7。

| 变体 | 开发版 | 稳定版 |
| --- | --- | --- |
| 标准版 | `dev-webui` | `latest` |
| 含 aria2b | `dev-aria2b` | `a2b-latest` |

默认使用 s6-overlay v2。使用 v3 时在标签末尾加 `-s6v3`，例如 `dev-webui-s6v3`。稳定版也可用 UTC 发布日期替代 `latest`，格式为 `YY-MM-DD`。

内置 WebUI 允许浏览器缓存 AriaNg，重新请求页面时会向 NAS 校验文件是否更新。首次升级后若仍显示旧版，请手动刷新一次，无需清除站点数据或重新配置 RPC。

### 复用已有配置

先备份 `./config`，保留 `/config` 和 `/downloads` 的挂载位置。使用仓库发布的镜像时，在 Compose 文件所在目录执行以下命令。本地构建的镜像按[本地构建](#本地构建)更新。

```bash
docker compose pull
docker compose up -d
docker compose logs aria2
```

| 文件 | 重启或更换镜像时的行为 |
| --- | --- |
| `/config/aria2.conf` | 首次复制模板。已有文件只更新[受管选项](#环境变量)，不会自动改用新版的并发和重试值。升级方法见[下载核心](#下载核心)。 |
| `/config/setting.conf` | 用新版模板合并七个已知选项。保留已填的非空值，补齐默认值，旧注释和未知键不保留。 |
| `/config/文件过滤.conf` | 只在缺失时复制模板。已有规则保留。 |
| `/config/aria2.session`、`/config/dht.dat` | 缺失时创建。保留旧卷以继续使用会话和 DHT 数据。 |

启动横幅显示配置和密钥状态。请在 AriaNg 中确认 RPC 已连接，再检查原有任务与下载目录。

### 迁移自定义脚本

`/aria2/scripts/` 下的 `start.sh`、`completed.sh`、`pause.sh` 和 `stop.sh` 都是指向 `/usr/local/bin/aria2-helper` 的符号链接。由 aria2c 直接执行。自定义脚本不能再用 `bash` 或 `source` 加载这些入口。旧版 `/aria2/scripts/lib/*.sh` 已移除，运行镜像不再额外安装 jq 或 GNU findutils。

手动更新 Tracker 时，在容器内执行 `aria2-helper tracker rpc` 可更新当前进程，执行 `aria2-helper tracker file` 可写入 `/config/aria2.conf` 供下次启动使用。所有来源均失败时保留原列表。

### aria2b

`dev-aria2b` 和 `dev-aria2b-s6v3` 使用 [Rust 版 aria2b](https://github.com/SuperNG6/aria2b/tree/rust)，通过 RPC 识别 BT 客户端，用 iptables 和 ipset 封禁符合规则的 Peer。升级后可执行 `docker exec aria2 aria2b --version` 核对版本。开发版不再安装 Node.js，依赖 `node` 的自定义脚本需自行提供运行环境。

使用 `dev-aria2b` 或 `a2b-latest` 时，为服务添加 `cap_add: [NET_ADMIN]`，并在现有 `volumes` 中追加 `/lib/modules:/lib/modules:ro`。原有的 `ab-` 参数继续写在 `/config/aria2.conf`。

**默认关闭定时重启**。aria2b 在 RPC 或防火墙暂时不可用时自动重试，进程退出后由 s6 重新启动。旧 Compose 中的 `CRA2B=2h` 仍会每两小时重启一次。要使用新默认值，请删除该行或改为 `CRA2B=false`，再执行 `docker compose up -d` 重建容器。

仓库的 [docker-compose.yml](../docker-compose.yml) 是开发版 aria2b（`dev-aria2b`）的 **host 网络**示例。它直接使用主机端口，封禁规则也会作用于主机的 INPUT 链。部署前请更换公开密钥、核对目录权限，并限制对管理端口的访问。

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
| `SECRET` | `yourtoken` | RPC 密钥，务必替换。显式传空值时沿用 `aria2.conf` 中的 `rpc-secret`。两者均为空时不要求密钥 |
| `PORT` / `BTPORT` | `6800` / `32516` | RPC 和 BT/DHT 监听端口 |
| `WEBUI` / `WEBUI_PORT` | `true` / `8080` | 启用 AriaNg 及其监听端口 |
| `CACHE` / `FA` | `128M` / `falloc` | 磁盘缓存和预分配方式，后者也支持 `none`、`trunc`、`prealloc` |
| `QUIET` | `true` | 调试时设为 `false` 查看 aria2c 输出 |
| `SMD` | `true` | 将磁力链接的元数据保存为种子。关闭后仍按 `handle-torrent` 处理已有种子 |
| `BT_MIN_FILE_SIZE` | 沿用配置，缺省 `0` | 新 BT 任务的[小文件过滤阈值](#bt-小文件过滤)，如 `100MB`，设为 `0` 关闭服务端默认过滤 |
| `UT` / `RUT` | 均为 `true` | 启动时更新 Tracker 列表并写入配置 / 每天 05:00 经 RPC 更新 |
| `CTU` | 未设置 | 自定义 Tracker 列表地址，多个 URL 用英文逗号分隔 |
| `BT_TRACKER_PROXY` | 沿用配置 | [专用 SOCKS5 地址](#tracker-代理)，显式留空禁用 |
| `BT_TRACKER_PROXY_REMOTE_DNS` / `BT_TRACKER_PROXY_UDP` | 均为 `true` | 由代理解析域名 / 代理 UDP Tracker，后者关闭时 UDP Tracker 直连 |
| `A2B` | a2b 版为 `true` | 启用 aria2b，仅 a2b 版可用 |
| `A2B_DISABLE_LOG` | `false` | 设为 `true` 关闭 aria2b 日志 |
| `CRA2B` | `false` | 默认关闭定时重启。可设为 `1h` 至 `24h`，例如 `2h` |

每次启动会修复 `on-download-start`、`on-download-complete`、`on-download-pause` 和 `on-download-stop`，并按环境变量写入 `rpc-listen-port`、`dht-listen-port`、`listen-port`、`bt-save-metadata` 和 `file-allocation`。只有 `UT=true` 且列表获取成功时才更新 `bt-tracker`。

**RPC 密钥**取决于容器实际收到的 `SECRET`。不传变量时镜像使用公开默认值 `yourtoken`，请主动设置随机密钥。在 Compose 中显式设置 `SECRET: ""` 时，aria2c 沿用旧卷中的 `rpc-secret`。事件 hook、Tracker 和 aria2b 自动使用相同密钥，请在 AriaNg 中也填入该值。若文件中也没有密钥，RPC 将不要求鉴权。修改 Compose 后请重新创建容器，修改配置文件后请重启容器。

### RPC 加密

默认关闭 TLS。`rpc-secure=true`、`rpc-secure` 和 `rpc-secure=` 均会启用 TLS。先将证书和私钥放入 `/config/ssl/`，再在 `/config/aria2.conf` 中取消 `rpc-secure`、`rpc-certificate` 和 `rpc-private-key` 的注释，核对路径后重启容器。证书缺失可能导致启动失败。AriaNg 的 RPC 协议也要切换为 HTTPS 或 WSS。

## 文件整理与回收站

编辑 [`/config/setting.conf`](../root/aria2/conf/setting.conf)，每行写一个 `key=value`，不加空格或引号。请使用 UTF-8 保存，支持 CRLF。下一次事件自动读取，暂停等待结束时还会重读。这七项只从文件读取。

**第一个可选值是默认值。** 缺键、空值或拼写错误都只影响这一项。拼错的非空值会保留在文件中，横幅和事件日志提示实际采用的值。例如 `move-task=flase` 按 `move-task=false` 处理，内容留在原处，不执行过滤，照常清理 `.aria2` 和本任务匹配的分片。

**去重默认开启。** 若要关闭，必须准确写成 `remove-repeat-task=false`。拼错时仍会清理与完成目录同名的新任务。已知键重复或值含内嵌 CR、NUL 时，升级保留原文件，事件停止处理。修正后下次事件重新读取。

| 默认设置 | 其他可选值 | 作用 |
| --- | --- | --- |
| `remove-task=rmaria` | `recycle`、`delete` | 默认保留下载内容和共享分片，清理 `.aria2`。`recycle` 移入 `/downloads/recycle`，`delete` 永久删除内容。种子另按 `handle-torrent` 处理。 |
| `move-task=false` | `true`、`dmof` | `true` 按原目录结构移入 `/downloads/completed`。`dmof` 跳过下载目录为 `/downloads` 且文件数为 1 的任务，包括自带文件夹的单文件 BT。 |
| `content-filter=false` | `true` | 需要移动时按[过滤规则](#文件筛选)清理文件。 |
| `delete-empty-dir=true` | `false` | 启用内容过滤后，清理任务内的空目录。 |
| `handle-torrent=backup-rename` | `retain`、`delete`、`backup`、`rename` | 默认按任务名备份到 `/config/backup-torrent`。其他选项依次为原地保留、删除、按原名备份、原地重命名。只处理已有的 `<infoHash>.torrent`，不处理 RPC 上传的种子。 |
| `remove-repeat-task=true` | `false` | 若完成目录中已有同名文件夹，清理新任务文件并尝试取消新任务。自带目录的单文件 BT 也参与检测。 |
| `move-paused-task=false` | `true` | 暂停 30 秒后仍未恢复就按完成任务整理，即使 `move-task=false` 也会移动。成功移入 completed 并写入历史后，任务从暂停列表移出。文件可能不完整。即使移动失败也会清理控制文件和匹配分片，原路径可能无法续传。 |

回收站内重名时在原名后加时间戳，文件名过长时改用任务 GID。若 GID 已被占用，再追加 `-1`、`-2` 等序号。实际保存路径见 `/config/logs/recycle.log`。

**`remove-task` 只在删除正在下载的任务时生效。** 删除已暂停任务、移除已完成或已停止的记录都不会触发文件处理。遇到下载错误时也保留文件。主文件确实无法回收时会尝试永久删除。分片冲突只保留原分片并告警，不影响已回收的主文件。

完成后移动和暂停整理都可能覆盖目标同名文件。主目标无法接收时尝试 `/downloads/move-failed`，该目录是软链接时不会写入。可按[日志分类](LOGGING_PRD.md#3-去哪里查)查找实际落点。

### 文件筛选

- **下载前**，新建种子或磁力任务时可以按大小[筛选 BT 文件](#bt-小文件过滤)，也可以在任务列表展开目录逐个勾选。
- **下载后**，先编辑 [`/config/文件过滤.conf`](../root/aria2/conf/文件过滤.conf)，再开启 `move-task=true` 和 `content-filter=true`。例如 `exclude-file=html|url|lnk` 会删除对应扩展名的文件。还可按大小、关键词或正则筛选。

需要移动且源目录实际包含多个文件时，先按原路径过滤，再检查目标盘空间并移动剩余内容。扩展名和关键词忽略大小写，关键词只匹配文件名。POSIX 扩展正则匹配移动前的完整路径。`min-size` 按实际字节数比较，无单位按 512 字节块计算。无效大小只跳过该条规则，正则错误或遍历失败会跳过整次过滤。如果同一规则（包括 `min-size`）填写了多个非空值，或规则会删光任务文件，本次过滤和空目录清理都会跳过。暂停后移动也会触发过滤。

## 下载核心

镜像使用 [SuperNG6/aria2](https://github.com/SuperNG6/aria2/releases/latest) 的 Linux 静态版。启动日志显示实际发布标签、架构、提交、BT 即时清理和 Tracker 代理状态。查看容器中 `/aria2/build-info.json` 可核对依赖版本及二进制 SHA-256。

启动时可用 `docker compose logs aria2` 查找 `bt-remove-unselected-file-immediately=true` 和 `bt-tracker-proxy: [启用]`。未启用代理时显示 `bt-tracker-proxy: [禁用]`。横幅读取已有的 `/config/aria2.conf`，首次启动读取默认模板。两项均支持等号两侧的空格、制表符和 Windows 换行，同一项重复时以最后一条未注释的设置为准。`BT_TRACKER_PROXY` 环境变量优先，显式留空会禁用代理。横幅只显示开关状态，不显示代理地址或凭据。启动后通过 RPC 修改的设置请在 AriaNg 中查看。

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

### BT 小文件过滤

想默认跳过小于 100 MB 的文件，可以在[示例 Compose](../docker-compose.yml) 的 `environment` 下取消 `- BT_MIN_FILE_SIZE=100MB` 这一行的注释，重建容器后查看启动横幅中的 `bt-min-file-size=100MB`。也可以在 `/config/aria2.conf` 写入 `bt-min-file-size=100MB` 后重启。标准版和 aria2b 版用法相同。

- **优先级**。AriaNg 开启小文件过滤时提交的任务阈值优先。关闭页面上的过滤开关后，新任务沿用服务端默认值。环境变量只覆盖本次启动，不写回文件。移除变量后恢复文件值，旧卷缺键和新模板均默认 `0`。要关闭默认过滤可显式设置 `BT_MIN_FILE_SIZE=0`。
- **填写规则**。用非负整数加大写 `MB` 后缀，1 MB 按 1048576 字节计算。`0` 和 `0MB` 都关闭过滤。留空或填写 `100`、`100M`、`100mb`、`1.5MB` 等无效值会阻止 aria2c 启动。请按日志修正环境变量或配置行。即使设置了环境变量，也要修正文件中的错误行。
- **选择结果**。aria2c 取得 BT 内容列表后筛选一次。等于阈值的文件保留，单文件或全部低于阈值时照常下载。已有 `select-file` 的任务沿用原选择，手动勾回小文件后不会反复排除。已在下载的任务需另在 AriaNg 中预览并确认，筛选只会缩小当前选择。跨文件的共享分片可能包含相邻文件的字节，清理仍取决于任务原有的两个 BT 清理选项。移动时的 `content-filter` 独立生效。
- **重启与旧卷**。在配套核心上，更改默认阈值不会重新筛选已保存的任务。使用模板的 `/config/aria2.session` 读写路径时，带 GID 且没有阈值的旧记录保留原选择。选择「稍后下载」后已手动启动的磁力任务，命中本地元数据缓存时也会继续下载。仍暂停的任务保持暂停。
- **关闭浏览器**。使用配套的新版 AriaNg 和核心时，等页面确认任务提交成功就可以关闭浏览器。aria2c 会继续处理本地种子、磁力链接和远程种子。选择「稍后下载」时，内容任务筛选后仍暂停。提交前关闭页面、取不到元数据或没有可用 Peer 时不能保证下载。
- **版本要求**。新版 AriaNg 通过当前 RPC 的 `aria2.getVersion` 返回的 `enabledFeatures` 中是否有 `BitTorrent File Filter` 判断支持情况。也可运行 `docker exec aria2 aria2c --version` 检查该标识。`aria2.getGlobalOption` 中的 `bt-min-file-size` 只表示当前默认值。新界面连接缺少标识的旧核心时沿用浏览器流程，旧界面启用自动筛选时也仍需保持页面打开，直至筛选完成。旧镜像不会因设置环境变量而获得新能力。使用新镜像前请核对[发布依赖](DEVELOPMENT_SPEC.md#2-构建产物与依赖)。

## 下载历史

配套核心与 AriaNg 新增下载历史，默认使用配置卷中的 `/config/download-history.db`，无需额外服务或保持浏览器开启。旧配置缺少键时，Rust helper 仅添加本次启动参数，不修改原文件。可在 `/config/aria2.conf` 使用 `download-history-db=` 关闭，或指定其他可写路径；`download-history-max-results=10000` 默认保留最近一万条任务，0 禁用自动按数量淘汰。重启后生效。

- 下载历史独立于当前任务及内存中的已停止列表；仍在做种的任务留在活动列表，任务结束时保存历史。
- 开启 `move-paused-task=true` 后，成功移入 `/downloads/completed` 的暂停任务会归入「已完成」，列表和详情标注「暂停后移动」。移动时尚未下载完的任务显示橙色「手动移动（未完成）」，请核对实际下载量。已下载完再暂停做种的任务仍显示绿色「已完成」。普通暂停、已在目标目录、移动失败或回退到 `/downloads/move-failed` 都不会归档。升级前已移动的任务不会自动补录。
- 30 秒内可以恢复下载。使用配套历史功能时，通过 RPC 更改输出路径会取消本轮整理，脚本不会按旧文件名移动。整理开始后，单独恢复或修改该任务会提示文件正在移动，全部恢复会跳过该任务。
- 如果刚归档就断电，旧会话可能仍有一条同名暂停任务。先核对已完成目录及下载历史，确认无须续传后再移除多余的暂停项。
- 关闭历史或历史写入失败时，已移走的文件保留在目标目录，任务仍在暂停列表。遇到归档告警，请先核对下载历史、暂停列表及 `/config/logs/move.log` 中的实际落点，直接恢复可能会重新下载。
- AriaNg 按日期分页显示真实历史与最终文件选择；删除历史不触碰下载内容、任务或控制文件。
- 原保存目录不代表移动后的文件位置。历史数据库应随 /config 进行备份。若存储不可用，核心报告历史不可用，不改变下载结果。
- 升级顺序：具有 SQLite 历史选项的核心、支持历史接口的 AriaNg，然后构建 Docker 镜像。降级到旧核心且使用自定义新配置时，应删除/注释这两个新配置键；不删除历史数据库。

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

请在仓库根目录使用支持 BuildKit 的 Docker。编译工具链随构建镜像提供，宿主无需另装 Rust。可指定独立的镜像名，避免替换本机已有的发布标签。

```bash
IMAGE=local/aria2 ./build.sh standard
```

将[快速开始](../README.md#快速开始)的 `image` 改为 `local/aria2:latest`，在 Compose 文件所在目录执行 `docker compose up -d --pull never`。使用独立目录试用时，不要让两个容器共用正在写入的下载目录和配置卷。源码变化后，重新构建并再执行该启动命令。

`./build.sh [standard|a2b|all] [s6v2|s6v3|all]` 默认构建 `standard` 的 v2 镜像。第二个参数优先于环境变量 `S6_VERSION`。本地脚本只生成最新标签，开发版标签由 `dev` 发布工作流生成。以下示例省略了 `IMAGE`，默认镜像名为 `superng6/aria2`。

```bash
./build.sh all                # v2 的两个变体
./build.sh a2b s6v3          # 仅构建 a2b-latest-s6v3
./build.sh all all            # 四个镜像
docker build --build-arg S6_VERSION=s6v3 -t superng6/aria2:latest-s6v3 .
```

更多信息见[开发说明](DEVELOPMENT_SPEC.md)和[测试指南](../tests/README.md)。
