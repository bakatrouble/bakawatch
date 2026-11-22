#!/usr/bin/env bash
# Run the workspace test suite against a kevy server that this script owns:
# start it before the run, stop it after the run (also on failure or Ctrl-C).
# Extra arguments go to `cargo nextest run`.
set -euo pipefail

PORT="${KEVY_TEST_PORT:-6399}"
DATA_DIR="$(mktemp -d /tmp/opencode/kevy-suite.XXXXXX)"
KEVY_PID=""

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
cargo nextest run --workspace "$@"
