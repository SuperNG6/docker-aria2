#!/usr/bin/env bash
# 统一事件日志：log_line 级别 类型 消息。每条记录只取一次时间，
# 终端仅给级别着色，磁盘写纯文本。批量过滤时使用 Bash 内建时间格式化。
log_line() {
    local level=$1 category=$2 msg=$3 file="" stamp color fd=1
    case "$level" in
        INFO)    color=32 ;;
        WARNING) color=33; fd=2 ;;
        ERROR)   color=31; fd=2 ;;
        *) return 1 ;;
    esac
    # 只有需要留档的操作写入对应文件，准备步骤和运行状态只输出到终端。
    case "$category" in
        文件移动|空间检查|移动回退) file=$MOVE_LOG ;;
        永久删除|重复任务清理|控制文件清理|分片清理|种子删除) file=$DELETE_LOG ;;
        文件回收|重名回收|分片回收|回收失败转删除) file=$RECYCLE_LOG ;;
        文件过滤|空目录清理|过滤规则|过滤保护) file=$CF_LOG ;;
    esac
    printf -v stamp '%(%Y/%m/%d %H:%M:%S)T' -1
    # 每条记录只占一行，文件名中的反斜杠按原文输出。
    msg=${msg//$'\n'/\\n}
    msg=${msg//$'\r'/\\r}
    msg=${msg//$'\e'/\\e}
    msg="[$category] $msg"
    printf '%s [\033[1;%sm%s\033[0m] %s\n' "$stamp" "$color" "$level" "$msg" >&"$fd" || :
    # 日志写入失败只告警，不能改变文件操作结果或触发回收失败退路。
    if [[ -n $file ]] && ! printf '%s [%s] %s\n' "$stamp" "$level" "$msg" >> "$file"; then
        log_line WARNING 日志写入 "无法写入日志文件: $file"
    fi
    return 0
}

# 删除任务没有移动目标，调用时传 no-target。
TASK_INFO() {
    local msg="${TASK_TYPE} 根下载路径: ${DOWNLOAD_PATH} 任务位置: ${SOURCE_PATH} 首个文件位置: ${FILE_PATH} 任务文件数量: ${FILE_NUM}"
    if [[ ${1:-} != no-target ]]; then
        msg+=" 移动至目标文件夹: ${TARGET_PATH}"
    fi
    log_line INFO 任务信息 "$msg"
}
