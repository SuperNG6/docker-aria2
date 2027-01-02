#!/usr/bin/env bash
http_completion() {
    local gid
    # 同一容器中热修改设置；同一分类目录内保留一个未涉及的文件。
    mkdir -p /downloads/category
    printf 'NEIGHBOR\n' > /downloads/category/neighbor
    curl -fsS --max-time 3 http://127.0.0.1:8080/index.html -o /tmp/expected.html
    gid=$(add_http category/stay.html) || die 'HTTP 添加失败'
    wait_status "${gid}" complete
    eventually 15 '不移动 hook 完成' hook_idle
    same_file /tmp/expected.html /downloads/category/stay.html
    absent /downloads/completed/category/stay.html
    setting move-task true
    gid=$(add_http category/move.html) || die 'HTTP 添加失败'
    wait_status "${gid}" complete
    eventually 15 '完成文件移动' test -f /downloads/completed/category/move.html
    same_file /tmp/expected.html /downloads/completed/category/move.html
    absent /downloads/category/move.html
    same_file /tmp/expected.html /downloads/category/stay.html
    equal NEIGHBOR "$(cat /downloads/category/neighbor)" '分类目录其他文件保留'
    owner_is_abc /downloads/completed/category/move.html
    assert '记录移动结果' grep -Fq '/downloads/category/move.html -> /downloads/completed/category' /config/logs/move.log
}
bt_completion() {
    local mode=$1 gid options='{"check-integrity":"true"}'
    setting move-task true
    complete_fixture
    case "${mode}" in
        filter-partial)
            setting content-filter true
            mkdir /downloads/fixture-task/{empty,locked}
            touch /downloads/fixture-task/locked/blocked.txt
            chmod a-w /downloads/fixture-task/locked
            printf 'exclude-file=txt\nkeyword-file=remove\n' > /config/文件过滤.conf ;;
        filter-all)
            setting content-filter true
            printf 'exclude-file=txt\nkeyword-file=keep\n' > /config/文件过滤.conf
            mkdir /downloads/fixture-task/empty ;;
        selected|parts-no-move)
            if [ "$mode" = parts-no-move ]; then setting move-task false; fi
            local hash dir=/downloads/fixture-task.aria2.parts
            hash=$(torrent_hash multi) || die '读取种子哈希失败'
            [[ $hash =~ ^[0-9a-f]{40}$ ]] || die '种子哈希无效'
            assert '创建共享分片目录' mkdir "$dir"
            printf 'aria2-parts/1 %s.2 5 7 16384\nREMOVE\n' "$hash" > "$dir/$hash.2" || die '写入分片失败'
            options='{"check-integrity":"true","select-file":"1"}' ;;
    esac
    gid=$(add_torrent multi "${options}") || die 'BT 添加失败'
    wait_status "${gid}" complete
    if [ "$mode" = parts-no-move ]; then
        eventually 15 '关闭移动仍清理分片' test ! -e /downloads/fixture-task.aria2.parts
        same_file "${TESTS}/fixtures/keep.mp4" /downloads/fixture-task/keep.mp4
        absent /downloads/completed/fixture-task
        return
    fi
    eventually 15 'BT 完成移动' test -f /downloads/completed/fixture-task/keep.mp4
    eventually 15 'BT 移动后清理完成' hook_idle
    same_file "${TESTS}/fixtures/keep.mp4" /downloads/completed/fixture-task/keep.mp4
    absent /downloads/fixture-task
    owner_is_abc /downloads/completed/fixture-task/keep.mp4
    case "${mode}" in
        filter-partial)
            absent /downloads/completed/fixture-task/remove.txt
            assert '过滤删除记录包含时间戳和级别' grep -Eq \
                '^[0-9]{4}/[0-9]{2}/[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2} \[INFO\] \[文件过滤\] .*remove\.txt' /config/logs/文件过滤日志.log
            absent /downloads/completed/fixture-task/empty
            assert '记录空目录清理' grep -Fq '[INFO] [空目录清理] 已过滤删除: /downloads/fixture-task/empty' /config/logs/文件过滤日志.log
            assert '删不掉的文件随任务保留' test -f /downloads/completed/fixture-task/locked/blocked.txt
            assert '过滤失败单独留档' grep -Fq '[ERROR] [文件过滤] 过滤删除失败: /downloads/fixture-task/locked/blocked.txt' /config/logs/文件过滤日志.log ;;
        filter-all)
            same_file "${TESTS}/fixtures/remove.txt" /downloads/completed/fixture-task/remove.txt
            assert '保护时不清理空目录' test -d /downloads/completed/fixture-task/empty
            assert '记录整次过滤跳过' grep -Fq '会删除当前任务全部文件' /config/logs/文件过滤日志.log ;;
        selected)
            absent /downloads/fixture-task.aria2.parts
            absent /downloads/completed/fixture-task.aria2.parts ;;
    esac
}
single_bt() {
    local gid
    setting move-task true
    mkdir -p '/downloads/custom dir'
    cp "${TESTS}/fixtures/single.iso" '/downloads/custom dir/single.iso'
    printf NEIGHBOR > '/downloads/custom dir/neighbor'
    gid=$(add_torrent single '{"dir":"/downloads/custom dir/","check-integrity":"true"}') || die '单文件 BT 添加失败'
    wait_status "${gid}" complete
    eventually 15 '单文件 BT 移动' test -f '/downloads/completed/custom dir/single.iso'
    same_file "${TESTS}/fixtures/single.iso" '/downloads/completed/custom dir/single.iso'
    absent '/downloads/custom dir/single.iso'
    equal NEIGHBOR "$(cat '/downloads/custom dir/neighbor')" '保留自定义目录其他内容'
    # 从 completed 续种：任务已在目标根目录内，完成后不得再嵌套移动到 completed/completed
    gid=$(add_torrent single '{"dir":"/downloads/completed/custom dir","check-integrity":"true"}') || die '续种任务添加失败'
    wait_status "${gid}" complete
    consistently 5 '续种任务不嵌套移动' test ! -e /downloads/completed/completed
    eventually 15 '续种 hook 完成' hook_idle
    same_file "${TESTS}/fixtures/single.iso" '/downloads/completed/custom dir/single.iso'
}
move_storage() {
    local mode=$1 gid destination
    setting move-task true
    complete_fixture
    if [ "${mode}" = cross-device ]; then
        [ "$(stat -c %d /downloads)" != "$(stat -c %d /downloads/completed)" ] \
            || die '夹具错误：目标必须位于不同文件系统'
        # 过滤前超过 32 MiB 的目标卷容量，只有先按源路径过滤才能通过空间检查。
        setting content-filter true
        truncate -s 40M /downloads/fixture-task/discard.bin
        printf 'exclude-file-regex=^/downloads/fixture-task/discard[.]bin$\n' > /config/文件过滤.conf
        destination=/downloads/completed/fixture-task
    else
        chmod a-w /downloads/completed
        destination=/downloads/move-failed/fixture-task
    fi
    gid=$(add_torrent multi '{"check-integrity":"true"}') || die '存储场景添加任务失败'
    wait_status "${gid}" complete
    eventually 20 '文件移动到预期存储位置' test -f "${destination}/remove.txt"
    same_file "${TESTS}/fixtures/keep.mp4" "${destination}/keep.mp4"
    same_file "${TESTS}/fixtures/remove.txt" "${destination}/remove.txt"
    absent /downloads/fixture-task
    owner_is_abc "${destination}/keep.mp4"
    if [ "${mode}" = cross-device ]; then
        absent "$destination/discard.bin"
        absent /downloads/move-failed/fixture-task
        assert '按源路径过滤大文件' grep -Fq '已过滤删除: /downloads/fixture-task/discard.bin' /config/logs/文件过滤日志.log
    fi
    if [ "${mode}" = move-failure ]; then
        eventually 15 '移动回退完成' hook_idle
        assert '原目标失败记录源和目标' grep -Fq '[ERROR] [文件移动] 文件移动失败: /downloads/fixture-task -> /downloads/completed' /config/logs/move.log
        assert '回退成功记录实际落点' grep -Fq "[INFO] [移动回退] 已将文件移动至: /downloads/fixture-task -> $destination" /config/logs/move.log
        if grep -Fq '[ERROR] [移动回退]' /config/logs/move.log; then die '回退成功不应报告回退失败'; fi
    fi
}
repeat_task() {
    local gid
    # 拼写错误仍使用默认的去重策略。repeat-active 另测显式 true。
    setting remove-repeat-task flase
    mkdir /downloads/completed/fixture-task
    printf OLD > /downloads/completed/fixture-task/old
    gid=$(add_torrent multi) || die '重复任务添加失败'
    wait_status "${gid}" removed
    eventually 15 '重复任务清理完成' hook_idle
    absent /downloads/fixture-task
    equal OLD "$(cat /downloads/completed/fixture-task/old)" '已有副本完整'
    assert '保留原配置便于修正' grep -Fxq remove-repeat-task=flase /config/setting.conf
}
pause_task() {
    local mode=$1 gid hash history dir=/downloads/fixture-task.aria2.parts
    setting move-paused-task true
    gid=$(add_torrent multi) || die '暂停任务添加失败'
    wait_status "${gid}" active
    eventually 15 '活动任务落盘' test -f /downloads/fixture-task/remove.txt
    rpc aria2.pause "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" paused
    # 等待正式 pause hook 已进入睡眠，确保后续操作真的发生在等待窗口中。
    eventually 10 '暂停 hook 已启动' pgrep -f '^/usr/local/bin/aria2-helper worker pause( |$)'
    cp /downloads/fixture-task/keep.mp4 /tmp/paused-keep
    cp /downloads/fixture-task/remove.txt /tmp/paused-remove
    case "${mode}" in
        pause-fallback)
            chmod a-w /downloads/completed
            eventually 50 '暂停后回退' test -f /downloads/move-failed/fixture-task/keep.mp4
            eventually 15 '暂停整理退出' hook_idle
            same_file /tmp/paused-keep /downloads/move-failed/fixture-task/keep.mp4
            same_file /tmp/paused-remove /downloads/move-failed/fixture-task/remove.txt
            absent /downloads/fixture-task ;;
        pause-failure)
            # 移动失败不撤销过滤，确认暂停后仍清理控制文件、有效分片并处理种子。
            hash=$(torrent_hash multi) || die '读取暂停任务哈希失败'
            setting handle-torrent backup
            printf 'META' > "/downloads/$hash.torrent"
            mkdir -p "$dir" /downloads/move-failed
            printf 'KEEP' > "$dir/other"
            printf 'aria2-parts/1 %s.2 5 7 16384\nDATA' "$hash" > "$dir/$hash.2"
            chmod a-w /downloads/completed /downloads/move-failed
            setting content-filter true
            printf 'exclude-file=txt\n' > /config/文件过滤.conf
            eventually 50 '回退也失败' grep -Fq '依然失败' /config/logs/move.log
            eventually 15 '暂停整理退出' hook_idle
            absent /downloads/fixture-task.aria2
            absent /downloads/completed/fixture-task
            absent "$dir/$hash.2"
            equal KEEP "$(cat "$dir/other")" '移动失败也不碰其他分片'
            absent "/downloads/$hash.torrent"
            equal META "$(cat "/config/backup-torrent/$hash.torrent")" '移动失败仍备份种子'
            same_file /tmp/paused-keep /downloads/fixture-task/keep.mp4
            absent /downloads/fixture-task/remove.txt
            absent /downloads/move-failed/fixture-task ;;
        pause-move)
            # 暂停→恢复→再暂停：两个等待中的 hook 只能移动一次，后到的不得报移动失败
            rpc aria2.unpause "[\"${gid}\"]" >/dev/null
            wait_status "${gid}" active
            rpc aria2.pause "[\"${gid}\"]" >/dev/null
            wait_status "${gid}" paused
            hash=$(torrent_hash multi) || die '读取暂停任务哈希失败'
            mkdir -p "$dir"
            printf 'aria2-parts/1 %s.2 5 7 16384\nDATA' "$hash" > "$dir/$hash.2"
            printf KEEP > "$dir/other"
            eventually 50 '暂停后移动' test -f /downloads/completed/fixture-task/keep.mp4
            eventually 40 '暂停 hook 全部退出' hook_idle
            same_file /tmp/paused-keep /downloads/completed/fixture-task/keep.mp4
            same_file /tmp/paused-remove /downloads/completed/fixture-task/remove.txt
            absent /downloads/fixture-task
            absent /downloads/fixture-task.aria2
            absent "$dir/$hash.2"
            equal KEEP "$(cat "$dir/other")" '暂停整理不触碰其他分片'
            assert '暂停整理成功后移出下载队列' not_queued "$gid"
            if grep -q ERROR /config/logs/move.log; then die "重复的暂停 hook 不应记录移动失败: $(cat /config/logs/move.log)"; fi ;;
        pause-disable|pause-resume)
            if [ "${mode}" = pause-disable ]; then
                setting move-paused-task false
            else
                rpc aria2.unpause "[\"${gid}\"]" >/dev/null
                wait_status "${gid}" active
            fi
            consistently 35 '暂停取消后文件与控制文件留在原位' pause_files_preserved
            eventually 15 '暂停 hook 退出' hook_idle
            same_file /tmp/paused-keep /downloads/fixture-task/keep.mp4
            same_file /tmp/paused-remove /downloads/fixture-task/remove.txt ;;
    esac
    history=$(rpc aria2.getDownloadHistory '[{}]') || die '下载历史不可用'
    if [ "$mode" = pause-move ]; then
        assert '只归档一次，按已完成显示并保留真实进度' jq -e --arg gid "$gid" '
            [.result.items[] | select(.gid == $gid)] |
            length == 1 and .[0].status == "completed" and
            .[0].completionReason == "movedAfterPause" and
            .[0].incompleteManualMove == "true" and .[0].completedBytes == "0"
        ' <<< "$history"
    else
        assert '未移入 completed 不记历史' jq -e --arg gid "$gid" \
            'all(.result.items[]; .gid != $gid)' <<< "$history"
        if [ "$mode" != pause-resume ]; then
            assert '任务保留在暂停列表' status_is "$gid" paused
        fi
    fi
}
pause_files_preserved() {
    [ -f /downloads/fixture-task/keep.mp4 ] && [ -f /downloads/fixture-task/remove.txt ] \
        && [ -f /downloads/fixture-task.aria2 ] && [ ! -e /downloads/completed/fixture-task ]
}
stop_task() {
    local mode=$1 gid destination
    if [ "${mode}" = recycle-failure ]; then
        setting remove-task recycle
        # abc 无写权限，构造真实 mv 失败，不替换生产函数。
        chmod a-w /downloads/recycle
    elif [ "${mode}" = recycle-conflict ]; then
        setting remove-task recycle
        # 回收站里已有同名任务（如同一个种子删过一次）。
        mkdir /downloads/recycle/fixture-task
        printf OLD > /downloads/recycle/fixture-task/old
    else
        setting remove-task "${mode}"
    fi
    gid=$(add_torrent multi) || die '停止任务添加失败'
    wait_status "${gid}" active
    eventually 15 '活动文件落盘' test -f /downloads/fixture-task/remove.txt
    cp /downloads/fixture-task/keep.mp4 /tmp/stopped-keep
    cp /downloads/fixture-task/remove.txt /tmp/stopped-remove
    rpc aria2.forceRemove "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" removed
    eventually 15 '停止文件清理' test ! -e /downloads/fixture-task
    eventually 15 '停止 hook 完成' hook_idle
    absent /downloads/fixture-task.aria2
    if [ "${mode}" = recycle ]; then
        destination=/downloads/recycle/fixture-task
        same_file /tmp/stopped-keep "${destination}/keep.mp4"
        same_file /tmp/stopped-remove "${destination}/remove.txt"
        assert '记录回收结果' grep -Fq '已移至 /downloads/recycle:' /config/logs/recycle.log
    elif [ "${mode}" = recycle-conflict ]; then
        # 重名不能覆盖旧内容，也不能落到永久删除退路；新任务以带后缀的名字入站。
        equal OLD "$(cat /downloads/recycle/fixture-task/old)" '回收站旧内容保持不变'
        absent /downloads/recycle/fixture-task/keep.mp4
        destination=$(find /downloads/recycle -mindepth 1 -maxdepth 1 -name 'fixture-task.*')
        assert '新任务以新名字进入回收站' test -d "${destination}"
        same_file /tmp/stopped-keep "${destination}/keep.mp4"
        same_file /tmp/stopped-remove "${destination}/remove.txt"
        assert '记录回收结果' grep -Fq "[INFO] [重名回收] 已移至 /downloads/recycle: /downloads/fixture-task -> ${destination}" /config/logs/recycle.log
    elif [ "${mode}" = recycle-failure ]; then
        absent /downloads/recycle/fixture-task
        assert '永久删除前明确警告' grep -Fq '[WARNING] [回收失败转删除] 回收失败，将尝试永久删除: /downloads/fixture-task' /config/logs/recycle.log
        assert '记录已接受的永久删除退路' grep -Fq '已删除文件' /config/logs/recycle.log
    else
        absent /downloads/recycle/fixture-task
        assert '记录删除结果' grep -Fq '文件删除成功' /config/logs/delete.log
    fi
}
peer_complete() {
    local gid file
    # 内容全部来自 peer（其余完成场景是预置文件后校验通过），再走完成后移动。
    setting move-task true
    start_peer_seeder 0
    gid=$(add_torrent peer) || die 'peer 任务添加失败'
    wait_status "${gid}" complete
    eventually 15 '完成后移动' test -f /downloads/completed/peer-task/sub/d.bin
    eventually 15 'hook 完成' hook_idle
    for file in "${PEER_FILES[@]}"; do
        same_file "/tmp/seed/peer-task/${file}" "/downloads/completed/peer-task/${file}"
    done
    absent /downloads/peer-task
    absent /downloads/peer-task.aria2
}
repeat_active() {
    local gid attempt progressed=false
    # 与 repeat 相同的用户操作，但新任务真的在下载：去重删掉源目录后、RPC 移除任务前，
    # aria2 仍在收数据并回写控制文件，零进度的 repeat 场景看不到这段残留。
    setting remove-repeat-task true
    mkdir /downloads/completed/peer-task
    printf OLD > /downloads/completed/peer-task/old
    start_peer_seeder 100K
    # 去重只给任务约 3 秒；连接 peer 偶尔来不及，重加任务直到确实带着进度被取消。
    for attempt in 1 2 3; do
        gid=$(add_torrent peer) || die '重复任务添加失败'
        wait_status "${gid}" removed
        eventually 15 '重复任务清理完成' hook_idle
        if has_progress "${gid}"; then progressed=true; break; fi
        rpc aria2.removeDownloadResult "[\"${gid}\"]" >/dev/null
    done
    [ "${progressed}" = true ] || die '任务未在被取消前获得下载进度，场景没有验证到目标现场'
    absent /downloads/peer-task
    absent /downloads/peer-task.aria2
    assert '去重记录保留目录和清理路径' grep -Fq "completed 中已有同名任务: /downloads/completed/peer-task，将清理重复任务: /downloads/peer-task（GID=$gid）" /config/logs/delete.log
    assert '重复任务清理记录关联任务' grep -Fq "[INFO] [重复任务清理] 重复任务清理完成（GID=$gid）: /downloads/peer-task" /config/logs/delete.log
    equal OLD "$(cat /downloads/completed/peer-task/old)" '已有副本完整'
}
recycle_active() {
    local gid file
    # 回收一个已有部分进度的任务：文件整体入站，控制文件不残留。
    setting remove-task recycle
    start_peer_seeder 100K
    gid=$(add_torrent peer) || die '活动任务添加失败'
    eventually 30 '任务获得下载进度' has_progress "${gid}"
    rpc aria2.forceRemove "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" removed
    eventually 15 '停止文件清理' test ! -e /downloads/peer-task
    eventually 15 '停止 hook 完成' hook_idle
    absent /downloads/peer-task.aria2
    for file in "${PEER_FILES[@]}"; do
        assert "回收站保留 ${file}" test -f "/downloads/recycle/peer-task/${file}"
    done
    assert '记录回收结果' grep -Fq '已移至 /downloads/recycle:' /config/logs/recycle.log
}
reserved_directory() {
    local gid
    setting remove-task delete
    gid=$(add_torrent reserved '{"dir":"/downloads/"}') || die '共享目录任务添加失败'
    wait_status "${gid}" active
    eventually 15 '共享目录内任务落盘' test -f /downloads/completed/remove.txt
    rpc aria2.forceRemove "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" removed
    eventually 15 '停止 hook 退出' hook_idle
    assert '不对共享目录整删' test -f /downloads/completed/keep.mp4
    sentinels_unchanged
}
http_nested() {
    local gid
    # 单文件任务移走后，--out 带出的空子目录逐级清理；仍有内容的分类目录必须保留。
    setting move-task true
    curl -fsS --max-time 3 http://127.0.0.1:8080/index.html -o /tmp/expected.html
    mkdir -p '/downloads/剧集 [A]/其他'
    printf 'NEIGHBOR\n' > '/downloads/剧集 [A]/其他/neighbor'
    gid=$(add_http '剧集 [A]/第1季, 特别篇/a.html') || die 'HTTP 添加失败'
    wait_status "${gid}" complete
    eventually 15 '嵌套文件移动' test -f '/downloads/completed/剧集 [A]/第1季, 特别篇/a.html'
    eventually 15 '移动 hook 完成' hook_idle
    same_file /tmp/expected.html '/downloads/completed/剧集 [A]/第1季, 特别篇/a.html'
    absent '/downloads/剧集 [A]/第1季, 特别篇'
    equal NEIGHBOR "$(cat '/downloads/剧集 [A]/其他/neighbor')" '非空分类目录保留'
    gid=$(add_http 'OpenList/测试/b.html') || die 'HTTP 添加失败'
    wait_status "${gid}" complete
    eventually 15 '多级目录文件移动' test -f /downloads/completed/OpenList/测试/b.html
    eventually 15 '移动 hook 完成' hook_idle
    absent /downloads/OpenList
    owner_is_abc /downloads/completed/OpenList/测试/b.html
    # 停止路径同样清理：限速让 HTTP 任务保持活动，再按 remove-task=delete 删除。
    setting remove-task delete
    gid=$(add_http '删除/剧名/c.html' '{"max-download-limit":"1K"}') || die 'HTTP 添加失败'
    wait_status "${gid}" active
    eventually 15 '活动文件落盘' test -f '/downloads/删除/剧名/c.html.aria2'
    rpc aria2.forceRemove "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" removed
    eventually 15 '停止后删除并清理空目录' test ! -e /downloads/删除
    eventually 15 '停止 hook 完成' hook_idle
}
complex_bt() {
    local gid root="/downloads/completed/${COMPLEX_TASK}"
    # 多级目录 + 特殊字符名称：完整移动、按扩展名过滤、过滤后清理空目录。
    setting move-task true
    setting content-filter true
    printf 'exclude-file=txt\n' > /config/文件过滤.conf
    complex_fixture
    gid=$(add_torrent complex '{"check-integrity":"true"}') || die '复杂路径 BT 添加失败'
    wait_status "${gid}" complete
    eventually 15 '复杂路径移动' test -f "${root}/Season 2/第01集.mkv"
    eventually 15 '复杂路径过滤完成' hook_idle
    equal EPISODE1 "$(cat "${root}/Season 1/第01集 [1080p].mkv")" '第一季内容完整'
    equal EPISODE2 "$(cat "${root}/Season 2/第01集.mkv")" '第二季内容完整'
    absent "${root}/Season 1/Extras"
    absent "/downloads/${COMPLEX_TASK}"
    owner_is_abc "${root}/Season 1/第01集 [1080p].mkv"
}
magnet_default() {
    local hash gid follow
    # 零配置用户：不改 setting.conf，走磁力两阶段流程（元数据 → .torrent → 接续任务 → 完成）。
    # 默认 move-task=false、handle-torrent=backup-rename：内容留在原处，种子按任务名备份。
    start_seeder
    hash=$(torrent_hash multi)
    gid=$(add_magnet "${hash}") || die '磁力任务添加失败'
    wait_status "${gid}" complete
    follow=$(rpc aria2.tellStatus "[\"${gid}\"]" | jq -er '.result.followedBy[0]') || die '磁力任务未接续下载任务'
    wait_status "${follow}" complete
    eventually 15 '种子按任务名备份' test -f /config/backup-torrent/fixture-task.torrent
    eventually 15 'hook 完成' hook_idle
    equal "${hash}" "$(aria2c -S /config/backup-torrent/fixture-task.torrent | sed -n 's/^Info Hash: //p')" '备份种子即本任务'
    absent "/downloads/${hash}.torrent"
    same_file "${TESTS}/fixtures/keep.mp4" /downloads/fixture-task/keep.mp4
    same_file "${TESTS}/fixtures/remove.txt" /downloads/fixture-task/remove.txt
    absent /downloads/fixture-task.aria2
    absent /downloads/completed/fixture-task
}
inactive_files_kept() {
    [ -f /downloads/fixture-task/keep.mp4 ] && [ -f /downloads/fixture-task/remove.txt ]
}
forget_task() {
    # 已暂停任务被删除后不留记录，清除记录失败是预期内的。
    rpc aria2.removeDownloadResult "[\"$1\"]" >/dev/null 2>&1 || true
    rm -rf /downloads/fixture-task /downloads/fixture-task.aria2
}
stop_inactive() {
    local gid
    # aria2 只在活动任务停止时调用 hook；删除已暂停任务、移除已完成记录不发事件。
    # 固定已文档化的行为：remove-task=delete 时这两种操作都不动文件。
    setting remove-task delete
    gid=$(add_torrent multi) || die '活动任务添加失败'
    wait_status "${gid}" active
    eventually 15 '活动文件落盘' test -f /downloads/fixture-task/remove.txt
    rpc aria2.remove "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" removed
    eventually 15 '活动任务删除文件' test ! -e /downloads/fixture-task
    eventually 15 'hook 完成' hook_idle
    forget_task "${gid}"

    gid=$(add_torrent multi) || die '暂停任务添加失败'
    wait_status "${gid}" active
    eventually 15 '暂停前文件落盘' test -f /downloads/fixture-task/remove.txt
    rpc aria2.forcePause "[\"${gid}\"]" >/dev/null
    wait_status "${gid}" paused
    rpc aria2.remove "[\"${gid}\"]" >/dev/null
    eventually 15 '已暂停任务离开队列' not_queued "${gid}"
    consistently 5 '删除已暂停任务不动文件' inactive_files_kept
    forget_task "${gid}"

    complete_fixture
    gid=$(add_torrent multi '{"check-integrity":"true"}') || die '完成任务添加失败'
    wait_status "${gid}" complete
    eventually 15 'hook 完成' hook_idle
    rpc aria2.removeDownloadResult "[\"${gid}\"]" >/dev/null
    consistently 5 '移除已完成记录不动文件' inactive_files_kept
    equal 1 "$(grep -c '文件删除成功' /config/logs/delete.log)" '只有活动任务触发删除'
}

