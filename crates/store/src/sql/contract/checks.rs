//! Per-area checks for the shared storage contract (split from
//! [`super`] to keep every file under the 400-line cap). Each check is a
//! method on the store under test and runs one phase in order; failures name
//! the check.

use std::collections::BTreeMap;

use bakawatch_schema::audit::AuditAction;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{
    OwnerKind, RoomState, SponsorBlockSettings, SponsorMode, create_room_state,
};

use crate::repos::accounts::RegisterOutcome;
use crate::repos::audit::AuditEntry;
use crate::repos::identities::{LinkOutcome, UnlinkOutcome};
use crate::repos::rooms::RoomRegistration;
use crate::repos::rooms::normalize_custom_slug;
use crate::sql::{SqlStore, SqlStoreError};

use super::fail;
use bakawatch_schema::room::SplitRoom;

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
        creator_id: owner,
        creator_kind: OwnerKind::User,
        permanent: true,
        display_name: Some("Lounge"),
        now_ms,
    }
}

impl SqlStore {
    /// Claim the registry row for a room the way room creation does: the
    /// durable row is the claim (`LiveRoomsRepo::claim_record` runs the same
    /// insert before it writes the live half). `None` when the slug is taken
    /// or invalid, so a later claim reads back nothing.
    pub(super) async fn claim_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, SqlStoreError> {
        let Ok(slug) = normalize_custom_slug(reg.slug) else {
            return Ok(None);
        };
        let mut fresh = create_room_state(&slug, reg.creator_id, reg.creator_kind, reg.now_ms);
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        fresh.sponsor_block = Some(contract_sponsor_block());
        let parts = SplitRoom::from(&fresh);
        if !self.insert_durable(&parts.durable).await? {
            return Ok(None);
        }
        Ok(Some(RoomState::merge(
            parts.durable,
            parts.ephemeral,
            &parts.resolved,
        )))
    }

    /// Accounts: create, case-insensitive duplicate, find. Returns the new uid.
    pub(super) async fn check_accounts(&self) -> Result<String, String> {
        let uid = match self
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
            match self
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
        let found = self
            .find_by_username("aLiCe")
            .await
            .map_err(|e| fail("find_by_username", format!("{e:?}")))?
            .ok_or_else(|| fail("find_by_username", "case-insensitive hit missing"))?;
        if found.uid != uid || found.username != "Alice" || found.disabled {
            return Err(fail("find_by_username", "row mismatch"));
        }
        let by_uid = self
            .find_by_uid(&uid)
            .await
            .map_err(|e| fail("find_by_uid", format!("{e:?}")))?
            .ok_or_else(|| fail("find_by_uid", "row missing"))?;
        if by_uid.username != "Alice" {
            return Err(fail("find_by_uid", "row mismatch"));
        }
        if self
            .find_by_username("nobody")
            .await
            .map_err(|e| fail("find_missing", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("find_missing", "unknown name must miss"));
        }
        if self
            .find_by_uid("no-such-uid")
            .await
            .map_err(|e| fail("find_missing", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("find_missing", "unknown uid must miss"));
        }
        Ok(uid)
    }

    /// Disable flag round-trip.
    pub(super) async fn check_disable(&self, uid: &str) -> Result<(), String> {
        self.set_disabled(uid, true)
            .await
            .map_err(|e| fail("disable", format!("{e:?}")))?;
        let disabled = self
            .find_by_uid(uid)
            .await
            .map_err(|e| fail("disable", format!("{e:?}")))?
            .ok_or_else(|| fail("disable", "row missing"))?;
        if !disabled.disabled {
            return Err(fail("disable", "flag not set"));
        }
        self.set_disabled(uid, false)
            .await
            .map_err(|e| fail("reenable", format!("{e:?}")))?;
        Ok(())
    }

    /// Password hash read and write.
    pub(super) async fn check_password(&self, uid: &str) -> Result<(), String> {
        let hash = self
            .password_hash(uid)
            .await
            .map_err(|e| fail("password_read", format!("{e:?}")))?
            .ok_or_else(|| fail("password_read", "row missing"))?;
        if hash != "hash-1" {
            return Err(fail("password_read", "unexpected hash"));
        }
        self.set_password_hash(uid, "hash-2")
            .await
            .map_err(|e| fail("password_write", format!("{e:?}")))?;
        let hash = self
            .password_hash(uid)
            .await
            .map_err(|e| fail("password_write", format!("{e:?}")))?
            .ok_or_else(|| fail("password_write", "row missing"))?;
        if hash != "hash-2" {
            return Err(fail("password_write", "hash not stored"));
        }
        if self
            .password_hash("no-such-uid")
            .await
            .map_err(|e| fail("password_missing", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("password_missing", "unknown uid must miss"));
        }
        Ok(())
    }

