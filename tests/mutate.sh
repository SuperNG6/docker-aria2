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
for mutation in reserved config-upgrade filter-all pause-disable http hook-registration http-nested magnet; do
    printf '\n验证原始镜像: %s\n' "${mutation}"
    TEST_ROOTFS="" TEST_ARTIFACTS="${ARTIFACTS}/baseline-${mutation}" bash "${TESTS}/run.sh" "${IMAGE}" "${VARIANT}" "${mutation}"
    overlay="${TEMP}/overlay-${mutation}"
    python3 - "${TESTS}/.." "${overlay}" "${mutation}" <<'PY'
from pathlib import Path
import sys
repo, overlay, mutation = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
changes = {
    'reserved': ('src/task.rs', 'b"completed" | ', ''),
    'config-upgrade': ('etc/cont-init.d/20-config', 'aria2-helper upgrade', 'cp /aria2/conf/setting.conf /config/setting.conf'),
    'filter-all': ('aria2/scripts/lib/filter.sh', 'if [ "${candidate_num}" -ge "${REAL_FILE_NUM}" ]; then', 'if false; then'),
    'pause-disable': ('aria2/scripts/pause.sh', '    # 等待期间关闭功能时，取消本次尚未执行的移动。\n    [ "${MPT}" = "true" ] || return 0', '    # mutation: 忽略等待期间关闭的开关'),
    'http': ('src/task.rs', 'else { first.clone() }', 'else { first.parent()?.to_owned() }'),
    'hook-registration': ('etc/cont-init.d/30-config', 'printf \'%s=%s\\n\' "${key}" "${value}" >> "${ARIA2_CONF}"', ':'),
    'http-nested': ('aria2/scripts/lib/files.sh', 'rmdir -- "${dir}" 2>/dev/null || break', 'break'),
    'magnet': ('aria2/scripts/lib/torrent.sh', 'backup-rename) target="${BAK_TORRENT_DIR}/${TASK_NAME}.torrent";', 'backup-rename) target="${BAK_TORRENT_DIR}/";'),
}
relative, before, after = changes[mutation]
if relative.startswith('src/'):
    import shutil
    context = overlay.parent / ('build-' + mutation)
    for item in ['Cargo.toml', 'Cargo.lock', 'root/aria2/conf/setting.conf']:
        (context / item).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(repo / item, context / item)
    shutil.copytree(repo / 'src', context / 'src')
    target = context / relative
    source = target.read_text()
else:
    source = (repo / 'root' / relative).read_text()
    target = overlay / relative
if source.count(before) != 1:
    raise SystemExit(f'变异位置已改变，需人工更新: {mutation}')
target.parent.mkdir(parents=True, exist_ok=True)
target.write_text(source.replace(before, after, 1))
target.chmod(0o755)
PY
    if [ -d "${TEMP}/build-${mutation}" ]; then
        # 仅导出修改后的 Rust 程序，不重新下载核心和 WebUI。
        (cat "${TESTS}/../Dockerfile"; printf '\nFROM scratch AS mutant\nCOPY --from=helper /aria2-helper /usr/local/bin/aria2-helper\n') |
            docker build --target mutant --output "type=local,dest=${overlay}" -f - "${TEMP}/build-${mutation}"
    fi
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
