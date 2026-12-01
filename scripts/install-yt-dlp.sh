#!/bin/sh
# Install the pinned yt-dlp standalone musl binary to /usr/local/bin/yt-dlp.
#
# Usage: install-yt-dlp.sh <version>      e.g. install-yt-dlp.sh 2026.10.26
#
# The download is verified against the release's SHA2-256SUMS: a checksum
# mismatch aborts the install. Only x86_64 and aarch64 are supported (the
# musllinux assets).
set -eu

version="${1:?usage: install-yt-dlp.sh <version>}"

arch="$(uname -m)"
case "$arch" in
  x86_64) asset=yt-dlp_musllinux ;;
  aarch64) asset=yt-dlp_musllinux_aarch64 ;;
  *) echo "unsupported arch: $arch" >&2; exit 1 ;;
esac

base="https://github.com/yt-dlp/yt-dlp/releases/download/${version}"
workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT

wget -O "$workdir/$asset" "$base/$asset"
wget -O "$workdir/SHA2-256SUMS" "$base/SHA2-256SUMS"
(cd "$workdir" && awk -v a="$asset" '$2==a' SHA2-256SUMS | sha256sum -c -)

install -m 0755 "$workdir/$asset" /usr/local/bin/yt-dlp
/usr/local/bin/yt-dlp --version
