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
| [`tests/`](../tests) | Bash 静态检查、库测试、真实容器场景及变异验证 |

## 2. 构建产物与依赖

Dockerfile 的全局构建参数 `S6_VERSION` 同时选择 builder 和最终镜像的基础镜像。两版共用 `ALPINE_VERSION`（默认 `3.25.1`），`s6v2` 使用 `superng6/alpine:${ALPINE_VERSION}`，`s6v3` 使用 `superng6/alpine:${ALPINE_VERSION}-s6v3`。v3 通过兼容层复用 `cont-init.d` 和 `services.d`。`./build.sh all all` 在本机构建两种版本的全部变体，`all` 仅供脚本展开。仓库没有固定基础镜像 digest，也未在 Dockerfile 中安装 `bash`、`curl`、`wget` 或 s6：构建与启动依赖基础镜像提供这些命令、`/init`、`with-contenv`、`s6-setuidgid`、`s6-svc` 和 `abc` 用户。Rust 通过系统调用读取设备号，跨盘移动使用 `du -sb`、`df --output=avail -B1` 和 GNU mv。另用系统的 `curl`、`chown` 和 `crond`。Dockerfile 默认 `PUID=1026`、`PGID=100`；`40-config` 将 `/config`、`/www`、`/downloads` 递归授权给 `abc`。基础镜像的具体包版本和预设 UID/GID 不由本仓库锁定。

独立的 helper 阶段在构建机上用 Rust 1.90、rust-lld 和 musl 交叉编译，目标平台由 BuildKit 提供。只把静态程序复制到 `/usr/local/bin/aria2-helper`。

builder 从最新 release 下载 SuperNG6/aria2 静态 aria2c 和 AriaNg AllInOne，使用基础镜像自带的 BusyBox unzip 提取 `index.html`。核心从同一发布标签下载目标压缩包与 SHA256SUMS，校验通过后检查即时清理、Tracker 代理及增强重试选项。镜像保留 `/aria2/core.version` 和 `/aria2/build-info.json`，CI 核对可执行文件摘要及 CA 证书。最终镜像只额外安装通用依赖 `darkhttpd`。测试工具和 Rust 编译器不复制进运行镜像。`VARIANT=a2b` 再增加 `iptables`、`iptables-legacy`、`ipset`、`nodejs` 和 aria2b；`standard` 删除 aria2b 服务目录。`A2B_DEFAULT` 与变体配套，供运行时默认开关使用。仓库的 compose 示例和 CI 为 a2b 提供 `NET_ADMIN`，并在可用时只读挂载 `/lib/modules`；a2b 启动脚本将 `/config/aria2.conf` 路径传给 aria2b。

builder 在目标架构环境运行，按 `uname -m` 选择资产：`x86_64 → amd64`、`aarch64 → arm64`、`armv7l → armv7`、`i386/i686 → i386`；未知架构构建失败。本地使用 `./build.sh [standard|a2b|all]` 同时设置 `VARIANT` 与 `A2B_DEFAULT`。默认 `--no-cache`，使最新上游 release 在重建时重新下载。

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

[`services.d/aria2/run`](../root/etc/services.d/aria2/run) 用 `s6-setuidgid abc` 启动 aria2c，传入配置文件、磁盘缓存、静默开关和非空 RPC secret。[`webui/run`](../root/etc/services.d/webui/run) 以前台 darkhttpd 服务 `/www`，访问日志写 `/dev/null`；[`aria2b/run`](../root/etc/services.d/aria2b/run) 从有效 `rpc-secure=true` 选择 HTTP/HTTPS，最多探测本地 RPC 30 次，然后传入配置路径、RPC URL 和 secret；探测超时也会尝试启动。可选服务关闭时执行 `s6-svc -d .`，避免退出后重启循环。这些入口只负责将环境交给 Rust 程序。Rust 用 exec 交接服务进程。四个事件入口由镜像构建时创建的符号链接提供，继承 aria2c 的运行身份和环境。

## 4. 配置与数据契约

| 路径 | 所有权与更新规则 |
| --- | --- |
| `/config/aria2.conf` | 首次复制模板。启动时 [init.rs](../src/init.rs) 修复事件入口、RPC 和 BT 端口、`bt-save-metadata`、`file-allocation`。只更新受管键，保留用户注释与其他设置。仅在 UT 启用且成功取得列表时更新 bt-tracker。 |
| `/config/setting.conf` | [config.rs](../src/config.rs) 在启动时升级并在每次事件重读。缺失和空值使用模板默认值。重复的已知键、内嵌 CR 或 NUL 会中止操作。升级按新版模板保留已知键，丢弃未知键和旧注释。两种配置的更新都使用同目录临时文件，写入并同步后原子替换。 |
| `/config/文件过滤.conf` | [filter.rs](../src/filter.rs) 在需要移动且启用了过滤时读取。支持 CRLF。 |
| `/config/aria2.session`、`dht.dat` | aria2 会话与 DHT 数据。 |
| `/config/logs/`、`backup-torrent/` | 文件操作日志与磁力元数据种子备份。 |
| `/downloads` | 原始任务；`completed`、`recycle` 为共享目录，`move-failed` 按需创建。 |

