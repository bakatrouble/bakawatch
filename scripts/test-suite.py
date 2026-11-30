#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["sh>=2"]
# ///
"""Run the workspace test suite against a kevy server that this script owns.

The server starts before the run and stops after it, also when the run fails
or is interrupted (Ctrl-C, SIGTERM). Extra arguments go to `cargo nextest
run`, which covers the whole workspace unless they pick packages with
`-p`/`--package`.

    mise run test -- --no-fail-fast
    mise run test -- -p bakawatch-ratelimit
    mise run test -- --exec pnpm exec playwright test e2e

`--exec <cmd> [args...]` runs that command instead of `cargo nextest run`,
with the same kevy lifecycle and the same VALKEY_TEST_URL export (the web e2e
suite, scripts/web-e2e.py, uses it for Playwright).

KEVY_TEST_PORT picks the port (default 6399). The server's data directory and
log live in a temp directory under /tmp/opencode, removed on exit. The exit
code is the one of the command that was run; a command killed by a signal
exits with 128 + the signal number.

Dependencies (the `sh` library) are declared above; run the file through
`uv run --script`, which `mise run test` does.
"""

import os
import pathlib
import shutil
import signal
import socket
import sys
import tempfile
import time

import sh

TMP_ROOT = pathlib.Path("/tmp/opencode")
DEFAULT_PORT = 6399
READY_ATTEMPTS = 100
READY_INTERVAL = 0.1
STOP_TIMEOUT = 5.0

# Every exit status and every signal death is reported through `exit_code`;
# none of them is raised as an exception.
ANY_EXIT = range(-64, 256)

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
    if child is None or not child.is_alive():
        raise SystemExit(128 + signum)
    if _signals > 1:
        child.kill()
        return
    try:
        child.signal(signum)
    except ProcessLookupError:
        pass


def restore_signals() -> None:
    """Default dispositions in a child (Python ignores these at startup)."""
    for sig in (signal.SIGHUP, signal.SIGXFSZ):
        signal.signal(sig, signal.SIG_DFL)


def inherited_streams() -> dict:
    """The child writes to and reads from this process's terminal or pipes."""
    return {"_in": sys.stdin, "_out": sys.stdout, "_err": sys.stderr}


def start_kevy(port: int, data_dir: pathlib.Path) -> sh.RunningCommand:
    try:
        kevy = sh.Command("kevy")
    except sh.CommandNotFound:
        raise SystemExit("test-suite: kevy not found on PATH") from None
    log = data_dir / "kevy.log"
    # `_bg` starts it without waiting; the handle stops it later. The log file
    # and /dev/null are duplicated into the child, so they can close here.
    with log.open("wb") as out, open(os.devnull, "rb") as stdin:
        return kevy(
            "--port",
            str(port),
            "--no-aof",
            "--threads",
            "1",
            "--dir",
            str(data_dir),
            _bg=True,
            _bg_exc=False,
            _ok_code=ANY_EXIT,
            _in=stdin,
            _out=out,
            _err_to_out=True,
            _preexec_fn=restore_signals,
        )


def wait_for_port(port: int, proc: sh.RunningCommand, data_dir: pathlib.Path) -> None:
    deadline = time.monotonic() + READY_ATTEMPTS * READY_INTERVAL
    while time.monotonic() < deadline:
        if not proc.is_alive():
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


def stop_kevy(proc: sh.RunningCommand | None) -> None:
    if proc is None or not proc.is_alive():
        return
    proc.terminate()
    try:
        proc.wait(timeout=STOP_TIMEOUT)
    except sh.TimeoutException:
        proc.kill()
        proc.wait()


def exit_code(code: int) -> int:
    """Shell-style exit code for a process exit code (negative means a signal)."""
    return 128 - code if code < 0 else code


def run_child(command: list[str], env: dict[str, str]) -> int:
    global _child
    program, *args = command
    try:
        cmd = sh.Command(program)
    except sh.CommandNotFound:
        sys.stderr.write(f"test-suite: {program} not found on PATH\n")
        return 127
    sys.stdout.flush()
    child = cmd(
        *args,
        **inherited_streams(),
        _bg=True,
        _bg_exc=False,
        _env=env,
        _ok_code=ANY_EXIT,
        _preexec_fn=restore_signals,
    )
    _child = child
    try:
        child.wait()
        return exit_code(child.exit_code)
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
