# syntax=docker/dockerfile:1
FROM rust:1.100.1-slim-bookworm AS chef
WORKDIR /source
COPY docker/build-packages.txt /tmp/build-packages.txt
RUN apt-get update && xargs -a /tmp/build-packages.txt apt-get install -y --no-install-recommends \
    && rm -rf /var/lib/apt/lists/*
# cargo-chef compiles dependencies in their own layer, so a source change no
# longer rebuilds all of them.
RUN cargo install cargo-chef --locked --version 0.1.78
# Install the pinned toolchain once here instead of inside every build step.
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain

FROM chef AS sources
COPY Cargo.toml Cargo.lock ./
COPY build.rs ./
COPY assets ./assets
# Embedded with include_str! by src/http/cookie_bridge.rs.
COPY browser-connector ./browser-connector
COPY src ./src
COPY tests ./tests
COPY examples ./examples

FROM sources AS planner
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS test
# Two jobs keep local Docker Desktop builds within its memory limit; CI passes more.
ARG TEST_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=${TEST_BUILD_JOBS} CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
COPY --from=planner /source/recipe.json recipe.json
RUN cargo chef cook --locked --all-targets --recipe-path recipe.json
COPY --from=sources /source ./
ENV HTTP_PROXY="" HTTPS_PROXY="" ALL_PROXY="" NO_PROXY="127.0.0.1,localhost"
RUN cargo test --locked --all-targets

FROM chef AS release
COPY --from=planner /source/recipe.json recipe.json
RUN cargo chef cook --locked --release --recipe-path recipe.json
COPY --from=sources /source ./
RUN cargo build --locked --release

# Debian 12 has Mesa 22, whose software Vulkan driver leaves the window black.
FROM debian:trixie-slim AS runtime
COPY docker/runtime-packages.txt /tmp/runtime-packages.txt
RUN apt-get update && xargs -a /tmp/runtime-packages.txt apt-get install -y --no-install-recommends \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 1000 rustapi \
    && mkdir -p /data /tmp/runtime-rustapi \
    && chown rustapi:rustapi /data /tmp/runtime-rustapi \
    && chmod 700 /tmp/runtime-rustapi
# rfd uses the desktop portal for import/export file dialogs on Linux.
RUN apt-get update && apt-get install -y --no-install-recommends \
    xdg-desktop-portal xdg-desktop-portal-gtk \
    && rm -rf /var/lib/apt/lists/*
COPY --from=release /source/target/release/rustapi /usr/local/bin/rustapi
COPY LICENSE NOTICE /usr/share/doc/rustapi/
COPY packaging/linux/rustapi.desktop /usr/share/applications/
COPY assets/icons/hicolor /usr/share/icons/hicolor
# Brand the noVNC page: tab title and favicons instead of the noVNC defaults.
RUN for size in 16 24 32 48 64 128; do \
        for icon in /usr/share/novnc/app/images/icons/novnc-${size}x${size}.png; do \
            [ -e "$icon" ] && cp /usr/share/icons/hicolor/${size}x${size}/apps/rustapi.png "$icon"; \
        done; \
    done; \
    sed -i 's|<title>[^<]*</title>|<title>RustAPI</title>|' /usr/share/novnc/vnc.html
LABEL org.opencontainers.image.title="RustAPI" \
      org.opencontainers.image.description="Fast, file-based API testing client in the browser via noVNC" \
      org.opencontainers.image.source="https://github.com/wulfnb/rustapi" \
      org.opencontainers.image.licenses="GPL-3.0-or-later"
COPY docker/supervisord.conf /etc/rustapi/supervisord.conf
COPY docker/start-desktop.sh docker/healthcheck.py docker/check-portal.py docker/check-screen.py /usr/local/bin/
RUN chmod 755 /usr/local/bin/start-desktop.sh
ENV DISPLAY=:99 HOME=/home/rustapi RUSTAPI_DATA_DIR=/data \
    XDG_RUNTIME_DIR=/tmp/runtime-rustapi XDG_CURRENT_DESKTOP=GNOME
USER rustapi
EXPOSE 6080
VOLUME ["/data"]
HEALTHCHECK --interval=10s --timeout=5s --start-period=30s --retries=6 \
    CMD ["python3", "/usr/local/bin/healthcheck.py"]
CMD ["supervisord", "-c", "/etc/rustapi/supervisord.conf"]
