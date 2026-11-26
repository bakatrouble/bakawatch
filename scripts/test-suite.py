#!/usr/bin/env python3
"""Run the workspace test suite against a kevy server that this script owns.

The server starts before the run and stops after it, also when the run fails
or is interrupted (Ctrl-C, SIGTERM). Extra arguments go to `cargo nextest
run`, which covers the whole workspace unless they pick packages with
`-p`/`--package`.

    python3 -I scripts/test-suite.py --no-fail-fast
    python3 -I scripts/test-suite.py --exec bunx playwright test e2e

`--exec <cmd> [args...]` runs that command instead of `cargo nextest run`,
with the same kevy lifecycle and the same VALKEY_TEST_URL export (the web e2e
suite, scripts/web-e2e.py, uses it for Playwright).

KEVY_TEST_PORT picks the port (default 6399). The server's data directory and
log live in a temp directory under /tmp/opencode, removed on exit. The exit
code is the one of the command that was run.
"""

import os
import pathlib
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

TMP_ROOT = pathlib.Path("/tmp/opencode")
DEFAULT_PORT = 6399
READY_ATTEMPTS = 100
READY_INTERVAL = 0.1
STOP_TIMEOUT = 5.0

# The command being run, so a signal can be forwarded to it.
_child = None
_signals = 0


def usage() -> int:
    sys.stderr.write(
        "usage: test-suite.py [--exec <cmd> [args...]] [nextest args...]\n"
    )
    return 2


def on_signal(signum: int, _frame) -> None:
    """Forward the signal to the child; escalate on a second one."""
    global _signals
    _signals += 1
    child = _child
    if child is None or child.poll() is not None:
        raise SystemExit(128 + signum)
    if _signals > 1:
        child.kill()
        return
    try:
        child.send_signal(signum)
    except ProcessLookupError:
        pass


def start_kevy(port: int, data_dir: pathlib.Path) -> subprocess.Popen:
    log = data_dir / "kevy.log"
    command = [
        "kevy",
        "--port",
        str(port),
        "--no-aof",
        "--threads",
        "1",
        "--dir",
        str(data_dir),
    ]
    with log.open("wb") as out:
        try:
            return subprocess.Popen(
                command,
                stdin=subprocess.DEVNULL,
                stdout=out,
                stderr=subprocess.STDOUT,
            )
        except FileNotFoundError:
            raise SystemExit("test-suite: kevy not found on PATH") from None


def wait_for_port(port: int, proc: subprocess.Popen, data_dir: pathlib.Path) -> None:
    deadline = time.monotonic() + READY_ATTEMPTS * READY_INTERVAL
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            break
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=READY_INTERVAL):
                return
        except OSError:
            time.sleep(READY_INTERVAL)
    tail = []
    log = data_dir / "kevy.log"
    if log.exists():
        tail = log.read_text(errors="replace").splitlines()[-20:]
    sys.stderr.write(
        f"test-suite: kevy did not accept connections on 127.0.0.1:{port}\n"
    )
    for line in tail:
        sys.stderr.write("  " + line + "\n")
    raise SystemExit(1)


def stop_kevy(proc: subprocess.Popen | None) -> None:
    if proc is None or proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=STOP_TIMEOUT)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait()


def exit_code(code: int) -> int:
    """Shell-style exit code for a wait() result (negative means a signal)."""
    return 128 - code if code < 0 else code


def run_child(command: list[str], env: dict[str, str]) -> int:
    global _child
    child = subprocess.Popen(command, env=env)
    _child = child
    try:
        return exit_code(child.wait())
    finally:
        _child = None


def selects_packages(args: list[str]) -> bool:
    """Whether the nextest arguments pick packages (`-p`, `--package`)."""
    return any(
        arg in ("-p", "--package")
        or arg.startswith("--package=")
        or (arg.startswith("-p") and len(arg) > 2)
        for arg in args
    )


def nextest_command(args: list[str]) -> list[str]:
    """`cargo nextest run`, over the workspace unless packages are picked."""
    scope = [] if selects_packages(args) else ["--workspace"]
    return ["cargo", "nextest", "run", *scope, *args]


def main(argv: list[str]) -> int:
    args = list(argv)
    port = int(os.environ.get("KEVY_TEST_PORT") or DEFAULT_PORT)
    exec_mode = False
    if args and args[0] == "--exec":
        args.pop(0)
        if not args:
            return usage()
        exec_mode = True

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    try:
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        data_dir = pathlib.Path(tempfile.mkdtemp(dir=TMP_ROOT, prefix="kevy-suite."))
    except OSError as error:
        sys.stderr.write(
            f"test-suite: cannot create a temp directory in {TMP_ROOT}: {error}\n"
        )
        return 1

    kevy = None
    try:
        kevy = start_kevy(port, data_dir)
        wait_for_port(port, kevy, data_dir)
        env = dict(os.environ, VALKEY_TEST_URL=f"redis://127.0.0.1:{port}")
        command = args if exec_mode else nextest_command(args)
        return run_child(command, env)
    finally:
        stop_kevy(kevy)
        shutil.rmtree(data_dir, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
