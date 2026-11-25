#!/usr/bin/env bash
# Run the project gates in order and print how long each step took:
# cargo check, the test suite (scripts/test-suite.sh), fmt, clippy with
# default and no-default features, cargo deny (advisories, licenses,
# sources, bans), the generated-docs comparison against
# HEAD, then the web checks (biome + eslint, vue-tsc, vitest) and the
# Playwright suite (scripts/web-e2e.sh). Step logs go to /tmp/opencode. Stops at the first failing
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

failed=()

if step tests "timeout 900 ./scripts/test-suite.sh --no-fail-fast"; then :; else failed+=(tests); fi
sed 's/\x1b\[[0-9;]*m//g' "$LOG_DIR/tests.txt" | grep -E "Summary|^\s+FAIL|TIMEOUT" | sort -u | head -15

if step fmt "cargo fmt --check"; then :; else failed+=(fmt); fi
if step clippy "timeout 900 cargo clippy --all-targets --workspace -- -D warnings"; then :; else failed+=(clippy); fi
if step clippy_nodef "timeout 900 cargo clippy --all-targets --workspace --no-default-features -- -D warnings"; then :; else failed+=(clippy_nodef); fi

if step deny "timeout 900 cargo deny check"; then :; else failed+=(deny); fi
if step machete "cargo machete"; then :; else failed+=(machete); fi
if step layout "python3 -I scripts/check-layout.py"; then :; else failed+=(layout); fi

if git show HEAD:src/docs/openapi.yaml 2>/dev/null | cmp -s - src/docs/openapi.yaml; then o=same; else o=DIFF; fi
if git show HEAD:src/docs/asyncapi.yaml 2>/dev/null | cmp -s - src/docs/asyncapi.yaml; then a=same; else a=DIFF; fi
echo "docs: openapi=$o asyncapi=$a"
[ "$o" = same ] && [ "$a" = same ] || failed+=(docs)
grep -E "^(error|warning)" -A6 "$LOG_DIR/clippy.txt" | head -30

# Web: biome + eslint, type check, unit tests, then the Playwright suite.
if step web_check "cd web && bun run check"; then :; else failed+=(web_check); fi
if step web_types "cd web && bunx vue-tsc --noEmit"; then :; else failed+=(web_types); fi
if step web_test "cd web && bun run test"; then :; else failed+=(web_test); fi
if step web_e2e "timeout 900 ./scripts/web-e2e.sh"; then :; else failed+=(web_e2e); fi
sed 's/\x1b\[[0-9;]*m//g' "$LOG_DIR/web_e2e.txt" | grep -E "^\s+[0-9]+ (passed|failed|skipped|flaky)|✘" | head -15

if [ "${#failed[@]}" -gt 0 ]; then
    echo "GATE FAIL: ${failed[*]}"
    exit 1
fi
echo "GATE PASS"
exit 0
