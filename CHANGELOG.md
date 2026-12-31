# 更新记录

历史条目中的配置和升级步骤仅适用于当时的版本。当前部署请看 [快速开始](README.md#快速开始)。

## 2026/12/31 开发版

本次更新 `dev-webui`、`dev-aria2b`、`dev-webui-s6v3` 和 `dev-aria2b-s6v3`。稳定版标签保持不变。

- 启动配置、事件 hook、文件整理和 Tracker 更新由 `aria2-helper` 执行。原四个 `.sh` 路径保留为可执行链接。自定义脚本迁移见[配置指南](docs/configuration.md#镜像与升级)。
- 本地与 CI 使用 Rust 1.100.1。编译阶段使用 `rust:1.100.1-trixie`，运行镜像仍使用 Alpine，保留 s6-overlay v2/v3 和两种镜像变体。
- `a2b` 镜像切换到 [Rust 版 aria2b](https://github.com/SuperNG6/aria2b/releases/tag/v3.0.0)，按 amd64、arm64、armv7 下载并校验静态程序，移除 Node.js。aria2b 自行重试 RPC 连接，密钥不再出现在 aria2b 命令行中。
- 默认关闭 aria2b 定时重启（`CRA2B=false`）。s6 仍会在进程意外退出后重新启动它。旧 Compose 中显式设置的 `CRA2B=2h` 仍然生效。
- `setting.conf` 每项第一个可选值为默认值。拼错时仅该项回退，保留原值并告警。去重默认开启，完成后移动默认关闭。未移动的完成任务仍清理控制文件和本任务的有效分片。
- 回收站重名时优先追加时间戳，名称过长改用 GID。移动回退时拒绝写入软链接目录。
- 明确 `SMD=false` 时已有元数据种子的处理方式。空 `SECRET` 时遵循旧配置的 `rpc-secret`，支持 `rpc-secure` 省略值的写法。
- 更新[配置指南](docs/configuration.md)、[日志说明](docs/LOGGING_PRD.md)和[测试指南](tests/README.md)，补充旧卷升级、过滤保护与异常回退的验证。

## 2026/09/27

- 集成 AriaNg 增强版 2.2.3：任务列表可直接展开文件清单，查看文件大小、进度和多目录结构
- 新建 BT／磁力任务支持按文件大小筛选下载内容
- 更新 aria2b v2.2.5：优化吸血客户端识别与无进度上传检测，降低扫描开销，增强长期运行稳定性
- 重构下载事件与配置初始化流程，完善路径保护、文件移动和回收失败时的处理

## 2026/05/24

- 更新基础环境到 Alpine 3.23
- 更新 aria2c 下载核心，继续使用解除线程限制的新版核心
- 修复 a2b 镜像构建失败问题
- 启动时版本信息补充 AriaNg / aria2b 版本，排查问题更直观

## 2026/05/23

- 镜像拆分为普通版与 a2b 版，普通用户无需安装 aria2b 相关组件，镜像更干净
- 默认 `SECRET=yourtoken` 启动时输出红色安全警告，提醒用户及时更换 token
- 修复 BT 重复任务、种子文件处理、tracker 更新、磁盘预分配默认值等问题
- a2b 关闭时不会再反复重启刷日志，启动稳定性更好
- 附加功能（移动、回收站、过滤、种子处理、重复任务检测等）统一通过 `/config/setting.conf` 配置，修改后即时生效
- WebUI 启动失败时会输出错误提示，方便排查端口占用等问题

## 2025/08/12

- 更新 baseimage-alpine 3.22
- a2b镜像增加开关aria2b日志功能`A2B_DISABLE_LOG=true`
- 增加ghcr.io渠道:`ghcr.io/superng6/aria2`

## 2025/06/09

- 新增移动文件前判断磁盘空间是否足够功能

## 2025/02/18

- 更新 AriaNg 1.3.10

## 2024/12/18

- 更新 baseimage-alpine 3.21
- 更新 AriaNg 1.3.8

## 2024/11/01

- 更新 AriaNg 1.3.7
- 更新 baseimage-alpine 3.20
- 更新 http 服务器 darkhttpd/1.16

## 2023/08/27

- `superng6/aria2:a2b-latest` 镜像可屏蔽迅雷、qq旋风、影音先锋、百度网盘等吸血客户端`A2B=true`(集成自makeding/aria2b，感谢)
  具体使用方法请翻到最下面，查看docker-compose
  需要开启`cap_add:- NET_ADMIN` 和挂载 `/lib/modules:/lib/modules`
- 添加ENV `CRA2B=2h`,默认为2小时重启一次aria2b。可设置为1h到24h，CRA2B=false则为禁用自动重启aria2b

## 2023/08/26

- `superng6/aria2:a2b-latest` 镜像可屏蔽迅雷、qq旋风、影音先锋、百度网盘等吸血客户端`A2B=true`(集成自makeding/aria2b，感谢)
  具体使用方法请翻到最下面，查看docker-compose
  需要开启`cap_add:- NET_ADMIN` 和挂载 `/lib/modules:/lib/modules`

## 2022/11/16

- 没写更新日志，但是ariang一直在更新，且保持在最新版本

## 2022/5/15

- 更新ariang v1.2.4

## 2021/10/25

- 更新ariang v1.2.3

## 2021/09/10

- 增加启动容器时显示正在运行的docker-aria2版本提示
- 合并普通版和WEBUI版，增加选项`是否启用WEBUI` `-e WEBUI=true`,默认启用，端口8080

## 2021/09/09

- 支持修改`BT监听端口`和`DHT网络监听端口`，默认`BTPORT=32516`
- 增强程序健壮性，"/config/setting.conf"的参数误删除也会使用默认参数
- 下个版本可能会合并webui版和普通版，二者资源占用上几乎没有区别，不想再多维护一个版本了
- docker-compose 事例说明中加入host模式写法，推荐使用host模式，性能更好
- "/config/setting.conf"的`自定义tracker地址`功能，变更至docker环境变量中,| `-e CTU=` |启动容器时更新自定义trackes地址中的trackes|

## 2021/08/24

- 更新 aria2 1.36.0

## 2021/08/14

- 添加WEBUI_PORT设置，默认`WEBUI_PORT=8080`

## 2021/07/28

- 自定义tracker地址变更至`/config/setting.conf`
  现在无需重启容器也能方便修改自定义tracker了



## 2021/07/08

- 更新：P3TERX Aria2脚本
- 更新：webui-AriaNg 1.2.2
- 新增：正则表达式文件过滤功能。感谢 @hereisderek
- 新增：支持自定义多个 tracker 列表 感谢 @hereisderek；ENV：CUSTOM_TRACKER_URL=

## 2021/03/18

- 控制台任务信息显示支持中文
- 默认开启保存磁力链接为种子文件，并开启重命名备份，种子备份位于`/config/backup-torrent`

## 2021/03/17

- 变更：日志文件地址变更为`/config/logs`
- 修复：任务类型为文件夹内的单文件BT下载任务会出现移动文件后文件夹保留的情况
- 修复：修复部分磁力链接保存为种子文件并重命名失败的情况
- 更新：更新webui至AriaNg v1.2.1

## 2021/02/15

- 新增：任务暂停后移动文件，部分任务下载至百分之99时无法下载，可以启动本选项，具体请查看`/config/setting.conf`中的详细说明
- 更新AriaNg 1.2.0(Add dark theme)

## 2021/01/31

- 文件过滤：新增关键词过滤，具体请参照`/config/文件过滤.conf`

## 2021/01/29

- 新增检测重复任务功能，若已完成目录有当前任务，则取消下载，并删除任务文件，默认开启
- 参考P3TERX大佬的配置文件，检测任务的方式由递归变更为RPC，把aria2的官方文档啃了一遍，收获颇多
- 新增种子文件文件备份、重命名功能，具体请查看`/config/setting.conf`中的详细说明
- 自动更新新功能至`/config/setting.conf`
- 更强的稳定性，绝大部分可能会出现的状况都考虑到了
- 更多功能请自行体验

## 2021/01/24
- **破坏性更新**
   - 1、重构脚本，减少维护工作量，方便后续扩展功能
   - 2、核心功能选项单独列出，方便设置
   - 3、新增`setting.conf`，docker aria2 扩展功能设置
   - 4、`MOVE`、`内容过滤`、`删除空文件夹`、`回收站`等选项，移至`/config/setting.conf`，建议删除容器重新配置

- 可以自定义任意二级目录，不用像之前那样手动预设二级目录了（后处理脚本正确运行）
- 如果有特殊需要，想使用大改版前的版本，可以使用`stable-21-01-23`版，`docker pull superng6/aria2:stable-21-01-23`
- 新增历史版本，请在docker hub tags中查阅

## 2021/01/16

- 新增可选项`移动文件前，删除该下载的任务中的空文件夹`--`DET=true`，开启该选项需要同时开启`CF=true`、`MOVE=true`或`MOVE=dmof`
  本选项隶属于文件过滤的附加选项

## 2020/09/25

- 新增任务文件过滤，由于aria2自身限制，只能在下载后才能移出文件
  请在/config/文件过滤.conf中设置
  开关`CF=true`，在同时开启下载后移动文件选项时生效

## 2020/07/27

- 新增支持rpc的方式更新trackers（来自P3TERX）
- 可选是否每天自动更新trackers(不需要重启aria2) `RUT=true`
- 参数更改`UpdateTracker`变为`UT`

## 2020/06/18

- 新增设置下载文件预分配磁盘模式选择，部分arm设备系统可能需要选择为`FA=none`
  不过好像aria2即便把`file-allocation=none`，也会使用`prealloc`，导致磁盘预分配时间大大加长
  能够使用`file-allocation=falloc`就使用这个，大部分操作系统都支持

## 2020/06/02

- aria2-with-webui分支添加aria2 webui ariang（真不知道有啥用，但是好多人就是喜欢容器里也有webui）
- 内置AriaNg-1.1.6-AllInOne，如果想替换为其他webui或其他版本ariang，挂载`/www`，把webui扔进去就可以了
- 使用darkhttpd，轻量化网页服务器，默认webui端口为`80`

## 2020/05/20

- 调整`dmof`逻辑，下载任务为单文件且路径为自定义路径则保留目录结构移动
- 完善删除脚本与回收脚本对于自定义路径中文件任务单执行逻辑

## 2020/05/18

- 增加自定义二级目录功能`CUSDIR=cusdir`-->`/download/cusdir` （ENV中只能添加一个CUS）
- 预设的三个目录`动画片->ANIDIR`,`电影->MOVDIR`,`电视->TVDIR`，可根据自己喜好修改预设分类目录名称
  详见《环境变量说明》
- 完善了单文件任务中包含多级目录的移动机制
- 进一步完善脚本

## 2020/05/12

- 调整了回收站脚本、下载完成后移动文件脚本、删除文件和删除.aria2文件脚本的执行逻辑
- 重点事项说明，由于aria2自身的限制，BT任务如果自身包含多文件夹，需要注意文件归类目录的问题
  1.如果像我一样，下载文件喜欢归类；如任务类型为电影，归类在`/downloads/movies`，需要注意归类目录名称
  2.其实大部分下载任务不需要注意下载路径，只有在BT任务包含多文件夹的情况才需要注意
  3.目前我已经提前设定了3个归类路径`/downloads/movies`,`/downloads/tv`,`/downloads/ani`
  如需归类，请按照以上路径进行归类（如果在BT任务不包含多文件夹则路径选择哪都无所谓）
- 基本没什么可改的了（有些地方受限于aria2自身，我也无能为力），大部分情况的我都写了判断，aria2还是少更新的好。
  重启aria2后DHT重建，对下载速度影响极大，下载别人的DHT文件也无任何意义，感兴趣的可以去了解一下DHT是什么

## 2020/05/11

- 修复`动画片种子中，种子文件包含多文件夹`下的文件夹移动、回收失败问题，如果需要下载归类的话，动画片请务必设置目录为`/downloads/ani`
- 增加`movies`,`tv`,`ani`文件夹，推荐下载任务时选择对应的文件夹，防止文件移动，删除失败（说真的也就动画片的文件夹会这么复杂）
- 调整`dmof`策略，不移动无文件夹的单文件
- 优化删除文件和删除.aria2文件脚本执行逻辑

## 2020/05/08

- 步子迈的太大，扯到了。完善回收站脚本、完善移动文件脚本
- 现在，回收站和已完成任务文件夹可以保持完整的目录结构了
  例[source_path:/downloads/movies/date/Justice/Justice.mkv]->[recycle_path:/downloads/recycle/movies/date/Justice/Justice.mkv]
- 添加文件数量等于1时不移动选项，默认关闭`-e MOVE=dmof`
- 有qBittorrent的7成功力了

## 2020/05/07

- 添加回收站功能，默认关闭`-e RECYCLE=false`，可选择开启,/downloads/recycle（修改脚本自[P3TERX/aria2.conf](https://github.com/P3TERX/aria2.conf)，感谢）
- 下载完文件后自动移动到/downloads/completed,默认关闭`-e MOVE=false`，可选择开启（修改脚本自[P3TERX/aria2.conf](https://github.com/P3TERX/aria2.conf)，感谢）
- 更换aria2静态编译版本，解除aria2c线程限制（来自[P3TERX/aria2-builder](https://github.com/P3TERX/aria2-builder)，感谢）
- 本次更新的两个选项（回收站，下载完成后移动到completed文件夹）均可手动开关，极大的提升了aria2的使用体验
- 更新base imgae `lsiobase/alpine:3.11`
- 优化启动脚本
- 增加是否保存磁力链接为种子选项，默认关闭(bt-save-metadata=false) `SMD=false`
- 默认force-save=false && save-session-interval=1，重启容器后不重复下载已完成和已删除的任务
  这个我纠结了很久，我个人是不建议关闭force-save的，我有UPS，几乎不存在断电情况，关闭这个选项，意味着，重启容器后会丢失已完成和删除的任务列表
  save-session-interval的频率太高也也会影响性能，但是新版本加入了回收站和自动移动下载完成文件，如果不调整这两个参数，重启容器会重复下载，并且因为文件位置已移动的缘故
  allow-overwrite=true几乎等同于失效，所以新版本，调整了这两个参数
- 默认设置auto-save-interval=60，这个不能太低，否则会非常吃硬盘


## 2020/04/17

- 使用jsdelivr cdn加速下载trackers，但是会出现缓存导致的不是最新版本

## 2020/03/02

- 更新base image lsiobase/alpine:3.10
- 增加了静默下载功能，默认下载不输出到console --quiet[=true|false]

## 2020/02/22

- update delete.sh & delete.aria2.sh 现在可以删除自定义目录的`.aria2`文件和文件夹了
  至此，`.aria2`删除和`文件/目录`删除功能已完善
- 增加了`downloads1`、`downloads2`、`downloads3`、`downloads4`、`downloads5`目录
  方便多磁盘用户的多磁盘下载，权限修复

## 2020/01/15

- update delete.sh & delete.aria2.sh

## 2020/01/10

- 增加arm64v8、arm32v7平台镜像
- 针对arm平台设备ram小的情况，增加配置下载缓存大小设置
- 进一步压缩镜像体积，现在只有10.77 MB

## 2019/12/27

- 新增自动更新tracker，默认开启，每次启动容器时会自动检查并更新tracker列表


## 2019/12/19

- 回退脚本，新版脚本会在删除已完成任务时会删除下载任务指定的二级目录

## 2019/12/04

- 更新了P3TERX/P3TERX/aria2.conf及触发脚本
- 更新trackers(XIU2 / TrackersListCollection )
- 梳理、优化了文件结构
- 本次更新请手动删除你的Aria2配置文件（可以直接删除配置目录）
- 改善 delete.sh、delete.aria2.sh 路径判断逻辑，增加删除空目录功能
- 重启Aria2后不会重复下载已完成的任务
