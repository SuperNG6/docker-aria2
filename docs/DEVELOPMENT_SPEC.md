# docker-aria2 开发 Spec（当前实现）

> 本文记录代码装配、运行契约和验证方式；用户可见行为见 [PRD](PRD.md)。改动前以目标代码和对应测试核实本文件。本文不定义未来版本计划。

## 1. 系统边界与源码位置

仓库负责装配 aria2c、AriaNg 与可选 aria2b，并实现启动配置、tracker 更新和 aria2 事件后处理。下载协议、BT 算法及 RPC 服务来自 aria2c；WebUI 页面来自 AriaNg；客户端识别与封禁来自 aria2b。

| 位置 | 职责 |
| --- | --- |
| [`Dockerfile`](../Dockerfile)、[`build.sh`](../build.sh) | 变体构建、上游制品和本地镜像标签 |
| [`root/etc/cont-init.d/`](../root/etc/cont-init.d) | 启动横幅、配置初始化、cron 与权限 |
| [`root/etc/services.d/`](../root/etc/services.d) | s6 监管 aria2c、WebUI 和可选 aria2b |
| [`root/aria2/conf/`](../root/aria2/conf) | 首次启动的 aria2、行为、过滤及 cron 模板 |
| [`src/`](../src) | Rust 入口、初始化、配置、RPC、事件、存储、分片、过滤、日志与 Tracker，见 [开发规范](RUST_DEVELOPMENT.md) 和 [设计](RUST_DESIGN.md) |
| [`tests/`](../tests) | Rust 入口测试、Shell 静态检查、真实容器场景及变异验证 |

## 2. 构建产物与依赖

Dockerfile 的全局构建参数 `S6_VERSION` 同时选择下载核心的 `builder` 阶段和最终运行阶段的基础镜像。两版共用 `ALPINE_VERSION`（默认 `3.25.1`），`s6v2` 使用 `superng6/alpine:${ALPINE_VERSION}`，`s6v3` 使用 `superng6/alpine:${ALPINE_VERSION}-s6v3`。v3 通过兼容层复用 `cont-init.d` 和 `services.d`。`./build.sh all all` 在本机构建两种版本的全部变体，`all` 仅供脚本展开。仓库没有固定基础镜像 digest，也未在 Dockerfile 中安装 `bash`、`curl`、`wget` 或 s6：构建与启动依赖基础镜像提供这些命令、`/init`、`with-contenv`、`s6-setuidgid`、`s6-svc` 和 `abc` 用户。Rust 通过系统调用读取设备号，跨盘移动使用 `du -sb`、`df --output=avail -B1` 和 GNU mv。另用系统的 `curl`、`chown` 和 `crond`。Dockerfile 默认 `PUID=1026`、`PGID=100`；`40-config` 将 `/config`、`/www`、`/downloads` 递归授权给 `abc`。基础镜像的具体包版本和预设 UID/GID 不由本仓库锁定。

独立的 helper 阶段使用 `rust:1.100.1-trixie`，在构建机上用 rust-lld 和 musl 交叉编译，目标平台由 BuildKit 提供。运行镜像只从这个阶段复制静态程序到 `/usr/local/bin/aria2-helper`。测试专用的 `contract-build` 编译测试程序，在目标的 `debug` 目录树中查找可执行文件，由 `contracts` 阶段导出为 `/contracts`。

builder 从最新 release 下载 SuperNG6/aria2 静态 aria2c 和 AriaNg AllInOne，使用基础镜像自带的 BusyBox unzip 提取 `index.html`。核心从同一发布标签下载目标压缩包与 SHA256SUMS，校验通过后检查即时清理、Tracker 代理及增强重试选项。镜像保留 `/aria2/core.version` 和 `/aria2/build-info.json`，CI 核对可执行文件摘要及 CA 证书。最终镜像只额外安装通用依赖 `darkhttpd`。测试工具和 Rust 编译器不复制进运行镜像。

暂停归档需要先发布配套核心和 AriaNg，再构建镜像。构建时核对核心 `--help=#all` 中的 `aria2.archivePausedDownload` 和 AllInOne 中的 `incompleteManualMove`，避免只更新 helper 而缺少归档能力或界面标识。

