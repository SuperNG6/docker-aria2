#!/usr/bin/env bash
# 在专用容器注入八个明确错误，检查场景是否真的能发现它们。工作区代码不变。
set -euo pipefail
TESTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
IMAGE=${1:-superng6/aria2:latest}
VARIANT=${2:-standard}
TEMP=$(mktemp -d)
ARTIFACTS=${TEST_ARTIFACTS:-"${TMPDIR:-/tmp}/aria2-mutations-$(date +%s)-$$"}
mkdir -p "${ARTIFACTS}"
printf '变异验证日志: %s\n' "${ARTIFACTS}"
trap 'rm -rf "${TEMP}"' EXIT
case "$(docker image inspect "$IMAGE" --format '{{.Architecture}}')" in
    amd64) target=x86_64-unknown-linux-musl ;;
    arm64) target=aarch64-unknown-linux-musl ;;
    arm) target=armv7-unknown-linux-musleabihf ;;
    *) echo '未支持的架构' >&2; exit 2 ;;
esac
# 每个变异复制原始源码，依赖和编译缓存仅在本轮临时目录共享。
mkdir -p "$TEMP/build/root/aria2/conf"
cp "$TESTS/../Cargo.toml" "$TESTS/../Cargo.lock" "$TEMP/build/"
cp "$TESTS/../root/aria2/conf/setting.conf" "$TEMP/build/root/aria2/conf/"
for mutation in reserved config-upgrade filter-all pause-disable http hook-registration http-nested magnet; do
    printf '\n验证原始镜像: %s\n' "${mutation}"
    TEST_ROOTFS="" TEST_ARTIFACTS="${ARTIFACTS}/baseline-${mutation}" bash "${TESTS}/run.sh" "${IMAGE}" "${VARIANT}" "${mutation}"
    overlay="${TEMP}/overlay-${mutation}"
    cp -R "$TESTS/../src" "$TEMP/build/"
    python3 - "$TEMP/build/src" "$mutation" <<'PY'
from pathlib import Path
import sys
changes = {
    'reserved': ('task.rs', 'b"completed" | ', ''),
    'config-upgrade': ('config.rs', 'Self::load(path)?.render()', 'TEMPLATE.to_string()'),
    'filter-all': ('filter.rs', 'if files.len() == total {', 'if false {'),
    'pause-disable': ('events.rs', 'if !self.settings.pause() {', 'if false {'),
    'http': ('task.rs', 'else { first.clone() }', 'else { first.parent()?.to_owned() }'),
    'hook-registration': ('init.rs', 'if !written[idx] && !value.is_empty() {', 'if false {'),
    'http-nested': ('storage.rs', 'if fs::remove_dir(parent).is_err() {', 'if true {'),
    'magnet': ('bt.rs', 'backup.join(named)', 'backup.join(format!("{hash}.torrent"))'),
}
name, before, after = changes[sys.argv[2]]
target = Path(sys.argv[1]) / name
source = target.read_text()
if source.count(before) != 1:
    raise SystemExit(f'变异位置已改变，需人工更新: {name}')
target.write_text(source.replace(before, after, 1))
PY
    RUSTFLAGS="-C linker=rust-lld" cargo build --manifest-path "$TEMP/build/Cargo.toml" --locked --target "$target"
    mkdir -p "$overlay/usr/local/bin"
    cp "$TEMP/build/target/$target/debug/aria2-helper" "$overlay/usr/local/bin/"
    chmod 755 "$overlay/usr/local/bin/aria2-helper"
    printf '注入错误: %s\n' "${mutation}"
    rc=0
    TEST_ROOTFS="${overlay}" TEST_ARTIFACTS="${ARTIFACTS}/mutant-${mutation}" \
        bash "${TESTS}/run.sh" "${IMAGE}" "${VARIANT}" "${mutation}" || rc=$?
    if [ "${rc}" -ne 1 ] \
        || ! grep -Fq "FAIL [${mutation}]" "${ARTIFACTS}/mutant-${mutation}/${mutation}/case.log"; then
        echo "变异未被有效断言捕获，或基础设施失败: ${mutation}" >&2
        exit 1
    fi
    printf 'CAUGHT %s\n' "${mutation}"
done
