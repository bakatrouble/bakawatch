//! Build-time API documents (oas-forge, PLAN §3): `cargo build` regenerates
//! the committed exports from the doc annotations, so the served specs and
//! the web generators never go stale.
//!
//! The HTTP document (scoped `http`) goes to
//! `crates/api/src/api/docs/openapi.yaml`, and the WebSocket document (the
//! `@asyncapi`/`@channel` blocks) goes to
//! `crates/api/src/api/docs/asyncapi.yaml`. Both carry the crate version through the
//! `{{CARGO_PKG_VERSION}}` placeholder in their root blocks, so
//! `Cargo.toml` is the only place the version is written.
//! `emit_cargo_directives(true)`, as the oas-forge docs suggest, rebuilds
//! when a source changes and surfaces findings as Cargo warnings.
//!
//! The generated YAML files live inside the scanned `crates/api/src` tree,
//! so they are excluded from the scan inputs explicitly: oas-forge only
//! excludes each run's own output, and the sibling document would otherwise
//! count as an extra spec root (`MultipleRootsFound`). The same exclusion
//! keeps the `crates/domain` annotations in the documents once the domain
//! layer moves out of `src` (SYNC-202 step 1): both trees are scanned, the
//! outputs are not, and regeneration stays byte-identical.

use std::path::{Path, PathBuf};

use oas_forge::{Generator, OutputKind};

/// Maximal scan subtrees of `src`, excluding `excluded` (the generated-docs
/// dir). oas-forge scans directory inputs recursively with no own exclude
/// knob, so the tree is expanded around the excluded dir: a directory that
/// contains it contributes its children instead of itself. Files are passed
/// through directly (walkdir accepts file inputs), so top-level `src/*.rs`
/// files keep being scanned.
fn scan_inputs(src: &Path, excluded: &Path) -> Vec<PathBuf> {
    fn expand(dir: &Path, excluded: &Path, out: &mut Vec<PathBuf>) {
        if dir == excluded {
            return;
        }
        if excluded.starts_with(dir) {
            let mut children: Vec<PathBuf> = Vec::new();
            let entries = std::fs::read_dir(dir).unwrap_or_else(|error| {
                eprintln!("docs scan failed: cannot read {}: {error}", dir.display());
                std::process::exit(1);
            });
            for entry in entries.filter_map(Result::ok) {
                children.push(entry.path());
            }
            children.sort();
            for child in children {
                if child.is_dir() {
                    expand(&child, excluded, out);
                } else {
                    out.push(child);
                }
            }
        } else {
            out.push(dir.to_path_buf());
        }
    }

    let mut inputs = Vec::new();
    expand(src, excluded, &mut inputs);
    inputs
}

fn generate(root: &Path, extra_srcs: &[&Path]) {
    let docs = root.join("crates/api/src/routes/docs");
    let mut inputs = scan_inputs(&root.join("src"), &docs);
    // The api tree holds the generated docs, so it is expanded around the
    // docs dir like `src` (never pushed whole): the YAML outputs would
    // otherwise count as extra spec roots (`MultipleRootsFound`). Api comes
    // before the other extra roots to preserve the original relative order
    // (`src/api/*` sorted before `src/auth/*`, `src/media/*` and
    // `src/api/ws/*` sorted before `src/realtime/*`, all before the domain
    // root in the old input list), keeping regeneration byte-identical.
    let mut api_inputs = scan_inputs(&root.join("crates/api/src"), &docs);
    inputs.append(&mut api_inputs);
    // Domain, media, ws, and store annotations moved out of `src` (SYNC-202 step 1,
    // SYNC-205 step 4, SYNC-206 step 5, SYNC-207 step 6) stay in the documents
    // through these extra scan roots. Media comes before ws before store
    // before domain to preserve the original relative order, keeping
    // regeneration byte-identical. Guarded by existence so the script also
    // runs on trees without those crates.
    for extra in extra_srcs {
        if extra.is_dir() {
            inputs.push((*extra).to_path_buf());
        }
    }

    let mut http = Generator::new().scope("http");
    for input in &inputs {
        http = http.input(input);
    }
    if let Err(error) = http
        .output_as(OutputKind::Full, docs.join("openapi.yaml"))
        .emit_cargo_directives(true)
        .generate()
    {
        eprintln!("OpenAPI generation failed: {error:?}");
        std::process::exit(1);
    }

    let mut ws = Generator::new();
    for input in &inputs {
        ws = ws.input(input);
    }
    if let Err(error) = ws
        .output_as(OutputKind::AsyncApi, docs.join("asyncapi.yaml"))
        .emit_cargo_directives(true)
        .generate()
    {
        eprintln!("AsyncAPI generation failed: {error:?}");
        std::process::exit(1);
    }
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let media_src = root.join("crates/media/src");
    let ws_src = root.join("crates/ws/src");
    let store_src = root.join("crates/store/src");
    let domain_src = root.join("crates/domain/src");
    generate(&root, &[&media_src, &ws_src, &store_src, &domain_src]);
}
