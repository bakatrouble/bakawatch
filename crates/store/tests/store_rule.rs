//! SYNC-217 regression check: every Valkey and SQL operation lives in
//! `crates/store`.
//!
//! Fails if any crate other than `bakawatch-store` (production code or
//! tests) contains:
//! * `redis::`, `sea_orm::` or `sqlx::` paths (direct client/ORM use), or
//! * Lua script text (`redis.call`), i.e. a script constant or inline
//!   script outside the store, or
//! * raw script handles (`EVALSHA`, `Script::new`).
//!
//! Key builders (`keys::`) and named [`Store`](bakawatch_store::valkey::Store)
//! methods are the sanctioned cross-crate surface and are not flagged.
//! Likewise the `redis`/`sea-orm`/`sqlx` dependency edges must exist only
//! in `crates/store/Cargo.toml`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only file: tests fail loudly instead of threading typed errors.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Crate roots outside the store whose `.rs` files are scanned.
const SCAN_ROOTS: &[&str] = &[
    "crates/media/src",
    "crates/ws/src",
    "crates/api/src",
    "src",
    "tests",
];

/// Forbidden substrings outside `crates/store`.
const FORBIDDEN: &[&str] = &[
    "redis::",
    "sea_orm::",
    "sqlx::",
    "redis.call",
    "EVALSHA",
    "Script::new",
];

fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/store has two ancestors")
        .to_owned()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("read scanned dir");
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn violations_in_file(path: &Path) -> Vec<&'static str> {
    let text = std::fs::read_to_string(path).expect("read source file");
    FORBIDDEN
        .iter()
        .copied()
        .filter(|needle| text.contains(needle))
        .collect()
}

#[test]
fn no_valkey_or_sql_operations_outside_store() {
    let root = workspace_root();
    let mut files = Vec::new();
    for scan in SCAN_ROOTS {
        collect_rs_files(&root.join(scan), &mut files);
    }
    assert!(!files.is_empty(), "scanned no files");
    let mut hits: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for file in &files {
        let violations = violations_in_file(file);
        if !violations.is_empty() {
            let rel = file
                .strip_prefix(&root)
                .unwrap_or(file)
                .to_string_lossy()
                .into_owned();
            hits.insert(rel, violations);
        }
    }
    assert!(
        hits.is_empty(),
        "Valkey/SQL operations outside crates/store (move into bakawatch-store):\n{}",
        hits.iter()
            .map(|(file, needles)| format!("  {file}: {}", needles.join(", ")))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Only `crates/store` may depend on the Valkey/SQL client crates
/// (`redis`, `sea-orm`, `sea-orm-migration`, `sqlx`).
#[test]
fn only_store_depends_on_valkey_or_sql_clients() {
    let root = workspace_root();
    let mut offenders = Vec::new();
    for manifest in [
        "Cargo.toml",
        "crates/media/Cargo.toml",
        "crates/ws/Cargo.toml",
        "crates/api/Cargo.toml",
    ] {
        let text = std::fs::read_to_string(root.join(manifest)).expect("read Cargo.toml");
        for dep in ["redis", "sea-orm", "sea-orm-migration", "sqlx"] {
            // Only the dependency tables of each crate count as "depends". The
            // root's `[workspace.dependencies]` is a version catalog: it names
            // the client crates once, and members pick them up with
            // `name.workspace = true`, which is what this rule checks for.
            let mut in_catalog = false;
            let flagged = text.lines().any(|line| {
                let line = line.trim_start();
                if line.starts_with('[') {
                    in_catalog = line == "[workspace.dependencies]";
                    return false;
                }
                if in_catalog {
                    return false;
                }
                // Match a dependency line (`redis = ...`), not prose.
                line.starts_with(&format!("{dep} "))
                    || line.starts_with(&format!("{dep}="))
                    || line.starts_with(&format!("{dep}."))
            });
            if flagged {
                offenders.push(format!("{manifest} depends on {dep}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "client dependencies outside crates/store:\n{}",
        offenders.join("\n")
    );
    // The store itself must keep the edges (it owns the backends).
    let store_manifest =
        std::fs::read_to_string(root.join("crates/store/Cargo.toml")).expect("store manifest");
    for dep in ["redis", "sea-orm"] {
        assert!(
            store_manifest.contains(dep),
            "crates/store must depend on {dep}"
        );
    }
}
