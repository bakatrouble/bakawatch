use bakawatch_egress::proxy::no_proxy::NoProxy;

#[test]
fn empty_list_matches_nothing() {
    assert_eq!(NoProxy::parse(None), NoProxy::default());
    assert!(!NoProxy::parse(None).matches("example.com"));
    assert!(!NoProxy::parse(Some(" , ,")).matches("example.com"));
}

#[test]
fn wildcard_matches_every_host() {
    assert!(NoProxy::parse(Some("*")).matches("anything.example"));
}

#[test]
fn bare_entry_matches_host_and_subdomains() {
    let list = NoProxy::parse(Some("example.com"));
    assert!(list.matches("example.com"));
    assert!(list.matches("EXAMPLE.COM."));
    assert!(list.matches("media.example.com"));
    assert!(!list.matches("notexample.com"));
    assert!(!list.matches("example.com.evil"));
}

#[test]
fn dotted_entry_matches_subdomains_only() {
    let list = NoProxy::parse(Some(".example.com"));
    assert!(list.matches("media.example.com"));
    assert!(!list.matches("example.com"));
}

#[test]
fn ports_are_ignored_and_entries_are_trimmed() {
    let list = NoProxy::parse(Some(" 127.0.0.1:8080 , [::1]:9000 "));
    assert!(list.matches("127.0.0.1"));
    assert!(list.matches("::1"));
    assert!(!list.matches("127.0.0.2"));
}
