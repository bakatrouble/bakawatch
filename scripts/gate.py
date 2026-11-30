#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["sh>=2"]
# ///
"""Run the project gates in order and print how long each step took.

    mise run gate

Steps: cargo check, the test suite (scripts/test-suite.py), fmt, clippy with
default and no-default features, cargo deny (advisories, licenses, sources,
bans), cargo machete, the layout check, the task-id check (no SYNC-nnn), the generated-docs comparison against
HEAD, then the web checks (vp fmt, vp lint, tsrs typecheck, vitest) and the Playwright
suite (scripts/web-e2e.py).

Step logs go to GATE_LOG_DIR (default /tmp/opencode/gate). A failing `check`
stops the run; every later step still runs and reports its own status, and the
summary lists all failed steps. Environment variables for the suites
(KEVY_TEST_PORT, E2E_*) pass through to the steps. Exit 0 on GATE PASS, 1
otherwise.

A step over its timeout is reported as rc=124 (as GNU timeout reports it). The
timeout signals the step's own process only; GNU timeout also signalled the
process group.
"""

import os
import pathlib
import re
import signal
import sys
import time

import sh

ROOT = pathlib.Path(__file__).resolve().parent.parent
WEB = ROOT / "web"
SCRIPTS = ROOT / "scripts"
LOG_DIR = pathlib.Path(os.environ.get("GATE_LOG_DIR") or "/tmp/opencode/gate")
ANSI = re.compile(r"\x1b\[[0-9;]*m")
TIMEOUT = 900
TIMEOUT_RC = 124
MISSING_RC = 127

# Every exit status and every signal death is reported through `exit_code`;
# none of them is raised as an exception.
ANY_EXIT = range(-64, 256)


def strip_ansi(text: str) -> str:
    return ANSI.sub("", text)


def exit_code(code: int) -> int:
    """Shell-style exit code for a process exit code (negative means a signal)."""
    return 128 - code if code < 0 else code


def run_logged(
    program: str,
    args: list[str],
    log: pathlib.Path,
    cwd: pathlib.Path,
    timeout: int | None,
) -> int:
    """Run a command with stdout and stderr in `log`; return its exit code."""
    try:
        command = sh.Command(program)
    except sh.CommandNotFound:
        return MISSING_RC
    with log.open("wb") as out, open(os.devnull, "rb") as stdin:
        try:
            running = command(
                *args,
                _cwd=cwd,
                _in=stdin,
                _out=out,
                _err_to_out=True,
                _ok_code=ANY_EXIT,
                _return_cmd=True,
                _timeout=timeout,
                _timeout_signal=signal.SIGTERM,
            )
        except sh.TimeoutException:
            return TIMEOUT_RC
    return exit_code(running.exit_code)


def step(
    name: str,
    program: str,
    args: list[str],
    cwd: pathlib.Path = ROOT,
    timeout: int | None = None,
) -> int:
    """Run one step with its output in the log, and print name, rc and time."""
    log = LOG_DIR / f"{name}.txt"
    start = time.monotonic()
    rc = run_logged(program, args, log, cwd, timeout)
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
    """The content of `path` at HEAD, or None if git has no such file."""
    try:
        result = sh.git(
            "show",
            f"HEAD:{path}",
            _cwd=ROOT,
            _ok_code=ANY_EXIT,
            _tty_out=False,
            _return_cmd=True,
        )
    except sh.CommandNotFound:
        return None
    return result.stdout if result.exit_code == 0 else None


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
        "check",
        "cargo",
        ["check", "--workspace", "--all-targets"],
        timeout=TIMEOUT,
    ):
        excerpt("check", r"^(error|warning)", 6, 60)
        print("GATE FAIL: check")
        return 1

    failed = []

    if step(
        "tests",
        sys.executable,
        ["-I", str(SCRIPTS / "test-suite.py"), "--no-fail-fast"],
        timeout=TIMEOUT,
    ):
        failed.append("tests")
    summary("tests", r"Summary|^\s+FAIL|TIMEOUT", 15, unique=True)

    if step("fmt", "cargo", ["fmt", "--check"]):
        failed.append("fmt")
    if step(
        "clippy",
        "cargo",
        [
            "clippy",
            "--all-targets",
            "--workspace",
            "--",
            "-D",
            "warnings",
        ],
        timeout=TIMEOUT,
    ):
        failed.append("clippy")
    if step(
        "clippy_nodef",
        "cargo",
        [
            "clippy",
            "--all-targets",
            "--workspace",
            "--no-default-features",
            "--",
            "-D",
            "warnings",
        ],
        timeout=TIMEOUT,
    ):
        failed.append("clippy_nodef")

    if step("deny", "cargo", ["deny", "check"], timeout=TIMEOUT):
        failed.append("deny")
    if step("machete", "cargo", ["machete"]):
        failed.append("machete")
    if step("layout", sys.executable, ["-I", str(SCRIPTS / "check-layout.py")]):
        failed.append("layout")
    if step("task ids", sys.executable, ["-I", str(SCRIPTS / "check-task-ids.py")]):
        failed.append("task ids")

    openapi = "same" if docs_same("openapi.yaml") else "DIFF"
    asyncapi = "same" if docs_same("asyncapi.yaml") else "DIFF"
    print(f"docs: openapi={openapi} asyncapi={asyncapi}")
    if openapi != "same" or asyncapi != "same":
        failed.append("docs")
    excerpt("clippy", r"^(error|warning)", 6, 30)

    # Web: lint and format checks, tsrs type check, unit tests, then the Playwright suite.
    if step("web_check", "bun", ["run", "check"], cwd=WEB):
        failed.append("web_check")
    if step("web_types", "bun", ["run", "typecheck"], cwd=WEB):
        failed.append("web_types")
    if step("web_test", "bun", ["run", "test"], cwd=WEB):
        failed.append("web_test")
    if step(
        "web_e2e",
        sys.executable,
        ["-I", str(SCRIPTS / "web-e2e.py")],
        timeout=TIMEOUT,
    ):
        failed.append("web_e2e")
    summary("web_e2e", r"^\s+[0-9]+ (passed|failed|skipped|flaky)|✘", 15)

    if failed:
        print(f"GATE FAIL: {' '.join(failed)}")
        return 1
    print("GATE PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
