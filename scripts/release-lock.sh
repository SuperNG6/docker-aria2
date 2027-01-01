#!/usr/bin/env bash
# 一次解析发布身份和资产摘要；各架构只使用同一批锁定数据。
set -euo pipefail

fail() { echo "Release 锁定失败: $*" >&2; exit 1; }
valid_tag() { [[ $1 =~ ^[a-zA-Z0-9][a-zA-Z0-9._-]*$ ]]; }
valid_sha() { [[ $1 =~ ^[0-9a-f]{40}$ ]]; }
valid_digest() { [[ $1 =~ ^[0-9a-f]{64}$ ]]; }

resolve_release() {
    local repo=$1 tag=$2 expected=$3 suffix=latest release real_tag ref refs commit
    if [[ -n "$tag" ]]; then
        valid_tag "$tag" || fail "无效标签（$repo）"
        suffix="tags/$tag"
    fi
    release=$(curl -fsSL "https://api.github.com/repos/SuperNG6/$repo/releases/$suffix")
    real_tag=$(jq -er '.tag_name | strings' <<< "$release")
    valid_tag "$real_tag" || fail "无效发布标签（$repo）"
    [[ -z "$tag" || "$real_tag" == "$tag" ]] || fail "标签不匹配（$repo）"
    jq -e '.draft == false and .prerelease == false' <<< "$release" >/dev/null ||
        fail "必须使用正式 Release（$repo $real_tag）"
    ref="refs/tags/$real_tag"
    refs=$(git ls-remote --tags "https://github.com/SuperNG6/$repo.git" "$ref" "$ref^{}")
    commit=$(awk -v ref="$ref" '$2 == ref { plain=$1 } $2 == ref "^{}" { peeled=$1 } END { print (peeled != "" ? peeled : plain) }' <<< "$refs")
    valid_sha "$commit" || fail "无法确认源码提交（$repo $real_tag）"
    [[ -z "$expected" || "$expected" == "$commit" ]] ||
        fail "源码提交与指定值不同（$repo $real_tag）"
    shift 3
    local assets='{}' file digest
    for file in "$@"; do
        [[ "$file" != @AllInOne ]] || file="AriaNg-$real_tag-AllInOne.zip"
        digest=$(jq -er --arg file "$file" '[.assets[] | select(.name == $file and .state == "uploaded")] |
            if length == 1 then .[0].digest | strings | select(test("^sha256:[0-9a-f]{64}$")) | ltrimstr("sha256:") else empty end' <<< "$release") ||
            fail "缺少唯一 SHA-256 资产（$repo $real_tag $file）"
        valid_digest "$digest" || fail "无效摘要（$repo $file）"
        assets=$(jq -c --arg file "$file" --arg digest "$digest" '. + {($file): $digest}' <<< "$assets")
    done
    jq -cn --arg tag "$real_tag" --arg commit "$commit" --argjson assets "$assets" '{tag:$tag,commit:$commit,assets:$assets}'
}

prepare() {
    local core_tag="" core_commit="" ui_tag="" ui_commit="" core ui
    if (($# != 0)); then
        (($# == 4)) || fail "需同时指定两个标签及对应的完整源码 SHA"
        core_tag=$1; core_commit=$2; ui_tag=$3; ui_commit=$4
        valid_tag "$core_tag" && valid_tag "$ui_tag" && valid_sha "$core_commit" && valid_sha "$ui_commit" ||
            fail "需同时指定两个有效标签及 40 位源码 SHA"
    fi
    core=$(resolve_release aria2 "$core_tag" "$core_commit" SHA256SUMS aria2-linux-{amd64,arm64,armv7,i386}.tar.gz)
    # 本地缺省选 latest；先确定 UI 标签才能定位 AllInOne 名称。
    ui=$(resolve_release AriaNg "$ui_tag" "$ui_commit" '@AllInOne')
    jq -cn --argjson core "$core" --argjson ui "$ui" '{core:$core,ui:$ui}'
}

# 摘要校验后再解析资产。不存在有效锁时不回退 latest。
fetch_asset() {
    local repo=$1 tag=$2 digest=$3 file=$4
    valid_tag "$tag" && valid_digest "$digest" || fail "无效资产锁（$repo $file）"
    curl -fsSL -o "$file" "https://github.com/SuperNG6/$repo/releases/download/$tag/$file"
    printf '%s  %s\n' "$digest" "$file" | sha256sum -c -
}
fetch() {
    local arch=$1 lock=${RELEASE_LOCK:?需要提供 prepare 生成的 RELEASE_LOCK}
    case "$arch" in amd64|arm64|armv7|i386) ;; *) fail "不支持的架构 $arch" ;; esac
    local core_tag core_commit core_file core_hash sums_hash ui_tag ui_commit ui_file ui_hash binary_hash
    core_tag=$(jq -er '.core.tag | strings' <<< "$lock")
    core_commit=$(jq -er '.core.commit | strings' <<< "$lock")
    ui_tag=$(jq -er '.ui.tag | strings' <<< "$lock")
    ui_commit=$(jq -er '.ui.commit | strings' <<< "$lock")
    valid_tag "$core_tag" && valid_tag "$ui_tag" && valid_sha "$core_commit" && valid_sha "$ui_commit" ||
        fail "无效标签或源码提交"
    core_file="aria2-linux-$arch.tar.gz"
    ui_file="AriaNg-$ui_tag-AllInOne.zip"
    core_hash=$(jq -er --arg file "$core_file" '.core.assets[$file] | strings' <<< "$lock")
    sums_hash=$(jq -er '.core.assets.SHA256SUMS | strings' <<< "$lock")
    ui_hash=$(jq -er --arg file "$ui_file" '.ui.assets[$file] | strings' <<< "$lock")
    valid_digest "$core_hash" && valid_digest "$sums_hash" && valid_digest "$ui_hash" ||
        fail "缺少有效摘要"
    fetch_asset aria2 "$core_tag" "$core_hash" "$core_file"
    fetch_asset aria2 "$core_tag" "$sums_hash" SHA256SUMS
    # 同一发布的 checksum 清单也必须和 API 锁定摘要一致。
    [[ $(awk -v file="$core_file" '$2 == file { print $1 }' SHA256SUMS) == "$core_hash" ]] ||
        fail "核心压缩包与 SHA256SUMS 不一致"
    tar -xOzf "$core_file" ./build-info.json > build-info.json
    tar -xOzf "$core_file" ./aria2c > aria2c
    binary_hash=$(jq -er --arg target "linux-$arch" --arg commit "$core_commit" '
        select(.target == $target and .commit == $commit) | .aria2c_sha256 | strings' build-info.json) ||
        fail "核心 build-info 的架构或源码提交不匹配"
    valid_digest "$binary_hash" || fail "无效的核心二进制摘要"
    printf '%s  aria2c\n' "$binary_hash" | sha256sum -c -
    fetch_asset AriaNg "$ui_tag" "$ui_hash" "$ui_file"
    if command -v busybox >/dev/null; then
        busybox unzip -p "$ui_file" index.html > index.html
    else
        unzip -p "$ui_file" index.html > index.html
    fi
    test -s index.html
    grep -Fq 'BitTorrent File Filter' index.html && grep -Fq 'bt-min-file-size' index.html ||
        fail "AriaNg $ui_tag 缺少 BitTorrent File Filter 能力，请先发布配套 AllInOne"
    # 核心来源、摘要和 UI 已全通过；此后才执行核心。
    chmod +x aria2c
    ./aria2c --no-conf --version > version
    ./aria2c --no-conf --help=#all > options
    grep -Fq 'BitTorrent File Filter' version && grep -Fq -- '--bt-min-file-size=' options ||
        fail "aria2 $core_tag 缺少 BitTorrent File Filter 能力，请先发布配套核心"
    for option in --bt-remove-unselected-file-immediately --bt-tracker-proxy= --retry-on-unknown; do
        grep -Fq -- "$option" options || fail "aria2 $core_tag 缺少 $option"
    done
    printf '%s\n' "$core_tag" > core.version
    printf '%s\n' "$ui_tag" > ariang.ver
    jq -c . <<< "$lock" > release-lock.json
}

case ${1:-} in
    prepare) shift; prepare "$@" ;;
    fetch) shift; (($# == 1)) || fail "请指定目标架构"; fetch "$1" ;;
    *) fail "用法: $0 prepare [core_tag core_commit ui_tag ui_commit] | fetch arch" ;;
esac