`setting.conf` 的七个 key 为 `remove-task=rmaria`、`move-task=false`、`content-filter=false`、`delete-empty-dir=true`、`handle-torrent=backup-rename`、`remove-repeat-task=true`、`move-paused-task=false`。缺 key 使用默认值，这些选项不接受环境变量首次写入。`FA` 仅接受 `falloc`、`trunc`、`prealloc`、`none`，其他值回退 `falloc`。`SECRET`、`CACHE`、`QUIET` 由 aria2c 命令行传入。

`11-version` 从已有 aria2.conf 或首次安装模板读取即时清理和代理开关，代理地址仅显示启用状态。两个开关读取时忽略键值两端空白，重复项取最后一条，布尔键省略值视为启用。服务入口将 `BT_TRACKER_PROXY`、`BT_TRACKER_PROXY_REMOTE_DNS`、`BT_TRACKER_PROXY_UDP` 作为命令行覆盖传给 aria2c，不改配置文件。地址显式为空时停用专用代理，布尔值为空时继承配置。用户名与密码保留在配置文件内。默认值及升级方法见 [下载核心](configuration.md#下载核心)。

## 5. 下载事件处理

[main.rs](../src/main.rs) 根据入口文件名分发四类事件。[events.rs](../src/events.rs) 接收 GID、文件数、首个文件路径，跳过零文件或无路径的磁力元数据阶段。配置、RPC 或路径校验失败时不处理任务。后台子进程通过私有管道接收下载目录、infoHash 和配置快照，文件路径使用原始 OS 参数，快照不传令牌或完整 RPC 响应。入口恢复 SIGCHLD 的默认处置以获取真实的命令退出状态。

[rpc.rs](../src/rpc.rs) 用 serde_json 生成请求，通过 curl 的 stdin 发送。先试本地 HTTP，失败再尝试允许自签证书的本地 HTTPS。连接超时 5 秒，单次请求最多 15 秒。tellStatus 只查询 dir、status、infoHash。非 BT 任务允许无哈希。

[task.rs](../src/task.rs) 按路径组件规范化。单文件 HTTP 和根目录单文件 BT 只操作首个文件，多文件和带子目录的 BT 取首层目录。拒绝下载根、越界路径及三个共享目录本身，任务目录和目标目录经过软链接时中止。此检查无法完全消除并发更换目录的风险。

| 入口 | 执行顺序 |
| --- | --- |
| start.sh | 仅目录任务参与去重。启用去重且发现对应已完成目录时，处理种子、删除重复源，等待三秒后调用 remove。RPC 移除失败单独告警。 |
| completed.sh | 做种结束后前台处理种子，独立 worker 执行整理。禁用移动、dmof 命中或已在目标内时就地清理控制文件和有效分片。 |
| pause.sh | 开关开启时启动 worker，等待 30 秒后重读配置，按 GID 互斥并确认源、下载目录、infoHash 和暂停状态。确认后强制启用同一整理流程，无论移动结果如何，均按设置处理种子。 |
| stop.sh | error 状态不处理。源已消失时处理残留控制文件。源存在时 rmaria 只清理控制文件，recycle 回收，delete 永久删除。已知策略按配置处理种子，未知策略保留文件。 |

### 5.1 过滤、移动与回收

需要移动时，先在源目录按 POSIX ERE、关键词、扩展名、实际字节数过滤。预检只遍历一次，候选按路径计一次。少于两个真实文件、扫描或正则失败、全部命中时不删文件或空目录。单个 min-size 无效时只忽略该条规则。非空的已知规则键重复时跳过整次过滤和空目录清理。删除前复核设备和 inode，跳过软链接，目录只用非递归删除。单个文件删除失败不阻断移动。

[storage.rs](../src/storage.rs) 对跨盘目标按过滤后的任务大小检查空间。主目标成功返回 Moved。失败时先记 ERROR 再尝试 move-failed，回退成功返回 Fallback 并记录实际落点。两次都失败返回 Failed，剩余内容留在原处，已执行的过滤不会撤销。

完成和确认暂停后的整理共用收尾逻辑，移动成功或失败均清理控制文件和匹配分片。只有移动成功后才逐级清理空父目录，止于任务下载目录。回收重名使用时间戳及序号，按最终名称搬运分片。仅主文件回收真正失败时沿用永久删除退路。

[bt.rs](../src/bt.rs) 处理磁力种子和本任务的有效分片。仅处理普通文件，校验 40 位小写十六进制 infoHash、正整数索引和匹配的 aria2-parts/1 头。忽略其他任务和未知格式。分片冲突或失败保留原件并告警，不能触发回收退路。

### 5.2 事件日志

[log.rs](../src/log.rs) 统一时间戳、终端级别颜色、特殊字符转义和磁盘分类。新增持久化类型时同步更新 [日志系统 PRD](LOGGING_PRD.md) 和对应场景。日志写入失败不改变业务结果。

## 6. Tracker 与 cron

[tracker.rs](../src/tracker.rs) 优先尝试 jsDelivr，再尝试 cf.trackerslist.com。自定义 CTU 支持多个来源，合并成功结果并去重。失败的来源按非空地址的顺序从 1 开始编号告警，不打印 URL。每个源最多尝试两次，每次限时三秒。拒绝空列表、无效内容及截断传输。全部失败保留旧值。启动时直接更新受管配置，定时调用 `aria2-helper tracker rpc`，只有 changeGlobalOption 的结果为 OK 才算成功。

30-config 以 [基础周期任务](../root/aria2/conf/rpc-tracker0) 为底稿生成 root crontab。RUT 启用时每天 05:00 更新 Tracker。仅安装且启用 aria2b 时注册服务重启，CRA2B=false 关闭，非法间隔回退两小时。写完后启动 crond。

## 7. 验证与发布

[`tests/lint.sh`](../tests/lint.sh) 运行 `bash -n`、ShellCheck、测试工具自检和 `git diff --check`。[`tests/run.sh`](../tests/run.sh) 为每个场景建独立容器与匿名卷并行执行，以 `abc` 运行库或生命周期测试；需要重启的场景复用同一卷。真实生命周期测试通过 aria2 RPC、正式 hook 和本地固定夹具验证结果，不直接 source 生产库或手写其全局变量；异步结果使用有上限的条件轮询。[`tests/mutate.sh`](../tests/mutate.sh) 在专用容器注入故障以验证关键断言。场景清单见 [测试说明](../tests/README.md)。

[构建工作流](../.github/workflows/Build%20Image.yml) 仅允许从 `dev` 手动发布开发版，同一时间只执行一轮发布。两种 s6 版本 × `standard`、`a2b` 两种变体 × `linux/amd64`、`linux/arm/v7`、`linux/arm64` 三种平台，共 12 种组合。单架构镜像先按 digest 推送，按版本、变体和平台隔离 artifact，再做服务连通和版本检查；amd64 额外运行完整行为测试，a2b 完整就绪也只在 amd64 验证。全部通过后，按版本和变体分别合并三个架构的 manifest，向 Docker Hub 和 GHCR 发布[四组开发版标签](configuration.md#镜像与升级)。[Shell Lint 工作流](../.github/workflows/Shell%20Lint.yml) 对相关 PR/push 运行 ShellCheck 与 actionlint。

```bash
bash tests/lint.sh
./build.sh standard
bash tests/run.sh superng6/aria2:latest standard
./build.sh a2b
bash tests/run.sh superng6/aria2:a2b-latest a2b

./build.sh all s6v3
bash tests/run.sh superng6/aria2:latest-s6v3 standard
bash tests/run.sh superng6/aria2:a2b-latest-s6v3 a2b
```

## 8. 已评估的边界（审查时不要重复报告）

本节记录已被提出、评估过并有结论的边界，避免每次审查重新发现同一批“问题”。产品层面的取舍另见 [PRD §4](PRD.md)。只有当某次改动让其中一项变得真正有害，或“重新评估的条件”成立时才再次提出。

### 8.1 所有者确认的设计

| 行为 | 结论与理由 |
| --- | --- |
| `40-config` 每次启动对 `/config`、`/www`、`/downloads` 执行 `chown -R` | 有意为之。 |
| `move-task=dmof` 跳过下载目录为 `/downloads` 且文件数为 1 的任务，包括自带文件夹的单文件种子 | 既定语义。 |
| `crond` 由 `30-config` 直接启动，不是 s6 服务 | 保持现状。 |
| 显式传入空值 `-e PORT=` 会让 hook 的 RPC 地址失效 | 不处理；Dockerfile 已提供默认值。 |
| 跨盘 `mv` 进行中容器停止，会留下半份拷贝且不重试 | 接受的 `mv` 局限。 |
| 回收站移动因目标不可写等原因真正失败时转永久删除 | 接受的退路，由 `recycle-failure` 场景固定。重名不属于失败，见 §5。 |
| 完成后移动用 `mv -f`，同名文件会被覆盖；过滤只在移动流程中执行；RRT 遇历史同名目录会误判；MPT 会破坏原路径续传 | 已在 PRD §4 和模块设计中说明，均可用开关规避。 |
| 经 RPC 上传的种子以 `<sha1>.torrent` 留在下载目录，不被种子策略处理 | aria2 以整个种子文件的 SHA-1 命名，无法由 infoHash 推算；`setting.conf` 注释已说明。 |
| 三者构建时取最新 release，aria2c 校验 SHA-256，AriaNg 和 aria2b 未校验；基础镜像不固定 digest | 有意跟随上游最新版，见 §2。 |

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

RRT 去重删掉源目录后、RPC 移除任务前，aria2 仍在下载并回写 `.aria2`，导致控制文件残留。零进度的 `repeat` 场景长期通过，直到用带 peer 的夹具才复现（现由 `repeat-active` 固定）。结论：涉及活动任务的判断，以有真实下载进度的场景为准。
