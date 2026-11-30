#!/usr/bin/env python3
"""Layout rules from CONTRIBUTING.md, checked over the repository.

1. No test module under src/: no `#[cfg(test)]` attribute in any src/ file.
   Tests live under each crate's tests/unit/.
2. No folder whose only entry is a mod.rs. Fold it into a `name.rs` file or
   give the folder real submodules.
3. No ellipsis character (U+2026) in any tracked file. Write "..." instead.
   Generated files are skipped: their text comes from the sources that
   generate them.

Known violations of rule 2 are listed in scripts/layout-baseline.txt. The
check fails on any violation not in the baseline, and on any baseline entry
that no longer applies (so the baseline only shrinks). Rule 1 has no baseline.

Exit 0 when clean, 1 otherwise. Run from anywhere: paths are repo-relative.
"""

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "layout-baseline.txt"
SKIP_DIRS = {"target", "node_modules", ".git"}


def rust_files(base: pathlib.Path):
    for path in base.rglob("*.rs"):
        if SKIP_DIRS.intersection(path.parts):
            continue
        yield path


def cfg_test_in_src() -> list[str]:
    hits = []
    src_roots = [ROOT / "src", *sorted((ROOT / "crates").glob("*/src"))]
    for src in src_roots:
        if not src.is_dir():
            continue
        for path in rust_files(src):
            for number, line in enumerate(path.read_text().splitlines(), 1):
                if line.strip() == "#[cfg(test)]":
                    hits.append(f"{path.relative_to(ROOT)}:{number}")
    return hits


def mod_only_folders() -> list[str]:
    found = []
    for path in ROOT.rglob("mod.rs"):
        if SKIP_DIRS.intersection(path.parts):
            continue
        folder = path.parent
        entries = [e for e in folder.iterdir() if e.name != ".DS_Store"]
        if len(entries) == 1:
            found.append(folder.relative_to(ROOT).as_posix())
    return sorted(found)


ELLIPSIS = "\u2026"


def is_generated(path: str) -> bool:
    return "/generated/" in f"/{path}" or path in {
        "src/docs/openapi.yaml",
        "src/docs/asyncapi.yaml",
    }


def ellipsis_hits() -> list[str]:
    listed = subprocess.run(
        ["git", "ls-files", "-z"],
        cwd=ROOT,
        capture_output=True,
        check=True,
    ).stdout.decode()
    hits = []
    for name in listed.split("\0"):
        if not name or is_generated(name):
            continue
        path = ROOT / name
        if not path.is_file():
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        for number, line in enumerate(text.splitlines(), 1):
            if ELLIPSIS in line:
                hits.append(f"{name}:{number}")
    return hits


def read_baseline() -> set[str]:
    if not BASELINE.exists():
        return set()
    return {
        line.strip()
        for line in BASELINE.read_text().splitlines()
        if line.strip() and not line.startswith("#")
    }


def main() -> int:
    failures = []

    cfg = cfg_test_in_src()
    for hit in cfg:
        failures.append(f"cfg(test) under src/: {hit}")

    for hit in ellipsis_hits():
        failures.append(f"ellipsis character (use ...): {hit}")

    current = set(mod_only_folders())
    baseline = read_baseline()
    for folder in sorted(current - baseline):
        failures.append(f"folder holds only mod.rs (not in baseline): {folder}")
    for folder in sorted(baseline - current):
        failures.append(f"baseline entry no longer applies, remove it: {folder}")

    if failures:
        print("layout check failed:")
        for line in failures:
            print("  " + line)
        return 1
    print(f"layout check passed ({len(current)} baselined mod-only folders)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
