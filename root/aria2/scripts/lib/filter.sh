#!/usr/bin/env bash
# 文件过滤库：根据 /config/文件过滤.conf 的规则删除不需要的文件
# 仅在 CF=true（内容过滤启用）且任务目录内确有多个文件时生效
# 由 files.sh 的 MOVE_FILE 在移动前调用

# 探测任务源路径中的真实文件数。
# aria2 hook 传入的 FILE_NUM 偶尔与落盘内容不一致，不能用它决定是否过滤。
DETECT_REAL_FILE_NUM() {
    if [ -d "${SOURCE_PATH:-}" ] && IS_TASK_SOURCE_PATH "${SOURCE_PATH}"; then
        # 每个文件输出一个字节，遍历失败时不能使用部分计数。
        REAL_FILE_NUM=$(set -o pipefail; find "${SOURCE_PATH}" -type f -printf . | wc -c) || return 1
        REAL_FILE_NUM=${REAL_FILE_NUM//[[:space:]]/}
    elif [ -f "${SOURCE_PATH:-}" ] && IS_TASK_SOURCE_PATH "${SOURCE_PATH}"; then
        REAL_FILE_NUM=1
    else
        REAL_FILE_NUM=0
    fi
}

# 去掉值两端成对的单/双引号
_STRIP_OPTIONAL_QUOTES() {
    local value=$1
    case "${value}" in
        \"*\") value=${value:1:${#value}-2} ;;
        \'*\') value=${value:1:${#value}-2} ;;
    esac
    printf '%s' "${value}"
}

# 读取一条过滤规则的值；去掉 CRLF 的 CR，否则它会成为扩展名或正则的一部分而使规则失效。
# 必须锚定 ^key=：include-file 是 include-file-regex 的前缀，只锚 ^include-file
# 会把 regex 行的值也吞进 INCLUDE_FILE，拼进 find -iregex 后整条规则失效。
_filter_value() {
    grep "^$1=" "${FILTER_CONF}" | cut -d= -f2- | tr -d '\r'
}

# 从文件过滤配置读取规则到全局变量：最小文件大小、包含/排除扩展名、关键词、正则
LOAD_FILTER_CONF() {
    MIN_SIZE="$(_filter_value min-size)"                     # 小于此大小的文件将被删除（如 100k）
    INCLUDE_FILE="$(_filter_value include-file)"             # 只保留这些扩展名（如 mp4|mkv|avi）
    EXCLUDE_FILE="$(_filter_value exclude-file)"             # 删除这些扩展名（如 txt|jpg）
    KEYWORD_FILE="$(_filter_value keyword-file)"             # 文件名包含这些关键词则删除
    INCLUDE_FILE_REGEX="$(_filter_value include-file-regex)" # 只保留匹配此正则的文件
    EXCLUDE_FILE_REGEX="$(_filter_value exclude-file-regex)" # 删除匹配此正则的文件
    # 模板中的正则示例历史上带双引号；兼容已有配置，避免引号成为正则本身。
    INCLUDE_FILE_REGEX=$(_STRIP_OPTIONAL_QUOTES "${INCLUDE_FILE_REGEX}")
    EXCLUDE_FILE_REGEX=$(_STRIP_OPTIONAL_QUOTES "${EXCLUDE_FILE_REGEX}")
}

# 把 min-size 换算为字节数，非法值返回 1。
# find -size -N<单位> 会先把文件大小按单位向上取整再比较，-size -10M 会保留 9.5M 的文件；
# 换算成字节后用 c 单位比较，使"低于此大小"按实际字节数生效。单位沿用 find 的写法：
# 不带单位为 512 字节块，k/M/G 为 1024 进制（大小写均可），c 为字节，w 为双字节。
_MIN_SIZE_BYTES() {
    local number unit
    # 位数先限制在 18 位以内，避免 10# 解析本身溢出
    [[ "${1:-}" =~ ^([0-9]{1,18})([cwbkKmMgG]?)$ ]] || return 1
    number=$((10#${BASH_REMATCH[1]}))
    case "${BASH_REMATCH[2]}" in
        c)    unit=1 ;;
        w)    unit=2 ;;
        ''|b) unit=512 ;;
        k|K)  unit=1024 ;;
        m|M)  unit=$((1024 ** 2)) ;;
        g|G)  unit=$((1024 ** 3)) ;;
    esac
    # 乘积超过 2^62 会在 64 位整数运算中回绕成任意阈值，按非法值处理
    ((number <= (1 << 62) / unit)) || return 1
    printf '%s' "$((number * unit))"
}

# 按相同的 find 条件预览或删除匹配文件。
# 预览使用 NUL 分隔，既能安全处理特殊文件名，也能让多条规则的结果准确去重。
_filter_rule() {
    local action=$1
    shift
    if [ "${action}" = "preview" ]; then
        find "${SOURCE_PATH}" -type f "$@" -print0
    else
        _delete_filtered 文件过滤 -type f "$@"
    fi
}

