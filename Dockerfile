ARG S6_VERSION=s6v2
ARG ALPINE_VERSION=3.25.1
FROM superng6/alpine:${ALPINE_VERSION} AS base-s6v2
FROM superng6/alpine:${ALPINE_VERSION}-s6v3 AS base-s6v3

# 在构建机上交叉编译，避免 ARMv7 依赖目标平台的 Rust 工具链镜像。
FROM --platform=$BUILDPLATFORM rust:1.90-alpine AS helper
ARG TARGETARCH
ARG TARGETVARIANT
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY root/aria2/conf/setting.conf root/aria2/conf/setting.conf
RUN case "$TARGETARCH/$TARGETVARIANT" in \
        amd64/) target=x86_64-unknown-linux-musl ;; \
        arm64/*) target=aarch64-unknown-linux-musl ;; \
        arm/v7) target=armv7-unknown-linux-musleabihf ;; \
        386/) target=i686-unknown-linux-musl ;; \
        *) exit 1 ;; \
    esac \
    && rustup target add "$target" \
    && RUSTFLAGS="-C linker=rust-lld" cargo build --release --locked --target "$target" \
    && cp "target/$target/release/aria2-helper" /aria2-helper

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
    && ./aria2c --no-conf --help=#all > options \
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
    && echo "${VER}" > /tmp/ariang.ver


FROM base-${S6_VERSION}

ARG VARIANT=standard
ARG A2B_DEFAULT=false

LABEL maintainer="NG6"
ENV TZ=Asia/Shanghai UT=true SECRET=yourtoken CACHE=128M QUIET=true \
    SMD=true RUT=true PORT=6800 WEBUI=true WEBUI_PORT=8080 BTPORT=32516 \
    PUID=1026 PGID=100 CRA2B=2h A2B_DISABLE_LOG=false
ENV A2B=${A2B_DEFAULT}

COPY root/ /
COPY --from=helper --chmod=755 /aria2-helper /usr/local/bin/aria2-helper
COPY --from=builder /tmp/index.html       /www/index.html
COPY --from=builder /tmp/ariang.ver       /tmp/ariang.ver
COPY --from=builder /tmp/aria2c /usr/local/bin/aria2c
COPY --from=builder /tmp/core.version /tmp/build-info.json /aria2/

# 公共依赖：curl/wget 由基础镜像提供，此处只补基础镜像没有的包
RUN apk add --no-cache darkhttpd jq findutils \
    && test -s /etc/ssl/certs/ca-certificates.crt \
    && chmod a+x /usr/local/bin/aria2c

# a2b 变体：装额外包 + 拉 aria2b 二进制；standard 直接删空服务目录
RUN if [ "${VARIANT}" = "a2b" ]; then \
        apk add --no-cache iptables iptables-legacy ipset nodejs && \
        LATEST_URL=$(curl -fsSL -o /dev/null -w '%{url_effective}' \
          https://github.com/SuperNG6/aria2b/releases/latest) && \
        A2B_VER=${LATEST_URL##*/} && \
        [ -n "${A2B_VER}" ] && \
        curl -fsSL "https://github.com/SuperNG6/aria2b/releases/download/${A2B_VER}/aria2b" -o /usr/local/bin/aria2b && \
        chmod a+x /usr/local/bin/aria2b && \
        echo "${A2B_VER}" > /tmp/a2b.ver; \
    else \
        rm -rf /etc/services.d/aria2b; \
    fi

# 版本戳 + 清理
RUN { \
        echo "docker-aria2-$(date +%Y-%m-%d)"; \
        echo "docker-ariang-$(cat /tmp/ariang.ver)"; \
        if [ -f /tmp/a2b.ver ]; then echo "docker-aria2b-$(cat /tmp/a2b.ver)"; fi; \
    } > /aria2/build-date \
    && rm -rf /var/cache/apk/* /tmp/*

VOLUME /config /downloads

EXPOSE 8080 6800 32516 32516/udp
