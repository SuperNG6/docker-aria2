# 行为回归测试

测试从用户能看到的结果判断成败，包括文件内容、落点、相邻文件、服务状态和诊断。部分场景还检查镜像集成的 aria2c 增强选项。预期结果由夹具和行为契约给出。

## Rust 与容器的测试范围

在仓库根目录执行宿主检查。Rust 工具链由 [rust-toolchain.toml](../rust-toolchain.toml) 指定。Linux 宿主需要 GNU find、GNU mv，Shell 静态检查和离线制品锁测试需要 Bash、ShellCheck、Python 3、jq 与 unzip（或 BusyBox）。

```bash
rustup toolchain install --no-self-update
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
bash tests/lint.sh

# 仅列出可选场景，不需要启动 Docker
bash tests/run.sh local/aria2:latest standard --list
bash tests/run.sh local/aria2:a2b-latest a2b --list
```

- 宿主运行模块单元测试和 [tests/helper.rs](helper.rs) 入口测试。包含默认值、快照、横幅脱敏、GNU find 只读差分、长文件名回收和软链接回退。
- [src/contracts.rs](../src/contracts.rs) 中的 `contracts::*` 依赖隔离的 `/config`、`/downloads` 和 `abc` 权限，在宿主显示为 ignored。**不要在宿主用 `--ignored` 执行。**
- [run.sh](run.sh) 运行全部场景或 `lib:*` 时，从 Docker 的 `contracts` 阶段导出测试程序。单独运行 `http` 等生命周期场景不构建该阶段。运行前请核对 [AGENTS.md 的授权范围](../AGENTS.md#开发与验证)。
- [Rust CI](../.github/workflows/Rust.yml) 对 `rust` 分支推送运行两种 s6 和两个变体。amd64 运行全部场景，ARM64 与 ARMv7 使用 QEMU 运行 `http`。另一个 [dev 发布流程](../.github/workflows/Build%20Image.yml) 在 ARM 上做服务连通、版本和摘要检查，amd64 还要通过完整回归。

### Rust 版 aria2b 验证

三种架构都检查 `aria2b --version` 与镜像版本戳一致、许可文件存在且不再安装 Node.js。amd64 发布检查临时启用 `DEV=1`，等待扫描日志出现 `RPC连续异常=0`。单独看到“aria2b 已启动”只能确认防火墙初始化完成。

用户态 QEMU 下，`ipset` 可能因 `NETLINK_NETFILTER` 不受支持而报告 `Cannot open session to kernel`，即使同一宿主上的 amd64 容器能正常初始化。此时 aria2b 暂停扫描并自动重试。RPC、WebUI 和 HTTP 下载通过只能确认下载服务正常。

验证 ARM 封禁功能时，使用支持 ipset 和 xt_set 的原生 ARM 内核或完整系统仿真。在隔离的 a2b 测试环境中检查 aria2b 已启动扫描、`ipset list bt_blacklist` 能列出集合，并确认 iptables 的 INPUT 规则引用该集合。只查看进程或定时任务无法确认防火墙已就绪。

## 运行

容器场景要求支持 BuildKit 的 Docker、Bash、curl 和 sha256sum。`rpc-tls` 还需要 openssl 生成临时自签证书，私钥保存在诊断目录之外。检出时确保容器内的 `abc` 能读取测试脚本与夹具，例如使用 umask 022。

以下使用本地镜像名，避免覆盖已发布镜像的本地标签。按需选择构建和场景，测试时使用与当前源码一致的镜像。

```bash
# 构建标准版 s6v2
IMAGE=local/aria2 ./build.sh standard

# 每条命令只运行一个场景
bash tests/run.sh local/aria2:latest standard http
bash tests/run.sh local/aria2:latest standard lib:parts
bash tests/run.sh local/aria2:latest standard lib:move-fallback

# 构建并验证四种组合
IMAGE=local/aria2 ./build.sh all all
bash tests/run.sh local/aria2:latest standard
bash tests/run.sh local/aria2:a2b-latest a2b
bash tests/run.sh local/aria2:latest-s6v3 standard
bash tests/run.sh local/aria2:a2b-latest-s6v3 a2b
```

每个场景使用独立容器和匿名卷，结束时删除。重启场景保留同一组卷。测试不挂载用户下载目录、不占用宿主端口。a2b 需要 `NET_ADMIN`，宿主存在 `/lib/modules` 时只读挂载。缺少 Docker 或镜像时执行失败。

| 变量 | 用途 |
| --- | --- |
| `TEST_JOBS` | 并行场景数，默认 4。暂停和重启场景优先调度 |
| `TEST_PLATFORM` | 指定与待测镜像匹配的平台。CI 按矩阵传值 |
| `TEST_ARTIFACTS` | 测试输出目录，默认位于宿主临时目录。失败时查看对应场景的 `case.log`、`container.log`、`state.log` 和 `logs/` |
| `TEST_JQ` | 可选的 jq 1.8.1 静态文件。未提供时自动下载。两种来源均按镜像架构校验 SHA-256，仅复制到测试容器的 `/tmp/tests` |
| `TEST_CONTRACTS` | 可选的同版本、同架构契约测试程序，用于跳过导出阶段 |
| `TEST_ROOTFS` | 仅供变异测试和定位问题时注入文件。正式验收使用原镜像 |

## 分工与行为约定

| 测试 | 触发方式 | 必须成立 |
|---|---|---|
| `identity` | `/init` 正常启动 | abc 身份、配置可写、四种正式 hook 已注册，核心二进制摘要与构建信息一致，RPC 确认增强参数 |
| `core-proxy` | 用环境变量指定本地 SOCKS5 地址并关闭远端 DNS、UDP 中继 | RPC 返回覆盖值，地址不写回配置。此场景不连接外部代理 |
| `core-selection` | 从限速的本地 Peer 获取进度，RPC 取消勾选一个未完成文件后重新勾选 | 文件即时清理，任务自动恢复，最终四个文件与做种端一致 |
| `lib:logs` | 只读控制文件目录、异常文件名、日志不可写 | 结果真实，单行纯文本，写入失败不改变删除结果 |
| `lib:parts` | 以核心 v1 文件头构造共享分片、同名冲突和软链接 | 回收、删除只处理有效分片，冲突时保留两份，长目录名重名时分片随主目录改用 GID。拼错 `move-task` 时保留内容、跳过过滤，清理控制文件和匹配分片 |
| `lib:banner` | 首次模板、带空白及 CRLF 的配置、重复键、省略布尔值、环境变量清空代理和凭据脱敏 | 核心标签、即时清理和代理状态正确，日志无地址和密码 |
| `http` | 本地 HTTP 完成、热修改配置、再次下载 | 先留后移，内容完整，分类目录兄弟文件不变 |
| `filter-partial` | 真实多文件 BT 完成 | 检查过滤成功、只读目录内删除失败和空目录清理的日志类型及实际落盘结果 |
| `filter-all` | 多条规则合计匹配全部文件 | 整次过滤及空目录清理跳过，仍正常移动 |
| `selected` | BT 只选第一个文件 | 移动选中内容，源和目标均无分片目录 |
| `parts-no-move` | BT 只选第一个文件，关闭自动移动 | 完成后清理共享分片，保留原处的下载内容 |
| `single-bt` | 自定义目录、尾斜杠、单文件 BT，再从 completed 续种 | 只移动单文件，分类目录其他内容保留；续种完成后不嵌套移动 |
| `cross-device` | 目标 tmpfs 为 32 MiB，源含待过滤的 40 MiB 文件 | 按源路径过滤后通过空间检查，跨盘移动保留内容与所有者，不触发回退 |
| `move-failure` | completed 对 abc 不可写 | 原任务完整移动至 move-failed，先记录原目标移动失败，再记录回退成功的实际路径 |
| `repeat` | 已有同名完成目录，`remove-repeat-task=flase` | 默认去重仍生效，清理并取消新任务，旧副本完整，拼错的值留待修正 |
| `pause-failure` | 启用暂停整理和内容过滤，两个目标均不可写 | 已命中的文件被过滤，剩余内容留在原处，控制文件和有效分片被清理，其他分片保留，种子仍备份 |
| `pause-move` | 暂停→恢复→再暂停并保持暂停 | 延迟后只移动一次，内容完整，清理旧控制文件及匹配分片，其他分片保留，任务仍暂停，不记录移动失败 |
| `pause-disable` / `pause-resume` | hook 等待期间关闭功能或恢复任务 | 整个观察窗口内原文件与控制文件保留 |
| `recycle` / `delete` | RPC 删除活动任务 | 按配置回收或删除，记录结果，不触碰无关文件 |
| `recycle-conflict` | 回收站已有同名任务目录、RPC 删除任务 | 旧内容不变，新任务以带后缀的名字入站，不走永久删除 |
| `peer-complete` | 多文件 BT 全部内容由本地做种端下载完成 | 内容与做种端逐文件一致，整体移入 completed，无残留控制文件 |
| `repeat-active` | completed 中已有相同任务目录，新任务正从 peer 下载 | 任务带着下载进度被取消，源目录与 `.aria2` 均不残留，旧副本完整 |
| `recycle-active` | RPC 删除已有部分进度的任务 | 文件整体进入回收站，`.aria2` 不残留 |
| `recycle-failure` | 回收目标不可写、RPC 删除任务 | 遵守项目已接受的永久删除退路，并记录日志 |
| `reserved` | 下载目录带尾斜杠、BT 根目录叫 completed | 停止时不得整体操作历史共享目录 |
| `config-upgrade` | 精简非默认配置、真实重启同一容器 | 保留 `bt-min-file-size=100MB` 并经 RPC 确认阈值，行为设置补齐缺项、键唯一、仍可写。空 `SECRET` 时 hook 和 Tracker 使用旧卷 `rpc-secret` |
| `bt-threshold` | 删除旧卷缺失键，重启，再写入 100MB；同一卷另起带 BT_MIN_FILE_SIZE=0 的容器，关闭后重启原容器 | RPC 阈值按 0 → 100MB → 0 → 100MB 生效，用户文件值不被环境变量改写 |
| `http-nested` | HTTP 下载到多级、带特殊字符的分类子目录 | 移动后空子目录逐级清理，仍有内容的分类目录保留 |
| `complex-bt` | 多级目录、中文/方括号/逗号/单引号名称的 BT 完成 | 结构完整移动，过滤与空目录清理正确 |
| `magnet` | 零配置用户添加磁力链接（本地做种端 + 静态 tracker） | 元数据接续为下载任务；默认不移动、种子按任务名备份、无残留控制文件 |
| `stop-inactive` | `remove-task=delete` 下删除活动任务、已暂停任务、已完成记录 | 只有活动任务触发删除；后两种 aria2 不发事件，文件保持原位 |
| `ownership-root` / `ownership-custom` | `PUID/PGID` 为 0 或 1234 | aria2c 身份、配置与移动后文件所有者均为指定值 |
| `hook-registration` | 用户自带 aria2.conf 缺 hook 行、hook 指向别处、末尾无换行，再重启 | 托管键补齐且唯一，用户注释保留，真实完成事件触发 hook |
| `rpc-tls` | 使用不带值的 `rpc-secure` 后重启 | 明文 RPC 关闭，hook 经 HTTPS 回退仍完成移动 |
| `a2b-default`（仅 a2b） | 不覆盖镜像的 `CRA2B` | 没有 aria2b 定时重启任务，s6 仍直接监管唯一的 aria2b 进程 |
| `a2b-restart`（仅 a2b） | 显式设置 `CRA2B=2h`，由 root 执行 crontab 中的定时重启命令 | 间隔为两小时，aria2b 重启而 aria2c 不受影响 |
| `lib:filter-rules`、`lib:filter-guard`、`lib:filter-failure` | 临时目录和过滤规则 | 校验实际字节数、CRLF、重复规则、全删保护、预检失败和原文件保留 |
| `lib:paths` | 等价路径及软链接 | 下载根与共享根受保护，源父目录的链接被拒绝 |
| `lib:torrent` | `SMD=false`，卷中已有元数据种子 | 五种策略按预期处理，未知值按 `backup-rename` 处理，备份失败保留原种子 |
| `lib:tracker` | 本地列表和 curl 测试桩 | 合并去重、截断拒绝、镜像源回退、RPC 错误判定和来源脱敏 |
| `lib:a2b-scheme`（仅 a2b） | 配置中的 `rpc-secure` | 正确选择 HTTP 或 HTTPS，兼容布尔简写 |
| `lib:config-failure` | 禁止 abc 写配置目录 | `Settings::upgrade` 和 `aria2-helper prepare` 均失败，旧配置字节不变且无临时文件残留 |
| `lib:move-fallback` | 先阻挡两个目录，再放开回退目录 | 两处失败保留下载内容，成功和失败均清理控制文件及匹配分片，日志区分建目录失败和空间不足；回退目录为软链接时保留源，主目标成功时不受影响 |
| `lib:config-crlf` | CRLF 行尾的 setting.conf | 开关与横幅识别用户值，升级合并后不残留 CR |

[runtime.sh](runtime.sh) 对常规文件场景建立两个哨兵文件，检查历史完成目录和相邻任务未受影响。[library.sh](library.sh) 通过正式命令验证横幅和 Tracker，其他库场景逐项运行 Rust 契约测试。生命周期测试使用 RPC、配置编辑和容器重启，等待真实 hook 退出后再检查结果。汇总按独立场景计数。

## 验证测试确实有用

```bash
bash tests/mutate.sh local/aria2:latest standard
```

宿主额外需要 Python 3、Cargo 和镜像对应的 musl target，例如 `rustup target add x86_64-unknown-linux-musl`。待测镜像必须由当前工作区构建。
脚本依次取消共享路径保护、将升级改为默认覆盖、取消全文件过滤保护、忽略暂停开关、
把 HTTP 文件移动改成移动父目录、不追加缺失的 hook 行、不清理空父目录、种子备份不按任务名重命名。每项先验证正常镜像通过，再向专用容器复制有错误的文件。
对应场景必须输出明确失败断言；Docker 启动失败或脚本语法错误不算捕获成功。
工作区不会被修改。此项用于修改测试后的人工验收，常规 CI 不重复运行慢场景。

新增场景先写“用户操作、应该改变什么、绝不能改变什么”，再准备最小夹具。
不要为了增加 PASS 数量拆分字段断言，也不要给每个生产函数机械配一个同构测试。

## 夹具

`fixtures/multi.torrent` 包含 `fixture-task/keep.mp4`（`KEEP\n`）和
`fixture-task/remove.txt`（`REMOVE\n`）；`reserved.torrent` 仅将根目录改为 `completed`；
`single.torrent` 包含 `single.iso`（`SINGLE\n`）；`complex.torrent` 的根目录为 `[字幕组] 名字 Vol.1, 测试's`，
包含 `Season 1/第01集 [1080p].mkv`（`EPISODE1\n`）、`Season 1/Extras/说明.txt`（`README\n`）和
`Season 2/第01集.mkv`（`EPISODE2\n`），内容由场景写入。这四个小夹具的 piece length 均为 16384，
piece hash 为顺序拼接内容的 SHA-1，announce 指向本地不可用端口。
完成场景预置正确内容，让真实 aria2 校验后触发 hook；活动场景由 aria2 自己创建文件。
HTTP 场景通过本容器 AriaNg 获取固定页面，不访问公网。
磁力场景在容器内另起一个不读配置的 aria2c 做种（端口 51413），并把 compact peer 列表写成
WebUI 下的静态 `announce` 文件充当 tracker，全程离线。
`fixtures/peer.torrent` 的根目录为 `peer-task`，含 `a.bin`、`b.bin`、`sub/c.bin`、`sub/d.bin` 各 512 KiB，
piece length 为 65536，announce 指向上述静态 tracker。内容不入库：每个文件由 `peer-fixture <路径>\n`
循环填满，做种端在容器内现场写出；种子由 `fixtures/make-peer-torrent.py` 生成。
上面的小夹具没有 peer，活动任务始终零进度；`peer-*`、`*-active` 场景用同一做种端真实供数，
并以上传限速（100K）让任务停在“已有进度、尚未完成”的状态。
