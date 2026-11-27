use bakawatch_egress::guard::*;
use std::net::IpAddr;
use std::str::FromStr;

struct FakeDns {
    addresses: Vec<IpAddr>,
    fail: bool,
}

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        if self.fail {
            return Err(DnsLookupError::Failed(hostname.to_owned()));
        }
        Ok(self.addresses.clone())
    }
}

fn public_dns() -> FakeDns {
    FakeDns {
        addresses: vec![IpAddr::from_str("93.184.216.34").unwrap()],
        fail: false,
    }
}

fn allow(entries: &[&str]) -> AllowList {
    AllowList::from_entries(&entries.iter().map(ToString::to_string).collect::<Vec<_>>())
        .expect("test allowlist must parse")
}

#[test]
fn public_urls_pass() {
    for raw in [
        "http://example.com/video.mp4",
        "https://example.com:8443/a/b?c=d#f",
        "https://93.184.216.34/stream",
        "https://[2606:2800:220:1:248:1893:25c8:1946]/x",
    ] {
        assert!(
            assert_public_http_url_with_allowlist(raw, &AllowList::empty()).is_ok(),
            "{raw}"
        );
        assert!(
            assert_public_http_url_resolved_with_allowlist(raw, &public_dns(), &AllowList::empty())
                .is_ok(),
            "{raw}"
        );
    }
}

#[test]
fn non_http_schemes_rejected() {
    for raw in [
        "ftp://example.com/x",
        "file:///etc/passwd",
        "rtsp://example.com/x",
        "javascript:alert(1)",
        "gopher://example.com/",
    ] {
        assert_eq!(
            assert_public_http_url_with_allowlist(raw, &AllowList::empty()),
            Err(UrlSafetyError::UnsupportedScheme),
            "{raw}"
        );
    }
    // Scheme rule holds even with a broad allowlist present.
    let allow = allow(&["example.com", "10.0.0.0/8"]);
    assert_eq!(
        assert_public_http_url_with_allowlist("ftp://example.com/x", &allow),
        Err(UrlSafetyError::UnsupportedScheme)
    );
}

#[test]
fn invalid_urls_rejected() {
    for raw in ["", "not a url", "http://", "://missing-scheme"] {
        assert_eq!(
            assert_public_http_url_with_allowlist(raw, &AllowList::empty()),
            Err(UrlSafetyError::InvalidUrl),
            "{raw}"
        );
    }
}

#[test]
fn blocked_hostnames_rejected() {
    for raw in [
        "http://localhost/",
        "http://LOCALHOST./x",
        "http://metadata/x",
        "http://metadata.google.internal/x",
        "http://METADATA.GOOGLE.INTERNAL./x",
        "http://foo.localhost/x",
        "http://jellyfin.local/x",
        "http://host.LOCAL/x",
    ] {
        assert!(
            matches!(
                assert_public_http_url_with_allowlist(raw, &AllowList::empty()),
                Err(UrlSafetyError::BlockedHostname(_))
            ),
            "{raw}"
        );
    }
}

#[test]
fn blocked_literal_ips_rejected() {
    for raw in [
        "http://127.0.0.1/",
        "http://10.0.0.5/x",
        "http://172.16.4.4/x",
        "http://172.31.255.1/x",
        "http://192.168.1.20/x",
        "http://169.254.169.254/latest/meta-data/",
        "http://0.0.0.0/x",
        "http://100.64.0.1/x",
        "http://224.0.0.1/x",
        "http://[::1]/x",
        "http://[::]/x",
        "http://[fc00::1]/x",
        "http://[fd00::5]/x",
        "http://[fe80::1]/x",
        "http://[ff02::1]/x",
        "http://[::ffff:127.0.0.1]/x",
        "http://[::ffff:192.168.1.1]/x",
        "http://[::ffff:7f00:1]/x",
    ] {
        assert!(
            matches!(
                assert_public_http_url_with_allowlist(raw, &AllowList::empty()),
                Err(UrlSafetyError::BlockedIp(_))
            ),
            "{raw}"
        );
    }
}

#[test]
fn allowlist_exempts_private_ip_and_cidr() {
    let allow = allow(&["192.168.1.20", "10.0.0.0/24"]);
    assert!(assert_public_http_url_with_allowlist("http://192.168.1.20/x", &allow).is_ok());
    assert!(assert_public_http_url_with_allowlist("http://10.0.0.7/x", &allow).is_ok());
    // Not listed: still blocked.
    assert!(assert_public_http_url_with_allowlist("http://10.0.1.7/x", &allow).is_err());
    assert!(assert_public_http_url_with_allowlist("http://127.0.0.1/", &allow).is_err());
}

