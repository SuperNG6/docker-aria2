#!/usr/bin/env bash
# 配置展示和 Tracker 从安装好的入口验证，库测试用同版本 Rust 测试程序。
set -eo pipefail
TESTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
CASE=${1:?需要库测试组名称}
. "${TESTS}/lib/assert.sh"
equal "$(id -u abc)" "$(id -u)" '库测试必须由 abc 执行'
LOG_DIR=$(mktemp -d)
trap 'rm -rf "$LOG_DIR"' EXIT
hdr() { printf '%s\n' "$*"; }
ok() { :; }
ng() { die "$*"; }
t_startup_banner_contract() {
    hdr "6. 启动信息的数据来源与脱敏"
    local fail="" conf setting missing out secret title
    conf="${LOG_DIR}/startup-aria2.conf"
    setting="${LOG_DIR}/startup-setting.conf"
    missing="${LOG_DIR}/missing-setting.conf"
    secret='startup-secret-must-not-leak'

    printf 'rpc-secure=true\nbt-tracker-proxy=socks5://private.example:1234\nbt-tracker-proxy-passwd=hidden-test\n' > "${conf}"
    printf '%s\n' \
        'remove-task=recycle' \
        'move-task=dmof' \
        'content-filter=false' \
        'delete-empty-dir=true' \
        'handle-torrent=backup-rename' \
        'remove-repeat-task=false' \
        'move-paused-task=true' \
        > "${setting}"

    out=$(SECRET="${secret}" PORT=16800 BTPORT=32517 \
        WEBUI=false WEBUI_PORT=18080 CACHE=512M QUIET=false \
        UT=false RUT=true CTU=https://tracker.example/list \
        SMD=false FA=trunc A2B=true CRA2B=false A2B_DISABLE_LOG=true \
        aria2-helper banner "${conf}" "${setting}" 2>&1)

    for title in '📦 镜像信息' '🌐 服务配置' '⚙️  下载核心' '🔄 Tracker 更新' '📂 任务管理' '🛡️  客户端管理' '📚 帮助链接' '✓ 启动配置检查完成'; do
        [[ $out == *"$title"* ]] || fail+=" $title"
    done
    [[ $out == *$'\033[1;36m'* && $out != *"安全警告"* ]] || fail+=" banner"
    [[ $out == *"bt-tracker-proxy: [启用]"* && $out == *"bt-remove-unselected-file-immediately=false"* ]] || fail+=" proxy"
    [[ $out != *private.example* && $out != *hidden-test* ]] || fail+=" proxy-secret"
    [[ $out == *"SuperNG6 核心: v"* ]] || fail+=" core"
    [[ "${out}" == *"RPC协议: HTTPS"* ]] || fail+=" rpc"
    [[ "${out}" == *"WEBUI_PORT=18080 · WEBUI=false"* ]] || fail+=" webui"
    [[ "${out}" == *"move-task=dmof"*"移至 /downloads/completed，跳过根目录单文件"* ]] \
        || fail+=" setting"
    [[ "${out}" == *"handle-torrent=backup-rename"*"重命名并备份至 /config/backup-torrent [SMD=false，仍处理已有的元数据种子]"* ]] \
        || fail+=" dependency"
    [[ "${out}" != *"(Aria2)"* ]] || fail+=" aria2-version"
    [[ "${out}" != *"${secret}"* ]] || fail+=" secret"

    # 与核心的配置解析一致：去除键值两端空白，同名键取最后一条。
    printf 'bt-remove-unselected-file-immediately=false\n  bt-remove-unselected-file-immediately = true  \r\n\tbt-tracker-proxy = socks5://private.example:1234 \r\n#bt-tracker-proxy=\n' > "$conf"
    out=$(aria2-helper banner "$conf" "$setting" 2>&1)
    [[ $out == *"bt-remove-unselected-file-immediately=true"* && $out == *"bt-tracker-proxy: [启用]"* && $out != *private.example* ]] || fail+=" whitespace"
    out=$(BT_TRACKER_PROXY='' aria2-helper banner "$conf" "$setting" 2>&1)
    [[ $out == *"bt-tracker-proxy: [禁用]"* ]] || fail+=" proxy-override"
    printf 'bt-remove-unselected-file-immediately\nbt-tracker-proxy =  \r\nbt-tracker-proxy-user=test\n' > "$conf"
    out=$(aria2-helper banner "$conf" "$setting" 2>&1)
    [[ $out == *"bt-remove-unselected-file-immediately=true"* && $out == *"bt-tracker-proxy: [禁用]"* ]] || fail+=" implicit-boolean"

    rm -f "${missing}"
    out=$(SECRET=randomXYZ123 aria2-helper banner \
        "${LOG_DIR}/missing-aria2.conf" "${missing}" 2>&1)
    [[ $out == *"bt-remove-unselected-file-immediately=true"* ]] || fail+=" immediate"
    [[ "${out}" == *"首次配置: 检测到配置文件缺失"* ]] \
        && [[ "${out}" == *"附加下载处理: 本次使用项目默认配置"* ]] \
        && [[ "${out}" != *"move-task="* ]] \
        || fail+=" first-start"

    out=$(SECRET=yourtoken aria2-helper banner "$conf" "$setting" 2>&1)
    [[ $out == *$'\033[1;31m'*'默认 RPC 令牌'*'openssl rand -hex 24'* ]] || fail+=" default-token"
    out=$(SECRET='' aria2-helper banner "$conf" "$setting" 2>&1)
    [[ $out == *"RPC 身份验证未启用"* ]] || fail+=" no-token"

    if [ -z "${fail}" ]; then
        ok "已有/首次配置展示正确，自定义 SECRET 未泄露"
    else
        ng "启动信息契约组异常:${fail}"
    fi
}