**BT 小文件过滤的发布顺序**。三个项目的开发分支、接口和测试结果见 [联调交接记录](https://github.com/SuperNG6/aria2/blob/9a347b71ff403e948376b2f643dc34c8380fcd0b/doc/bt-file-filter-handoff.md)。先发布带有 `BitTorrent File Filter` 标识与 `--bt-min-file-size` 选项的 SuperNG6/aria2 Linux 静态包及校验文件，再发布支持该能力的 SuperNG6/AriaNg AllInOne。确认两个仓库的 `releases/latest` 均已指向相应版本，最后重新构建并验证 Docker 开发版。Dockerfile 检查核心 `--version` 的标识、`--help=#all` 的选项及 AllInOne 的 `index.html` 中的这两项。实际 RPC 能力由 `aria2.getVersion` 的 `enabledFeatures` 标识确认，`aria2.getGlobalOption` 用于读取默认阈值。构建不会读取本地其他仓库源码，现有镜像标签也不会随源码自动更新。

`VARIANT=a2b` 额外安装 `iptables`、`iptables-legacy` 和 `ipset`。按 `TARGETARCH`、`TARGETVARIANT` 从 SuperNG6/aria2b 最新发布下载 Rust 静态程序 `aria2b-linux-{amd64,arm64,armv7}`，其他平台构建失败。用同一标签的 `SHA256SUMS` 校验程序、`LICENSE` 和 `licenses.tar.gz`，许可文件放在 `/usr/share/licenses/aria2b/`。核对 `aria2b --version` 后将版本写入 `/aria2/build-date`。`standard` 不下载这些文件并删除 aria2b 服务目录。`A2B_DEFAULT` 与变体配套，供运行时默认开关使用。仓库的 Compose 示例和 CI 为 a2b 提供 `NET_ADMIN`，并在可用时只读挂载 `/lib/modules`。

builder 在目标架构环境运行，按 `uname -m` 选择 aria2c 资产。映射为 `x86_64 → amd64`、`aarch64 → arm64`、`armv7l → armv7`、`i386/i686 → i386`。仅前三种进入 CI 和发布矩阵。i386 仅保留标准版构建映射。未知架构构建失败。本地使用 `./build.sh [standard|a2b|all] [s6v2|s6v3|all]` 同时设置 `VARIANT` 与 `A2B_DEFAULT`。默认 `--no-cache`，使最新上游 release 在重建时重新下载。

## 3. 启动顺序与服务监管

项目使用基础镜像的 s6 初始化机制；仓库内编号脚本依序运行，基础镜像自身的初始化逻辑不在本仓库维护。项目脚本顺序为：

```text
11-version  展示本次启动配置；不把横幅当健康检查
20-config   创建 /config 与 /downloads 子目录，复制或合并模板
30-config   覆盖 aria2 配置、可选更新 tracker、写 cron、启动 crond
40-config   授权 abc
90 / 99     保留的自定义初始化钩子
services.d  由 s6 监管 aria2c、webui、aria2b
```

[`services.d/aria2/run`](../root/etc/services.d/aria2/run) 用 `s6-setuidgid abc` 启动 aria2c，传入配置文件、磁盘缓存、静默开关和非空 RPC secret。[`webui/run`](../root/etc/services.d/webui/run) 以前台 darkhttpd 服务 `/www`，访问日志写 `/dev/null`。可选服务关闭时执行 `s6-svc -d .`，避免退出后重启循环。这些入口只负责将环境交给 Rust 程序。Rust 用 exec 交接服务进程。四个事件入口由镜像构建时创建的符号链接提供，继承 aria2c 的运行身份和环境。

[`aria2b/run`](../root/etc/services.d/aria2b/run) 通过 helper 传入 `-c /config/aria2.conf` 和 `-u` 本地 RPC 地址。helper 结合 `PORT` 与最后一项 `rpc-secure` 选择地址，兼容 `true`、省略值或空值启用 HTTPS。启动时从子进程环境移除 `SECRET`，只有非空密钥才通过 `ARIA2B_RPC_SECRET` 传递，否则由 aria2b 读取文件密钥。aria2b 自行重试 RPC 并检查防火墙，s6 负责进程退出后的重启。

## 4. 配置与数据契约

| 路径 | 所有权与更新规则 |
| --- | --- |
| `/config/aria2.conf` | 首次复制模板。启动时 [init.rs](../src/init.rs) 修复事件入口、RPC 和 BT 端口、`bt-save-metadata`、`file-allocation`。只更新受管键，保留用户注释与其他设置。仅在 UT 启用且成功取得列表时更新 bt-tracker。 |
| `/config/setting.conf` | [config.rs](../src/config.rs) 在启动时升级并在每次事件重读。缺键、空值或无效值使用对应选项首值。重复的已知键、值中内嵌 CR 或 NUL 会中止操作。升级按新版模板保留已知键的非空原值，丢弃未知键和旧注释。两种配置的更新都使用同目录临时文件，写入并同步后原子替换。 |
| `/config/文件过滤.conf` | [filter.rs](../src/filter.rs) 在需要移动且启用了过滤时读取。支持 CRLF。 |
| `/config/aria2.session`、`/config/dht.dat` | aria2 会话与 DHT 数据。 |
| `/config/logs/`、`/config/backup-torrent/` | 文件操作日志与磁力元数据种子备份。 |
| `/downloads` | 原始任务；`completed`、`recycle` 为共享目录，`move-failed` 按需创建。 |

`setting.conf` 的七个 key 为 `remove-task=rmaria`、`move-task=false`、`content-filter=false`、`delete-empty-dir=true`、`handle-torrent=backup-rename`、`remove-repeat-task=true`、`move-paused-task=false`。`config.rs` 中的 `OPTIONS` 按可选值顺序定义默认值，宿主测试核对其与模板一致。无效值保留在配置文件里供修正，事件告警只说明键名和实际值。后台快照中的设置只包含七项生效值。环境变量不初始化或覆盖这些选项。

`FA` 仅接受 `falloc`、`trunc`、`prealloc`、`none`，其他值回退 `falloc`。非空 `SECRET`、`CACHE`、`QUIET` 由 aria2c 命令行传入。`SECRET` 为空时，启动横幅、aria2b、事件 hook 和 Tracker RPC 均沿用 `aria2.conf` 的 `rpc-secret`，不改写旧密钥。

`11-version` 从已有 aria2.conf 或首次安装模板读取即时清理和代理开关，代理地址仅显示启用状态。两个开关读取时忽略键值两端空白，重复项取最后一条，布尔键省略值视为启用。服务入口将 `BT_TRACKER_PROXY`、`BT_TRACKER_PROXY_REMOTE_DNS`、`BT_TRACKER_PROXY_UDP` 作为命令行覆盖传给 aria2c，不改配置文件。地址显式为空时停用专用代理，布尔值为空时继承配置。用户名与密码保留在配置文件内。默认值及升级方法见 [下载核心](configuration.md#下载核心)。

`11-version` 显示 `BT_MIN_FILE_SIZE` 或文件中最后的 `bt-min-file-size`，旧卷缺键按 0 显示。仅显式设置环境变量时才向 aria2c 传入 `--bt-min-file-size=100MB` 这样的参数，`0MB` 等同于 `0`。不写回配置。横幅和命令行共用简单的格式检查，防止输出误填的凭据或传入换行符。完整配置和数值范围由核心校验。

## 5. 下载事件处理

[main.rs](../src/main.rs) 根据入口文件名分发四类事件。[events.rs](../src/events.rs) 接收 GID、文件数、首个文件路径，跳过零文件或无路径的磁力元数据阶段。配置、RPC 或路径校验失败时不处理任务。后台子进程通过私有管道接收下载目录、infoHash、暂停标识和配置快照，文件路径使用原始 OS 参数，快照不传令牌或完整 RPC 响应。入口恢复 SIGCHLD 的默认处置以获取真实的命令退出状态。

[rpc.rs](../src/rpc.rs) 用 serde_json 生成请求，通过 curl 的 stdin 发送。先试本地 HTTP，失败再尝试允许自签证书的本地 HTTPS。连接超时 5 秒，单次请求最多 15 秒。tellStatus 只查询 dir、status、infoHash 和 pauseId。非 BT 任务允许无哈希。

[task.rs](../src/task.rs) 按路径组件规范化。单文件 HTTP 和根目录单文件 BT 只操作首个文件，多文件和带子目录的 BT 取首层目录。拒绝下载根、越界路径及三个共享目录本身，任务目录和目标目录经过软链接时中止。此检查无法完全消除并发更换目录的风险。

| 入口 | 执行顺序 |
| --- | --- |
| start.sh | 仅目录任务参与去重。启用去重且发现对应已完成目录时，处理种子、删除重复源，等待三秒后调用 remove。RPC 移除失败单独告警。 |
| completed.sh | 做种结束后先派发独立 worker，再由前台处理种子。禁用移动、移动值拼错、dmof 命中或已在目标内时，跳过过滤与移动，就地清理控制文件和本任务有效分片。 |
| pause.sh | 开关开启时先比对核心派发的 `ARIA2_PAUSE_ID` 和首次 RPC 返回的 pauseId。worker 等待 30 秒并重读配置，再按 GID 加锁、检查源并复核暂停状态、pauseId、下载目录和 infoHash。强制启用同一整理流程，无论移动结果如何，均按设置处理种子。仅实际移入 completed 时调用 `aria2.archivePausedDownload(gid,pauseId)`，核心在同一次暂停且历史提交成功后移出队列。未提供 pauseId 时沿用只移动文件的行为，不调用 remove。 |
| stop.sh | error 状态不处理。源已消失时处理残留控制文件。源存在时 rmaria 只清理控制文件，recycle 回收，delete 永久删除。拼错策略时按 rmaria 处理。源存在时三个策略都按 handle-torrent 处理种子。 |

启动 aria2c 时，helper 将现有锁路径前缀 `/tmp/aria2-pause-` 作为内部环境变量 `ARIA2_PAUSE_LOCK_PREFIX` 传入。暂停整理持有排他锁至移动、清理和归档结束。Linux 核心通过非阻塞共享锁检查该 GID，整理中拒绝单项恢复和修改任务选项，全部恢复跳过忙碌项。锁文件即使还在，进程退出后也不再持锁。等待期间修改 `out`、`dir` 或 `index-out` 的值会让本轮暂停标识失效，避免旧路径文件以新名称归档。

### 5.1 过滤、移动与回收

需要移动时，先在源目录按 POSIX ERE、关键词、扩展名、实际字节数过滤。预检只遍历一次，候选按路径计一次。少于两个真实文件、扫描或正则失败、全部命中时不删文件或空目录。单个 min-size 无效时只忽略该条规则。非空的已知规则键重复时跳过整次过滤和空目录清理。删除前复核设备和 inode，跳过软链接，目录只用非递归删除。单个文件删除失败不阻断移动。

[storage.rs](../src/storage.rs) 对跨盘目标按过滤后的任务大小检查空间。主目标成功返回 Moved。主目标失败先记 ERROR，再尝试 `/downloads/move-failed`。在创建目录或写入前校验实际目标，拒绝向软链接目录移动。回退成功返回 Fallback 并记录实际落点。两次都失败返回 Failed，剩余内容留在原处，已执行的过滤不会撤销。

完成和确认暂停后的整理共用收尾逻辑，移动成功或失败均清理控制文件和匹配分片。只有移动成功后才逐级清理空父目录，止于任务下载目录。回收重名使用时间戳及序号。目标文件系统判定名称过长时改用 GID，若仍重名依次尝试 `<GID>-1`、`<GID>-2`。名称过长不触发永久删除，分片按最终名称搬运。仅主文件回收真正失败时沿用永久删除退路。

[bt.rs](../src/bt.rs) 处理磁力种子和本任务的有效分片。`SMD` 仅控制核心是否保存新种子，已有的 `<infoHash>.torrent` 仍按 `handle-torrent` 处理。仅处理普通文件，校验 40 位小写十六进制 infoHash、正整数索引和匹配的 aria2-parts/1 头。忽略其他任务和未知格式。分片冲突或失败保留原件并告警，不能触发回收退路。

### 5.2 事件日志

[log.rs](../src/log.rs) 统一时间戳、终端级别颜色、特殊字符转义和磁盘分类。新增持久化类型时同步更新 [日志系统 PRD](LOGGING_PRD.md) 和对应场景。日志写入失败不改变业务结果。

## 6. Tracker 与 cron

[tracker.rs](../src/tracker.rs) 优先尝试 jsDelivr，再尝试 cf.trackerslist.com。自定义 CTU 支持多个来源，合并成功结果并去重。失败的来源按非空地址的顺序从 1 开始编号告警，不打印 URL。每个源最多尝试两次，每次限时三秒。拒绝空列表、无效内容及截断传输。全部失败保留旧值。启动时直接更新受管配置，定时调用 `aria2-helper tracker rpc`，只有 changeGlobalOption 的结果为 OK 才算成功。

30-config 以 [基础周期任务](../root/aria2/conf/rpc-tracker0) 为底稿生成 root crontab。RUT 启用时每天 05:00 更新 Tracker。`CRA2B` 未设置或为 `false` 时不注册 aria2b 定时重启任务。仅在已安装且启用 aria2b 并显式指定间隔时注册。沿用原有间隔解析规则，提取的数字须为不带前导零的 1 至 24，否则回退到 2 小时。写完后启动 crond。

## 7. 验证与发布

本地检查见 [Rust 开发规范](RUST_DEVELOPMENT.md#按改动选择验证)，容器操作范围见 [AGENTS.md](../AGENTS.md#开发与验证)。[测试指南](../tests/README.md)列出本地场景、夹具和诊断方式。

| 工作流 | 触发与覆盖 |
| --- | --- |
| [Rust](../.github/workflows/Rust.yml) | PR 及指定分支的推送运行格式、Clippy、宿主测试和三平台 `helper` 构建。仅推送到 `rust` 时运行 12 组容器验证。amd64 跑完整场景，ARM64、ARMv7 各跑 `http`，验证下载和移动。此流程不发布镜像。 |
| [Shell Lint](../.github/workflows/Shell%20Lint.yml) | 相关文件变更时运行 `tests/lint.sh` 和 actionlint。前者执行 Bash 语法检查、ShellCheck、测试工具自检、预发布离线夹具与 `git diff --check`。 |
| [Build Image](../.github/workflows/Build%20Image.yml) | 仅从 `dev` 手动发布开发版。先按 digest 推送到 Docker Hub 和 GHCR，再按 digest 拉取并检查版本、核心摘要、RPC 与 WebUI。amd64 另验 s6 监管、a2b 就绪及完整行为。全部通过后按 s6 版本与变体合并 manifest，发布[四组开发版标签](configuration.md#镜像与升级)。12 组 smoke 先核对实际核心/UI/aria2b 版本及内容一致性；四组 manifest 合并后还需核对两个 registry 的三平台 digest。全部通过才创建 GitHub 预发布。 |

12 组来自 `s6v2` / `s6v3`、`standard` / `a2b`、`linux/amd64` / `linux/arm64` / `linux/arm/v7` 的组合。ARM 作业通过 QEMU 执行。

通过 Codex 发布时，按 [AGENTS.md](../AGENTS.md#发布开发版前由-codex-撰写-release) 先阅读变更，再通过 `workflow_dispatch` 的 `release_title` 和 `release_notes` 传入标题和 Markdown 正文。首次创建 Release 时，用户说明在前，实测组件版本和折叠的构建记录在后。直接手动运行时可省略输入，此时仅发布构建信息。

开发版 GitHub 预发布标签为 `dev-YYYYMMDD-r运行号`，日期取该次 Actions 运行创建的 UTC 日期，tag 指向该次构建源码提交，不标记为 Latest。发布说明记录真实上游版本、源码、运行链接和两仓可按摘要拉取的镜像引用；浮动 dev 标签不改名，稳定标签不参与。上游仍分别获取 latest，非锁定构建；检测到不同矩阵上游版或内容不一致则停止合并。两仓推送不是原子事务，部分合并已完成但其他组失败时不生成预发布。

同一运行重复执行须匹配现有 tag 及记录的制品摘要，不移动 tag、不覆盖 Release；发布失败但已创建的同 SHA tag 可供重试。镜像摘要可能随 registry 保留策略失效，不能承诺永久回退。历史比较仅在最近 100 条 Release 中选择可核实且属于当前提交祖先的较早 dev 预发布，不对旧正式版作错误比较。旧工作流已经启动的运行不会自动补上这个 Job。

## 8. 已评估的边界（审查时不要重复报告）

本节记录已被提出、评估过并有结论的边界，避免每次审查重新发现同一批“问题”。产品层面的取舍另见 [PRD §4](PRD.md)。只有当某次改动让其中一项变得真正有害，或“重新评估的条件”成立时才再次提出。

### 8.1 所有者确认的设计

| 行为 | 结论与理由 |
| --- | --- |
| BT 小文件过滤面向普通用户，只提供大写 MB 整数阈值和 0 关闭 | 复用配置读取和核心校验，避免维护第二套解析器。核心先解析配置文件，再应用命令行覆盖。即使设置了环境变量，文件中已有的错误行仍需修正。选文件由核心完成，helper 不轮询任务、不改选文件或改变清理策略。 |
| `40-config` 每次启动对 `/config`、`/www`、`/downloads` 执行 `chown -R` | 有意为之。 |
| `move-task=dmof` 跳过下载目录为 `/downloads` 且文件数为 1 的任务，包括自带文件夹的单文件种子 | 既定语义。 |
| `setting.conf` 每项的首个选项为默认值 | 缺失、留空或拼错时只回退该项。保持默认去重，`remove-repeat-task` 拼错仍按 `true` 执行。希望关闭时须显式填写 `false`。 |
| 回收站重名导致文件名过长 | 改用任务 GID，已有同名 GID 时加序号，避免因重名丢失新文件。 |
| `abc` 可遍历 `/downloads/completed` | 视为部署前提，不为缺少遍历权限单设回退分支。正常移动失败仍按 §5.1 处理。 |
| `crond` 由 `30-config` 直接启动，不是 s6 服务 | 保持现状。 |
| 显式传入空值 `-e PORT=` 会让 hook 的 RPC 地址失效 | 不处理；Dockerfile 已提供默认值。 |
| 跨盘 `mv` 进行中容器停止，会留下半份拷贝且不重试 | 接受的 `mv` 局限。 |
| 历史已提交、会话尚未保存时被强制终止，重启后同一 GID 可能同时出现在下载历史和暂停列表 | 历史库和会话文件独立保存。模板每秒保存一次会话，正常关闭会保存。已移动文件不受影响，不为此引入跨存储事务。 |
| 回收站移动因目标不可写等原因真正失败时转永久删除 | 接受的退路，由 `recycle-failure` 场景固定。重名不属于失败，见 §5。 |
| 完成后移动用 `mv -f`，同名文件会被覆盖；过滤只在移动流程中执行；`remove-repeat-task=true` 遇历史同名目录可能误判；`move-paused-task=true` 可能破坏原路径续传 | 已在 PRD §4 和模块设计中说明，均可用开关规避。 |
| 经 RPC 上传的种子以 `<sha1>.torrent` 留在下载目录，不被种子策略处理 | aria2 以整个种子文件的 SHA-1 命名，无法由 infoHash 推算；`setting.conf` 注释已说明。 |
| 三者构建时取最新 release，aria2c 和 aria2b 校验 SHA-256，AriaNg 未校验，基础镜像不固定 digest | 有意跟随上游最新版，见 §2。 |

### 8.2 评估后认定无实际影响

| 现象 | 评估结论 | 重新评估的条件 |
| --- | --- | --- |
| Dockerfile 用 `uname -m` 选架构；在 arm64 主机上运行 arm/v7 容器时它返回 `aarch64` | 发布只走 x86 + QEMU 的 CI（返回 `armv7l`），`build.sh` 只构建本机架构，现有流程不会选错。 | CI 改用原生 ARM runner，或开始在 ARM 主机上交叉构建 32 位镜像。 |
| `/config/logs/*.log` 没有轮转 | 每个任务只写几行。 | 有用户反馈日志体积。 |
| `pause.sh` 的 `/tmp/aria2-pause-<GID>.lock` 不删除 | 仅 `move-paused-task=true` 时产生，是空文件，容器重建即清空。 | 无。 |
| `CRA2B` 生成 `0 */N`，N 不整除 24 时间隔不均匀 | 对“定期重启 aria2b”没有实际影响。 | 无。 |
| RPC 用 curl -f，HTTP 400 也会触发一次本机 HTTPS 尝试 | 只影响报错文案，不影响文件处理结果。 | 需要按错误类型分支处理时。 |
| Metalink 多文件任务按“首层目录即任务目录”推算路径 | 未验证，也没有使用证据。 | 有用户实际使用 Metalink 并报告问题。 |

### 8.3 曾被测试掩盖的真实缺陷

开始事件去重删掉源目录后、RPC 移除任务前，aria2 仍在下载并回写 `.aria2`，导致控制文件残留。零进度的 `repeat` 场景长期通过，直到用带 peer 的夹具才复现（现由 `repeat-active` 固定）。结论：涉及活动任务的判断，以有真实下载进度的场景为准。
