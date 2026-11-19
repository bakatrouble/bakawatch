/// Live-Valkey unlink through the `user:{uid}:oidc` reverse index.
/// Ignored by default; run with e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test --test oidc_link -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_unlink_uses_reverse_index() {
    use bakasync::storage::valkey::{Store, keys};

    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let (uid_a, sub_a) = (format!("u-a-{stamp}"), format!("s-a-{stamp}"));
    let (uid_b, sub_b) = (format!("u-b-{stamp}"), format!("s-b-{stamp}"));

    for (sub, uid) in [(&sub_a, &uid_a), (&sub_b, &uid_b)] {
        assert_eq!(
            store.link_identity("oidc", sub, uid).await.expect("link"),
            LinkOutcome::Linked
        );
    }
    assert_eq!(
        store
            .unlink_identity("oidc", &uid_a)
            .await
            .expect("unlink a"),
        UnlinkOutcome::Removed
    );

    assert_eq!(
        store
            .lookup_identity("oidc", &sub_a)
            .await
            .expect("lookup a"),
        None
    );
    assert!(
        store
            .smembers(&keys::user_oidc_index(&uid_a))
            .await
            .expect("index a")
            .is_empty()
    );
    assert_eq!(
        store
            .lookup_identity("oidc", &sub_b)
            .await
            .expect("lookup b"),
        Some(uid_b.clone())
    );
    assert_eq!(
        store
            .smembers(&keys::user_oidc_index(&uid_b))
            .await
            .expect("index b"),
        vec![keys::user_identity("oidc", &sub_b)]
    );
    assert_eq!(
        store
            .unlink_identity("oidc", &uid_b)
            .await
            .expect("cleanup b"),
        UnlinkOutcome::Removed
    );
}
