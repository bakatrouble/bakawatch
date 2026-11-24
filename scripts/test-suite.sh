#!/usr/bin/env bash
# Run the workspace test suite against a kevy server that this script owns:
# start it before the run, stop it after the run (also on failure or Ctrl-C).
# Extra arguments go to `cargo nextest run`.
#
# `--exec <cmd> [args...]` runs that command instead of `cargo nextest run`,
# with the same kevy lifecycle and the same VALKEY_TEST_URL export (the web
# e2e suite, scripts/web-e2e.sh, uses it).
set -euo pipefail

PORT="${KEVY_TEST_PORT:-6399}"
DATA_DIR="$(mktemp -d /tmp/opencode/kevy-suite.XXXXXX)"
KEVY_PID=""
EXEC_MODE=0

if [ "${1:-}" = "--exec" ]; then
    shift
    if [ "$#" -eq 0 ]; then
        echo "usage: $0 --exec <cmd> [args...]" >&2
        exit 2
    fi
    EXEC_MODE=1
fi

cleanup() {
    if [ -n "$KEVY_PID" ]; then
        kill "$KEVY_PID" 2>/dev/null || true
        wait "$KEVY_PID" 2>/dev/null || true
    fi
    rm -rf "$DATA_DIR"
}
trap cleanup EXIT INT TERM

# Pre-suite: start kevy and wait until it accepts connections.
kevy --port "$PORT" --no-aof --threads 1 --dir "$DATA_DIR" >"$DATA_DIR/kevy.log" 2>&1 &
KEVY_PID=$!
for _ in $(seq 1 100); do
    if (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then
        break
    fi
    sleep 0.1
done

export VALKEY_TEST_URL="redis://127.0.0.1:$PORT"

if [ "$EXEC_MODE" -eq 1 ]; then
    "$@"
else
    cargo nextest run --workspace "$@"
fi
