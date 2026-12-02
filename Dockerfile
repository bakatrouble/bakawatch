# syntax=docker/dockerfile:1
#
# bakawatch single-image deploy: Rust API plus the web bundle served from disk
# (`dir` feature). The binary does not embed the frontend, so a frontend change
# rebuilds only the web stage and the final copy. The Rust stage never sees
# web/ and stays cached.
# Base images pinned by digest (human-readable tag kept in comments).
#   rust:alpine             -> sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409
#   oven/bun:1.4.5-alpine   -> sha256:da816670775f4c2b4e990b6b1847cf5540dcdc721a42033dd331ce7a88ba6a3b (musl; web-build ONLY)
#   alpine:3.24.4           -> sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
# Compose pins valkey/valkey:9.1-alpine -> sha256:bf09d58e96d6b4524a15396b65b242bbe18beebbcc15a04d8ee75ddac62fae0b
# No UDP ports anywhere; only TCP 3000 is exposed.

# ---- web build ----
# bun 1.4.5, pinned by web/package.json `packageManager` and web/bun.lock.
# oven/bun:1.4.5-alpine (musl). The tsrs typecheck (`bun run typecheck`) runs on
# its @tsrs/linux-*-musl binary.
FROM oven/bun:1.4.5-alpine@sha256:da816670775f4c2b4e990b6b1847cf5540dcdc721a42033dd331ce7a88ba6a3b AS web-build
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
RUN bun run build
# Precompressed siblings for gzip clients, written here because the Rust build
# no longer sees dist/. Same rule as the root build.rs used: the text types
# listed below, and a `.gz` only when it is smaller than the original.
RUN find dist -type f \( -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.json' -o -name '*.svg' -o -name '*.map' -o -name '*.txt' \) \
    | while read -r file; do \
        gzip -9 -c "$file" > "$file.gz"; \
        if [ "$(stat -c %s "$file.gz")" -ge "$(stat -c %s "$file")" ]; then rm "$file.gz"; fi; \
      done

# ---- rust build ----
# The workspace has member crates under crates/, a root build.rs that reads
# their sources, and integration fixtures under tests/. No web/ files are copied:
# with the `dir` feature the binary reads web/dist at runtime, so nothing here
# depends on the frontend. Dependency reuse comes from BuildKit cache mounts
# (the registry, the git dependency db, and /build/target).
# No openssl anywhere: current deps need no TLS in Rust (reqwest uses rustls).
FROM rust:alpine@sha256:2cccd8b212b37dad15a555589c1b6787da4ab913fe24d8a9b2d99d3498869409 AS rust-build
# mold (Alpine package) links the release binary instead of GNU ld.
RUN apk add --no-cache musl-dev mold
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY crates/ ./crates/
COPY src/ ./src/
COPY tests/ ./tests/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --release --locked --no-default-features --features dir \
    && cp target/release/bakawatch /tmp/bakawatch

# ---- final ----
FROM alpine:3.24.4@sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf
ARG YTDLP_VERSION=2026.10.26
# deno (apk provides 2.7.4, checked 2.7.4-r2): yt-dlp JS runtime for YouTube;
# yt-dlp enables deno by default, so no --js-runtimes flag is needed. tini as
# PID 1; ca-certificates for TLS; ffmpeg (ships ffprobe): server-side
# thumbnails and the duration probe.
RUN apk add --no-cache ca-certificates deno tini ffmpeg
# Pinned yt-dlp standalone musl binary, checksum-verified (scripts/install-yt-dlp.sh).
COPY scripts/install-yt-dlp.sh /tmp/install-yt-dlp.sh
RUN sh /tmp/install-yt-dlp.sh "${YTDLP_VERSION}" && rm -f /tmp/install-yt-dlp.sh
COPY --from=rust-build /tmp/bakawatch /usr/local/bin/bakawatch
# The web bundle the server reads per request (SPA_DIST_DIR), with its .gz siblings.
COPY --from=web-build /build/web/dist /app/web/dist
RUN adduser -D -u 10001 -g 10001 bakawatch \
    && mkdir -p /app/data \
    && chown 10001:10001 /app/data
WORKDIR /app
# Git revision of this image, from `--build-arg GIT_SHA=$(git rev-parse HEAD)`.
# The server reads BAKAWATCH_GIT_SHA at runtime (GET /api/version) and the OCI
# label carries it for registries and tooling.
ARG GIT_SHA=""
# Version of this image, from the crate version: `--build-arg VERSION=<Cargo.toml version>`.
ARG VERSION=""
LABEL org.opencontainers.image.revision="${GIT_SHA}" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.source="https://github.com/bakatrouble/bakawatch"
ENV PORT=3000 \
    SPA_DIST_DIR=/app/web/dist \
    BAKAWATCH_GIT_SHA=${GIT_SHA}
USER 10001
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/api/health | grep -q '"ok":true'
ENTRYPOINT ["/sbin/tini","--"]
CMD ["bakawatch"]
