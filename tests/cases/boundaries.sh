#!/usr/bin/env bash
path_aliases() {
    local alias result
    for alias in /downloads/ /downloads//completed /downloads/./recycle \
        /downloads/category/../move-failed /downloads/../config; do
        if IS_TASK_SOURCE_PATH "${alias}"; then die "不应接受路径: ${alias}"; fi
    done
    for alias in /downloads /downloads/ /downloads/./ /downloads/category/..; do
        result=$(
            DOWNLOAD_DIR="${alias}" TARGET_DIR=/downloads/completed
            FILE_PATH="${alias}/剧集 name/episode.mkv" FILE_NUM=2 INFO_HASH=abc123
            GET_FINAL_PATH || exit 1
            printf '%s|%s' "${SOURCE_PATH}" "${TARGET_PATH}"
        ) || die '正常 BT 路径计算失败'
        equal '/downloads/剧集 name|/downloads/completed' "${result}" "等价目录 ${alias}"
    done
}

config_copy_failure() {
    # 以 abc 身份阻止同目录创建临时文件，同时检查正式启动入口的退出码。
    printf 'move-task=dmof\nremove-task=recycle\n' > /config/setting.conf
    assert '保存旧配置快照' cp /config/setting.conf "${LOG_DIR}/before.conf"
    assert '禁止配置目录写入' chmod a-w /config
    local rc=0
    aria2-helper upgrade > "${LOG_DIR}/upgrade.log" 2>&1 || rc=$?
    if ( . /etc/cont-init.d/20-config ) > "${LOG_DIR}/init-failure.log" 2>&1; then
        die '配置升级失败时 20-config 必须返回非零'
    fi
    assert '恢复权限' chmod u+w /config
    assert '初始化失败应来自配置升级' grep -Fq '无法更新配置' "${LOG_DIR}/init-failure.log"
    [ "${rc}" -ne 0 ] || die '写入失败必须返回非零'
    same_file "${LOG_DIR}/before.conf" /config/setting.conf
    if compgen -G '/config/setting.conf.*.new' > /dev/null; then die '残留临时文件'; fi
}