# 有进度后取消一个确实尚未完成的文件，再重新勾选并验证所有文件内容。
core_selection() {
    local gid files index path keep params file
    start_peer_seeder 128K
    gid=$(add_torrent peer '{"file-allocation":"prealloc","no-file-allocation-limit":"0"}') || die '添加筛选任务失败'
    eventually 30 '筛选前获得进度' has_progress "$gid"
    files=$(rpc aria2.getFiles "[\"$gid\"]")
    index=$(jq -er '[.result[] | select(.completedLength != .length)][0].index' <<< "$files")
    path=$(jq -er --arg i "$index" '.result[] | select(.index == $i).path' <<< "$files")
    assert '未完成文件已预分配' test -f "$path"
    keep=$(jq -r --arg i "$index" '[.result[].index | select(. != $i)] | join(",")' <<< "$files")
    params=$(jq -nc --arg gid "$gid" --arg keep "$keep" '[$gid,{"select-file":$keep}]')
    rpc aria2.changeOption "$params" >/dev/null
    eventually 10 '取消选择后立即清理' test ! -e "$path"
    wait_status "$gid" active
    rpc aria2.changeOption "[\"$gid\",{\"select-file\":\"1-4\"}]" >/dev/null
    wait_status "$gid" complete
    for file in "${PEER_FILES[@]}"; do
        same_file "/tmp/seed/peer-task/$file" "/downloads/peer-task/$file"
    done
}