    /// Identities: find, link, unlink, list. Returns the second account's uid.
    pub(super) async fn check_identities(&self, uid: &str) -> Result<String, String> {
        if self
            .lookup_identity("oidc", "contract-sub-1")
            .await
            .map_err(|e| fail("identity_find", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("identity_find", "unlinked identity must miss"));
        }
        match self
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
        match self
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
        let linked = self
            .lookup_identity("oidc", "contract-sub-1")
            .await
            .map_err(|e| fail("identity_find", format!("{e:?}")))?;
        if linked.as_deref() != Some(uid) {
            return Err(fail("identity_find", "link points elsewhere"));
        }
        let members = self
            .load_identities(uid)
            .await
            .map_err(|e| fail("identity_list", format!("{e:?}")))?;
        if !members.iter().any(|m| m == "oidc") {
            return Err(fail("identity_list", "oidc member missing"));
        }
        let other = match self
            .create_account("Bob", "hash-b")
            .await
            .map_err(|e| fail("identity_other", format!("{e:?}")))?
        {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => return Err(fail("identity_other", "fresh name taken")),
        };
        match self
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
        match self
            .unlink_identity("oidc", uid)
            .await
            .map_err(|e| fail("identity_unlink", format!("{e:?}")))?
        {
            UnlinkOutcome::Removed => {}
            UnlinkOutcome::NoLink => {
                return Err(fail("identity_unlink", "expected Removed, got NoLink"));
            }
        }
        match self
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

    /// Rooms: register, duplicate, find, owner lists.
    pub(super) async fn check_rooms(&self, uid: &str, other: &str) -> Result<(), String> {
        let room = self
            .claim_room(reg("contract-room", uid, 1_700_000_000_000))
            .await
            .map_err(|e| fail("room_register", format!("{e:?}")))?
            .ok_or_else(|| fail("room_register", "first claim must win"))?;
        if !room.is_owner(uid) || room.display_name.as_deref() != Some("Lounge") || !room.permanent
        {
            return Err(fail("room_register", "record mismatch"));
        }
        if self
            .claim_room(reg("Contract-Room", other, 1_700_000_000_001))
            .await
            .map_err(|e| fail("room_duplicate", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("room_duplicate", "slug claim is not exclusive"));
        }
        let found = self
            .find_room("contract-room")
            .await
            .map_err(|e| fail("room_find", format!("{e:?}")))?
            .ok_or_else(|| fail("room_find", "room missing"))?;
        if !found.is_owner(uid) {
            return Err(fail("room_find", "owner mismatch"));
        }
        if found.sponsor_block != Some(contract_sponsor_block()) {
            return Err(fail("room_find", "sponsorBlock did not round-trip as JSON"));
        }
        if self
            .find_room("contract-missing")
            .await
            .map_err(|e| fail("room_missing", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("room_missing", "unknown room must miss"));
        }
        self.claim_room(reg("contract-other", other, 1_700_000_000_002))
            .await
            .map_err(|e| fail("room_register_other", format!("{e:?}")))?;
        let mut owned: Vec<String> = self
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

    /// Sweep lookup: only rooms empty before the cutoff qualify.
    pub(super) async fn check_sweep(&self, uid: &str) -> Result<(), String> {
        self.claim_room(RoomRegistration {
            slug: "contract-temp-old",
            creator_id: uid,
            creator_kind: OwnerKind::User,
            permanent: false,
            display_name: None,
            now_ms: 1_000,
        })
        .await
        .map_err(|e| fail("room_register_temp", format!("{e:?}")))?;
        let mut candidates: Vec<String> = self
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

    /// Remove: the room and its owner entry go away.
    pub(super) async fn check_remove(&self, uid: &str) -> Result<(), String> {
        self.remove_room("contract-room")
            .await
            .map_err(|e| fail("room_remove", format!("{e:?}")))?;
        if self
            .find_room("contract-room")
            .await
            .map_err(|e| fail("room_remove", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("room_remove", "removed room still reads back"));
        }
        let owned: Vec<String> = self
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
    pub(super) async fn check_audit(&self) -> Result<(), String> {
        let entry = |n: i64| AuditEntry {
            actor: "cli".to_owned(),
            action: AuditAction::Create,
            target: format!("entry-{n}"),
            occurred_at: from_unix_millis((1_700_000_000 + n) * 1_000),
        };
        for n in 1..=3 {
            self.append_audit(&entry(n))
                .await
                .map_err(|e| fail("audit_append", format!("{e:?}")))?;
        }
        let page = self
            .list_audit(0, 10)
            .await
            .map_err(|e| fail("audit_list", format!("{e:?}")))?;
        if page.len() < 3 || !page.contains(&entry(1)) {
            return Err(fail("audit_list", format!("unexpected page: {page:?}")));
        }
        let middle = self
            .list_audit(1, 1)
            .await
            .map_err(|e| fail("audit_page", format!("{e:?}")))?;
        if middle != [entry(2)] {
            return Err(fail("audit_page", format!("unexpected slice: {middle:?}")));
        }
        let past_end = self
            .list_audit(99, 10)
            .await
            .map_err(|e| fail("audit_past_end", format!("{e:?}")))?;
        if !past_end.is_empty() {
            return Err(fail("audit_past_end", "past-the-end page must be empty"));
        }
        Ok(())
    }
}
