# 仓库贡献指南

## 从哪里开始

按任务阅读相关文件，无需每次通读仓库。用户可见行为查 [PRD](docs/PRD.md)，启动、配置及事件契约查 [开发 Spec](docs/DEVELOPMENT_SPEC.md)，测试场景查 [tests/README.md](tests/README.md)。修改时先看目标文件、直接调用方和对应测试；文档与代码不一致时，以当前代码和测试核实后同步文档。

## 目录与实现边界

`Dockerfile` 和 `build.sh` 构建 `standard`、`a2b` 两种镜像。`root/` 是容器 overlay：`root/etc/cont-init.d/` 依序初始化，`root/etc/services.d/` 定义 s6 服务，`root/aria2/conf/` 存模板，`root/aria2/scripts/` 存事件入口与 `lib/`。`tests/cases/`、`tests/lib/`、`tests/fixtures/` 分别放场景、辅助函数和本地夹具。

项目支持 s6-overlay v2 和 v3（使用旧式服务兼容层）；保持初始化数字顺序和 `services.d` 布局。文件处理开关以 `/config/setting.conf` 为准，后续 hook 重新读取；`aria2.conf` 的部分 key 会在启动时被环境变量覆盖。事件路径先确定 completed/recycle 目标，再查询 RPC 和计算任务源路径。保留 `/downloads` 根目录及 `completed`、`recycle`、`move-failed` 共享目录保护。

## 开发与验证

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

`build.sh all` 默认构建 v2 的两种变体，`build.sh all all` 构建全部四个镜像；`tests/run.sh <镜像> <变体> --list` 列出场景，末尾改为 `lib:paths` 等名称可只运行一个。容器测试前先构建当前工作区镜像。脚本改动至少运行 `tests/lint.sh`（Bash 语法、ShellCheck、自检和 diff 检查）；用户可见行为还需运行相关容器场景。场景默认 4 个并行（`TEST_JOBS`）。宿主需 Bash、Docker、openssl，静态检查需 ShellCheck。

## 代码与测试约定

沿用周围 Bash 代码的缩进和命名；变量展开加引号，公共函数及跨库变量使用大写名称，局部变量使用小写。被 `source` 的库用 `${BASH_SOURCE[0]}` 定位自身。错误处理：库函数失败时打印原因并返回非零，不调用 `exit`；只有事件入口脚本及 `INIT_EVENT`、`GUARD_EVENT` 可以结束进程。终端输出中 ERROR、WARNING 写 stderr，INFO 写 stdout；需要留档的结果另用 `log_line` 写入 `/config/logs`。编写或修改代码时，注释统一使用中文；为函数、复杂分支和易误解的边界说明目的与原因，命令、配置键及专有名词保留原文。避免逐行复述显而易见的操作，也不要顺手格式化或重构无关文件。

确定性规则放 `tests/cases/library.sh` 或 `boundaries.sh`；下载、暂停、删除、配置升级等用户流程放 `lifecycle.sh` 或 `configuration.sh`。aria2c 是上游，只用来产生真实事件；真实场景通过 aria2 RPC、正式 hook 或容器重启触发，以 `abc` 身份运行（观察 s6 服务的放 `tests/root.sh`），使用本地夹具和有上限的条件轮询；不要直接 source 生产库或手写生产全局变量来代替用户流程。

## 代码审查约定

审查结论必须基于实际情况，不能只凭读代码推测“可能会怎样”。

- 报告前先查 [PRD §4](docs/PRD.md) 和 [Spec §8](docs/DEVELOPMENT_SPEC.md)：已列入的取舍和已评估的边界不要重复报告，除非本次改动让它变得真正有害。
- 每个问题都要在容器里复现，并写明触发前提（哪个非默认开关、什么用户操作）和观察到的实际后果。排查时可用 `TEST_ROOTFS="$PWD/root" bash tests/run.sh <镜像> <变体> <场景>` 把工作区代码注入现有镜像，免去重建；提交前的正式验证仍按上文先构建镜像。
- 没有复现的只能标“未验证”，不给严重度。默认配置、现有发布流程（x86 + QEMU 的 CI、`build.sh` 本机架构）都走不到的路径不算问题；泛泛的最佳实践（版本固定、日志轮转等）也不算。
- 活动任务相关的行为用带 peer 的夹具验证（`peer.torrent`，见 [tests/README.md](tests/README.md)）：其余小夹具没有 peer，任务始终零进度，aria2 回写 `.aria2` 之类的现场不会出现。
- 所有者确认某项为设计或接受某个取舍后，把它连同理由补进 Spec §8。

## 提交与安全

近期提交标题使用 `fix:`、`test:`、`refactor:`、`docs:`、`ci:` 等前缀。拉取请求说明行为变化、受影响变体及验证命令；相关 issue 存在时附链接。不要提交 token、用户配置或下载数据；对外开放 RPC 前替换公开默认值 `SECRET=yourtoken`。
