//! Writes the AsyncAPI document of `/api/ws` from the doc annotations in
//! `src/ws_schema` (oas-forge, build-time generation from source).
//!
//! Run: `cargo run --example export_asyncapi`
//! Writes `docs/asyncapi/asyncapi.yaml`; the web client is generated from that
//! document (`docs/asyncapi`, `gen:ws-client`).

use std::path::PathBuf;

use oas_forge::{Generator, OutputKind};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    Generator::new()
        .input(root.join("src/ws_schema"))
        .output_as(
            OutputKind::AsyncApi,
            root.join("docs/asyncapi/asyncapi.yaml"),
        )
        .generate()
        .expect("AsyncAPI generation failed");
}
