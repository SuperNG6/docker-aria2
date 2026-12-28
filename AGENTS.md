# 仓库贡献指南
Rust 开发请先阅读 [开发规范](docs/RUST_DEVELOPMENT.md) 和 [模块设计](docs/RUST_DESIGN.md)。

## 项目定位

这是给普通用户在 NAS 或家庭服务器上使用的 Docker 镜像。用户通常用 Compose 启动容器，在 AriaNg 里添加和管理任务。下载协议和传输由 aria2c 负责，Rust 程序 aria2-helper 负责配置、启动服务和按用户设置整理文件。

先从一次日常操作考虑改动。用户能否按说明启动并下载？暂停、完成或删除任务后，哪些文件还在、在哪里？换镜像后原来的配置和下载进度能否继续用？出错时，用户能否从日志看懂原因并知道下一步怎么做？

优先让默认设置好用、操作结果可预期。能在现有模块里直接解决的，就不要引入框架或新服务，也不要让用户多配一个开关、学一个内部概念或手动维护容器。

## 从哪里开始

按任务阅读相关文件，无需每次通读仓库。用户可见行为查 [PRD](docs/PRD.md)，启动、配置及事件契约查 [开发 Spec](docs/DEVELOPMENT_SPEC.md)，测试场景查 [tests/README.md](tests/README.md)。修改时先看目标文件、直接调用方和对应测试；文档与代码不一致时，以当前代码和测试核实后同步文档。

## 目录与实现边界

`Dockerfile` 和 `build.sh` 构建 `standard`、`a2b` 两种镜像。`root/` 是容器 overlay：`root/etc/cont-init.d/` 依序初始化，`root/etc/services.d/` 定义 s6 服务，`root/aria2/conf/` 存模板，`src/` 存业务代码，镜像构建时创建四个指向 aria2-helper 的事件链接。`tests/cases/`、`tests/lib/`、`tests/fixtures/` 分别放场景、辅助函数和本地夹具。

项目支持 s6-overlay v2 和 v3（使用旧式服务兼容层）；保持初始化数字顺序和 `services.d` 布局。文件处理开关以 `/config/setting.conf` 为准，后续 hook 重新读取；`aria2.conf` 的部分 key 会在启动时被环境变量覆盖。事件路径先确定 completed/recycle 目标，再查询 RPC 和计算任务源路径。保留 `/downloads` 根目录及 `completed`、`recycle`、`move-failed` 共享目录保护。

## 开发与验证

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
bash tests/lint.sh
./build.sh standard
bash tests/run.sh superng6/aria2:latest standard
./build.sh a2b
bash tests/run.sh superng6/aria2:a2b-latest a2b

./build.sh all s6v3
bash tests/run.sh superng6/aria2:latest-s6v3 standard
bash tests/run.sh superng6/aria2:a2b-latest-s6v3 a2b
```

`build.sh all` 默认构建 v2 的两种变体，`build.sh all all` 构建全部四个镜像；`tests/run.sh <镜像> <变体> --list` 列出场景，末尾改为 `lib:paths` 等名称可只运行一个。容器测试前先构建当前工作区镜像。脚本改动至少运行 `tests/lint.sh`（Bash 语法、ShellCheck、自检和 diff 检查）；用户可见行为还需运行相关容器场景。场景默认 4 个并行（`TEST_JOBS`）。宿主需 Bash、Docker、openssl，静态检查需 ShellCheck。

## 代码与测试约定

业务代码使用 Rust，遵循 [开发规范](docs/RUST_DEVELOPMENT.md)。保留 s6 的编号入口与用户扩展点。Shell 用于构建、测试和 exec 服务入口。代码注释使用中文，保留命令和专有名词。避免顺手格式化无关文件。

确定性规则放在相关 Rust 模块。依赖卷、权限或安装路径的契约测试放在 `src/contracts.rs`，仅由隔离容器运行。下载、暂停、删除、升级等场景放在 `tests/cases/`，经 RPC、真实 hook 和容器重启触发，异步结果用有上限的轮询。

## 实现与审查原则

遵循 KISS、YAGNI、Fail Fast 和单一事实来源原则。以用户目标是否达成、实现是否清晰易维护为准，不以发现的问题数、代码量或测试数量衡量质量。

### 先确认用户实际会遇到什么

- 从用户操作和预期结果出发，沿配置读取、事件入口、RPC 状态、文件操作到最终落盘和日志走完整条链路。检查调用方如何处理失败。比较分支时区分新增回归、已有行为和有意变更。
- 先查 [PRD §4](docs/PRD.md) 和 [Spec §8](docs/DEVELOPMENT_SPEC.md)。已接受的取舍不重复报告，除非有证据表明本次改动改变了影响。所有者确认的取舍及理由记入 Spec §8。
- 每项运行时缺陷都要在容器里复现，写清所需配置、用户操作、预期和实际后果。手工伪造内部状态或注入故障只能验证对应契约，不能单独证明真实流程会触发该问题。现有部署、支持的配置和发布流程均不可达的场景不列为缺陷。
- 与用户目标直接相关但无法复现的疑点只标“未验证”，不定级、不据此改代码。没有确认的缺陷就直接说明，验收目标满足后停止，不追加假设场景或无关整改。

### 在根因处做最小改动

- 优先删除多余逻辑，复用现有实现。每项配置只有一个权威来源，每个操作只有一个执行入口，调用方共享同一实现。删除被替代的旧实现，不为单一用途新建包装层。
- 只在用户输入、外部 API、文件与网络等必要边界校验。信任明确的内部契约，不逐层重复检查。保留权限、安全、并发、数据完整性保护和资源释放。
- 必要配置缺失或契约被违反时明确报错，将失败传到能处理它的调用方。不用空值、默认值或成功状态掩盖失败。不为假设需求新增兼容分支、重试、降级、依赖或配置。

### 验证用户可见结果

- 修复前先复现，修复后用同一操作核对最终结果和应保持不变的内容。比如过滤预检失败时，核对文件与空目录是否保留、任务是否按配置移动、失败原因能否查到。不得为通过测试弱化断言或改变正确的业务逻辑。
- 活动任务用带 peer 的夹具验证（`peer.torrent`，见 [tests/README.md](tests/README.md)）。其余小夹具没有 peer，无法验证有下载进度时的控制文件回写。
- 排查时可用 `TEST_ROOTFS=<包含 usr/local/bin/aria2-helper 的目录> bash tests/run.sh <镜像> <变体> <场景>` 注入测试二进制。正式验证仍按上文先构建镜像。交付前检查差异，移除重复校验、无依据的兜底和超出任务范围的改动。

## 提交与安全

近期提交标题使用 `fix:`、`test:`、`refactor:`、`docs:`、`ci:` 等前缀。拉取请求说明行为变化、受影响变体及验证命令；相关 issue 存在时附链接。不要提交 token、用户配置或下载数据；对外开放 RPC 前替换公开默认值 `SECRET=yourtoken`。
