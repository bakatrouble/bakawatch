#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["sh>=2"]
# ///
"""Run the web e2e suite: build the debug binary, then drive Playwright with a
kevy instance this script owns through scripts/test-suite.py.

    mise run e2e
    mise run e2e -- e2e/landing.spec.ts
    mise run e2e -- --grep landing

Extra arguments go to `playwright test` (for example a spec file, `--grep`).
E2E_NETWORK=1 adds the @network specs (they need real internet). Ports are
overridable; the defaults differ from the dev defaults:

    E2E_APP_PORT (4310), E2E_VITE_PORT (5310), E2E_FIXTURE_PORT (4410),
    KEVY_TEST_PORT (6410), E2E_OUTPUT_DIR (<tmp>/artifacts), E2E_NETWORK.

The run is isolated in a loopback-only network namespace (see E2E_NETNS
below); a throwaway SQLite database lives in a temp directory under
/tmp/opencode, removed on exit. The exit code is Playwright's.
"""

import os
import pathlib
import shutil
import signal
import socket
import sys
import tempfile

import sh

SCRIPT = pathlib.Path(__file__).resolve()
ROOT = SCRIPT.parent.parent
TEST_SUITE = ROOT / "scripts" / "test-suite.py"
TMP_ROOT = pathlib.Path("/tmp/opencode")
PORT_WAIT = 0.2

# Every exit status and every signal death is reported through `exit_code`;
# none of them is raised as an exception.
ANY_EXIT = range(-64, 256)

# The command being run, so a signal can be forwarded to it.
_child = None
_signals = 0


def usage() -> int:
    sys.stderr.write("usage: web-e2e.py [playwright test args...]\n")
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


def exit_code(code: int) -> int:
    """Shell-style exit code for a process exit code (negative means a signal)."""
    return 128 - code if code < 0 else code


def run_quiet(program: str, *args: str) -> int:
    """Run a command with no output and return its exit code."""
    with open(os.devnull, "r+b") as null:
        running = sh.Command(program)(
            *args,
            _in=null,
            _out=null,
            _err=null,
            _ok_code=ANY_EXIT,
            _return_cmd=True,
        )
    return exit_code(running.exit_code)


def enter_netns(argv: list[str]) -> None:
    """Re-exec in a private network namespace that holds only loopback.

    The browser reacts to host network changes (interfaces added or removed by
    containers, DHCP renewals) with net::ERR_NETWORK_CHANGED, which stops page
    loads in flight and stalls whichever test is running. Loopback traffic does
    not change with them. E2E_NETNS=0 turns this off (or where unshare cannot
    create a user namespace).

    The re-exec goes through sys.executable: under `uv run --script` that is
    the environment with the `sh` dependency, so the child can import it.
    """
    if os.environ.get("E2E_NETNS", "1") == "0":
        return
    if os.environ.get("E2E_IN_NETNS"):
        return
    if shutil.which("unshare") is None:
        return
    if run_quiet("unshare", "-rn", "true") != 0:
        return
    env = dict(os.environ, E2E_IN_NETNS="1")
    os.execvpe(
        "unshare",
        [
            "unshare",
            "-rn",
            "sh",
            "-c",
            'ip link set lo up || exit 1; exec "$0" "$@"',
            sys.executable,
            "-I",
            str(SCRIPT),
            *argv,
        ],
        env,
    )


def port_is_free(port: int) -> bool:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=PORT_WAIT):
            return False
    except OSError:
        return True


def run_child(command: list[str], cwd: pathlib.Path, env: dict[str, str]) -> int:
    global _child
    program, *args = command
    sys.stdout.flush()
    child = sh.Command(program)(
        *args,
        **inherited_streams(),
        _bg=True,
        _bg_exc=False,
        _cwd=cwd,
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


def build(env: dict[str, str]) -> int:
    """`cargo build` with its output on this process's terminal."""
    sys.stdout.flush()
    running = sh.cargo(
        "build",
        **inherited_streams(),
        _cwd=ROOT,
        _env=env,
        _ok_code=ANY_EXIT,
        _return_cmd=True,
    )
    return exit_code(running.exit_code)


def main(argv: list[str]) -> int:
    enter_netns(argv)
    if os.environ.get("E2E_IN_NETNS"):
        print(
            "web-e2e: running in the loopback network namespace (unshare -rn)",
            flush=True,
        )

    app_port = int(os.environ.get("E2E_APP_PORT") or "4310")
    vite_port = int(os.environ.get("E2E_VITE_PORT") or "5310")
    fixture_port = int(os.environ.get("E2E_FIXTURE_PORT") or "4410")
    kevy_port = int(os.environ.get("KEVY_TEST_PORT") or "6410")
    env = dict(
        os.environ,
        E2E_APP_PORT=str(app_port),
        E2E_VITE_PORT=str(vite_port),
        E2E_FIXTURE_PORT=str(fixture_port),
        KEVY_TEST_PORT=str(kevy_port),
    )

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    try:
        TMP_ROOT.mkdir(parents=True, exist_ok=True)
        tmp_dir = pathlib.Path(tempfile.mkdtemp(dir=TMP_ROOT, prefix="bakawatch-e2e."))
    except OSError as error:
        sys.stderr.write(
            f"web-e2e: cannot create a temp directory in {TMP_ROOT}: {error}\n"
        )
        return 1

    try:
        env["E2E_DATABASE_URL"] = f"sqlite://{tmp_dir}/e2e.sqlite?mode=rwc"
        env["E2E_OUTPUT_DIR"] = os.environ.get("E2E_OUTPUT_DIR") or str(
            tmp_dir / "artifacts"
        )

        for port in (app_port, vite_port, fixture_port, kevy_port):
            if not port_is_free(port):
                sys.stderr.write(
                    f"port {port} is already in use; set "
                    "E2E_APP_PORT/E2E_VITE_PORT/E2E_FIXTURE_PORT/KEVY_TEST_PORT\n"
                )
                return 1

        build_rc = build(env)
        if build_rc != 0:
            return build_rc

        command = [
            sys.executable,
            "-I",
            str(TEST_SUITE),
            "--exec",
            "pnpm",
            "exec",
            "playwright",
            "test",
            *argv,
        ]
        return run_child(command, ROOT / "web", env)
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
