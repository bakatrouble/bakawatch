#!/usr/bin/env python3
"""Run the web e2e suite: build the debug binary, then drive Playwright with a
kevy instance this script owns through scripts/test-suite.py.

    python3 -I scripts/web-e2e.py presence
    python3 -I scripts/web-e2e.py --grep landing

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
import subprocess
import sys
import tempfile

SCRIPT = pathlib.Path(__file__).resolve()
ROOT = SCRIPT.parent.parent
TMP_ROOT = pathlib.Path("/tmp/opencode")
PORT_WAIT = 0.2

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
    if child is None or child.poll() is not None:
        raise SystemExit(128 + signum)
    if _signals > 1:
        child.kill()
        return
    try:
        child.send_signal(signum)
    except ProcessLookupError:
        pass


def enter_netns(argv: list[str]) -> None:
    """Re-exec in a private network namespace that holds only loopback.

    The browser reacts to host network changes (interfaces added or removed by
    containers, DHCP renewals) with net::ERR_NETWORK_CHANGED, which stops page
    loads in flight and stalls whichever test is running. Loopback traffic does
    not change with them. E2E_NETNS=0 turns this off (or where unshare cannot
    create a user namespace).
    """
    if os.environ.get("E2E_NETNS", "1") == "0":
        return
    if os.environ.get("E2E_IN_NETNS"):
        return
    if shutil.which("unshare") is None:
        return
    probe = subprocess.run(
        ["unshare", "-rn", "true"],
        check=False,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    if probe.returncode != 0:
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
    child = subprocess.Popen(command, cwd=cwd, env=env)
    _child = child
    try:
        code = child.wait()
        return 128 - code if code < 0 else code
    finally:
        _child = None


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

        build = subprocess.run(
            ["cargo", "build"], check=False, cwd=ROOT, env=env
        ).returncode
        if build != 0:
            return build

        command = [
            sys.executable,
            "-I",
            str(ROOT / "scripts" / "test-suite.py"),
            "--exec",
            "bunx",
            "playwright",
            "test",
            *argv,
        ]
        return run_child(command, ROOT / "web", env)
    finally:
        shutil.rmtree(tmp_dir, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