move_target_unavailable() {
    # 用普通文件阻挡目标目录和回退目录，先观察两次移动都失败，再解除回退目录限制，
    # 不能因 stat 取不到目标设备号而误报磁盘空间不足。
    local task="${TEST_ROOT}/fallback-task" output
    assert '创建移动夹具' mkdir -p "${task}"
    assert '写入移动夹具' bash -c 'printf KEEP > "$1"' bash "${task}/keep.mp4"
    SOURCE_PATH="${task}"
    TARGET_PATH=/downloads/completed/${TEST_ROOT##*/}
    local INFO_HASH=0123456789abcdef0123456789abcdef01234567
    local dir="$task.aria2.parts" part="$INFO_HASH.2"
    assert '阻止创建目标和回退目录' touch "$TARGET_PATH" /downloads/move-failed
    mkdir "$dir"
    printf 'aria2-parts/1 %s 0 8192 16384\nDATA' "$part" > "$dir/$part"
    printf CONTROL > "$task.aria2"
    DOWNLOAD_DIR=/downloads
    FILE_PATH="${task}/keep.mp4"
    FILE_NUM=2
    MOVE=true
    CF=false
    if MOVE_FILE >/dev/null 2>&1; then die '两处均不可用时不应报告成功'; fi
    assert '两处都失败时记录回退错误' grep -Fq '[ERROR] [移动回退]' "$MOVE_LOG"
    equal KEEP "$(cat "$task/keep.mp4")" '移动失败保留主任务'
    equal CONTROL "$(cat "$task.aria2")" '移动失败保留控制文件'
    assert '移动失败保留分片' test -f "$dir/$part"
    assert '移除回退阻挡文件' rm /downloads/move-failed
    output=$(MOVE_FILE 2>&1) || die '回退移动应成功'
    absent "$task.aria2"
    absent "$dir"
    equal KEEP "$(cat /downloads/move-failed/fallback-task/keep.mp4)" '任务移入 move-failed'
    absent "${task}"
    assert '记录目标目录无法创建' grep -Fq '无法创建目标文件夹' "${MOVE_LOG}"
    [[ "${output}" != *"空间不足"* ]] || die '不应误报磁盘空间不足'
    if grep -Fq '空间不足' "${MOVE_LOG}"; then die '日志不应记录磁盘空间不足'; fi
}

crlf_settings() {
    # Windows 编辑器保存的 CRLF 配置也要生效；升级合并后写回的文件不再带 CR。
    local out
    assert '写入 CRLF 配置' bash -c 'printf "move-task=true\r\nremove-task=recycle\r\n" > /config/setting.conf'
    LOAD_CONF
    equal true "${MOVE}" 'CRLF move-task'
    equal recycle "${RMTASK}" 'CRLF remove-task'
    out=$(bash /etc/cont-init.d/11-version /config/aria2.conf /config/setting.conf 2>&1)
    [[ "${out}" == *"完成任务自动移动: [启用]"* ]] || die '横幅应识别 CRLF 配置值'
    assert '合并 CRLF 配置' aria2-helper upgrade
    assert '保留 CRLF 中的用户值' grep -Fxq move-task=true /config/setting.conf
    if grep -q $'\r' /config/setting.conf; then die '合并后的配置不应残留 CR'; fi
}

t_bt_parts() {
    local SOURCE_PATH="$TEST_ROOT/movie" DOWNLOAD_DIR="$TEST_ROOT" INFO_HASH=0123456789abcdef0123456789abcdef01234567
    local dir="$SOURCE_PATH.aria2.parts" target="$TEST_ROOT/target" part="$INFO_HASH.2"
    assert '建立分片夹具' mkdir -p "$SOURCE_PATH" "$target" "$dir"
    printf 'aria2-parts/1 %s 0 8192 16384\nDATA' "$part" > "$dir/$part"
    printf '用户文件' > "$dir/$INFO_HASH.3"
    ln -s "$dir/$INFO_HASH.3" "$dir/$INFO_HASH.4"
    printf 'aria2-parts/1 %s.backup.2 0 8192 16384\nDATA' "$INFO_HASH" > "$dir/$INFO_HASH.backup.2"
    printf '其他任务' > "$dir/other"
    assert '分片目录设为只读' chmod a-w "$dir"
    HANDLE_BT_PARTS
    assert '删除失败保留分片' test -f "$dir/$part"
    assert '分片删除警告留档' grep -Fq "[WARNING] [分片清理] 无法删除 BT 分片: $dir/$part" "$DELETE_LOG"
    assert '恢复分片目录权限' chmod u+w "$dir"
    assert "仅移动主目录" MOVE_SOURCE_PATH "$target"
    assert "主目录已移动" test -d "$target/movie"
    absent "$target/movie.aria2.parts"
    assert "单独移动主目录不处理分片" test -f "$dir/$part"
    assert "还原任务目录" mv "$target/movie" "$SOURCE_PATH"
    assert "回收任务和分片" MOVE_SOURCE_PATH "$target" recycle
    absent "$dir/$part"
    assert '不回收多段后缀文件' test -f "$dir/$INFO_HASH.backup.2"
    HANDLE_BT_PARTS
    assert '不删除多段后缀文件' test -f "$dir/$INFO_HASH.backup.2"
    assert '忽略非核心文件' test -f "$dir/$INFO_HASH.3"
    assert '忽略软链接' test -L "$dir/$INFO_HASH.4"
    assert '保留其他任务' test -f "$dir/other"
    SOURCE_PATH="$target/movie"
    assert '有效分片随任务回收' test -f "$SOURCE_PATH.aria2.parts/$part"
    assert '重名目标夹具' mkdir -p "$TEST_ROOT/conflict.aria2.parts"
    printf 'OLD' > "$TEST_ROOT/conflict.aria2.parts/$part"
    HANDLE_BT_PARTS "$TEST_ROOT/conflict.aria2.parts"
    equal OLD "$(cat "$TEST_ROOT/conflict.aria2.parts/$part")" '重名不覆盖'
    assert '回收冲突警告留档' grep -Fq '[WARNING] [分片回收]' "$RECYCLE_LOG"
    assert '冲突保留源分片' test -f "$SOURCE_PATH.aria2.parts/$part"
    assert '删除任务' REMOVE_SOURCE_PATH
    absent "$SOURCE_PATH.aria2.parts"
}

# 以 abc 权限验证删除结果与日志一致，并保证日志写入失败不改变操作结果。
t_event_logs() {
    local dir="$TEST_ROOT/readonly" out="$LOG_DIR/out" err="$LOG_DIR/err"
    local SOURCE_PATH="$dir/task"
    assert '创建控制文件目录' mkdir "$dir"
    assert '创建控制文件' touch "$SOURCE_PATH.aria2"
    assert '禁止删除' chmod a-w "$dir"
    if RM_ARIA2 > "$out" 2> "$err"; then die '控制文件删除失败应返回非零'; fi
    assert '控制文件仍在' test -f "$SOURCE_PATH.aria2"
    assert '失败没有成功输出' test ! -s "$out"
    assert '错误输出包含类型' grep -Fq '[控制文件清理]' "$err"
    assert '删除错误留档' grep -Fq "[ERROR] [控制文件清理] 删除控制文件失败: $SOURCE_PATH.aria2" "$DELETE_LOG"
    equal 1 "$(wc -l < "$DELETE_LOG")" '失败不得同时记成功'
    assert '恢复权限' chmod u+w "$dir"
    assert '清理控制文件' RM_ARIA2
    assert '成功记录类型' grep -Fq '[INFO] [控制文件清理]' "$DELETE_LOG"
    log_line INFO 文件过滤 $'a\\test\nb\r\e' > "$out"
    equal 1 "$(wc -l < "$CF_LOG")" '特殊字符不能拆分日志'
    assert '反斜杠保留、换行与颜色转义' grep -Fq '[INFO] [文件过滤] a\test\nb\r\e' "$CF_LOG"
    if grep -q $'\e' "$CF_LOG"; then die '磁盘日志不应包含颜色码'; fi
    assert '再次创建控制文件' touch "$SOURCE_PATH.aria2"
    DELETE_LOG="$dir" RM_ARIA2 > "$out" 2> "$err" || die '日志写入失败不应改变删除结果'
    absent "$SOURCE_PATH.aria2"
    assert '写入失败告警' grep -Fq '[日志写入]' "$err"
}

t_filter_failure() {
    local fault SOURCE_PATH DET=true
    for fault in count preview sort; do
        SOURCE_PATH=$(make_task "$fault" a.txt:1 b.txt:1) || die '准备预检夹具失败'
        assert '创建空目录' mkdir "$SOURCE_PATH/empty"
        reset_filter_vars
        EXCLUDE_FILE=txt
        if [[ $fault == count ]]; then
            assert '创建不可遍历目录' mkdir -m 000 "$SOURCE_PATH/locked"
        elif [[ $fault == preview ]]; then
            # 无效正则使第一条 find 失败，后面的有效规则不能继续删除。
            EXCLUDE_FILE='['
            KEYWORD_FILE=a
        else
            # shellcheck disable=SC2329
            sort() { return 2; }
        fi
        : > "$CF_LOG"
        DELETE_EXCLUDE_FILE && die "$fault 失败应返回非零"
        unset -f sort
        if [[ $fault == count ]]; then chmod 700 "$SOURCE_PATH/locked"; fi
        DELETE_EMPTY_DIR
        assert "$fault 失败保留 a.txt" test -f "$SOURCE_PATH/a.txt"
        assert "$fault 失败保留 b.txt" test -f "$SOURCE_PATH/b.txt"
        assert "$fault 失败保留空目录" test -d "$SOURCE_PATH/empty"
        assert "$fault 失败记录错误" grep -Fq '[ERROR] [过滤保护]' "$CF_LOG"
    done
}
