# syntax=docker/dockerfile:1
#
# bakawatch single-image deploy: Rust API + static web/dist + yt-dlp binary.
# Base images pinned by digest (human-readable tag kept in comments).
#   rust:alpine             -> sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409
#   oven/bun:1.4.4-alpine   -> sha256:4cf82f5686b196504fe119db3fcd9185b191f82ece82c40680e597228ec6070a (1.4.4 tag exists; pinned bun version)
#   oven/bun:1.4.4-debian   -> sha256:93d5032fe06d163427822dc1598f420363759bb18155c9cc90eb1be05a64a19e (glibc; web-build ONLY, see below)
#   alpine:3.24.4           -> sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
# Compose pins valkey/valkey:9.1-alpine -> sha256:bf09d58e96d6b4524a15396b65b242bbe18beebbcc15a04d8ee75ddac62fae0b
# No UDP ports anywhere; only TCP 3000 is exposed.

ARG YTDLP_VERSION=2026.10.26

# ---- web build ----
# NOTE: glibc-based bun here, NOT alpine. The `typescript` package is the
# typescript-native-bridge fork whose platform addon
# (@typescript-native-bridge/linux-x64/native/bridge.node) is linked against
# glibc (DT_NEEDED libc.so.6); Bun-on-musl refuses to dlopen it
# (ERR_DLOPEN_FAILED, "even with gcompat"), so `bun run build` (vue-tsc)
# cannot run on oven/bun:alpine. The final runtime stage below is still Alpine.
FROM oven/bun:1.4.4-debian@sha256:93d5032fe06d163427822dc1598f420363759bb18155c9cc90eb1be05a64a19e AS web-build
WORKDIR /build/web
COPY web/package.json web/bun.lock ./
RUN --mount=type=cache,target=/root/.bun/install/cache \
    bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

# ---- rust build ----
# Layer order for cache hits:
#   1. Cargo.toml + Cargo.lock -> dependency layer (stub root crate,
#      `cargo build`). Rebuilt only when a dependency changes.
#   2. Real src/ -> rebuild only the root crate, reusing the
#      dependency artifacts that stay in /build/target inside the layer.
#      web/dist comes from the web-build stage: the release binary embeds it
#      (rust-embed reads the folder at compile time).
# The crates registry is also a BuildKit cache mount (downloads survive layer
# invalidation). The rust:alpine image keeps cargo in /usr/local/cargo.
# No openssl anywhere: current deps need no TLS in Rust (reqwest uses rustls).
FROM rust:alpine@sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409 AS rust-build
RUN apk add --no-cache musl-dev
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    mkdir -p src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked \
    && rm -rf src target/release/bakawatch target/release/deps/bakawatch-* \
              target/release/deps/libbakawatch-* target/release/.fingerprint/bakawatch-*
COPY src/ ./src/
COPY --from=web-build /build/web/dist ./web/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    touch src/lib.rs src/main.rs \
    && cargo build --release --locked \
    && cp target/release/bakawatch /tmp/bakawatch

# ---- final ----
FROM alpine:3.24.4@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
ARG YTDLP_VERSION=2026.10.26
# nodejs (apk provides v24 LTS, checked 24.22.3): yt-dlp JS runtime for YouTube
# (old app passes --js-runtimes node); tini as PID 1; ca-certificates for TLS;
# ffmpeg (ships ffprobe): server-side thumbnails (SYNC-147) and the duration
# probe (SYNC-152).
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
COPY --from=web-build /build/web/dist /app/web/dist
RUN adduser -D -u 10001 -g 10001 bakawatch
WORKDIR /app
USER 10001
ENV PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/api/health | grep -q '"ok":true'
ENTRYPOINT ["/sbin/tini","--"]
CMD ["bakawatch"]
