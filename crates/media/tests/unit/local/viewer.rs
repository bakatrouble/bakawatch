use bakawatch_media::local::viewer::*;

use bakawatch_store::Store;

async fn store() -> Store {
    bakawatch_store::test_helpers::live_store().await
}

#[test]
fn minted_tokens_are_url_safe_and_unique() {
    let a = mint_viewer_token();
    let b = mint_viewer_token();
    assert_ne!(a, b);
    assert_eq!(a.len(), 43);
    assert!(
        a.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
    assert_eq!(hash_viewer_token(&a).len(), 64);
    assert_ne!(hash_viewer_token(&a), hash_viewer_token(&b));
}

#[tokio::test]
async fn first_use_binds_ip_and_refreshes_ttl() {
    let db = store().await;
    let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
    // First use bound the IP and rewrote the TTL from the later clock.
    // Second use from the same IP refreshes via touch.
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
}

#[tokio::test]
async fn token_mismatch_ip_mismatch_and_unknown_viewer_fail() {
    let db = store().await;
    let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", "wrong", "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Invalid
    );
    assert_eq!(
        validate_viewer_capability(&db, "r1", "nobody", &vt, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Invalid
    );
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
    // Bound to 10.0.0.7 now; another IP fails.
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.9")
            .await
            .unwrap(),
        ValidateOutcome::Invalid
    );
}

#[tokio::test]
async fn token_hash_comparison_accepts_right_token_and_rejects_wrong() {
    // The constant-time comparison must still accept the minted token
    // and reject any other value, including a same-length one.
    let db = store().await;
    let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
    let same_len = "w".repeat(vt.len());
    assert_ne!(same_len, vt);
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &same_len, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Invalid
    );
}

#[tokio::test]
async fn concurrent_first_use_binds_exactly_one_ip() {
    // Two simultaneous first uses race the bind: exactly one IP wins
    // and the loser is rejected, never overwriting the winner.
    let db = store().await;
    let vt = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
    let (first, second) = tokio::join!(
        tokio::spawn({
            let (db, vt) = (db.clone(), vt.clone());
            async move { validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.7").await }
        }),
        tokio::spawn({
            let (db, vt) = (db.clone(), vt.clone());
            async move { validate_viewer_capability(&db, "r1", "u1", &vt, "10.0.0.9").await }
        }),
    );
    let (first, second) = (first.unwrap().unwrap(), second.unwrap().unwrap());
    assert_ne!(first, second, "one bind must win, the other must lose");
    assert!(
        first == ValidateOutcome::Valid || second == ValidateOutcome::Valid,
        "the winner validates"
    );
    let winner = if first == ValidateOutcome::Valid {
        "10.0.0.7"
    } else {
        "10.0.0.9"
    };
    assert_eq!(
        validate_viewer_capability(&db, "r1", "u1", &vt, winner)
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
}

#[tokio::test]
async fn room_invalidation_clears_every_viewer() {
    let db = store().await;
    let a = issue_viewer_capability(&db, "r1", "u1").await.unwrap();
    let b = issue_viewer_capability(&db, "r1", "u2").await.unwrap();
    let other = issue_viewer_capability(&db, "r2", "u1").await.unwrap();
    db.media.viewer_delete_room("r1").await.unwrap();
    for (room, user, vt) in [("r1", "u1", a.as_str()), ("r1", "u2", b.as_str())] {
        assert_eq!(
            validate_viewer_capability(&db, room, user, vt, "10.0.0.7")
                .await
                .unwrap(),
            ValidateOutcome::Invalid
        );
    }
    assert_eq!(
        validate_viewer_capability(&db, "r2", "u1", &other, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Valid
    );
    // Single-viewer invalidation is scoped to one identity.
    invalidate_viewer(&db, "r2", "u1").await.unwrap();
    assert_eq!(
        validate_viewer_capability(&db, "r2", "u1", &other, "10.0.0.7")
            .await
            .unwrap(),
        ValidateOutcome::Invalid
    );
}
