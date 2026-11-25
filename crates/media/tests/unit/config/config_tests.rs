//! Jellyfin settings: validation, normalization, the single-server form,
//! the allowlist merge, and key redaction (SYNC-245).

use bakawatch_media::config::{JellyfinApiKey, JellyfinConfigError, JellyfinServer, MediaArgs};

const KEY: &str = "k3y-SECRET-value";

fn server(base: &str, key: &str) -> JellyfinServer {
    JellyfinServer {
        base_url: base.to_owned(),
        api_key: JellyfinApiKey::new(key),
    }
}

fn args_with(list: Vec<JellyfinServer>) -> MediaArgs {
    MediaArgs {
        jellyfin: list,
        ..MediaArgs::default()
    }
}

#[test]
fn base_url_is_normalized_and_key_trimmed() {
    let args = args_with(vec![server("https://jf.example/", &format!("  {KEY}  "))]);
    let servers = args.jellyfin_servers().expect("valid");
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].base_url, "https://jf.example");
    assert_eq!(servers[0].api_key.expose(), KEY);
}

#[test]
fn bad_entries_are_refused_with_index_and_no_key() {
    let cases = [
        (
            "ftp://jf.example",
            "base_url must be an absolute http or https URL",
        ),
        (
            "jf.example",
            "base_url must be an absolute http or https URL",
        ),
        (
            "https://u:p@jf.example",
            "base_url must not carry credentials",
        ),
        (
            "https://jf.example/?x=1",
            "base_url must not carry a query or fragment",
        ),
    ];
    for (base, reason) in cases {
        let err = args_with(vec![server(base, KEY)])
            .jellyfin_servers()
            .expect_err("must refuse");
        assert_eq!(err, JellyfinConfigError::Entry(0, reason), "base {base}");
        assert!(!err.to_string().contains(KEY), "key echoed: {err}");
    }
    let err = args_with(vec![server("https://jf.example", "   ")])
        .jellyfin_servers()
        .expect_err("empty key");
    assert_eq!(
        err,
        JellyfinConfigError::Entry(0, "api_key must not be empty")
    );
}

#[test]
fn duplicate_base_urls_are_refused() {
    let args = args_with(vec![
        server("https://jf.example", KEY),
        server("https://jf.example/", KEY),
    ]);
    assert_eq!(
        args.jellyfin_servers(),
        Err(JellyfinConfigError::Duplicate(1))
    );
}

#[test]
fn single_server_env_form_joins_the_list() {
    let args = MediaArgs {
        jellyfin: vec![server("https://a.example", KEY)],
        jellyfin_base_url: Some("https://b.example/".to_owned()),
        jellyfin_api_key: Some(JellyfinApiKey::new(KEY)),
        ..MediaArgs::default()
    };
    let bases: Vec<String> = args
        .jellyfin_servers()
        .expect("valid")
        .into_iter()
        .map(|s| s.base_url)
        .collect();
    assert_eq!(bases, ["https://a.example", "https://b.example"]);
}

#[test]
fn single_server_env_form_needs_both_halves() {
    let only_base = MediaArgs {
        jellyfin_base_url: Some("https://b.example".to_owned()),
        ..MediaArgs::default()
    };
    assert_eq!(
        only_base.jellyfin_servers(),
        Err(JellyfinConfigError::PartialSingleServer)
    );
    let only_key = MediaArgs {
        jellyfin_api_key: Some(JellyfinApiKey::new(KEY)),
        ..MediaArgs::default()
    };
    assert_eq!(
        only_key.jellyfin_servers(),
        Err(JellyfinConfigError::PartialSingleServer)
    );
}

#[test]
fn configured_hosts_join_the_private_host_allowlist() {
    let args = args_with(vec![
        server("https://jf.home.example", KEY),
        server("http://[fd00::5]:8096/jf", KEY),
    ]);
    let hosts = args.proxy_allow_private_hosts_normalized();
    assert_eq!(hosts, ["jf.home.example", "fd00::5"]);
}

#[test]
fn a_malformed_list_adds_no_allowlist_entries() {
    let args = args_with(vec![server("ftp://jf.example", KEY)]);
    assert!(args.proxy_allow_private_hosts_normalized().is_empty());
}

#[test]
fn debug_output_never_shows_the_key() {
    let args = args_with(vec![server("https://jf.example", KEY)]);
    let dump = format!("{args:?}");
    assert!(!dump.contains(KEY), "key in Debug: {dump}");
    assert!(dump.contains("<redacted>"));
}
