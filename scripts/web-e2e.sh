#!/usr/bin/env bash
# Run the web e2e suite: build the debug binary, then drive Playwright with a
# kevy instance this script owns through scripts/test-suite.sh.
#
# Extra arguments go to `playwright test` (for example `--grep landing`).
# E2E_NETWORK=1 adds the @network specs (they need real internet).
# Ports are overridable; the defaults differ from the dev defaults.
# The run is isolated in a loopback-only network namespace (see E2E_NETNS below).
set -euo pipefail

# Run the suite in a private network namespace that holds only loopback. The
# browser reacts to host network changes (interfaces added or removed by
# containers, DHCP renewals) with net::ERR_NETWORK_CHANGED, which stops page
# loads in flight and stalls whichever test is running. Loopback traffic does
# not change with them. E2E_NETNS=0 turns this off (or where unshare cannot
# create a user namespace).
if [ "${E2E_NETNS:-1}" != "0" ] && [ -z "${E2E_IN_NETNS:-}" ] \
    && command -v unshare >/dev/null 2>&1 && unshare -rn true 2>/dev/null; then
    export E2E_IN_NETNS=1
    exec unshare -rn sh -c 'ip link set lo up || exit 1; exec "$0" "$@"' "$0" "$@"
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_PORT="${E2E_APP_PORT:-4310}"
VITE_PORT="${E2E_VITE_PORT:-5310}"
FIXTURE_PORT="${E2E_FIXTURE_PORT:-4410}"
export KEVY_TEST_PORT="${KEVY_TEST_PORT:-6410}"
export E2E_APP_PORT="$APP_PORT"
export E2E_VITE_PORT="$VITE_PORT"
export E2E_FIXTURE_PORT="$FIXTURE_PORT"

TMP_DIR="$(mktemp -d /tmp/opencode/bakawatch-e2e.XXXXXX)"
export E2E_DATABASE_URL="sqlite://$TMP_DIR/e2e.sqlite?mode=rwc"
export E2E_OUTPUT_DIR="${E2E_OUTPUT_DIR:-$TMP_DIR/artifacts}"

cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

require_free_port() {
    local port=$1
    if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
        echo "port $port is already in use; set E2E_APP_PORT/E2E_VITE_PORT/E2E_FIXTURE_PORT/KEVY_TEST_PORT" >&2
        exit 1
    fi
}

require_free_port "$APP_PORT"
require_free_port "$VITE_PORT"
require_free_port "$FIXTURE_PORT"
require_free_port "$KEVY_TEST_PORT"

cd "$ROOT"
cargo build

cd "$ROOT/web"
"$ROOT/scripts/test-suite.sh" --exec bunx playwright test "$@"
