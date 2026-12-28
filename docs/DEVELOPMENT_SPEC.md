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
| [`root/aria2/scripts/`](../root/aria2/scripts) | 四个事件入口及 `lib/` 公共函数 |
| [`src/`](../src) | Rust 入口、行为配置加载与升级、任务路径保护、完成和暂停整理的主文件移动与回退，见 [开发规范](RUST_DEVELOPMENT.md) 与 [设计](RUST_DESIGN.md) |
| [`tests/`](../tests) | Bash 静态检查、库测试、真实容器场景及变异验证 |

## 2. 构建产物与依赖

Dockerfile 的全局构建参数 `S6_VERSION` 同时选择 builder 和最终镜像的基础镜像。两版共用 `ALPINE_VERSION`（默认 `3.25.1`），`s6v2` 使用 `superng6/alpine:${ALPINE_VERSION}`，`s6v3` 使用 `superng6/alpine:${ALPINE_VERSION}-s6v3`。v3 通过兼容层复用 `cont-init.d` 和 `services.d`。`./build.sh all all` 在本机构建两种版本的全部变体，`all` 仅供脚本展开。仓库没有固定基础镜像 digest，也未在 Dockerfile 中安装 `bash`、`curl`、`wget` 或 s6：构建与启动依赖基础镜像提供这些命令、`/init`、`with-contenv`、`s6-setuidgid`、`s6-svc` 和 `abc` 用户。脚本还调用 `chown`、`crond`、`crontab`、`stat`、`du`、`df`、`awk`、`sed`、`sort` 等工具；跨盘空间检查需要 `du -sb`、`df --output=avail -B1` 和 `stat -c %d` 的实现。Dockerfile 默认 `PUID=1026`、`PGID=100`；`40-config` 将 `/config`、`/www`、`/downloads` 递归授权给 `abc`。基础镜像的具体包版本和预设 UID/GID 不由本仓库锁定。

独立的 helper 阶段在构建机上用 Rust 1.90、rust-lld 和 musl 交叉编译，目标平台由 BuildKit 提供。只把静态程序复制到 `/usr/local/bin/aria2-helper`。

builder 从最新 release 下载 SuperNG6/aria2 静态 aria2c 和 AriaNg AllInOne，使用基础镜像自带的 BusyBox unzip 提取 `index.html`。核心从同一发布标签下载目标压缩包与 SHA256SUMS，校验通过后检查即时清理、Tracker 代理及增强重试选项。镜像保留 `/aria2/core.version` 和 `/aria2/build-info.json`，CI 核对可执行文件摘要及 CA 证书。最终镜像额外安装 `darkhttpd`、`jq`、`findutils`。`VARIANT=a2b` 再增加 `iptables`、`iptables-legacy`、`ipset`、`nodejs` 和 aria2b；`standard` 删除 aria2b 服务目录。`A2B_DEFAULT` 与变体配套，供运行时默认开关使用。仓库的 compose 示例和 CI 为 a2b 提供 `NET_ADMIN`，并在可用时只读挂载 `/lib/modules`；a2b 启动脚本将 `/config/aria2.conf` 路径传给 aria2b。

builder 在目标架构环境运行，按 `uname -m` 选择资产：`x86_64 → amd64`、`aarch64 → arm64`、`armv7l → armv7`、`i386/i686 → i386`；未知架构构建失败。本地使用 `./build.sh [standard|a2b|all]` 同时设置 `VARIANT` 与 `A2B_DEFAULT`。默认 `--no-cache`，使最新上游 release 在重建时重新下载。

## 3. 启动顺序与服务监管

项目使用基础镜像的 s6 初始化机制；仓库内编号脚本依序运行，基础镜像自身的初始化逻辑不在本仓库维护。项目脚本顺序为：

```text
11-version  展示本次启动配置；不把横幅当健康检查
20-config   创建 /config 与 /downloads 子目录，复制或合并模板
30-config   覆盖 aria2 配置、可选更新 tracker、写 cron、启动 crond
40-config   授权 abc，注册符合条件的 aria2b 重启 cron
90 / 99     保留的自定义初始化钩子
services.d  由 s6 监管 aria2c、webui、aria2b
```

[`services.d/aria2/run`](../root/etc/services.d/aria2/run) 用 `s6-setuidgid abc` 启动 aria2c，传入配置文件、磁盘缓存、静默开关和非空 RPC secret。[`webui/run`](../root/etc/services.d/webui/run) 以前台 darkhttpd 服务 `/www`，访问日志写 `/dev/null`；[`aria2b/run`](../root/etc/services.d/aria2b/run) 从有效 `rpc-secure=true` 选择 HTTP/HTTPS，最多探测本地 RPC 30 次，然后传入配置路径、RPC URL 和 secret；探测超时也会尝试启动。可选服务关闭时执行 `s6-svc -d .`，避免退出后重启循环。事件 hook 使用普通 Bash shebang，继承 aria2c 经 `with-contenv` 获得的环境。