tracker() {
    local conf="$LOG_DIR/conf" one="$LOG_DIR/one" two="$LOG_DIR/two"
    printf 'listen-port=6881' > "$conf"
    printf 'udp://a.test:1,udp://b.test:2\n' > "$one"
    printf 'udp://b.test:2\r\nudp://c.test:3?key=a&b=c\r\n' > "$two"
    CTU="file://$one, file://$two" aria2-helper tracker file "$conf"
    grep -Fxq 'listen-port=6881' "$conf"
    grep -Fxq 'bt-tracker=udp://a.test:1,udp://b.test:2,udp://c.test:3?key=a&b=c' "$conf"
    cp "$conf" "$LOG_DIR/saved"
    if CTU="file://$LOG_DIR/missing" aria2-helper tracker file "$conf"; then die '无效源返回成功'; fi
    same_file "$conf" "$LOG_DIR/saved"
    # 子进程桩验证 curl 部分输出、镜像回退和 JSON-RPC 错误。
    cat > "$LOG_DIR/curl" <<'MOCK'
#!/usr/bin/env bash
case "${*: -1}" in
    *jsonrpc) cat >/dev/null; if [ "$BAD_RPC" = true ]; then echo '{"error":{"message":"Token NOT OK"}}'; else echo '{"result":"OK"}'; fi ;;
    https://partial.test/list) echo 'udp://partial.test:1'; exit 18 ;;
    https://cdn.jsdelivr.net/*) if [ "$PRIMARY_OK" = true ]; then echo 'udp://primary.test:1'; else echo '<html>error</html>'; fi ;;
    https://cf.trackerslist.com/*|https://valid.test/list) printf 'udp://valid.test:1\r\n\r\nudp://other.test:2\r\n' ;;
    *) exit 1 ;;
esac
MOCK
    chmod +x "$LOG_DIR/curl"
    export PATH="$LOG_DIR:$PATH"
    if CTU=https://partial.test/list aria2-helper tracker file "$conf"; then die '接受了截断响应'; fi
    same_file "$conf" "$LOG_DIR/saved"
    CTU='https://partial.test/list, https://valid.test/list' aria2-helper tracker file "$conf" 2>"$LOG_DIR/partial.log"
    grep -Fq '自定义来源第 1 项获取失败' "$LOG_DIR/partial.log"
    if grep -Fq 'partial.test' "$LOG_DIR/partial.log"; then die '日志泄露自定义来源'; fi
    grep -Fxq 'bt-tracker=udp://other.test:2,udp://valid.test:1' "$conf"
    CTU='' aria2-helper tracker file "$conf"
    grep -Fxq 'bt-tracker=udp://valid.test:1,udp://other.test:2' "$conf"
    CTU='' PRIMARY_OK=true aria2-helper tracker file "$conf"
    grep -Fxq 'bt-tracker=udp://primary.test:1' "$conf"
    aria2-helper tracker rpc
    if BAD_RPC=true aria2-helper tracker rpc; then die 'RPC 错误被当作成功'; fi
}

case "$CASE" in
    banner) t_startup_banner_contract ;;
    tracker) tracker ;;
    *)
        ARIA2_ISOLATED_TEST=yes "$TESTS/contracts" --ignored --exact "contracts::${CASE//-/_}" --nocapture 2>&1 | tee "$LOG_DIR/result"
        grep -Fq '1 passed' "$LOG_DIR/result" || die '未运行指定契约测试'
        if [ "$CASE" = logs ]; then grep -Fq '[日志写入]' "$LOG_DIR/result" || die '未告警'; fi ;;
esac
