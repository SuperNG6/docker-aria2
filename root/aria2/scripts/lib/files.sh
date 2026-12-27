#!/usr/bin/env bash
# 文件操作库：移动、删除、回收站、清理 .aria2 控制文件
# 由 lib/event.sh 引入日志库并设置日志路径。

# 判断 SOURCE_PATH 是否是 /downloads 下的具体任务路径。
# 除根目录外，也拒绝项目共享目录本身；BT 根目录若与这些名称撞名，
# 不能把历史 completed/recycle/move-failed 内容当成本次任务整体操作。
IS_TASK_SOURCE_PATH() {
    local root="${DOWNLOAD_PATH%/}" path="${1:-}"
    [ -n "${root}" ] && [ -n "${path}" ] || return 1
    # 消除重复斜杠和 . / ..，避免共享目录的等价写法绕过检查。
    # -m 允许任务文件尚未落盘；-s 保留软链接的原有操作语义。
    root=$(realpath -ms -- "${root}") || return 1
    path=$(realpath -ms -- "${path}") || return 1
    case "${path}" in
        "${root}"|"${root}/completed"|"${root}/recycle"|"${root}/move-failed")
            return 1
            ;;
        "${root}/"*) return 0 ;;
        *)           return 1 ;;
    esac
}

# 任务源路径移走或删除后，逐级删除已变空的父目录，止于任务下载目录（不含）。
# 单文件任务的 --out 子目录（如 分类/剧名/第1集.mp4）移走文件后会留下空目录；
# 只用 rmdir：目录里还有兄弟任务或用户文件时天然失败，因此不会误删共享分类目录。
# 文件夹任务的父目录就是任务下载目录本身，循环不会执行。
PRUNE_EMPTY_PARENTS() {
    local stop=${DOWNLOAD_DIR%/} dir
    [ -n "${stop}" ] || return 0
    dir=$(dirname "${SOURCE_PATH}")
    while [ "${dir}" != "${stop}" ] && IS_TASK_SOURCE_PATH "${dir}"; do
        case "${dir}" in
            "${stop}/"*) ;;
            *) break ;;
        esac
        rmdir -- "${dir}" 2>/dev/null || break
        log_line INFO 父目录清理 "已删除空文件夹: ${dir}"
        dir=$(dirname "${dir}")
    done
    return 0
}

# 任务本身已位于目标根目录内（如从 completed 续种、在 recycle 里重新下载）。
# 再移动只会嵌套出 completed/completed/...，视为已就位。
_IN_TARGET_DIR() {
    # TARGET_DIR 为空时模式会退化成 "/"*，匹配一切路径
    [ -n "${TARGET_DIR:-}" ] || return 1
    case "${SOURCE_PATH}" in
        "${TARGET_DIR}/"*) return 0 ;;
    esac
    return 1
}