## 4. 配置与数据契约

| 路径 | 所有权与更新规则 |
| --- | --- |
| `/config/aria2.conf` | 首次复制模板；后续保留用户配置，但 `30-config` 每次启动重写四个 `on-download-*`、RPC/BT 端口、`bt-save-metadata`、`file-allocation`，`UT=true` 时更新 `bt-tracker`。这些 key 用锚定 `sed` 替换已有行，缺行（含只有注释行）时追加，保证用户自带配置也能注册 hook；其余内容原样保留。 |
| `/config/setting.conf` | 文件处理行为的唯一接口；每次 hook 通过 [`lib/config.sh`](../root/aria2/scripts/lib/config.sh) 重新加载，由 `aria2-helper settings` 读取 UTF-8 配置，支持 CRLF。缺失和空值使用内置模板默认值。重复的已知键或值含 NUL、内嵌 CR 时拒绝读取，事件停止操作。启动时 `aria2-helper upgrade` 在同目录独占创建临时文件，写入并同步后原子替换。失败保留旧文件并返回非零。未知 key 和旧注释不保留。 |
| `/config/文件过滤.conf` | 执行过滤时由 [`lib/filter.sh`](../root/aria2/scripts/lib/filter.sh) 读取，同样去掉 CR。 |
| `/config/aria2.session`、`dht.dat` | aria2 会话与 DHT 数据。 |
| `/config/logs/`、`backup-torrent/` | 文件操作日志与磁力元数据种子备份。 |
| `/downloads` | 原始任务；`completed`、`recycle` 为共享目录，`move-failed` 按需创建。 |

`setting.conf` 的七个 key 为 `remove-task=rmaria`、`move-task=false`、`content-filter=false`、`delete-empty-dir=true`、`handle-torrent=backup-rename`、`remove-repeat-task=true`、`move-paused-task=false`；对应共享变量依次为 `RMTASK`、`MOVE`、`CF`、`DET`、`TOR`、`RRT`、`MPT`。缺 key 使用默认值，这些选项不接受环境变量首次写入。`FA` 仅接受 `falloc`、`trunc`、`prealloc`、`none`，其他值回退 `falloc`。`SECRET`、`CACHE`、`QUIET` 由 aria2c 命令行传入。

