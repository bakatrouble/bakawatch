//! Build-time API documents (oas-forge): `cargo build` regenerates
//! the committed exports from the doc annotations, so the served specs and
//! the web generators never go stale.
//!
//! The HTTP document (scoped `http`) goes to `src/docs/openapi.yaml`, and
//! the WebSocket document (the `@asyncapi`/`@channel` blocks) goes to
//! `src/docs/asyncapi.yaml`. Both carry the crate version through the
//! `{{CARGO_PKG_VERSION}}` placeholder in their root blocks, so
//! `Cargo.toml` is the only place the version is written.
//! `emit_cargo_directives(true)`, as the oas-forge docs suggest, rebuilds
//! when a source changes and surfaces findings as Cargo warnings.
//!
//! The generated YAML files live inside the scanned `src` tree, so they are
//! excluded from the scan inputs explicitly: oas-forge only excludes each
//! run's own output, and the sibling document would otherwise count as an
//! extra spec root (`MultipleRootsFound`). The same exclusion keeps the
//! `crates/schema` annotations in the documents: both trees are scanned, the
//! outputs are not, and regeneration stays byte-identical.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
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
    let docs = root.join("src/docs");
    let mut inputs = scan_inputs(&root.join("src"), &docs);
    // Api comes before the other extra roots, keeping regeneration
    // byte-identical.
    let mut api_inputs = scan_inputs(&root.join("crates/api/src"), &docs);
    inputs.append(&mut api_inputs);
    // Domain, media, ws, store, and ratelimit annotations stay in the documents
    // through these extra scan roots. Media comes before ws before store
    // before domain before ratelimit to preserve the relative order, keeping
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

/// Extensions worth pre-compressing: text formats the web build emits.
/// Already-compressed formats (fonts, images) and `.gz` siblings themselves
/// are skipped.
const COMPRESSIBLE_EXTENSIONS: &[&str] = &["js", "css", "html", "json", "svg", "map", "txt"];

/// Pre-gzip every compressible file under `web/dist/` so the embedded bundle
/// (`src/web.rs`, `rust_embed::Embed` on `web/dist/`) carries a `.gz` sibling
/// next to each asset, and release can serve the already-compressed bytes
/// instead of compressing on every request. A debug build never serves the
/// bundle (it proxies the Vite dev server instead), and `web/dist` only
/// exists once the separate web build has run, so both skip this step.
fn gzip_web_dist(root: &Path) {
    let dist = root.join("web/dist");
    // A missing folder (the `dir` image builds without it) reruns the script on
    // every build, so watch this build script instead.
    if dist.is_dir() {
        println!("cargo:rerun-if-changed=web/dist");
    } else {
        println!("cargo:rerun-if-changed=build.rs");
    }
    if std::env::var("PROFILE").as_deref() != Ok("release") {
        return;
    }
    if !dist.is_dir() {
        return;
    }
    gzip_dir(&dist);
}

fn gzip_dir(dir: &Path) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|error| {
        eprintln!("web asset gzip: cannot read {}: {error}", dir.display());
        std::process::exit(1);
    });
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            gzip_dir(&path);
            continue;
        }
        let is_compressible = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| COMPRESSIBLE_EXTENSIONS.contains(&ext));
        if !is_compressible {
            continue;
        }
        gzip_file(&path);
    }
}

/// Writes `<path>.gz` from `path`'s contents, skipping it when gzip would not
/// make the file smaller (negligible for this bundle, but a correctness
/// guard rather than a size cutoff).
fn gzip_file(path: &Path) {
    let mut source = Vec::new();
    File::open(path)
        .and_then(|mut file| file.read_to_end(&mut source))
        .unwrap_or_else(|error| {
            eprintln!("web asset gzip: cannot read {}: {error}", path.display());
            std::process::exit(1);
        });
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&source).unwrap_or_else(|error| {
        eprintln!(
            "web asset gzip: cannot compress {}: {error}",
            path.display()
        );
        std::process::exit(1);
    });
    let compressed = encoder.finish().unwrap_or_else(|error| {
        eprintln!("web asset gzip: cannot finish {}: {error}", path.display());
        std::process::exit(1);
    });
    if compressed.len() >= source.len() {
        return;
    }
    let gz_path = {
        let mut name = path.as_os_str().to_owned();
        name.push(".gz");
        PathBuf::from(name)
    };
    std::fs::write(&gz_path, compressed).unwrap_or_else(|error| {
        eprintln!(
            "web asset gzip: cannot write {}: {error}",
            gz_path.display()
        );
        std::process::exit(1);
    });
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    gzip_web_dist(&root);
    let media_src = root.join("crates/media/src");
    let ws_src = root.join("crates/ws/src");
    let store_src = root.join("crates/store/src");
    let realtime_src = root.join("crates/realtime/src");
    let schema_src = root.join("crates/schema/src");
    let ratelimit_src = root.join("crates/ratelimit/src");
    generate(
        &root,
        &[
            &media_src,
            &ws_src,
            &store_src,
            &realtime_src,
            &schema_src,
            &ratelimit_src,
        ],
    );
}
