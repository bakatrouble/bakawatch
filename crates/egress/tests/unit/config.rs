use bakawatch_egress::config::{ConfigError, DEFAULT_LISTEN, EgressConfig, UpstreamProxy};

fn config(http: Option<&str>, https: Option<&str>) -> Result<EgressConfig, ConfigError> {
    EgressConfig::new(DEFAULT_LISTEN, http, https, None, &[])
}

#[test]
fn defaults_are_direct_loopback() {
    let cfg = config(None, None).unwrap();
    assert!(cfg.listen.ip().is_loopback());
    assert_eq!(cfg.listen.port(), 0);
    assert!(cfg.upstream_for(443).is_none());
    assert!(cfg.upstream_for(80).is_none());
    assert!(!cfg.no_proxy.matches("example.com"));
}

#[test]
fn upstream_url_parses_with_and_without_scheme() {
    for raw in ["http://proxy:3128", "proxy:3128"] {
        let parsed = UpstreamProxy::parse(raw).unwrap().unwrap();
        assert_eq!(parsed.authority, "proxy:3128");
        assert!(parsed.authorization.is_none());
    }
    let with_user = UpstreamProxy::parse("http://u:p@proxy:3128")
        .unwrap()
        .unwrap();
    assert_eq!(with_user.authority, "proxy:3128");
    assert!(with_user.authorization.unwrap().starts_with("Basic "));
    let v6 = UpstreamProxy::parse("http://[::1]:3128").unwrap().unwrap();
    assert_eq!(v6.authority, "[::1]:3128");
}

#[test]
fn upstream_selection_prefers_the_matching_port() {
    let cfg = config(Some("http://p:1"), Some("http://s:2")).unwrap();
    assert_eq!(cfg.upstream_for(443).unwrap().authority, "s:2");
    assert_eq!(cfg.upstream_for(8443).unwrap().authority, "p:1");
    let only_https = config(None, Some("http://s:2")).unwrap();
    assert_eq!(only_https.upstream_for(80).unwrap().authority, "s:2");
    let only_http = config(Some("http://p:1"), None).unwrap();
    assert_eq!(only_http.upstream_for(443).unwrap().authority, "p:1");
}

#[test]
fn empty_proxy_values_count_as_unset() {
    let cfg = config(Some("  "), Some("")).unwrap();
    assert!(cfg.upstream_http.is_none());
    assert!(cfg.upstream_https.is_none());
}

#[test]
fn bad_values_fail_loudly_without_credentials() {
    assert!(matches!(
        config(Some("proxy"), None),
        Err(ConfigError::InvalidUpstream(_))
    ));
    assert!(matches!(
        config(Some("socks5://proxy:1080"), None),
        Err(ConfigError::UnsupportedUpstreamScheme(_, _))
    ));
    let err = config(Some("https://u:secret@proxy:3128"), None).unwrap_err();
    let text = err.to_string();
    assert!(!text.contains("secret"), "{text}");
    assert!(!text.contains("u:"), "{text}");
    assert!(matches!(
        EgressConfig::new("0.0.0.0:0", None, None, None, &[]),
        Err(ConfigError::ListenNotLoopback(_))
    ));
    assert!(matches!(
        EgressConfig::new("not an address", None, None, None, &[]),
        Err(ConfigError::ListenNotLoopback(_))
    ));
}

#[test]
fn allowlist_errors_surface() {
    let entries = vec!["metadata.google.internal".to_owned()];
    assert!(matches!(
        EgressConfig::new(DEFAULT_LISTEN, None, None, None, &entries),
        Err(ConfigError::AllowList(_))
    ));
}