# 分片目录可能属于多个同名种子。仅处理本任务的普通文件，校验核心写入的文件头。
# 完成事件直接清理，回收和删除则等主文件操作成功。遇到冲突或失败保留原分片，不能触发回收失败的删除退路。
HANDLE_BT_PARTS() {
    local dir="${SOURCE_PATH}.aria2.parts" dest=${1:-} file name header error matched=false
    [[ ${INFO_HASH:-} =~ ^[0-9a-f]{40}$ && -d $dir && ! -L $dir ]] || return 0
    for file in "$dir/$INFO_HASH".*; do
        name=${file##*/}
        [[ -f $file && ! -L $file && $name =~ ^"$INFO_HASH."[1-9][0-9]*$ ]] || continue
        IFS= read -r -n 160 header < "$file" || continue
        [[ $header =~ ^"aria2-parts/1 $name "[0-9]+" "[0-9]+" "[1-9][0-9]*$ ]] || continue
        matched=true
        if [[ -z $dest ]]; then
            if error=$(rm -f -- "$file" 2>&1); then
                log_line INFO 分片清理 "已删除 BT 分片: $file"
            else
                log_line WARNING 分片清理 "无法删除 BT 分片: $file（$error）"
            fi
        elif [[ ! -L $dest ]] && mkdir -p -- "$dest" &&
            [[ ! -e $dest/$name && ! -L $dest/$name ]] && mv -nT -- "$file" "$dest/$name" && [[ ! -e $file ]]; then
            log_line INFO 分片回收 "已回收 BT 分片: $file -> $dest/$name"
        else
            log_line WARNING 分片回收 "BT 分片保留在原路径: $file"
        fi
    done
    if $matched; then rmdir -- "$dir" 2>/dev/null || true; fi
}

REMOVE_SOURCE_PATH() {
    IS_TASK_SOURCE_PATH "${SOURCE_PATH:-}" || return 1
    rm -rf "${SOURCE_PATH}" || return 1
    HANDLE_BT_PARTS
    PRUNE_EMPTY_PARENTS
}

MOVE_SOURCE_PATH() {
    local target=$1 final=$1
    IS_TASK_SOURCE_PATH "${SOURCE_PATH:-}" || return 1
    [[ ! -d $target ]] || final="$target/${SOURCE_PATH##*/}"
    mv -f "${SOURCE_PATH}" "${target}" || return 1
    # 只有回收时才搬运分片，避免把清理失败的分片带入完成目录。
    if [[ ${2:-} == recycle ]]; then
        HANDLE_BT_PARTS "${final}.aria2.parts"
    fi
    PRUNE_EMPTY_PARENTS
}

# 回收站内的落点：${TARGET_PATH} 下已有同名条目时改用带时间戳的新名字。
# 直接 mv 进去，同名非空目录会失败并落到永久删除退路，同名文件则被静默覆盖；
# 回收站的用途是可找回，两种结果都不该由"重名"这种平常情况触发。
_RECYCLE_DESTINATION() {
    local name=${SOURCE_PATH##*/} stamp candidate n=1
    if [ ! -e "${TARGET_PATH}/${name}" ] && [ ! -L "${TARGET_PATH}/${name}" ]; then
        printf '%s' "${TARGET_PATH}"
        return
    fi
    stamp=$(date +%Y%m%d-%H%M%S)
    candidate="${TARGET_PATH}/${name}.${stamp}"
    while [ -e "${candidate}" ] || [ -L "${candidate}" ]; do
        candidate="${TARGET_PATH}/${name}.${stamp}-${n}"
        n=$((n + 1))
    done
    printf '%s' "${candidate}"
}

# 删除 aria2 下载控制文件（.aria2 后缀），任务结束后清理用
RM_ARIA2() {
    local error
    if [ -e "${SOURCE_PATH}.aria2" ]; then
        if error=$(rm -f -- "${SOURCE_PATH}.aria2" 2>&1); then
            log_line INFO 控制文件清理 "已删除控制文件: ${SOURCE_PATH}.aria2"
        else
            log_line ERROR 控制文件清理 "删除控制文件失败: ${SOURCE_PATH}.aria2（$error）"
            return 1
        fi
    fi
}

# 下载完成后的清理：删除 .aria2 控制文件，并按配置过滤不需要的文件
# CF=true 且任务目录内探测到多个真实文件时才执行内容过滤
CLEAN_UP() {
    RM_ARIA2
    if [ "$CF" = "true" ]; then
        LOAD_FILTER_CONF
        # DELETE_EXCLUDE_FILE 内部探测一次真实文件数，并据此决定是否过滤。
        DELETE_EXCLUDE_FILE
        [ "${REAL_FILE_NUM}" -gt 1 ] && DELETE_EMPTY_DIR
    fi
}

# 判断源路径与目标路径是否跨磁盘（不同设备号即跨盘）
# 跨盘 mv 实际是 cp + rm，耗时随文件大小线性增长，需要预先校验目标盘空间
# 任一路径 stat 失败时返回"不跨盘"：交给随后的 mv 按真实错误失败，
# 而不是误走空间检查并报"空间不足"
_IS_CROSS_DEVICE() {
    local src_dev dst_dev
    src_dev=$(stat -c %d "$1" 2>/dev/null) && dst_dev=$(stat -c %d "$2" 2>/dev/null) || return 1
    [ "${src_dev}" != "${dst_dev}" ]
}

# 检查目标路径所在文件系统的可用空间是否容得下源路径全部数据
# 返回 0=够；返回 1=不够，并打印 GB 单位的对比 + 写入 MOVE_LOG
_CHECK_SPACE() {
    local src=$1 dst=$2 required available required_gb available_gb
    required=$(du -sb "${src}" | awk '{print $1}')
    available=$(df --output=avail -B1 "${dst}" | sed '1d')
    (( available >= required )) && return 0
    required_gb=$(awk "BEGIN {printf \"%.2f\", ${required}/1024/1024/1024}")
    available_gb=$(awk "BEGIN {printf \"%.2f\", ${available}/1024/1024/1024}")
    log_line ERROR 空间检查 "目标磁盘空间不足。需:${required_gb}G 可用:${available_gb}G 源:${src} -> 目标:${dst}"
    return 1
}

# 把任务移到 /downloads/move-failed 回退目录
# 三种情况调用：目标目录无法创建、跨盘前空间不足、主路径 mv 失败
# 传入 reason 描述会出现在日志前缀，区分调用上下文
_MOVE_TO_FAILED() {
    local reason=${1:-}
    local fail_dir="${DOWNLOAD_PATH}/move-failed"
    mkdir -p "${fail_dir}"
    if MOVE_SOURCE_PATH "${fail_dir}"; then
        log_line INFO 移动回退 "${reason}已将文件移动至: ${SOURCE_PATH} -> ${fail_dir}"
    else
        log_line ERROR 移动回退 "移动到 ${fail_dir} 依然失败: ${SOURCE_PATH}"
        return 1
    fi
}

# 将已完成任务移动到目标目录（MOVE 变量控制行为）
# MOVE=false：不移动，只清理控制文件
# MOVE=dmof：根目录的单文件任务不移动（防止把散落在 /downloads 的文件误移）
# MOVE=true 或 dmof（非根目录/多文件）：正常移动
# 其他值：什么也不做（保留向后兼容，未来扩展新模式不影响当前行为）
# 跨磁盘移动时先检查目标磁盘剩余空间，不足则移至 /downloads/move-failed
MOVE_FILE() {
    case "${MOVE}" in
        false)
            RM_ARIA2
            return
            ;;
        dmof)
            # 根目录单文件不移动
            if [ "${DOWNLOAD_DIR}" = "${DOWNLOAD_PATH}" ] && [ "${FILE_NUM}" -eq 1 ]; then
                RM_ARIA2
                return
            fi
            ;;
        true) ;;
        *) return ;;
    esac
    if _IN_TARGET_DIR; then
        RM_ARIA2
        log_line INFO 移动检查 "任务已位于 ${TARGET_DIR} 内，不再移动: ${SOURCE_PATH}"
        return
    fi

    TASK_TYPE="移动任务文件"
    TASK_INFO
    CLEAN_UP
    log_line INFO 移动准备 "开始移动该任务文件到: ${TARGET_PATH}"
    # 目标目录建不出来时，stat 取不到设备号会被误判为跨盘，再误报"空间不足"；
    # 直接按移动失败走 move-failed，日志写明真实原因
    if ! mkdir -p "${TARGET_PATH}"; then
        log_line ERROR 文件移动 "无法创建目标文件夹: ${TARGET_PATH}"
        _MOVE_TO_FAILED "因无法创建目标文件夹，"
        return 1
    fi

    # 跨盘前先验空间，空间不足走 move-failed 回退避免半成品
    if _IS_CROSS_DEVICE "${SOURCE_PATH}" "${TARGET_PATH}"; then
        log_line INFO 移动检查 "检测到跨磁盘移动，正在检查目标磁盘空间..."
        if ! _CHECK_SPACE "${SOURCE_PATH}" "${TARGET_PATH}"; then
            log_line WARNING 移动准备 "尝试将任务移动到: ${DOWNLOAD_PATH}/move-failed"
            _MOVE_TO_FAILED "因目标磁盘空间不足，"
            return 1
        fi
        log_line INFO 移动检查 "目标磁盘空间充足。"
    fi

    # 执行移动；失败回退到 move-failed 目录
    if MOVE_SOURCE_PATH "${TARGET_PATH}"; then
        log_line INFO 文件移动 "已移动文件至目标文件夹: ${SOURCE_PATH} -> ${TARGET_PATH}"
    else
        log_line ERROR 文件移动 "文件移动失败: ${SOURCE_PATH}"
        _MOVE_TO_FAILED
        return 1
    fi
}

