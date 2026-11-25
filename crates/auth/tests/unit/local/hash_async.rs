use bakawatch_auth::local::hash_async::*;

#[tokio::test]
async fn account_wrappers_match_sync_hash_and_verify() {
    let sync_hash = bakawatch_auth::local::hash_password("correct horse battery staple").unwrap();
    let async_hash = hash_account_password_async("correct horse battery staple")
        .await
        .expect("hash");
    assert!(async_hash.starts_with("$argon2id$"));
    for hash in [&sync_hash, &async_hash] {
        assert_eq!(
            verify_account_password_async("correct horse battery staple", hash).await,
            Ok(true),
            "same true as sync"
        );
        assert_eq!(
            verify_account_password_async("wrong password", hash).await,
            Ok(false),
            "same false as sync"
        );
    }
    assert_eq!(
        verify_account_password_async("secret", "not-a-phc-string").await,
        Ok(false),
        "malformed hash verifies false"
    );
}
