//! Pure ffprobe-document parsing tests: malformed documents degrade to
//! `None`, one malformed entry never hides a later picture.
//!
//! Split from `tests.rs` to keep both files under the 400-line cap. These
//! need no fixtures: they call straight into
//! [`super::ffprobe`](super::ffprobe).

use super::ffprobe::attached_pic_index_from_ffprobe_json;

/// Pure ffprobe-document parsing: the happy path finds the first picture.
#[test]
fn ffprobe_json_finds_first_attached_pic() {
    let doc = br#"{
        "streams": [
            {"index": 0, "disposition": {"attached_pic": 0}},
            {"index": 1, "disposition": {"attached_pic": 1}},
            {"index": 2, "disposition": {"attached_pic": 1}}
        ]
    }"#;
    assert_eq!(attached_pic_index_from_ffprobe_json(doc), Some(1));
}

/// Pure ffprobe-document parsing: malformed documents degrade to `None`
/// (frame fallback), mirroring the previous field-by-field read.
#[test]
fn ffprobe_json_malformed_is_none() {
    // No picture flagged.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": {"attached_pic": 0}}]}"#
        ),
        None
    );
    // Missing / null / wrong-type `streams`.
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"{}"#), None);
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": null}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": "oops"}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": {}}"#),
        None
    );
    // Not an object / not JSON at all.
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"[]"#), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(br#"null"#), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(b"not json"), None);
    assert_eq!(attached_pic_index_from_ffprobe_json(b""), None);
    // Missing or non-numeric `disposition` / `attached_pic` counts as no
    // picture for that stream.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [{"index": 0}]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [{"index": 0, "disposition": {}}]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": null}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 0, "disposition": "oops"}]}"#
        ),
        None
    );
    for bad_pic in [
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": 0}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": 2}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": "1"}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": true}}]}"#,
        r#"{"streams": [{"index": 0, "disposition": {"attached_pic": null}}]}"#,
    ] {
        assert_eq!(
            attached_pic_index_from_ffprobe_json(bad_pic.as_bytes()),
            None,
            "attached_pic {bad_pic} must not match"
        );
    }
    // Missing or non-numeric `index` is skipped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": "1", "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": null, "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    // An index that does not fit `u32` is skipped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(
            br#"{"streams": [{"index": 4294967296, "disposition": {"attached_pic": 1}}]}"#
        ),
        None
    );
    // Serde structs also accept sequences; arrays are not streams even
    // when their positions look field-shaped.
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"{"streams": [[0, {"attached_pic": 1}]]}"#),
        None
    );
    assert_eq!(
        attached_pic_index_from_ffprobe_json(br#"[[{"index": 0}]]"#),
        None
    );
}

/// One malformed stream entry never hides a later attached picture.
#[test]
fn ffprobe_json_skips_malformed_entries() {
    let doc = br#"{
        "streams": [
            {"index": "oops", "disposition": {"attached_pic": 1}},
            {"index": 0, "disposition": "oops"},
            "oops",
            42,
            null,
            {"index": 3, "disposition": {"attached_pic": 1}}
        ]
    }"#;
    assert_eq!(attached_pic_index_from_ffprobe_json(doc), Some(3));
}