# 彻底删除任务文件（RMTASK=delete 时由 stop.sh 调用）
DELETE_FILE() {
    TASK_TYPE="删除任务文件"
    TASK_INFO no-target    # 删除场景无目标路径，传 no-target 隐藏对应行
    log_line INFO 删除准备 "下载已停止，开始删除文件..."
    if REMOVE_SOURCE_PATH; then
        log_line INFO 永久删除 "文件删除成功: ${SOURCE_PATH}"
    else
        log_line ERROR 永久删除 "文件删除失败: ${SOURCE_PATH}"
        return 1
    fi
}

# 将任务文件移动到回收站（RMTASK=recycle 时由 stop.sh 调用）
# 移动失败时降级为直接删除，避免文件滞留在下载目录
MOVE_RECYCLE() {
    if _IN_TARGET_DIR; then
        log_line INFO 回收检查 "任务已位于回收站内，不再移动: ${SOURCE_PATH}"
        return
    fi
    TASK_TYPE="移动任务文件至回收站"
    TASK_INFO
    log_line INFO 回收准备 "开始移动已下载的任务至回收站 ${TARGET_PATH}"
    mkdir -p "${TARGET_PATH}"
    local destination category=文件回收
    destination=$(_RECYCLE_DESTINATION)
    [[ $destination == "$TARGET_PATH" ]] || category=重名回收
    if MOVE_SOURCE_PATH "${destination}" recycle; then
        log_line INFO "$category" "成功移动文件到回收站: ${SOURCE_PATH} -> ${destination}"
        return
    fi

    # 移到回收站失败，降级为删除
    log_line ERROR 文件回收 "移动文件到回收站失败: ${SOURCE_PATH}"
    log_line INFO 删除准备 "尝试删除文件: ${SOURCE_PATH}"
    if REMOVE_SOURCE_PATH; then
        log_line WARNING 回收失败转删除 "移动文件到回收站失败，已删除文件: ${SOURCE_PATH}"
    else
        log_line ERROR 回收失败转删除 "移动到回收站和删除文件都失败: ${SOURCE_PATH}"
        return 1
    fi
}

# stop.sh 的 RMTASK 分流。未知值必须不触碰 .aria2 / .torrent，
# 否则用户拼错配置会破坏断点续传或种子保留语义。
# recycle/delete 先删 .aria2：单文件任务的控制文件与任务同目录，
# 留到最后会让移走/删除后的空父目录清理因目录非空而失败。
HANDLE_STOP_TASK() {
    case "${RMTASK}" in
        recycle)
            RM_ARIA2
            MOVE_RECYCLE
            CHECK_TORRENT
            ;;
        delete)
            RM_ARIA2
            DELETE_FILE
            CHECK_TORRENT
            ;;
        rmaria)
            CHECK_TORRENT
            RM_ARIA2
            ;;
        *)
            log_line WARNING 配置 "未知的 RMTASK 值: ${RMTASK}（不处理文件、.aria2 或种子）"
            ;;
    esac
}
