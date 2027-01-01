#!/usr/bin/env bash
# 首个参数选变体，第二个参数选 s6 版本；默认构建 standard + s6v2。
# 与 CI 保持一致：a2b 构建必须同时传 VARIANT=a2b 和 A2B_DEFAULT=true。

set -euo pipefail

IMAGE="${IMAGE:-superng6/aria2}"
NO_CACHE="${NO_CACHE:-true}"
VARIANT="${1:-standard}"
S6_VERSION="${2:-${S6_VERSION:-s6v2}}"

DOCKER_ARGS=(--force-rm)
[ "${NO_CACHE}" = "true" ] && DOCKER_ARGS+=(--no-cache)

build_variant() {
    local version=$1 variant=$2 tag=$3 a2b_default=$4
    if [[ $version == s6v3 ]]; then tag+=-s6v3; fi
    echo "构建 ${IMAGE}:${tag} (S6_VERSION=${version}, VARIANT=${variant}, A2B_DEFAULT=${a2b_default})"
    docker build \
        "${DOCKER_ARGS[@]}" \
        --build-arg "RELEASE_LOCK_B64=${RELEASE_LOCK_B64}" \
        --build-arg "S6_VERSION=${version}" \
        --build-arg "VARIANT=${variant}" \
        --build-arg "A2B_DEFAULT=${a2b_default}" \
        --tag "${IMAGE}:${tag}" \
        .
}

if (( $# > 2 )) || [[ ! $VARIANT =~ ^(standard|a2b|all)$ || ! $S6_VERSION =~ ^(s6v2|s6v3|all)$ ]]; then
    echo "用法: $0 [standard|a2b|all] [s6v2|s6v3|all]" >&2
    echo "可选环境变量: IMAGE=superng6/aria2 NO_CACHE=true|false S6_VERSION=s6v2|s6v3|all" >&2
    exit 2
fi

# 同一次本地构建的全部变体共用一批发布制品。显式提供的锁不重新解析。
if [[ ! -v RELEASE_LOCK ]]; then
    RELEASE_LOCK=$(bash "$(dirname "${BASH_SOURCE[0]}")/scripts/release-lock.sh" prepare)
fi
[ -n "$RELEASE_LOCK" ] || { echo '缺少发布锁' >&2; exit 1; }

RELEASE_LOCK_B64=$(printf '%s' "$RELEASE_LOCK" | base64 | tr -d '\n')

for version in s6v2 s6v3; do
    [[ $S6_VERSION == all || $S6_VERSION == "$version" ]] || continue
    if [[ $VARIANT != a2b ]]; then
        build_variant "$version" standard latest false
    fi
    if [[ $VARIANT != standard ]]; then
        build_variant "$version" a2b a2b-latest true
    fi
done
