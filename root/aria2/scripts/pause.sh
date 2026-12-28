#!/usr/bin/env bash
# 下载暂停事件脚本
# aria2 在任务暂停时调用，参数：$1=GID $2=文件数量 $3=第一个文件路径
# 功能：MPT=true 时，等待 30 秒后确认任务仍为暂停状态，再移动到 /downloads/completed 目录
# 适用场景：暂停后手动整理文件，且不再恢复该任务
#
# ⚠ 重要：MPT=true 会破坏 aria2 的"暂停后恢复"能力
#    aria2 的恢复依赖原始 --dir 下的文件 + .aria2 控制文件；成功移动后会清理控制文件和匹配分片，任务文件位于
#    completed 后，后续 resume 找不到文件，会从头下载。
#    仅在确认"暂停 = 任务终结"语义时启用 MPT=true。

. "$(dirname "${BASH_SOURCE[0]}")/lib/event.sh"
LOAD_CONF || exit 1

# aria2 的 on-download-pause 不提供暂停原因。BT 文件筛选会短暂暂停任务以变更 select-file，
# 因此先等待 30 秒再查状态：已经恢复为 active/waiting 的任务不移动；仍 paused 才执行移动。
# 在后台执行，避免等待时间阻塞 aria2 对暂停 RPC 的响应。
RUN_PAUSE_HOOK() {
    [ "${MPT}" = "true" ] || return 0

    INIT_EVENT completed "$@"  # 初始化路径（目标目录：completed）
    GUARD_EVENT                 # 磁力/无效任务跳过；路径错误退出

    sleep 30
    LOAD_CONF || return 1
    # 等待期间关闭功能时，取消本次尚未执行的移动。
    [ "${MPT}" = "true" ] || return 0
    if ! GET_RPC_RESULT || ! GET_TASK_STATUS; then
        log_line WARNING 暂停任务 "无法确认暂停任务状态，跳过移动（GID=${TASK_GID}）"
        return 0
    fi
    if [ "${TASK_STATUS}" != "paused" ]; then
        log_line INFO 暂停任务 "暂停任务已恢复（状态=${TASK_STATUS}），跳过移动（GID=${TASK_GID}）"
        return 0
    fi
    # 暂停→恢复→再暂停会让同一任务有多个等待中的 hook。按 GID 加锁只让一个执行移动：
    # 跨盘移动是"复制后删源"，源路径在复制期间仍存在，不加锁会两个进程同时复制同一份数据。
    # 拿不到锁说明另一个 hook 正在移动；拿到锁后源路径已不存在说明已被移走。
    exec 9> "/tmp/aria2-pause-${TASK_GID}.lock"
    flock -n 9 || return 0
    [ -e "${SOURCE_PATH}" ] || return 0
    # 暂停整理视同完成，移动失败时保留续传数据和种子。
    MOVE=true MOVE_FILE || return 1
    CHECK_TORRENT
}

# 可被库测试 source；作为 aria2 hook 直接运行时才执行。
if [[ "${BASH_SOURCE[0]}" == "$0" && "${MPT}" = "true" ]]; then
    RUN_PAUSE_HOOK "$@" &
fi
