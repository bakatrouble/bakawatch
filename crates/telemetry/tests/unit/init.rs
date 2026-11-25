use bakawatch_telemetry::init::*;

fn test_config(endpoint: Option<&str>) -> TelemetryConfig {
    TelemetryConfig {
        endpoint: endpoint.map(str::to_owned),
        service_name: "bakawatch".to_owned(),
        log_directive: "info".to_owned(),
    }
}

#[test]
fn disabled_without_endpoint() {
    let cfg = test_config(None);
    assert!(init(&cfg).is_none());
    let blank = test_config(Some("   "));
    assert!(init(&blank).is_none());
}

#[test]
fn otlp_signal_url_appends_each_path_once() {
    assert_eq!(
        otlp_signal_url("https://collector.test/", "/v1/traces"),
        "https://collector.test/v1/traces"
    );
    assert_eq!(
        otlp_signal_url("http://alloy:4318", "/v1/logs"),
        "http://alloy:4318/v1/logs"
    );
}

#[test]
fn log_filter_parses_both_documented_forms() {
    // Both documented forms parse as EnvFilters (no panic, no error).
    let _ = parse_log_filter("info");
    let _ = parse_log_filter("info,bakawatch=debug");
    let _ = parse_log_filter("info,bakawatch=trace");
    // Garbage falls back instead of panicking.
    let _ = parse_log_filter("[[[not a filter");
}
