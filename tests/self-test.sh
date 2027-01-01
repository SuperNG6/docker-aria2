#!/usr/bin/env bash
# 验证测试工具本身会拒绝错误，防止重新引入“断言失败后仍然 PASS”。
set -euo pipefail
TESTS=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
TEMP=$(mktemp -d)
trap 'rm -rf "${TEMP}"' EXIT
for expression in 'assert "应当失败" false' 'equal expected actual "值不一致"' \
    'same_file /missing-test-file-a /missing-test-file-b'; do
    rc=0
    bash -c '. "$1"; CASE=self; eval "$2"; echo ASSERTION_WAS_IGNORED' \
        bash "${TESTS}/lib/assert.sh" "${expression}" > "${TEMP}/output" 2>&1 || rc=$?
    if [ "${rc}" -ne 1 ] || grep -q ASSERTION_WAS_IGNORED "${TEMP}/output" \
        || ! grep -Fq 'FAIL [self]' "${TEMP}/output"; then
        cat "${TEMP}/output" >&2
        echo '断言未可靠终止场景' >&2
        exit 1
    fi
done
echo 'PASS: 错误断言会结束场景，不会被后续成功命令覆盖'

# 只记录构建命令，让静态检查在没有 Docker 的环境也能验证标签和构建参数。
cat > "${TEMP}/docker" <<'MOCK'
#!/usr/bin/env bash
echo "$*" >> "$BUILD_LOG"
MOCK
chmod +x "${TEMP}/docker"
export RELEASE_LOCK='fixture-lock'
export PATH="${TEMP}:${PATH}" BUILD_LOG="${TEMP}/build.log" IMAGE=local/aria2 NO_CACHE=false
unset S6_VERSION
check_build() {
    : > "${BUILD_LOG}"
    bash "${TESTS}/../build.sh" "$@" > /dev/null
    diff -u - "${BUILD_LOG}"
}
check_build <<'EXPECTED'
build --force-rm --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v2 --build-arg VARIANT=standard --build-arg A2B_DEFAULT=false --tag local/aria2:latest .
EXPECTED
check_build all all <<'EXPECTED'
build --force-rm --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v2 --build-arg VARIANT=standard --build-arg A2B_DEFAULT=false --tag local/aria2:latest .
build --force-rm --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v2 --build-arg VARIANT=a2b --build-arg A2B_DEFAULT=true --tag local/aria2:a2b-latest .
build --force-rm --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v3 --build-arg VARIANT=standard --build-arg A2B_DEFAULT=false --tag local/aria2:latest-s6v3 .
build --force-rm --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v3 --build-arg VARIANT=a2b --build-arg A2B_DEFAULT=true --tag local/aria2:a2b-latest-s6v3 .
EXPECTED
S6_VERSION=s6v3 NO_CACHE=true check_build a2b <<'EXPECTED'
build --force-rm --no-cache --build-arg RELEASE_LOCK_B64=Zml4dHVyZS1sb2Nr --build-arg S6_VERSION=s6v3 --build-arg VARIANT=a2b --build-arg A2B_DEFAULT=true --tag local/aria2:a2b-latest-s6v3 .
EXPECTED
: > "${BUILD_LOG}"
rc=0
bash "${TESTS}/../build.sh" all invalid 2>/dev/null || rc=$?
if [[ $rc != 2 || -s $BUILD_LOG ]]; then
    echo '无效的 s6 版本必须在构建前拒绝' >&2
    exit 1
fi
rc=0
RELEASE_LOCK='' bash "${TESTS}/../build.sh" standard 2>/dev/null || rc=$?
if [[ $rc == 0 || -s $BUILD_LOG ]]; then
    echo '显式空发布锁必须失败，不得退回 latest' >&2
    exit 1
fi
echo 'PASS: 默认构建、四组镜像标签、环境变量、无效版本与空发布锁检查'
