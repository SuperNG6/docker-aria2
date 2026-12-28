#!/usr/bin/env bash
# Rust 迁移期间用 NUL 传递字段，避免命令替换吞掉换行或把用户值当成脚本执行。
SETTING_CONF=/config/setting.conf

# 显式等待进程替换，既检查退出码也拒绝被截断的结果。
READ_HELPER() {
    local expected=$1 fd pid
    local -n fields=$2
    shift 2
    exec {fd}< <("$@") || return 1
    pid=$!
    mapfile -d '' -t fields <&"$fd"
    exec {fd}<&-
    wait "$pid" && (( ${#fields[@]} == expected ))
}

LOAD_CONF() {
    local -a values
    if ! READ_HELPER 7 values aria2-helper settings "$SETTING_CONF"; then
        log_line ERROR 配置 "无法读取配置: $SETTING_CONF"
        return 1
    fi
    RMTASK=${values[0]} MOVE=${values[1]} CF=${values[2]} DET=${values[3]}
    TOR=${values[4]} RRT=${values[5]} MPT=${values[6]}
}
