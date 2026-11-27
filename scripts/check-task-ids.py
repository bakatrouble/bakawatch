#!/usr/bin/env python3
"""Reject tracker task ids (the SYNC- prefix) in committed text.

Task keys belong to the tracker, not to the code or docs: they go stale once
the task is archived. Run with file arguments (the commit hook passes the
staged files), or with none to scan every tracked file.

Exit 0 when clean, 1 when any file holds a match. Paths are repo-relative.
"""

import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PATTERN = re.compile(r"SYNC-\d+")


def tracked_files() -> list[pathlib.Path]:
    out = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z"],
        capture_output=True,
        check=True,
    ).stdout
    return [ROOT / name for name in out.decode().split("\0") if name]


def targets(args: list[str]) -> list[pathlib.Path]:
    if not args:
        return tracked_files()
    return [pathlib.Path(arg).resolve() for arg in args]


def shown(path: pathlib.Path) -> str:
    try:
        return path.relative_to(ROOT).as_posix()
    except ValueError:
        return path.as_posix()


def main() -> int:
    failures = []
    for path in targets(sys.argv[1:]):
        if not path.is_file():
            continue
        text = path.read_bytes().decode("utf-8", errors="ignore")
        for number, line in enumerate(text.splitlines(), 1):
            if PATTERN.search(line):
                failures.append(f"{shown(path)}:{number}: {line.strip()[:120]}")
    if failures:
        print("task ids (SYNC-nnn) are not allowed in committed files:")
        for failure in failures:
            print(f"  {failure}")
        return 1
    print("no task ids in committed files")
    return 0


if __name__ == "__main__":
    sys.exit(main())
