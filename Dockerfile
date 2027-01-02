ARG S6_VERSION=s6v2
ARG ALPINE_VERSION=3.25.1
FROM superng6/alpine:${ALPINE_VERSION} AS base-s6v2
FROM superng6/alpine:${ALPINE_VERSION}-s6v3 AS base-s6v3

# 在构建机上交叉编译，避免 ARMv7 依赖目标平台的 Rust 工具链镜像。
FROM --platform=$BUILDPLATFORM rust:1.100.1-trixie AS helper
ARG TARGETARCH
ARG TARGETVARIANT
RUN --mount=type=bind,source=src,target=/build/src \
    --mount=type=bind,source=Cargo.toml,target=/build/Cargo.toml \
    --mount=type=bind,source=Cargo.lock,target=/build/Cargo.lock \
    --mount=type=bind,source=root/aria2/conf/setting.conf,target=/build/root/aria2/conf/setting.conf \
    cd /build && case "$TARGETARCH/$TARGETVARIANT" in \
        amd64/) target=x86_64-unknown-linux-musl ;; \
        arm64/*) target=aarch64-unknown-linux-musl ;; \
        arm/v7) target=armv7-unknown-linux-musleabihf ;; \
        386/) target=i686-unknown-linux-musl ;; \
        *) exit 1 ;; \
    esac \
    && echo "$target" > /rust-target \
    && rustup target add "$target" \
    && CARGO_TARGET_DIR=/tmp/target RUSTFLAGS="-C linker=rust-lld" cargo build --release --locked --target "$target" \
    && cp "/tmp/target/$target/release/aria2-helper" /aria2-helper

# 独立测试程序由 tests/run.sh 导出并注入匿名测试卷，发布阶段不依赖此层。
FROM helper AS contract-build
RUN --mount=type=bind,source=src,target=/build/src \
    --mount=type=bind,source=Cargo.toml,target=/build/Cargo.toml \
    --mount=type=bind,source=Cargo.lock,target=/build/Cargo.lock \
    --mount=type=bind,source=root/aria2/conf/setting.conf,target=/build/root/aria2/conf/setting.conf \
    cd /build \
    && target=$(cat /rust-target) \
    && CARGO_TARGET_DIR=/tmp/target RUSTFLAGS="-C linker=rust-lld" cargo test --locked --target "$target" --bin aria2-helper --no-run \
    && find "/tmp/target/$target/debug" -type f -name 'aria2_helper-*' -perm -100 -exec cp {} /contracts \; \
    && test -x /contracts

FROM scratch AS contracts
COPY --from=contract-build /contracts /contracts

FROM base-${S6_VERSION} AS builder

RUN case "$(uname -m)" in \
         x86_64)        ARCH=amd64 ;; \
         aarch64)       ARCH=arm64 ;; \
         armv7l)        ARCH=armv7 ;; \
         i386|i686)     ARCH=i386 ;; \
         *) echo "unsupported arch: $(uname -m)" >&2; exit 1 ;; \
       esac \
    && cd /tmp \
    && URL=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/SuperNG6/aria2/releases/latest) \
    && TAG=${URL##*/} && test -n "$TAG" \
    && BASE="https://github.com/SuperNG6/aria2/releases/download/$TAG" \
    && FILE="aria2-linux-${ARCH}.tar.gz" \
    && curl -fsSL -o "$FILE" "$BASE/$FILE" \
    && curl -fsSL -o SHA256SUMS "$BASE/SHA256SUMS" \
    && awk -v file="$FILE" '$2 == file { print $1 "  " file }' SHA256SUMS > core.sha256 \
    && test -s core.sha256 && sha256sum -c core.sha256 \
    && tar -xzf "$FILE" ./aria2c ./build-info.json \
    && echo "$TAG" > core.version \
    && ./aria2c --no-conf --version > version \
    && ./aria2c --no-conf --help=#all > options \
    && if ! grep -Fq 'BitTorrent File Filter' version || ! grep -Fq -- '--bt-min-file-size=' options; then \
        echo "aria2 $TAG 缺少 BitTorrent File Filter 标识或 --bt-min-file-size 选项，请先发布配套核心" >&2; exit 1; fi \
    && if ! grep -Fq -- '--download-history-db=' options; then \
        echo "aria2 $TAG 缺少 SQLite 下载历史选项，请先发布配套核心" >&2; exit 1; fi \
    && if ! grep -Fq 'aria2.archivePausedDownload' options; then \
        echo "aria2 $TAG 缺少暂停后移动归档接口，请先发布配套核心" >&2; exit 1; fi \
    && grep -q -- '--bt-remove-unselected-file-immediately' options \
    && grep -q -- '--bt-tracker-proxy=' options \
    && grep -q -- '--retry-on-unknown' options

