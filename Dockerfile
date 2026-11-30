# syntax=docker/dockerfile:1
#
# bakawatch single-image deploy: Rust API (web/dist embedded in the binary,
# gzipped at build time) + yt-dlp binary.
# Base images pinned by digest (human-readable tag kept in comments).
#   rust:alpine             -> sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409
#   node:24-bookworm-slim   -> sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 (glibc; web-build ONLY, see below)
#   alpine:3.24.4           -> sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
# Compose pins valkey/valkey:9.1-alpine -> sha256:bf09d58e96d6b4524a15396b65b242bbe18beebbcc15a04d8ee75ddac62fae0b
# No UDP ports anywhere; only TCP 3000 is exposed.

# ---- web build ----
# bun, pinned by web/package.json `packageManager` (bun 1.4.5) and web/bun.lock.
# NOTE: glibc-based node here, NOT alpine. The `typescript`
# package is the typescript-native-bridge fork whose platform addon
# (@typescript-native-bridge/linux-x64/native/bridge.node) is linked against
# glibc (DT_NEEDED libc.so.6); it cannot be dlopen'ed on musl, so `vue-tsc`
# cannot run on alpine. The final runtime stage below is still Alpine.
# node:24-bookworm-slim (node v24.22.3).
FROM node:24-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530 AS web-build
RUN npm install -g bun@1.4.5
WORKDIR /build/web
COPY web/package.json web/bun.lock ./
COPY web/packages/api/package.json ./packages/api/
COPY web/packages/app/package.json ./packages/app/
COPY web/packages/player/package.json ./packages/player/
COPY web/packages/shared/package.json ./packages/shared/
COPY web/packages/ui/package.json ./packages/ui/
COPY web/packages/core/package.json ./packages/core/
COPY web/packages/common/package.json ./packages/common/
COPY web/packages/account/package.json ./packages/account/
COPY web/packages/room/package.json ./packages/room/
COPY web/packages/playlist/package.json ./packages/playlist/
RUN --mount=type=cache,target=/root/.bun/install/cache \
    bun install --frozen-lockfile
COPY web/ ./
# Git revision for the footer (web/git-revision.ts); .git is not in the build
# context, so the caller passes `--build-arg GIT_SHA=$(git rev-parse HEAD)`.
ARG GIT_SHA=""
ENV GIT_SHA=${GIT_SHA}
RUN bun run build

# ---- rust build ----
# The workspace has member crates under crates/, a root build.rs that reads
# their sources, and integration fixtures under tests/, so the build context
# is the real layout. Dependency reuse comes from BuildKit cache mounts rather
# than a stub layer: the registry, the git dependency db (the easy-ffprobe
# fork is a git dependency), and /build/target persist across builds.
# web/dist comes from the web-build stage: build.rs gzips its compressible
# files in place, then the release binary embeds the folder, originals and
# .gz siblings alike (rust-embed reads it at compile time). Nothing from
# web/dist is copied into the final image; the binary is the only artifact.
# No openssl anywhere: current deps need no TLS in Rust (reqwest uses rustls).
FROM rust:alpine@sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409 AS rust-build
# mold (Alpine package) links the release binary instead of GNU ld. Measured with one
# root-crate recompile: release step 56.3 s with mold vs 58.8 s with GNU ld. Codegen
# dominates the step; the link is a small share.
RUN apk add --no-cache musl-dev mold
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"
# Git revision for telemetry (crates/telemetry/build.rs); .git is not in the
# build context, so the caller passes `--build-arg GIT_SHA=$(git rev-parse HEAD)`.
ARG GIT_SHA=""
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY crates/ ./crates/
COPY src/ ./src/
COPY tests/ ./tests/
COPY --from=web-build /build/web/dist ./web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --release --locked \
    && cp target/release/bakawatch /tmp/bakawatch

# ---- final ----
FROM alpine:3.24.4@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
ARG YTDLP_VERSION=2026.10.26
# nodejs (apk provides v24 LTS, checked 24.22.3): yt-dlp JS runtime for YouTube
# (old app passes --js-runtimes node); tini as PID 1; ca-certificates for TLS;
# ffmpeg (ships ffprobe): server-side thumbnails and the duration
# probe.
RUN apk add --no-cache ca-certificates nodejs tini ffmpeg
# Pinned yt-dlp standalone musl binary, verified against the release SHA2-256SUMS.
# Build fails on checksum mismatch.
RUN set -eu; \
    arch="$(uname -m)"; \
    case "$arch" in \
      x86_64) asset=yt-dlp_musllinux ;; \
      aarch64) asset=yt-dlp_musllinux_aarch64 ;; \
      *) echo "unsupported arch: $arch" >&2; exit 1 ;; \
    esac; \
    base="https://github.com/yt-dlp/yt-dlp/releases/download/${YTDLP_VERSION}"; \
    wget -O "/tmp/${asset}" "${base}/${asset}"; \
    wget -O /tmp/SHA2-256SUMS "${base}/SHA2-256SUMS"; \
    (cd /tmp && awk -v a="$asset" '$2==a' SHA2-256SUMS | sha256sum -c -); \
    install -m 0755 "/tmp/${asset}" /usr/local/bin/yt-dlp; \
    rm -f "/tmp/${asset}" /tmp/SHA2-256SUMS; \
    /usr/local/bin/yt-dlp --version
COPY --from=rust-build /tmp/bakawatch /usr/local/bin/bakawatch
RUN adduser -D -u 10001 -g 10001 bakawatch
WORKDIR /app
USER 10001
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/api/health | grep -q '"ok":true'
ENTRYPOINT ["/sbin/tini","--"]
CMD ["bakawatch"]
