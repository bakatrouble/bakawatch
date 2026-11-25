use bakawatch_media::local::range::*;

#[test]
fn no_range_serves_full() {
    assert_eq!(parse_range_header(None, 1000), Ok(ParsedRange::Full));
}

#[test]
fn valid_ranges_clamp_and_slice() {
    assert_eq!(
        parse_range_header(Some("bytes=0-99"), 1000),
        Ok(ParsedRange::Ranged { start: 0, end: 99 })
    );
    assert_eq!(
        parse_range_header(Some("bytes=500-"), 1000),
        Ok(ParsedRange::Ranged {
            start: 500,
            end: 999
        })
    );
    // End past the size clamps.
    assert_eq!(
        parse_range_header(Some("bytes=900-5000"), 1000),
        Ok(ParsedRange::Ranged {
            start: 900,
            end: 999
        })
    );
    // Suffix range takes the tail; an oversized suffix takes all.
    assert_eq!(
        parse_range_header(Some("bytes=-100"), 1000),
        Ok(ParsedRange::Ranged {
            start: 900,
            end: 999
        })
    );
    assert_eq!(
        parse_range_header(Some("bytes=-5000"), 1000),
        Ok(ParsedRange::Ranged { start: 0, end: 999 })
    );
}

#[test]
fn out_of_range_is_unsatisfiable() {
    assert_eq!(
        parse_range_header(Some("bytes=1000-"), 1000),
        Err(RangeError::Unsatisfiable)
    );
    assert_eq!(
        parse_range_header(Some("bytes=5000-6000"), 1000),
        Err(RangeError::Unsatisfiable)
    );
    assert_eq!(
        parse_range_header(Some("bytes=200-100"), 1000),
        Err(RangeError::Unsatisfiable)
    );
    assert_eq!(
        parse_range_header(Some("bytes=0-0"), 0),
        Err(RangeError::Unsatisfiable)
    );
}

#[test]
fn invalid_headers_are_ignored_to_full() {
    for header in [
        "bytes=abc",
        "bytes=1-2-3",
        "bytes=-",
        "bytes=-0",
        "bytes=5-x",
        "items=0-99",
        "bytes=0-99,200-299",
        "bytes=",
    ] {
        assert_eq!(
            parse_range_header(Some(header), 1000),
            Ok(ParsedRange::Full),
            "{header}"
        );
    }
}

#[test]
fn content_range_formats() {
    assert_eq!(content_range_value(0, 99, 1000), "bytes 0-99/1000");
    assert_eq!(content_range_value(0, 999, 1000), "bytes 0-999/1000");
}