`11-version` 从已有 aria2.conf 或首次安装模板读取即时清理和代理开关，代理地址仅显示启用状态。两个开关读取时忽略键值两端空白，重复项取最后一条，布尔键省略值视为启用。服务入口将 `BT_TRACKER_PROXY`、`BT_TRACKER_PROXY_REMOTE_DNS`、`BT_TRACKER_PROXY_UDP` 作为命令行覆盖传给 aria2c，不改配置文件。地址显式为空时停用专用代理，布尔值为空时继承配置。用户名与密码保留在配置文件内。默认值及升级方法见 [下载核心](configuration.md#下载核心)。

## 5. 下载事件处理

`start.sh`、`pause.sh`、`stop.sh`、`completed.sh` 均加载 [`lib/event.sh`](../root/aria2/scripts/lib/event.sh)。aria2 传入 GID、文件数和第一个文件路径；事件初始化依次执行 **公共路径 → completed/recycle 目标 → [`lib/rpc.sh`](../root/aria2/scripts/lib/rpc.sh) 查询任务 → 计算源与目标路径**。目标目录必须先于路径计算确定。库以 `${BASH_SOURCE[0]}` 找到自身；事件辅助函数以返回码和 stderr 报错，由入口决定是否退出。

RPC 统一经 [`lib/rpc.sh`](../root/aria2/scripts/lib/rpc.sh) 的 `RPC_CALL` 发出：用 `jq` 构造 JSON，先试本地 HTTP，失败再试 HTTPS 并允许自签证书，单次请求最长 15 秒。`tellStatus` 提供状态、下载目录、infoHash；非 BT 的 `infoHash=null` 是正常结果。磁力任务在尚无文件路径或文件数为零时跳过文件操作。

`aria2-helper resolve` 接收下载目录、首个文件、文件数、infoHash 和目标根，按顺序返回规范化目录、首个文件、任务源、目标目录、任务名及去重目录。路径和配置字段用 NUL 分隔，Shell 检查字段数量和退出码。文件操作前的 `check-source` 与 resolve 共用 TaskPath 词法检查，不解析软链接。

路径规则是删除和移动的安全边界：多文件任务，以及位于任务下载目录子目录中的 BT 任务，取首层任务目录整体处理；单文件 HTTP/FTP 和根目录单文件 BT 只处理文件本身，以保留共享分类目录中的其他文件。目标保留 `/downloads` 内相对路径。源路径移走或删除后，`PRUNE_EMPTY_PARENTS` 用 `rmdir` 逐级清理已变空的父目录，止于任务下载目录；主文件移动或删除成功后先处理同级控制文件与分片，再清理空父目录。若 aria2 恰在 `mkdir` 与打开文件之间启动同目录的新任务，`rmdir` 有极小窗口与之竞争，这是已接受的取舍。规范化后拒绝 `/downloads` 根目录、其外部路径，以及 `completed`、`recycle`、`move-failed` 三个共享目录本身。只有文件夹任务计算 `COMPLETED_DIR`，用于开始事件的去重。

| 入口 | 主要分支 |
| --- | --- |
| `start.sh` | `RRT=true`、推算出文件夹任务的 `COMPLETED_DIR`、该目录已存在且状态非 error 时，清理新任务文件/种子，等待内部状态更新后尝试 RPC 移除；失败记警告。 |
| `pause.sh` | `MPT=true` 时后台等待 30 秒，重新加载开关与 RPC 状态；仍 paused 才强制移动。同一 GID 的多个 hook 用 `flock` 互斥，源路径已被移走时直接结束。 |
| `stop.sh` | 源路径已不存在时（如 `start.sh` 去重已删除）只清理残留的 `.aria2`（状态为 error 时不清理）后结束。源文件存在且状态非 error 时，按 `RMTASK` 保留内容、回收或删除；三种已知模式均处理可用的元数据种子并清理 `.aria2`，未知值全部不处理。aria2 仅在活动任务停止时调用本 hook，删除已暂停任务和 `removeDownloadResult` 不会触发。 |
| `completed.sh` | `MOVE_FILE` 后台处理大文件移动，种子操作在前台；等待 BT 做种结束后的 complete 事件。 |

完成和暂停整理共用 [`MOVE_FILE`](../root/aria2/scripts/lib/files.sh)。完成时 `MOVE=false`、`dmof` 命中或已经在 completed 内，均就地清理控制文件和匹配分片，不做内容过滤。暂停整理强制启用移动，不改变 RPC 任务状态。

[`aria2-helper move-completed`](../src/storage.rs) 只接收经校验的任务路径。在源目录完成内容过滤后才调用该命令。命令先创建目标目录，跨盘时按剩余内容大小检查空间，再调用 GNU mv。hook 通过 `env --default-signal=CHLD` 启动移动程序，避免继承忽略子进程退出通知的状态，否则主文件已移动时 Rust 仍可能收到 ECHILD。失败时尝试 `/downloads/move-failed`。两个目录都以 `Moved` 返回实际路径，原目标失败仍单独记录 ERROR，回退成功记录 INFO。两处都失败才返回 `Failed`。程序向 Shell 输出三个 NUL 分隔字段，依次为实际落点、主移动错误、回退错误。落点为空或无法读取完整结果时保留控制文件和分片，不回滚已完成的过滤。移动成功后在原处处理 `.aria2` 和匹配分片，再清理空父目录。清理失败不会重试移动。

回收站内已有同名条目时，以 `<名称>.<时间戳>` 入站，不覆盖也不视为失败。真正的回收失败按既有策略转永久删除，主文件操作成功后才处理控制文件和匹配分片。已经在回收站内的任务不嵌套移动。

确认需要移动且源目录实际存在多个文件时，按源路径执行一次过滤。回退不重复过滤。[`lib/filter.sh`](../root/aria2/scripts/lib/filter.sh) 用同一规则预览与删除，NUL 分隔并去重；全部文件将被匹配时跳过本次过滤和空目录清理。`min-size` 沿用 find 单位写法，但先换算为字节再以 `-size -Nc` 比较，避免 find 按单位向上取整而漏删；无法识别的值只忽略该规则并记日志。种子处理位于 [`lib/torrent.sh`](../root/aria2/scripts/lib/torrent.sh)，仅在推算出的 `.torrent` 存在时按 `TOR` 执行。

### 5.1 BT 共享分片

`select-file` 变更由核心处理。活动任务内部重启可再次触发 start，未主动暂停时不依赖 pause hook。不要在 `RM_ARIA2` 中删除共享分片。完成和暂停整理共用 `FINISH_TASK`，在主移动或回退成功后清理本任务有效分片。无需移动的完成任务也会清理。回收或删除则在主文件操作成功后处理分片。`HANDLE_BT_PARTS` 检查同级 `<源路径>.aria2.parts/` 中的普通文件，校验 RPC infoHash、正整数索引及匹配的 `aria2-parts/1` 头。跳过软链接、其他任务和未知格式。移动使用最终名称（含回收重名后缀），分片冲突不覆盖。分片移动失败记录警告并保留源，不把已成功的回收转成永久删除。只在处理过匹配项后尝试移除空目录。

### 5.2 事件日志

事件脚本通过 [log.sh](../root/aria2/scripts/lib/log.sh) 的 `log_line 级别 类型 "消息"` 输出。调用方只负责确认操作结果并传入消息。时间、级别颜色、输出流、特殊字符处理和目标文件由日志库统一决定。新增持久化类型时同步更新日志库的类型映射、[日志系统 PRD](LOGGING_PRD.md) 和对应场景测试。未映射类型仅在终端显示。日志写入失败不能改变业务分支。

## 6. Tracker 与 cron

[`lib/tracker.sh`](../root/aria2/scripts/lib/tracker.sh) 的 `file` 模式在启动时更新 `aria2.conf`；`rpc` 模式通过 `aria2.changeGlobalOption` 热更新，并要求响应 JSON 的 `.result == "OK"`。默认从 jsDelivr 上的 `all_aria2.txt` 获取，失败回退到 `cf.trackerslist.com`；`CTU` 可指定多个 URL，合并成功来源并去重。每个源最多尝试两次，每次限时 3 秒。全部失败时保留现有配置；cron 与事件 hook 的本地 RPC 请求共用 `RPC_CALL` 的时间上限，不重试。

`RUT=true` 将 [`rpc-tracker1`](../root/aria2/conf/rpc-tracker1) 写入 `/etc/crontabs/root`，每天 05:00 更新；否则使用 [`rpc-tracker0`](../root/aria2/conf/rpc-tracker0)。`crond` 始终启动。`40-config` 仅在 `A2B=true` 且 aria2b 实际存在时，经 `crontab -l/-` 注册 `s6-svc -r /var/run/s6/services/aria2b`；`CRA2B=false` 关闭，非法间隔回退两小时。两种 cron 写入方式在当前镜像中共存。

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
| 完成后移动用 `mv -f`，同名文件会被覆盖；过滤只在移动流程中执行；RRT 遇历史同名目录会误判；MPT 会破坏原路径续传 | 已在 PRD §4 和入口脚本注释中说明，均可用开关规避。 |
| 经 RPC 上传的种子以 `<sha1>.torrent` 留在下载目录，不被种子策略处理 | aria2 以整个种子文件的 SHA-1 命名，无法由 infoHash 推算；`setting.conf` 注释已说明。 |
| 三者构建时取最新 release，aria2c 校验 SHA-256，AriaNg 和 aria2b 未校验；基础镜像不固定 digest | 有意跟随上游最新版，见 §2。 |

### 8.2 评估后认定无实际影响

| 现象 | 评估结论 | 重新评估的条件 |
| --- | --- | --- |
| Dockerfile 用 `uname -m` 选架构；在 arm64 主机上运行 arm/v7 容器时它返回 `aarch64` | 发布只走 x86 + QEMU 的 CI（返回 `armv7l`），`build.sh` 只构建本机架构，现有流程不会选错。 | CI 改用原生 ARM runner，或开始在 ARM 主机上交叉构建 32 位镜像。 |
| `/config/logs/*.log` 没有轮转 | 每个任务只写几行。 | 有用户反馈日志体积。 |
| `pause.sh` 的 `/tmp/aria2-pause-<GID>.lock` 不删除 | 仅 `move-paused-task=true` 时产生，是空文件，容器重建即清空。 | 无。 |
| `CRA2B` 生成 `0 */N`，N 不整除 24 时间隔不均匀 | 对“定期重启 aria2b”没有实际影响。 | 无。 |
| `RPC_CALL` 用 `curl -f`，而 aria2 对 JSON-RPC 错误返回 HTTP 400，错误都表现为 “Aria2 RPC interface error” 并多试一次 HTTPS | 只影响报错文案，不影响文件处理结果。 | 需要按错误类型分支处理时。 |
| Metalink 多文件任务按“首层目录即任务目录”推算路径 | 未验证，也没有使用证据。 | 有用户实际使用 Metalink 并报告问题。 |

### 8.3 曾被测试掩盖的真实缺陷

RRT 去重删掉源目录后、RPC 移除任务前，aria2 仍在下载并回写 `.aria2`，导致控制文件残留。零进度的 `repeat` 场景长期通过，直到用带 peer 的夹具才复现（现由 `repeat-active` 固定）。结论：涉及活动任务的判断，以有真实下载进度的场景为准。
