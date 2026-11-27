//! Per-area checks for the shared repository contract (split from
//! [`super::contract`] to keep both files under the 400-line cap). Each
//! check runs one phase in order; failures name the check.

use bakawatch_schema::instant::from_unix_millis;
use std::collections::BTreeMap;

use super::{RoomRegistration, contract::fail};
use crate::repos::accounts::RegisterOutcome;
use crate::repos::audit::AuditEntry;
use crate::repos::identities::{LinkOutcome, UnlinkOutcome};
use crate::slugs::normalize_custom_slug;
use crate::sql::{SqlStore, SqlStoreError};
use bakawatch_schema::audit::AuditAction;
use bakawatch_schema::room::split::{merge, split};
use bakawatch_schema::room::{
    OwnerKind, RoomState, SponsorBlockSettings, SponsorMode, create_room_state,
};

/// The room's SponsorBlock settings in the contract: written as native JSON
/// and read back field by field on both backends.
fn contract_sponsor_block() -> SponsorBlockSettings {
    SponsorBlockSettings {
        enabled: false,
        categories: BTreeMap::from([("intro".to_owned(), SponsorMode::Show)]),
    }
}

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

/// Claim the registry row for a room the way room creation does: the
/// durable row is the claim (`LiveRoomsRepo::claim_record` runs the same
/// insert before it writes the live half). `None` when the slug is taken
/// or invalid, so a later claim reads back nothing.
pub(crate) async fn claim_room(
    repo: &SqlStore,
    reg: RoomRegistration<'_>,
) -> Result<Option<RoomState>, SqlStoreError> {
    let Ok(slug) = normalize_custom_slug(reg.slug) else {
        return Ok(None);
    };
    let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
    fresh.permanent = reg.permanent;
    fresh.display_name = reg.display_name.map(str::to_owned);
    fresh.sponsor_block = Some(contract_sponsor_block());
    let parts = split(&fresh);
    if !repo.insert_durable(&parts.durable).await? {
        return Ok(None);
    }
    Ok(Some(merge(parts.durable, parts.ephemeral, &parts.resolved)))
}

/// Rooms: register, duplicate, find, owner lists.
pub(super) async fn check_rooms(repo: &SqlStore, uid: &str, other: &str) -> Result<(), String> {
    let room = claim_room(repo, reg("contract-room", uid, 1_700_000_000_000))
        .await
        .map_err(|e| fail("room_register", format!("{e:?}")))?
        .ok_or_else(|| fail("room_register", "first claim must win"))?;
    if room.owner_id != uid || room.display_name.as_deref() != Some("Lounge") || !room.permanent {
        return Err(fail("room_register", "record mismatch"));
    }
    if claim_room(repo, reg("Contract-Room", other, 1_700_000_000_001))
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
    if found.sponsor_block != Some(contract_sponsor_block()) {
        return Err(fail("room_find", "sponsorBlock did not round-trip as JSON"));
    }
    if repo
        .find_room("contract-missing")
        .await
        .map_err(|e| fail("room_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("room_missing", "unknown room must miss"));
    }
    claim_room(repo, reg("contract-other", other, 1_700_000_000_002))
        .await
        .map_err(|e| fail("room_register_other", format!("{e:?}")))?;
    let mut owned: Vec<String> = repo
        .list_owned_rooms(uid)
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
    Ok(())
}

/// Remove: the room and its owner entry go away.
pub(super) async fn check_remove(repo: &SqlStore, uid: &str) -> Result<(), String> {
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
        .list_owned_rooms(uid)
        .await
        .map_err(|e| fail("room_remove", format!("{e:?}")))?
        .into_iter()
        .map(|s| s.room_id)
        .collect();
    if owned.contains(&"contract-room".to_owned()) {
        return Err(fail("room_remove", "removed room still listed"));
    }
    Ok(())
}

/// Audit: append and page. Entries come back typed, oldest first, with the
/// same instant.
pub(super) async fn check_audit(repo: &SqlStore) -> Result<(), String> {
    let entry = |n: i64| AuditEntry {
        actor: "cli".to_owned(),
        action: AuditAction::Create,
        target: format!("entry-{n}"),
        occurred_at: from_unix_millis((1_700_000_000 + n) * 1_000),
    };
    for n in 1..=3 {
        repo.append_audit(&entry(n))
            .await
            .map_err(|e| fail("audit_append", format!("{e:?}")))?;
    }
    let page = repo
        .list_audit(0, 10)
        .await
        .map_err(|e| fail("audit_list", format!("{e:?}")))?;
    if page.len() < 3 || !page.contains(&entry(1)) {
        return Err(fail("audit_list", format!("unexpected page: {page:?}")));
    }
    let middle = repo
        .list_audit(1, 1)
        .await
        .map_err(|e| fail("audit_page", format!("{e:?}")))?;
    if middle != [entry(2)] {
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

/// Sweep lookup: only rooms empty before the cutoff qualify.
pub(super) async fn check_sweep(repo: &SqlStore, uid: &str) -> Result<(), String> {
    claim_room(
        repo,
        RoomRegistration {
            slug: "contract-temp-old",
            owner_id: uid,
            owner_kind: OwnerKind::User,
            permanent: false,
            display_name: None,
            now_ms: 1_000,
        },
    )
    .await
    .map_err(|e| fail("room_register_temp", format!("{e:?}")))?;
    let mut candidates: Vec<String> = repo
        .sweep_candidates(from_unix_millis(2_000))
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
    Ok(())
}

/// Identities: find, link, unlink, list. Returns the second account's uid.
pub(super) async fn check_identities(repo: &SqlStore, uid: &str) -> Result<String, String> {
    if repo
        .lookup_identity("oidc", "contract-sub-1")
        .await
        .map_err(|e| fail("identity_find", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("identity_find", "unlinked identity must miss"));
    }
    match repo
        .link_identity("oidc", "contract-sub-1", uid)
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
        .link_identity("oidc", "contract-sub-1", uid)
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
        .lookup_identity("oidc", "contract-sub-1")
        .await
        .map_err(|e| fail("identity_find", format!("{e:?}")))?;
    if linked.as_deref() != Some(uid) {
        return Err(fail("identity_find", "link points elsewhere"));
    }
    let members = repo
        .load_identities(uid)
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
        .unlink_identity("oidc", uid)
        .await
        .map_err(|e| fail("identity_unlink", format!("{e:?}")))?
    {
        UnlinkOutcome::Removed => {}
        UnlinkOutcome::NoLink => {
            return Err(fail("identity_unlink", "expected Removed, got NoLink"));
        }
    }
    match repo
        .unlink_identity("oidc", uid)
        .await
        .map_err(|e| fail("identity_reunlink", format!("{e:?}")))?
    {
        UnlinkOutcome::NoLink => {}
        UnlinkOutcome::Removed => {
            return Err(fail("identity_reunlink", "expected NoLink, got Removed"));
        }
    }
    Ok(other)
}

/// Accounts: create, case-insensitive duplicate, find. Returns the new uid.
pub(super) async fn check_accounts(repo: &SqlStore) -> Result<String, String> {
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
    Ok(uid)
}
