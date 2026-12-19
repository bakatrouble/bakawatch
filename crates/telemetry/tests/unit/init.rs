use bakawatch_telemetry::init::*;

fn test_config(dsn: Option<&str>) -> TelemetryConfig {
    TelemetryConfig {
        dsn: dsn.map(str::to_owned),
        environment: "production".to_owned(),
        traces_sample_rate: 1.0,
        log_directive: "info".to_owned(),
    }
}

#[test]
fn disabled_without_dsn() {
    let cfg = test_config(None);
    assert!(cfg.init().is_none());
    let blank = test_config(Some("   "));
    assert!(blank.init().is_none());
}

#[test]
fn disabled_with_a_value_that_is_not_a_dsn() {
    assert!(test_config(Some("not a dsn")).init().is_none());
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