# GNU find 对每个匹配项直接返回删除结果，NUL 分隔可保留文件名中的换行。
# -delete 对目录只执行 rmdir，即便有新文件写入也不会递归删除。
_delete_filtered() {
    local category=$1 result path
    shift
    find "${SOURCE_PATH}" -depth "$@" \
        \( -delete -printf 'INFO\0%p\0' -o -printf 'ERROR\0%p\0' \) |
        while IFS= read -r -d '' result && IFS= read -r -d '' path; do
            if [[ $result == INFO ]]; then
                log_line INFO "$category" "已过滤删除: $path"
            else
                log_line ERROR "$category" "过滤删除失败: $path"
            fi
        done
}

# 所有规则集中在这里，确保预判和实际删除使用完全相同的匹配条件。
_run_filter_rules() {
    local action=$1
    [ -z "${MIN_SIZE_BYTES}" ]     || _filter_rule "${action}" -size "-${MIN_SIZE_BYTES}c" || return 1
    [ -z "${EXCLUDE_FILE}" ]       || _filter_rule "${action}" -regextype posix-extended -iregex ".*\.(${EXCLUDE_FILE})" || return 1
    # find 的 -iregex 匹配完整路径；限定最后一个路径段，避免任务目录名命中后删光整个任务。
    [ -z "${KEYWORD_FILE}" ]       || _filter_rule "${action}" -regextype posix-extended -iregex ".*/[^/]*(${KEYWORD_FILE})[^/]*" || return 1
    [ -z "${INCLUDE_FILE}" ]       || _filter_rule "${action}" -regextype posix-extended ! -iregex ".*\.(${INCLUDE_FILE})" || return 1
    [ -z "${EXCLUDE_FILE_REGEX}" ] || _filter_rule "${action}" -regextype posix-extended -iregex "${EXCLUDE_FILE_REGEX}" || return 1
    [ -z "${INCLUDE_FILE_REGEX}" ] || _filter_rule "${action}" -regextype posix-extended ! -iregex "${INCLUDE_FILE_REGEX}" || return 1
    return 0
}

# 按过滤规则删除任务目录内不需要的文件
# 只在真实多文件任务（文件夹）中运行，防止 aria2 文件数错误导致误删或漏删
DELETE_EXCLUDE_FILE() {
    local candidate_num
    FILTER_DELETE_BLOCKED=true
    if ! DETECT_REAL_FILE_NUM; then
        log_line ERROR 过滤保护 "无法统计任务文件，已跳过本次过滤: $SOURCE_PATH"
        return 1
    fi
    FILTER_DELETE_BLOCKED=false
    [ "${REAL_FILE_NUM}" -gt 1 ] || return
    # min-size 写错时只忽略这一条规则；交给 find 会报错并让预览结果失真
    MIN_SIZE_BYTES=""
    if [ -n "${MIN_SIZE}" ] && ! MIN_SIZE_BYTES=$(_MIN_SIZE_BYTES "${MIN_SIZE}"); then
        MIN_SIZE_BYTES=""
        log_line WARNING 过滤规则 "无法识别 min-size=${MIN_SIZE}，已忽略该规则: ${SOURCE_PATH}"
    fi
    # 任一规则非空即进入删除流程（拼接判定比 6 个独立 -n 更紧凑）
    [ -n "${MIN_SIZE_BYTES}${INCLUDE_FILE}${EXCLUDE_FILE}${KEYWORD_FILE}${EXCLUDE_FILE_REGEX}${INCLUDE_FILE_REGEX}" ] || return

    # 预检任一环节失败都不能用部分结果放行删除。pipefail 仅在统计子进程内生效。
    FILTER_DELETE_BLOCKED=true
    if ! candidate_num=$(
        set -o pipefail
        _run_filter_rules preview | sort -zu | tr -cd '\0' | wc -c
    ); then
        log_line ERROR 过滤保护 "无法预检过滤结果，已跳过本次过滤: $SOURCE_PATH"
        return 1
    fi
    candidate_num=${candidate_num//[[:space:]]/}

    if [ "${candidate_num}" -ge "${REAL_FILE_NUM}" ]; then
        log_line WARNING 过滤保护 "过滤规则会删除当前任务全部文件，已跳过本次文件过滤: ${SOURCE_PATH}"
        return
    fi

    FILTER_DELETE_BLOCKED=false
    log_line INFO 过滤准备 "删除不需要的文件..."
    _run_filter_rules delete
}

# 删除过滤后遗留的空目录（DET=true 时启用）
DELETE_EMPTY_DIR() {
    if [ "${FILTER_DELETE_BLOCKED:-false}" != "true" ] \
        && [ "${DET}" = "true" ] && IS_TASK_SOURCE_PATH "${SOURCE_PATH}"; then
        log_line INFO 过滤准备 "删除任务中空的文件夹 ..."
        # -depth 确保先处理深层目录，避免父目录未空时报错
        _delete_filtered 空目录清理 -type d -empty
    fi
}
