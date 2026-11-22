#!/usr/bin/env bash
# Run the project gates in order and print how long each step took:
# cargo check, the test suite (scripts/test-suite.sh), fmt, clippy with
# default and no-default features, and the generated-docs comparison
# against HEAD. Step logs go to /tmp/opencode. Stops at the first failing
# check step; the later steps still run and report their own status.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOG_DIR="${GATE_LOG_DIR:-/tmp/opencode/gate}"
mkdir -p "$LOG_DIR"
cd "$ROOT" || exit 1

step() {
    local name=$1
    shift
    local t0 t1 rc
    t0=$(date +%s.%N)
    bash -c "$*" >"$LOG_DIR/$name.txt" 2>&1
    rc=$?
    t1=$(date +%s.%N)
    printf "%-13s rc=%-3s %6.1fs\n" "$name" "$rc" "$(echo "$t1 - $t0" | bc)"
    return "$rc"
}

if ! step check "timeout 900 cargo check --workspace --all-targets"; then
    grep -E "^(error|warning)" -A6 "$LOG_DIR/check.txt" | head -60
    echo "GATE FAIL: check"
    exit 1
fi

step tests "timeout 900 ./scripts/test-suite.sh --no-fail-fast"
sed 's/\x1b\[[0-9;]*m//g' "$LOG_DIR/tests.txt" | grep -E "Summary|^\s+FAIL|TIMEOUT" | sort -u | head -15

step fmt "cargo fmt --check"
step clippy "timeout 900 cargo clippy --all-targets --workspace -- -D warnings"
step clippy_nodef "timeout 900 cargo clippy --all-targets --workspace --no-default-features -- -D warnings"

if git show HEAD:src/docs/openapi.yaml 2>/dev/null | cmp -s - src/docs/openapi.yaml; then o=same; else o=DIFF; fi
if git show HEAD:src/docs/asyncapi.yaml 2>/dev/null | cmp -s - src/docs/asyncapi.yaml; then a=same; else a=DIFF; fi
echo "docs: openapi=$o asyncapi=$a"
grep -E "^(error|warning)" -A6 "$LOG_DIR/clippy.txt" | head -30
