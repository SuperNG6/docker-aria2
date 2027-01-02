# aria2-helper 模块设计

重构以 `dev` 的 `d6f3465` 为基线。本文说明 `aria2-helper` 怎样从一次用户操作走到文件落盘。配置、镜像和发布细节见[开发 Spec](DEVELOPMENT_SPEC.md)，已确认的产品取舍见 [PRD §4](PRD.md#4-边界与已接受的取舍)。

## 1. 进程和入口

一个 Cargo 包生成一个同步可执行程序 `/usr/local/bin/aria2-helper`。s6 的编号入口依次调用 `banner`、`prepare`、`configure` 和 `permissions`，保留 90、99 两个用户扩展点。服务入口用 `exec` 将进程交给 aria2c、darkhttpd 或 aria2b，关闭的可选服务通过 `s6-svc -d .` 保持停止。

aria2c 以 `abc` 身份直接执行 `/aria2/scripts/` 中的四个符号链接。程序按 `argv[0]` 的文件名区分事件，启动时恢复 SIGCHLD 的默认处置，以便取得 curl、mv 的退出状态。

```text
aria2c → start.sh / completed.sh / pause.sh / stop.sh
       → 读取 setting.conf → aria2.tellStatus → 确认任务路径
       → 开始和停止在当前进程处理
       → 完成和暂停将整理任务交给独立的 worker
```

零文件或首路径为空的元数据阶段直接跳过。关闭暂停整理时也不查询 RPC。子进程通过命令行接收事件类型、GID、文件数和原始路径，通过私有管道接收下载目录、infoHash、暂停标识与七项生效值。快照不含令牌、错误输入原文或完整 RPC 响应。完成 worker 无须再次查询已结束任务。暂停 worker 等待后重新核对状态。交接失败时在终端报告 GID 和未完成动作。

## 2. 模块职责

| 源文件 | 职责 |
| --- | --- |
| [main.rs](../src/main.rs) | 识别子命令与 hook，统一进程退出状态及错误输出 |
| [config.rs](../src/config.rs) | 解析七项行为设置、选择默认值、升级模板、生成快照、原子替换配置 |
| [init.rs](../src/init.rs) | 创建目录和文件、更新 aria2 受管键、配置 cron 与权限、启动服务、解析 RPC 协议和密钥优先级 |
| [banner.rs](../src/banner.rs) | 输出启动摘要、配置异常和鉴权状态，隐藏敏感信息 |
| [rpc.rs](../src/rpc.rs) | 构造 JSON-RPC 请求，经 curl 的标准输入发送，检查响应并查询任务状态 |
| [task.rs](../src/task.rs) | 规范化路径、区分文件和目录任务、保护共享根目录、检查目录软链接 |
| [events.rs](../src/events.rs) | 决定四类事件的顺序、后台交接、暂停复核和整理收尾 |
| [storage.rs](../src/storage.rs) | 移动、空间检查、回收、删除、清理控制文件与空父目录，返回实际落点 |
| [filter.rs](../src/filter.rs) | 读取六类过滤规则，预检一次目录树，再按计划删除 |
| [bt.rs](../src/bt.rs) | 处理元数据种子、校验和处理共享分片。下载中取消选择文件由 aria2c 负责 |
| [tracker.rs](../src/tracker.rs) | 获取和校验 Tracker 列表，处理镜像源和自定义来源，执行 RPC 热更新 |
| [log.rs](../src/log.rs) | 任务信息、终端颜色、控制字符转义、按操作类型分配磁盘日志 |
| [unix.rs](../src/unix.rs) | 封装 Linux 信号、本地时间和 POSIX 正则的 C 接口 |
| [contracts.rs](../src/contracts.rs) | 仅在测试构建中编译，验证依赖容器路径、卷和用户权限的行为 |

### 配置的原值与生效值

`config.rs` 的 `OPTIONS` 为每个键列出合法值，首项是默认值。缺失、空值或拼错只回退对应项。非空错误值供启动提示与配置升级使用，事件只读取生效值。比如 `move-task=flase` 按 `false` 收尾，而 `remove-repeat-task=flase` 按 `true` 去重。重复键或值含内嵌 CR、NUL 时返回错误。

[setting.conf](../root/aria2/conf/setting.conf) 定义用户看到的注释和排版。修改选项时同步默认行、可选值顺序、横幅说明和[配置指南](configuration.md#文件整理与回收站)。过滤规则与行为设置分开解析。

### 任务路径

`args_os` 保留首个文件名的原始字节。`Task::resolve` 按路径组件检查下载目录和首文件的范围，允许文件尚未创建。停止事件使用 `/downloads/recycle`，其他事件使用 `/downloads/completed`。以下示例的 RPC 下载目录都是 `/downloads`。

| 任务 | 首个文件 | 实际处理对象 |
| --- | --- | --- |
| HTTP 单文件，自定义 out | `/downloads/电影/a.mkv` | 仅处理 `a.mkv`，保留同目录其他文件 |
| 单文件 BT，无自带目录 | `/downloads/a.iso` | 仅处理 `a.iso` |
| 多文件 BT 或自带目录的单文件 BT | `/downloads/剧集/第一季/a.mkv` | 处理整个 `/downloads/剧集` |
| BT 根目录与共享目录重名 | `/downloads/completed/a.mkv` | 拒绝把 `/downloads/completed` 当作任务目录 |

`TaskPath` 拒绝 `/downloads`、三个共享目录本身及下载根以外的路径。处理前检查源父目录和目标目录，移动时再次检查实际使用的目标，包括回退目录。检查与文件操作之间仍可能发生目录替换。空父目录只用非递归删除，遇到非空目录或任务下载目录即停止。

## 3. 四类事件

| 入口 | 顺序与约束 |
| --- | --- |
| `start.sh` | 仅目录任务参与去重。启用去重且对应的完成目录存在时，处理种子、删除重复源和控制文件，再等待 3 秒调用 `aria2.remove`。取消失败单独告警。 |
| `completed.sh` | 在下载和做种结束后派发 worker，前台按配置处理种子。worker 判断是否移动，移动前过滤并检查空间。跳过移动或移动失败仍清理原控制文件与匹配分片。 |
| `pause.sh` | 开启时用核心发出事件时的标识核对首次 RPC，再将 pauseId 随快照交给 worker。等待 30 秒后重读设置，按 GID 加锁并检查源，再复核暂停状态、pauseId、下载目录与 infoHash。持锁期间核心拒绝恢复该任务。通过后强制启用整理，移动失败也处理种子。 |
| `stop.sh` | error 状态保留文件。源已消失时只清理残留控制文件。源存在时按 `rmaria`、`recycle` 或 `delete` 处理，再执行种子策略。 |

`dmof` 按 RPC 下载目录与 hook 文件数判断。目录是 `/downloads` 且文件数为 1 时跳过移动，包括自带文件夹的单文件 BT。仅暂停整理返回 `Placement::Moved` 时向核心确认归档，回退、失败与跳过均保留暂停状态。归档、删除已暂停任务和移除历史记录不会产生停止事件。

## 4. 文件处理与失败结果

- **过滤**。只在需要移动时执行。候选按路径去重，少于两个普通文件、规则重复、正则或扫描失败、全部命中时跳过文件和空目录清理。非法 `min-size` 只影响该条。删除前复核设备号与 inode，单项失败不阻止后续移动。
- **移动**。跨盘时用 `du -sb` 和 `df --output=avail -B1` 比较过滤后的大小与剩余空间。GNU mv 成功返回 `Moved`。主目标失败先记录原因，再尝试 `/downloads/move-failed`。回退成功返回 `Fallback` 和实际路径，两处都失败返回 `Failed`。过滤不会回滚。
- **回收**。使用 `mv -nT` 并检查源是否仍在。重名时追加时间戳及序号，名称过长改用 GID，再次重名追加序号。只有主文件确实回收失败才进入永久删除退路。分片回收使用主文件的最终名称。
- **分片**。只处理非链接普通文件。名称必须是本任务的 40 位小写十六进制哈希和正整数索引，且文件头符合 `aria2-parts/1` 的名称与字段要求。冲突或移动失败保留原分片并告警。只清理处理后变空的分片目录。
- **日志**。磁盘日志写入失败时发出警告，不重做文件操作。落点和格式见[日志说明](LOGGING_PRD.md)。

## 5. 构建与验证

[Cargo.toml](../Cargo.toml) 只有两个直接依赖。`serde_json` 用于 RPC 消息、构建信息和 worker 快照，`libc` 用于系统调用、POSIX 正则及文件打开标记。运行镜像中的 helper 静态链接 musl，使用基础镜像的 curl 和 GNU coreutils。jq 仅用于容器测试，GNU find 用于宿主差分测试。

运行时依赖与多架构构建见[开发 Spec §2](DEVELOPMENT_SPEC.md#2-构建产物与依赖)。宿主检查按[开发规范](RUST_DEVELOPMENT.md#按改动选择验证)执行。真实下载、s6 监管、旧卷重启和变异验证按[测试指南](../tests/README.md)在获得相应授权后执行。
