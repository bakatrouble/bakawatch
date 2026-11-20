//! Export the HTTP OpenAPI document (PLAN §3, oas-forge `0.2.1`).
//!
//! Run: `cargo run --example export_openapi`
//! Writes `docs/openapi/openapi.json` and `docs/openapi/openapi.yaml` (same
//! document; the format follows the file extension). The document is
//! generated from the doc annotations next to the handlers, scoped to `http`
//! (see [`bakasync::openapi`]); the JSON is served at `GET /api.json` and
//! feeds the web generator (`web/openapi-ts.config.ts`), while both YAML
//! files back the `/docs` reference page.
//!
//! The crate version is baked into `info.version` by the generator itself:
//! the root block in [`bakasync::openapi`] uses the `{{CARGO_PKG_VERSION}}`
//! placeholder. The JSON post-processing below only re-asserts the same
//! value, so a stale placeholder can never ship.

use std::path::PathBuf;

use oas_forge::{Generator, OutputKind};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("docs/openapi/openapi.json");
    Generator::new()
        .input(root.join("src"))
        .scope("http")
        .output_as(OutputKind::Full, &out)
        .output_as(OutputKind::Full, root.join("docs/openapi/openapi.yaml"))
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
