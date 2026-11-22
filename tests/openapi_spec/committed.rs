//! The committed document matches a fresh regeneration from annotations.

use super::helpers::{committed, generated};

#[test]
fn committed_document_matches_annotations() {
    assert_eq!(
        committed(),
        generated(),
        "src/docs/openapi.yaml is stale: run `cargo build` to regenerate"
    );
}