#[test]
fn every_blocked_cidr_covers_a_sample_ip() {
    // One address inside each `BLOCKED_NETS` entry (`ip.rs`): the block list
    // is parsed with `filter_map` (no panics), so a malformed list entry
    // would silently drop its range here and fail this test instead of
    // weakening the SSRF gate in production.
    for raw in [
        "0.1.2.3",
        "10.1.2.3",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.10.20",
        "172.16.5.4",
        "192.168.1.1",
        "224.0.0.9",
        "240.0.0.1",
        "::",
        "::1",
        "fc00::1",
        "fe80::1",
        "ff02::1",
    ] {
        let ip = IpAddr::from_str(raw).unwrap();
        assert!(is_blocked_ip(ip), "{raw} must be blocked");
    }
    // Just outside the blocked ranges stays public.
    for raw in ["1.1.1.3", "11.0.0.1", "93.184.216.34"] {
        let ip = IpAddr::from_str(raw).unwrap();
        assert!(!is_blocked_ip(ip), "{raw} must not be blocked");
    }
}

#[test]
fn allowlist_exempts_hostname_from_dns_recheck() {
    let private_dns = FakeDns {
        addresses: vec![IpAddr::from_str("192.168.1.20").unwrap()],
        fail: false,
    };
    // Without the allowlist a public-looking hostname resolving private is rejected.
    assert!(
        assert_public_http_url_resolved_with_allowlist(
            "http://jellyfin.lan/x",
            &private_dns,
            &AllowList::empty()
        )
        .is_err()
    );
    // Listed hostname is trusted and skips re-resolution.
    let allow = allow(&["jellyfin.lan"]);
    assert!(
        assert_public_http_url_resolved_with_allowlist(
            "http://jellyfin.lan/x",
            &private_dns,
            &allow
        )
        .is_ok()
    );
}

#[test]
fn metadata_ip_never_allowlisted() {
    for entries in [
        vec!["169.254.169.254"],
        vec!["::ffff:169.254.169.254"],
        vec!["169.254.0.0/16"],
        vec!["0.0.0.0/0"],
        vec!["::/0"],
        vec!["metadata"],
        vec!["metadata.google.internal"],
    ] {
        let owned: Vec<String> = entries.iter().map(ToString::to_string).collect();
        assert!(
            matches!(
                AllowList::from_entries(&owned),
                Err(AllowListError::NeverAllowlisted(..))
            ),
            "{entries:?}"
        );
    }
    // Defense in depth (domain-tested with direct field access): even a
    // hand-built allowlist containing the metadata IP/net cannot pass the
    // gate — `check_literal_ip` rejects metadata before consulting the
    // allowlist. Via the public API the metadata address is never
    // allowlistable in the first place.
    let allow = allow(&["169.254.0.0/30"]);
    assert!(assert_public_http_url_with_allowlist("http://169.254.169.254/", &allow).is_err());
}

#[test]
fn malformed_allowlist_entries_rejected() {
    for entry in [
        "999.999.0.0/33",
        "10.0.0.0/8/8",
        "not a host!!",
        ".leading-dot",
    ] {
        let owned = vec![entry.to_string()];
        assert!(AllowList::from_entries(&owned).is_err(), "{entry}");
    }
}

#[test]
fn ipv4_mapped_unwrapped_as_ipv4() {
    assert_eq!(
        unwrap_mapped(IpAddr::from_str("::ffff:192.168.1.1").unwrap()),
        IpAddr::from_str("192.168.1.1").unwrap()
    );
    assert!(is_blocked_ip(IpAddr::from_str("::ffff:10.1.2.3").unwrap()));
    // Allowlisting the inner IPv4 also covers the mapped form.
    let allow = allow(&["10.1.2.3"]);
    assert!(allow.allows_ip(IpAddr::from_str("::ffff:10.1.2.3").unwrap()));
}

#[test]
fn resolved_check_rejects_private_dns_answers() {
    let private_dns = FakeDns {
        addresses: vec![IpAddr::from_str("10.9.9.9").unwrap()],
        fail: false,
    };
    assert_eq!(
        assert_public_http_url_resolved_with_allowlist(
            "http://public-looking.example/x",
            &private_dns,
            &AllowList::empty()
        ),
        Err(UrlSafetyError::BlockedIp("10.9.9.9".to_owned()))
    );
    let failing = FakeDns {
        addresses: vec![],
        fail: true,
    };
    assert!(matches!(
        assert_public_http_url_resolved_with_allowlist(
            "http://example.com/",
            &failing,
            &AllowList::empty()
        ),
        Err(UrlSafetyError::DnsLookupFailed(_))
    ));
    let empty = FakeDns {
        addresses: vec![],
        fail: false,
    };
    assert!(matches!(
        assert_public_http_url_resolved_with_allowlist(
            "http://example.com/",
            &empty,
            &AllowList::empty()
        ),
        Err(UrlSafetyError::DnsLookupFailed(_))
    ));
}
