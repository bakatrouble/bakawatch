//! Export the HTTP OpenAPI document (PLAN §3, oas-forge `0.2.1`).
//!
//! Run: `cargo run --example export_openapi`
//! Writes `docs/openapi/openapi.json`. The document is generated from the
//! doc annotations next to the handlers, scoped to `http` (see
//! [`bakasync::openapi`]); it is served at `GET /api.json` and feeds the
//! web generator (`web/openapi-ts.config.ts`).
//!
//! The crate version is baked into `info.version` after generation (the
//! generator falls back to `0.0.0` when the placeholder variable is absent),
//! so the committed file, the served document, and the crate agree.

use std::path::PathBuf;

use oas_forge::{Generator, OutputKind};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("docs/openapi/openapi.json");
    Generator::new()
        .input(root.join("src"))
        .scope("http")
        .output_as(OutputKind::Full, &out)
        .generate()
        .expect("OpenAPI generation failed");
    let text = std::fs::read_to_string(&out).expect("read generated spec");
    let mut doc: serde_json::Value = serde_json::from_str(&text).expect("spec parses as JSON");
    let version = env!("CARGO_PKG_VERSION").to_owned();
    if let Some(info) = doc.get_mut("info") {
        info["version"] = serde_json::Value::String(version);
    }
    let json = serde_json::to_string_pretty(&doc).expect("spec to JSON");
    std::fs::write(&out, json + "\n").expect("write spec");
    let paths = doc
        .get("paths")
        .and_then(serde_json::Value::as_object)
        .map_or(0, serde_json::Map::len);
    let schemas = doc
        .pointer("/components/schemas")
        .and_then(serde_json::Value::as_object)
        .map_or(0, serde_json::Map::len);
    println!("wrote {} ({paths} paths, {schemas} schemas)", out.display());
}
