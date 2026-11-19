//! Shared repository contract: one behaviour suite every backend runs.
//!
//! [`run_storage_contract`] exercises accounts, identities, rooms, and the
//! audit log through the repository traits only, so the Valkey backend and
//! the future SQL backend (SYNC-163) prove the same behaviour. Failures
//! return a `String` naming the check; tests assert on `Ok`.

use super::{AccountRepo, AuditLog, IdentityRepo, RoomRegistration, RoomRegistry};
use crate::auth::accounts::RegisterOutcome;
use crate::auth::oidc_link::{LinkOutcome, UnlinkOutcome};
use crate::realtime::state::OwnerKind;

pub(super) fn fail(check: &str, detail: impl std::fmt::Display) -> String {
    format!("contract {check}: {detail}")
}

/// Run the full behaviour suite against `repo`: create / duplicate
/// (case-insensitive) / find / disable, password read+write, identity
/// link/unlink with owner lists, room register/find/owner-lists/remove,
/// sweep lookup, and audit append+page. Repository-agnostic: only the
/// traits are used, never backend types.
pub async fn run_storage_contract<R>(repo: &R) -> Result<(), String>
where
    R: AccountRepo + IdentityRepo + RoomRegistry + AuditLog,
    <R as AccountRepo>::Error: std::fmt::Debug,
    <R as IdentityRepo>::Error: std::fmt::Debug,
    <R as RoomRegistry>::Error: std::fmt::Debug,
    <R as AuditLog>::Error: std::fmt::Debug,
{
    // --- Accounts: create, case-insensitive duplicate, find. ---
    let uid = match repo
        .create_account("Alice", "hash-1")
        .await
        .map_err(|e| fail("create", format!("{e:?}")))?
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => return Err(fail("create", "first claim must win")),
    };
    if uid.is_empty() {
        return Err(fail("create", "uid must not be empty"));
    }
    for dup in ["Alice", "ALICE", "alice", "aLiCe"] {
        match repo
            .create_account(dup, "hash-2")
            .await
            .map_err(|e| fail("duplicate", format!("{e:?}")))?
        {
            RegisterOutcome::NameTaken => {}
            RegisterOutcome::Created { .. } => {
                return Err(fail("duplicate", format!("second claim won: {dup}")));
            }
        }
    }
    let found = repo
        .find_by_username("aLiCe")
        .await
        .map_err(|e| fail("find_by_username", format!("{e:?}")))?
        .ok_or_else(|| fail("find_by_username", "case-insensitive hit missing"))?;
    if found.uid != uid || found.username != "Alice" || found.disabled {
        return Err(fail("find_by_username", "row mismatch"));
    }
    let by_uid = repo
        .find_by_uid(&uid)
        .await
        .map_err(|e| fail("find_by_uid", format!("{e:?}")))?
        .ok_or_else(|| fail("find_by_uid", "row missing"))?;
    if by_uid.username != "Alice" {
        return Err(fail("find_by_uid", "row mismatch"));
    }
    if repo
        .find_by_username("nobody")
        .await
        .map_err(|e| fail("find_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("find_missing", "unknown name must miss"));
    }
    if repo
        .find_by_uid("no-such-uid")
        .await
        .map_err(|e| fail("find_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("find_missing", "unknown uid must miss"));
    }

    // --- Disable flag. ---
    repo.set_disabled(&uid, true)
        .await
        .map_err(|e| fail("disable", format!("{e:?}")))?;
    let disabled = repo
        .find_by_uid(&uid)
        .await
        .map_err(|e| fail("disable", format!("{e:?}")))?
        .ok_or_else(|| fail("disable", "row missing"))?;
    if !disabled.disabled {
        return Err(fail("disable", "flag not set"));
    }
    repo.set_disabled(&uid, false)
        .await
        .map_err(|e| fail("reenable", format!("{e:?}")))?;

    // --- Password hash read and write. ---
    let hash = repo
        .password_hash(&uid)
        .await
        .map_err(|e| fail("password_read", format!("{e:?}")))?
        .ok_or_else(|| fail("password_read", "row missing"))?;
    if hash != "hash-1" {
        return Err(fail("password_read", "unexpected hash"));
    }
    repo.set_password_hash(&uid, "hash-2")
        .await
        .map_err(|e| fail("password_write", format!("{e:?}")))?;
    let hash = repo
        .password_hash(&uid)
        .await
        .map_err(|e| fail("password_write", format!("{e:?}")))?
        .ok_or_else(|| fail("password_write", "row missing"))?;
    if hash != "hash-2" {
        return Err(fail("password_write", "hash not stored"));
    }
    if repo
        .password_hash("no-such-uid")
        .await
        .map_err(|e| fail("password_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("password_missing", "unknown uid must miss"));
    }

    // --- Identities: find, link, unlink, list. ---
    if repo
        .find_identity("oidc", "contract-sub-1")
        .await
        .map_err(|e| fail("identity_find", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("identity_find", "unlinked identity must miss"));
    }
    match repo
        .link_identity("oidc", "contract-sub-1", &uid)
        .await
        .map_err(|e| fail("identity_link", format!("{e:?}")))?
    {
        LinkOutcome::Linked => {}
        other => {
            return Err(fail(
                "identity_link",
                format!("expected Linked, got {other:?}"),
            ));
        }
    }
    match repo
        .link_identity("oidc", "contract-sub-1", &uid)
        .await
        .map_err(|e| fail("identity_relink", format!("{e:?}")))?
    {
        LinkOutcome::AlreadyLinked => {}
        other => {
            return Err(fail(
                "identity_relink",
                format!("expected AlreadyLinked, got {other:?}"),
            ));
        }
    }
    let linked = repo
        .find_identity("oidc", "contract-sub-1")
        .await
        .map_err(|e| fail("identity_find", format!("{e:?}")))?;
    if linked.as_deref() != Some(uid.as_str()) {
        return Err(fail("identity_find", "link points elsewhere"));
    }
    let members = repo
        .list_identities(&uid)
        .await
        .map_err(|e| fail("identity_list", format!("{e:?}")))?;
    if !members.iter().any(|m| m == "oidc") {
        return Err(fail("identity_list", "oidc member missing"));
    }
    let other = match repo
        .create_account("Bob", "hash-b")
        .await
        .map_err(|e| fail("identity_other", format!("{e:?}")))?
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => return Err(fail("identity_other", "fresh name taken")),
    };
    match repo
        .link_identity("oidc", "contract-sub-1", &other)
        .await
        .map_err(|e| fail("identity_conflict", format!("{e:?}")))?
    {
        LinkOutcome::Conflict => {}
        other => {
            return Err(fail(
                "identity_conflict",
                format!("expected Conflict, got {other:?}"),
            ));
        }
    }
    match repo
        .unlink_identity("oidc", &uid)
        .await
        .map_err(|e| fail("identity_unlink", format!("{e:?}")))?
    {
        UnlinkOutcome::Removed => {}
        other => {
            return Err(fail(
                "identity_unlink",
                format!("expected Removed, got {other:?}"),
            ));
        }
    }
    match repo
        .unlink_identity("oidc", &uid)
        .await
        .map_err(|e| fail("identity_reunlink", format!("{e:?}")))?
    {
        UnlinkOutcome::NoLink => {}
        other => {
            return Err(fail(
                "identity_reunlink",
                format!("expected NoLink, got {other:?}"),
            ));
        }
    }

    // --- Rooms: register, duplicate, find, owner lists, remove. ---
    fn reg<'a>(slug: &'a str, owner: &'a str, now_ms: i64) -> RoomRegistration<'a> {
        RoomRegistration {
            slug,
            owner_id: owner,
            owner_kind: OwnerKind::User,
            permanent: true,
            display_name: Some("Lounge"),
            now_ms,
        }
    }
    let room = repo
        .register_room(reg("contract-room", &uid, 1_700_000_000_000))
        .await
        .map_err(|e| fail("room_register", format!("{e:?}")))?
        .ok_or_else(|| fail("room_register", "first claim must win"))?;
    if room.owner_id != uid || room.display_name.as_deref() != Some("Lounge") || !room.permanent {
        return Err(fail("room_register", "record mismatch"));
    }
    if repo
        .register_room(reg("Contract-Room", &other, 1_700_000_000_001))
        .await
        .map_err(|e| fail("room_duplicate", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("room_duplicate", "slug claim is not exclusive"));
    }
    let found = repo
        .find_room("contract-room")
        .await
        .map_err(|e| fail("room_find", format!("{e:?}")))?
        .ok_or_else(|| fail("room_find", "room missing"))?;
    if found.owner_id != uid {
        return Err(fail("room_find", "owner mismatch"));
    }
    if repo
        .find_room("contract-missing")
        .await
        .map_err(|e| fail("room_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("room_missing", "unknown room must miss"));
    }
    repo.register_room(reg("contract-other", &other, 1_700_000_000_002))
        .await
        .map_err(|e| fail("room_register_other", format!("{e:?}")))?;
    let mut owned: Vec<String> = repo
        .list_owned_rooms(&uid)
        .await
        .map_err(|e| fail("room_owned", format!("{e:?}")))?
        .into_iter()
        .map(|s| s.room_id)
        .collect();
    owned.sort();
    if owned != ["contract-room"] {
        return Err(fail(
            "room_owned",
            format!("unexpected owner list: {owned:?}"),
        ));
    }

    // --- Sweep lookup: only rooms empty before the cutoff qualify. ---
    repo.register_room(RoomRegistration {
        slug: "contract-temp-old",
        owner_id: &uid,
        owner_kind: OwnerKind::User,
        permanent: false,
        display_name: None,
        now_ms: 1_000,
    })
    .await
    .map_err(|e| fail("room_register_temp", format!("{e:?}")))?;
    let mut candidates: Vec<String> = repo
        .sweep_candidates(2_000)
        .await
        .map_err(|e| fail("room_sweep", format!("{e:?}")))?
        .into_iter()
        .map(|s| s.room_id)
        .collect();
    candidates.sort();
    if !candidates.contains(&"contract-temp-old".to_owned()) {
        return Err(fail("room_sweep", "old empty room missing"));
    }
    if candidates
        .iter()
        .any(|id| id == "contract-room" || id == "contract-other")
    {
        return Err(fail("room_sweep", "fresh rooms must not qualify"));
    }

    // --- Rename (SYNC-161): move to a new slug, mark permanent. ---
    super::contract_rename::check_room_rename(repo, &uid, &other).await?;

    // --- Remove: the room and its owner entry go away. ---
    repo.remove_room("contract-room")
        .await
        .map_err(|e| fail("room_remove", format!("{e:?}")))?;
    if repo
        .find_room("contract-room")
        .await
        .map_err(|e| fail("room_remove", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("room_remove", "removed room still reads back"));
    }
    let owned: Vec<String> = repo
        .list_owned_rooms(&uid)
        .await
        .map_err(|e| fail("room_remove", format!("{e:?}")))?
        .into_iter()
        .map(|s| s.room_id)
        .collect();
    if owned.contains(&"contract-room".to_owned()) {
        return Err(fail("room_remove", "removed room still listed"));
    }

    // --- Audit: append and page. ---
    for n in 1..=3 {
        repo.append_audit(&format!(r#"{{"n":{n}}}"#))
            .await
            .map_err(|e| fail("audit_append", format!("{e:?}")))?;
    }
    let page = repo
        .list_audit(0, 10)
        .await
        .map_err(|e| fail("audit_list", format!("{e:?}")))?;
    if page.len() < 3 || !page.contains(&r#"{"n":1}"#.to_owned()) {
        return Err(fail("audit_list", format!("unexpected page: {page:?}")));
    }
    let middle = repo
        .list_audit(1, 1)
        .await
        .map_err(|e| fail("audit_page", format!("{e:?}")))?;
    if middle != [r#"{"n":2}"#.to_owned()] {
        return Err(fail("audit_page", format!("unexpected slice: {middle:?}")));
    }
    let past_end = repo
        .list_audit(99, 10)
        .await
        .map_err(|e| fail("audit_past_end", format!("{e:?}")))?;
    if !past_end.is_empty() {
        return Err(fail("audit_past_end", "past-the-end page must be empty"));
    }
    Ok(())
}

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;

#[cfg(test)]
mod tests {
    use super::kevy_store::KevyStore;
    use super::run_storage_contract;

    /// The shared contract against the in-memory backend (the same store
    /// the other unit tests use; the SQL backend in SYNC-163 runs the same
    /// [`run_storage_contract`] suite).
    #[tokio::test]
    async fn storage_contract_holds_for_kevy_backend() {
        run_storage_contract(&KevyStore::default())
            .await
            .expect("storage contract");
    }
}
