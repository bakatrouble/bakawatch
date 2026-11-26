#!/usr/bin/env python3
"""Run the project gates in order and print how long each step took.

    python3 -I scripts/gate.py

Steps: cargo check, the test suite (scripts/test-suite.py), fmt, clippy with
default and no-default features, cargo deny (advisories, licenses, sources,
bans), cargo machete, the layout check, the generated-docs comparison against
HEAD, then the web checks (biome + eslint, vue-tsc, vitest) and the Playwright
suite (scripts/web-e2e.py).

Step logs go to GATE_LOG_DIR (default /tmp/opencode/gate). A failing `check`
stops the run; every later step still runs and reports its own status, and the
summary lists all failed steps. Environment variables for the suites
(KEVY_TEST_PORT, E2E_*) pass through to the steps. Exit 0 on GATE PASS, 1
otherwise.
"""

import os
import pathlib
import re
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
WEB = ROOT / "web"
LOG_DIR = pathlib.Path(os.environ.get("GATE_LOG_DIR") or "/tmp/opencode/gate")
ANSI = re.compile(r"\x1b\[[0-9;]*m")
TIMEOUT = "900"


def strip_ansi(text: str) -> str:
    return ANSI.sub("", text)


def step(name: str, command: list[str], cwd: pathlib.Path = ROOT) -> int:
    """Run one step with its output in the log, and print name, rc and time."""
    log = LOG_DIR / f"{name}.txt"
    start = time.monotonic()
    with log.open("wb") as out:
        rc = subprocess.run(
            command,
            check=False,
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            stdout=out,
            stderr=subprocess.STDOUT,
        ).returncode
    if rc < 0:  # killed by a signal: report it the way a shell does
        rc = 128 - rc
    print(f"{name:<13} rc={rc!s:<3} {time.monotonic() - start:6.1f}s")
    return rc


def step_lines(name: str) -> list[str]:
    try:
        text = (LOG_DIR / f"{name}.txt").read_text(errors="replace")
    except OSError:
        return []
    return text.splitlines()


def excerpt(
    name: str, pattern: str, after: int, limit: int, ansi: bool = False
) -> None:
    """Print matching lines plus the following `after` lines, up to `limit`."""
    lines = step_lines(name)
    if ansi:
        lines = strip_ansi("\n".join(lines)).splitlines()
    rx = re.compile(pattern)
    printed = 0
    for index, line in enumerate(lines):
        if printed >= limit:
            break
        if not rx.search(line):
            continue
        for following in lines[index : index + after + 1]:
            if printed >= limit:
                break
            print(following)
            printed += 1


def summary(name: str, pattern: str, limit: int, unique: bool = False) -> None:
    """Print unique (or first) matching lines of a step log, ANSI stripped."""
    text = strip_ansi("\n".join(step_lines(name)))
    rx = re.compile(pattern)
    hits = [line for line in text.splitlines() if rx.search(line)]
    if unique:
        hits = sorted(set(hits))
    for line in hits[:limit]:
        print(line)


def head_matches(path: pathlib.Path) -> bytes | None:
    result = subprocess.run(
        ["git", "show", f"HEAD:{path}"], check=False, cwd=ROOT, capture_output=True
    )
    return result.stdout if result.returncode == 0 else None


def docs_same(name: str) -> bool:
    path = pathlib.Path("src") / "docs" / name
    head = head_matches(path)
    return head is not None and head == (ROOT / path).read_bytes()


def main() -> int:
    try:
        LOG_DIR.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        sys.stderr.write(f"gate: cannot create log directory {LOG_DIR}: {error}\n")
        return 1

    if step(
        "check", ["timeout", TIMEOUT, "cargo", "check", "--workspace", "--all-targets"]
    ):
        excerpt("check", r"^(error|warning)", 6, 60)
        print("GATE FAIL: check")
        return 1

    failed = []

    if step(
        "tests",
        ["timeout", TIMEOUT, str(ROOT / "scripts" / "test-suite.py"), "--no-fail-fast"],
    ):
        failed.append("tests")
    summary("tests", r"Summary|^\s+FAIL|TIMEOUT", 15, unique=True)

    if step("fmt", ["cargo", "fmt", "--check"]):
        failed.append("fmt")
    if step(
        "clippy",
        [
            "timeout",
            TIMEOUT,
            "cargo",
            "clippy",
            "--all-targets",
            "--workspace",
            "--",
            "-D",
            "warnings",
        ],
    ):
        failed.append("clippy")
    if step(
        "clippy_nodef",
        [
            "timeout",
            TIMEOUT,
            "cargo",
            "clippy",
            "--all-targets",
            "--workspace",
            "--no-default-features",
            "--",
            "-D",
            "warnings",
        ],
    ):
        failed.append("clippy_nodef")

    if step("deny", ["timeout", TIMEOUT, "cargo", "deny", "check"]):
        failed.append("deny")
    if step("machete", ["cargo", "machete"]):
        failed.append("machete")
    if step(
        "layout", [sys.executable, "-I", str(ROOT / "scripts" / "check-layout.py")]
    ):
        failed.append("layout")

    openapi = "same" if docs_same("openapi.yaml") else "DIFF"
    asyncapi = "same" if docs_same("asyncapi.yaml") else "DIFF"
    print(f"docs: openapi={openapi} asyncapi={asyncapi}")
    if openapi != "same" or asyncapi != "same":
        failed.append("docs")
    excerpt("clippy", r"^(error|warning)", 6, 30)

    # Web: biome + eslint, type check, unit tests, then the Playwright suite.
    if step("web_check", ["bun", "run", "check"], cwd=WEB):
        failed.append("web_check")
    if step("web_types", ["bunx", "vue-tsc", "--noEmit"], cwd=WEB):
        failed.append("web_types")
    if step("web_test", ["bun", "run", "test"], cwd=WEB):
        failed.append("web_test")
    if step("web_e2e", ["timeout", TIMEOUT, str(ROOT / "scripts" / "web-e2e.py")]):
        failed.append("web_e2e")
    summary("web_e2e", r"^\s+[0-9]+ (passed|failed|skipped|flaky)|✘", 15)

    if failed:
        print(f"GATE FAIL: {' '.join(failed)}")
        return 1
    print("GATE PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
