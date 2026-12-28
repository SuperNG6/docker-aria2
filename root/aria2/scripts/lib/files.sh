#!/usr/bin/env bash
# 文件操作库：移动、删除、回收站、清理 .aria2 控制文件
# 由 lib/event.sh 引入日志库并设置日志路径。

# 判断 SOURCE_PATH 是否是 /downloads 下的具体任务路径。
# 除根目录外，也拒绝项目共享目录本身；BT 根目录若与这些名称撞名，
# 不能把历史 completed/recycle/move-failed 内容当成本次任务整体操作。
IS_TASK_SOURCE_PATH() {
    aria2-helper check-source "${1:-}"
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
# 完成、暂停整理、回收和删除都等主文件操作成功。遇到冲突或失败保留原分片，不能触发回收失败的删除退路。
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
    RM_ARIA2 || :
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
        RM_ARIA2 || :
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

# 仅在移动已成功或确实无需移动时清理。清理失败不能再次触发移动或回退。
FINISH_TASK() {
    RM_ARIA2 || :
    HANDLE_BT_PARTS
    [[ -n ${1:-} ]] || return 0
    PRUNE_EMPTY_PARENTS
    if [[ $CF == true ]]; then
        # 过滤只作用于实际落点。控制文件、分片和空父目录仍按原路径处理。
        local SOURCE_PATH="$1"
        LOAD_FILTER_CONF
        DELETE_EXCLUDE_FILE
        if (( REAL_FILE_NUM > 1 )); then DELETE_EMPTY_DIR; fi
    fi
    return 0
}

# 完成和暂停整理只在是否启用移动上有区别。暂停入口在确认任务仍暂停后强制开启。
MOVE_FILE() {
    local -a result
    case "$MOVE" in
        false) FINISH_TASK; return ;;
        dmof)
            if [[ $DOWNLOAD_DIR == "$DOWNLOAD_PATH" && $FILE_NUM -eq 1 ]]; then
                FINISH_TASK
                return
            fi ;;
        true) ;;
        *) return ;;
    esac
    if _IN_TARGET_DIR; then
        FINISH_TASK
        log_line INFO 移动检查 "任务已位于 ${TARGET_DIR} 内，不再移动: ${SOURCE_PATH}"
        return
    fi

    TASK_TYPE="移动任务文件"
    TASK_INFO
    log_line INFO 移动准备 "开始移动该任务文件到: ${TARGET_PATH}"
    # aria2c 的 hook 可继承被忽略的 SIGCHLD。恢复默认处理，否则 Rust 等不到 mv 的退出状态。
    if ! READ_HELPER 3 result env --default-signal=CHLD aria2-helper move-completed "$SOURCE_PATH"; then
        log_line ERROR 文件移动 "无法确认移动结果，跳过清理: $SOURCE_PATH"
        return 1
    fi
    if [[ -n ${result[1]} ]]; then
        log_line ERROR 文件移动 "${result[1]} 源: $SOURCE_PATH -> $TARGET_PATH"
    fi
    if [[ -z ${result[0]} ]]; then
        log_line ERROR 移动回退 "移动到 $DOWNLOAD_PATH/move-failed 依然失败: $SOURCE_PATH（${result[2]}）"
        return 1
    elif [[ -n ${result[1]} ]]; then
        log_line INFO 移动回退 "已将文件移动至: $SOURCE_PATH -> ${result[0]}"
    else
        log_line INFO 文件移动 "已移动文件至目标文件夹: $SOURCE_PATH -> ${result[0]}"
    fi
    FINISH_TASK "${result[0]}"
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
        RM_ARIA2 || :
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
# 回收或永久删除成功后再清理控制文件，最后尝试移除空父目录。
HANDLE_STOP_TASK() {
    case "${RMTASK}" in
        recycle)
            MOVE_RECYCLE
            CHECK_TORRENT
            ;;
        delete)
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
