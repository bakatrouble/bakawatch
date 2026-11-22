//! Pin [`WsConfig::test_config`]: the test default pins the values the old
//! monolith literal carried, so a drift in the engine defaults fails here.

use super::WsConfig;

#[test]
fn test_config_pins_engine_defaults() {
    let config = WsConfig::test_config();
    assert!(config.allow_anonymous);
    assert!(!config.youtube_iframe_default);
    assert_eq!(config.room_playlist_limit, 50);
    assert_eq!(config.room_action_log_limit, 500);
    assert_eq!(config.playlist_import_max_items, 50);
    assert_eq!(config.ytdlp_timeout_ms, 30_000);
    assert_eq!(config.ytdlp.timeout_ms, 30_000);
    assert_eq!(config.ytdlp.max_concurrent, 2);
    assert_eq!(
        config.proxy_allow_private_hosts,
        [] as [std::string::String; 0]
    );
    assert_eq!(
        config.ytdlp.valkey_url.as_deref(),
        Some("redis://127.0.0.1:6379")
    );
}
