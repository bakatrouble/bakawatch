use bakawatch_telemetry::otlp_headers::*;

fn lookup_from(
    pairs: &'static [(&'static str, &'static str)],
) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

#[test]
fn comma_separated_pairs_parse() {
    let headers = parse_header_string("x-one=1, x-two = 2 ,x-three=three=with-equals");
    assert_eq!(headers.get("x-one").unwrap(), "1");
    assert_eq!(headers.get("x-two").unwrap(), "2");
    assert_eq!(headers.get("x-three").unwrap(), "three=with-equals");
}

#[test]
fn percent_decoding_applies_to_values() {
    let headers = parse_header_string("Authorization=Basic%20dXNlcjpwYXNz");
    assert_eq!(headers.get("authorization").unwrap(), "Basic dXNlcjpwYXNz");
    // Lenient: a stray `%` stays literal, bad hex is not decoded.
    let headers = parse_header_string("x-a=100%,x-b=%zz,x-c=%41%42");
    assert_eq!(headers.get("x-a").unwrap(), "100%");
    assert_eq!(headers.get("x-b").unwrap(), "%zz");
    assert_eq!(headers.get("x-c").unwrap(), "AB");
}

#[test]
fn malformed_pairs_are_skipped() {
    let headers = parse_header_string(
        "novalue,,=empty-name,Bad Name=x,h\u{e9}ader=x,x-nl=%0A,x-ok=kept,",
    );
    assert_eq!(headers.len(), 1);
    assert_eq!(headers.get("x-ok").unwrap(), "kept");
    assert!(parse_header_string("").is_empty());
    assert!(parse_header_string(",,,").is_empty());
}

#[test]
fn signal_specific_var_overrides_generic() {
    let both = lookup_from(&[
        (
            "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
            "Authorization=traces-token",
        ),
        ("OTEL_EXPORTER_OTLP_HEADERS", "Authorization=generic-token"),
    ]);
    let traces = otlp_headers_with(Signal::Traces, &both);
    assert_eq!(traces.get("authorization").unwrap(), "traces-token");
    // Logs has no specific var set, so it falls back to the generic one.
    let logs = otlp_headers_with(Signal::Logs, &both);
    assert_eq!(logs.get("authorization").unwrap(), "generic-token");
}

#[test]
fn generic_var_used_when_specific_unset() {
    let generic = lookup_from(&[("OTEL_EXPORTER_OTLP_HEADERS", "x-a=1")]);
    assert_eq!(
        otlp_headers_with(Signal::Traces, &generic)
            .get("x-a")
            .unwrap(),
        "1"
    );
    assert_eq!(
        otlp_headers_with(Signal::Logs, &generic)
            .get("x-a")
            .unwrap(),
        "1"
    );
}

#[test]
fn nothing_set_yields_empty_map() {
    let none = lookup_from(&[]);
    assert!(otlp_headers_with(Signal::Traces, &none).is_empty());
    assert!(otlp_headers_with(Signal::Logs, &none).is_empty());
}
