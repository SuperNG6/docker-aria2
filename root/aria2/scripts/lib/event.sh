#!/usr/bin/env bash
# 事件脚本入口：引入公共库，并定义事件初始化、前置检查和路径计算
# 使用 BASH_SOURCE[0] 而非 $0，确保被 source 时路径仍然正确（$0 指向调用者）

_LIB="$(dirname "${BASH_SOURCE[0]}")"
. "${_LIB}/log.sh"     # 统一日志与任务信息
. "${_LIB}/config.sh"
. "${_LIB}/files.sh"   # RM_ARIA2、FINISH_TASK、MOVE_FILE、DELETE_FILE、MOVE_RECYCLE
. "${_LIB}/filter.sh"  # LOAD_FILTER_CONF、DELETE_EXCLUDE_FILE、DELETE_EMPTY_DIR
. "${_LIB}/torrent.sh" # HANDLE_TORRENT、CHECK_TORRENT
. "${_LIB}/rpc.sh"     # GET_RPC_INFO 及所有 RPC 子函数

# 设置项目全局路径常量（每次事件脚本触发时调用一次）
GET_BASE_PATH() {
    DOWNLOAD_PATH="/downloads"               # aria2 根下载目录（容器内固定路径，对应卷挂载点）
    BAK_TORRENT_DIR="/config/backup-torrent" # 种子文件备份目录
    FILTER_CONF="/config/文件过滤.conf"        # 文件内容过滤规则配置文件（由 lib/filter.sh 的 LOAD_FILTER_CONF 读取）
    CF_LOG="/config/logs/文件过滤日志.log"    # 过滤操作日志
    MOVE_LOG="/config/logs/move.log"          # 移动操作日志
    DELETE_LOG="/config/logs/delete.log"      # 删除操作日志
    RECYCLE_LOG="/config/logs/recycle.log"    # 回收站操作日志
}

# Rust 统一校验任务范围，整组字段返回成功才更新事件上下文。
GET_FINAL_PATH() {
    local -a paths
    if ! READ_HELPER 6 paths aria2-helper resolve "$DOWNLOAD_DIR" "$FILE_PATH" "$FILE_NUM" "$INFO_HASH" "$TARGET_DIR"; then
        GET_PATH_INFO=error
        return 1
    fi
    DOWNLOAD_DIR=${paths[0]} FILE_PATH=${paths[1]} SOURCE_PATH=${paths[2]}
    TARGET_PATH=${paths[3]} TASK_NAME=${paths[4]} COMPLETED_DIR=${paths[5]}
}

# 事件脚本公共初始化
# path_type：completed（移动到已完成目录）或 recycle（移动到回收站）
# 其余参数 $2 $3 $4 对应 aria2 传入的 GID、文件数量、第一个文件路径
# 调用顺序：GET_BASE_PATH → 路径目录设置 → GET_RPC_INFO → GET_FINAL_PATH
# 顺序不能打乱：GET_FINAL_PATH 依赖 TARGET_DIR（由路径函数设置）和 DOWNLOAD_DIR（由 RPC 返回）
INIT_EVENT() {
    local path_type=$1
    TASK_GID=$2
    FILE_NUM=$3
    FILE_PATH=$4
    GET_BASE_PATH
    # 目标根目录：/downloads/completed 或 /downloads/recycle
    TARGET_DIR="${DOWNLOAD_PATH}/${path_type}"
    GET_RPC_INFO || exit 1
    if [[ ${FILE_NUM:-0} != 0 && -n $FILE_PATH ]]; then GET_FINAL_PATH; fi
}

# 事件脚本公共前置检查
# 磁力链接任务（FILE_NUM=0）或路径为空时直接退出（正常情况，不是错误）
# 路径计算失败（GET_PATH_INFO=error）时报错退出，避免对错误路径执行文件操作
GUARD_EVENT() {
    # 显式声明环境契约：未传参数（异常路径调用、aria2 极端情况）也不让 -eq 报错
    : "${FILE_NUM:=0}" "${FILE_PATH:=}"
    if [ "${FILE_NUM}" -eq 0 ] || [ -z "${FILE_PATH}" ]; then
        exit 0
    elif [ "${GET_PATH_INFO}" = "error" ]; then
        log_line ERROR 任务路径 "GID:${TASK_GID} GET TASK PATH ERROR!"
        exit 1
    fi
}
