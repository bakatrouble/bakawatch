use bakawatch_store::valkey::{YTDLP_NEG_TTL_SECS, keys};

#[test]
fn negative_ttl_is_sixty_seconds() {
    assert_eq!(YTDLP_NEG_TTL_SECS, 60);
    assert_eq!(keys::ytdlp_neg("h1"), "media:ytdlp:neg:h1");
}