RUN LATEST_URL=$(curl -fsSL -o /dev/null -w '%{url_effective}' \
             https://github.com/SuperNG6/AriaNg/releases/latest) \
    && VER=${LATEST_URL##*/} \
    && [ -n "${VER}" ] \
    && curl -fsSL -o /tmp/ariang.zip \
       "https://github.com/SuperNG6/AriaNg/releases/download/${VER}/AriaNg-${VER}-AllInOne.zip" \
    && busybox unzip -p /tmp/ariang.zip index.html > /tmp/index.html \
    && test -s /tmp/index.html \
    && if ! grep -Fq 'BitTorrent File Filter' /tmp/index.html || ! grep -Fq 'bt-min-file-size' /tmp/index.html; then \
        echo "AriaNg $VER 缺少 BitTorrent File Filter 标识或 bt-min-file-size 选项，请先发布配套 AllInOne" >&2; exit 1; fi \
    && if ! grep -Fq 'aria2.getDownloadHistory' /tmp/index.html && ! grep -Fq 'getDownloadHistory' /tmp/index.html; then \
        echo "AriaNg $VER 缺少下载历史接口，请先发布配套 AllInOne" >&2; exit 1; fi \
    && if ! grep -Fq 'incompleteManualMove' /tmp/index.html; then \
        echo "AriaNg $VER 缺少暂停后移动标识，请先发布配套 AllInOne" >&2; exit 1; fi \
    && echo "${VER}" > /tmp/ariang.ver


FROM base-${S6_VERSION}

ARG VARIANT=standard
ARG A2B_DEFAULT=false

LABEL maintainer="NG6"
ENV TZ=Asia/Shanghai UT=true SECRET=yourtoken CACHE=128M QUIET=true \
    SMD=true RUT=true PORT=6800 WEBUI=true WEBUI_PORT=8080 BTPORT=32516 \
    PUID=1026 PGID=100 CRA2B=false A2B_DISABLE_LOG=false
ENV A2B=${A2B_DEFAULT}

COPY root/ /
COPY --from=helper --chmod=755 /aria2-helper /usr/local/bin/aria2-helper
COPY --from=builder /tmp/index.html       /www/index.html
COPY --from=builder /tmp/ariang.ver       /tmp/ariang.ver
COPY --from=builder /tmp/aria2c /usr/local/bin/aria2c
COPY --from=builder /tmp/core.version /tmp/build-info.json /aria2/

# 公共依赖：curl/wget 由基础镜像提供，此处只补基础镜像没有的包
RUN apk add --no-cache darkhttpd \
    && test -s /etc/ssl/certs/ca-certificates.crt \
    && chmod a+x /usr/local/bin/aria2c \
    && mkdir -p /aria2/scripts \
    && for hook in start completed pause stop; do ln -s /usr/local/bin/aria2-helper "/aria2/scripts/$hook.sh" || exit 1; done

# Rust 版 aria2b 按目标平台分发静态程序，standard 不下载也不安装防火墙工具。
ARG TARGETARCH
ARG TARGETVARIANT
RUN <<'SH'
set -eu
if [ "$VARIANT" != a2b ]; then
    rm -rf /etc/services.d/aria2b
    exit 0
fi
case "$TARGETARCH/${TARGETVARIANT:-}" in
    amd64/)   arch=amd64 ;;
    arm64/*)  arch=arm64 ;;
    arm/v7)   arch=armv7 ;;
    *) echo "aria2b 不支持目标平台 $TARGETARCH/${TARGETVARIANT:-}" >&2; exit 1 ;;
esac
apk add --no-cache iptables iptables-legacy ipset
url=$(curl -fsSL -o /dev/null -w '%{url_effective}' https://github.com/SuperNG6/aria2b/releases/latest)
tag=${url##*/}
test -n "$tag"
base="https://github.com/SuperNG6/aria2b/releases/download/$tag"
binary="aria2b-linux-$arch"
curl -fsSL -o /tmp/aria2b.sums "$base/SHA256SUMS"
for file in "$binary" LICENSE licenses.tar.gz; do
    curl -fsSL -o "/tmp/$file" "$base/$file"
    awk -v file="$file" -v path="/tmp/$file" '$2 == file { print $1 "  " path }' /tmp/aria2b.sums > /tmp/aria2b.sha256
    test -s /tmp/aria2b.sha256
    sha256sum -c /tmp/aria2b.sha256
done
mv "/tmp/$binary" /usr/local/bin/aria2b
chmod 755 /usr/local/bin/aria2b
aria2b --version > /tmp/aria2b.version
grep -Fq "aria2b $tag " /tmp/aria2b.version
mkdir -p /usr/share/licenses/aria2b
mv /tmp/LICENSE /tmp/licenses.tar.gz /usr/share/licenses/aria2b/
echo "$tag" > /tmp/a2b.ver
rm /tmp/aria2b.sums /tmp/aria2b.sha256 /tmp/aria2b.version
SH

# 版本戳 + 清理
RUN { \
        echo "docker-aria2-$(date +%Y-%m-%d)"; \
        echo "docker-ariang-$(cat /tmp/ariang.ver)"; \
        if [ -f /tmp/a2b.ver ]; then echo "docker-aria2b-$(cat /tmp/a2b.ver)"; fi; \
    } > /aria2/build-date \
    && rm -rf /var/cache/apk/* /tmp/*

VOLUME /config /downloads

EXPOSE 8080 6800 32516 32516/udp
