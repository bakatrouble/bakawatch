//! Build-time API documents (oas-forge, PLAN §3): `cargo build` regenerates
//! the committed exports from the doc annotations, so the served specs and
//! the web generators never go stale.
//!
//! The HTTP document (scoped `http`) goes to `docs/openapi/openapi.json`
//! and `docs/openapi/openapi.yaml` — same document, the format follows the
//! file extension. The crate version is baked in by the
//! `{{CARGO_PKG_VERSION}}` placeholder in the root block (see
//! [`bakasync::openapi`]) and re-asserted below for the JSON. The WebSocket
//! document (the `@asyncapi`/`@channel` blocks) goes to
//! `docs/asyncapi/asyncapi.yaml`. `emit_cargo_directives(true)`, as the
//! oas-forge docs suggest, rebuilds when a source changes and surfaces
//! findings as Cargo warnings.

use std::path::PathBuf;

use oas_forge::{Generator, OutputKind};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    Generator::new()
        .input(root.join("src"))
        .scope("http")
        .output_as(OutputKind::Full, root.join("docs/openapi/openapi.json"))
        .output_as(OutputKind::Full, root.join("docs/openapi/openapi.yaml"))
        .emit_cargo_directives(true)
        .generate()
        .expect("OpenAPI generation failed");

    let json_path = root.join("docs/openapi/openapi.json");
    let text = std::fs::read_to_string(&json_path).expect("read generated spec");
    let mut doc: serde_json::Value = serde_json::from_str(&text).expect("spec parses as JSON");
    let version = env!("CARGO_PKG_VERSION").to_owned();
    if let Some(info) = doc.get_mut("info") {
        info["version"] = serde_json::Value::String(version);
    }
    let json = serde_json::to_string_pretty(&doc).expect("spec to JSON");
    std::fs::write(&json_path, json + "\n").expect("write spec");

    Generator::new()
        .input(root.join("src"))
        .output_as(
            OutputKind::AsyncApi,
            root.join("docs/asyncapi/asyncapi.yaml"),
        )
        .emit_cargo_directives(true)
        .generate()
        .expect("AsyncAPI generation failed");
}
