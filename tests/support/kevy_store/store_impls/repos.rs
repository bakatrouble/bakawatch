//! Account, identity, session, throttle, and CLI-admin repositories over
//! [`KevyStore`](super::super::KevyStore).

use super::*;
use bakasync_api::routes::rest::account_routes::TRACK_SESSION_SCRIPT;
use bakasync_domain::accounts::{
    PasswordStore, RegisterOutcome, find_account_by_name, register_account,
};
use bakasync_domain::identities::{LinkOutcome, OidcLinkStore, UnlinkOutcome};
use bakasync_domain::sessions::USER_SESSIONS_TTL_SECS;
use bakasync_store::cli_admin::{AdminStore as CliAdminStore, CreateResult, SITE_ROLE_ADMIN};
use bakasync_store::identities::{LINK_IDENTITY_SCRIPT, UNLINK_IDENTITY_SCRIPT};
use bakasync_store::throttle::ThrottleStore;
use bakasync_store::valkey::INCR_WITH_TTL_SCRIPT;

/// SYNC-162 repositories over the same commands and scripts: the shared
/// contract suite runs against this backend.
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::AccountRepo for KevyStore {
    type Error = String;
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<bakasync_domain::accounts::RegisterOutcome, String> {
        register_account(self, username, password_hash).await
    }
    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, String> {
        find_account_by_name(self, username).await
    }
    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, String> {
        self.account_row(uid)
    }
    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), String> {
        self.hset(
            &keys::user(uid),
            "disabled",
            if disabled { "true" } else { "false" },
        );
        Ok(())
    }
    async fn password_hash(&self, uid: &str) -> Result<Option<String>, String> {
        Ok(self.account_row(uid)?.map(|row| row.password_hash))
    }
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), String> {
        self.hset(&keys::user(uid), "password_hash", hash);
        Ok(())
    }
    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), String> {
        self.hset(&keys::user(uid), "displayName", name.unwrap_or(""));
        Ok(())
    }
    async fn delete_account(&self, uid: &str) -> Result<bool, String> {
        let Some(row) = self.account_row(uid)? else {
            return Ok(false);
        };
        for m in self.set_members(&format!("user:{uid}:oidc")) {
            self.del(&m);
        }
        self.del(&keys::user_name(&row.username));
        self.del(&keys::user_identities(uid));
        self.del(&format!("user:{uid}:oidc"));
        self.del(&keys::user_sessions(uid));
        self.del(&keys::user_rooms(uid));
        self.srem(keys::user_index(), uid);
        self.del(&keys::user(uid));
        Ok(true)
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::IdentityRepo for KevyStore {
    type Error = String;
    async fn find_identity(&self, provider: &str, sub: &str) -> Result<Option<String>, String> {
        OidcStore::lookup_identity(self, provider, sub).await
    }
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<bakasync_domain::identities::LinkOutcome, String> {
        OidcLinkStore::link_identity(self, provider, sub, uid).await
    }
    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<bakasync_domain::identities::UnlinkOutcome, String> {
        OidcLinkStore::unlink_identity(self, provider, uid).await
    }
    async fn list_identities(&self, uid: &str) -> Result<Vec<String>, String> {
        OidcStore::load_identities(self, uid).await
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl OidcLinkStore for KevyStore {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, String> {
        let set_key = keys::user_identities(uid);
        let id_key = format!("user:identity:{provider}:{sub}");
        let index_key = format!("user:{uid}:oidc");
        let count = self.eval_int(
            LINK_IDENTITY_SCRIPT,
            &[set_key.as_str(), id_key.as_str(), index_key.as_str()],
            &[OIDC_IDENTITY_MEMBER, uid],
        )?;
        Ok(match count {
            1 => LinkOutcome::Linked,
            0 => LinkOutcome::AlreadyLinked,
            _ => LinkOutcome::Conflict,
        })
    }
    async fn unlink_identity(&self, provider: &str, uid: &str) -> Result<UnlinkOutcome, String> {
        let index_key = format!("user:{uid}:oidc");
        let ids_key = keys::user_identities(uid);
        let prefix = format!("user:identity:{provider}:");
        let count = self.eval_int(
            UNLINK_IDENTITY_SCRIPT,
            &[index_key.as_str(), ids_key.as_str()],
            &[OIDC_IDENTITY_MEMBER, uid, prefix.as_str()],
        )?;
        Ok(if count == 1 {
            UnlinkOutcome::Removed
        } else {
            UnlinkOutcome::NoLink
        })
    }
}
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl PasswordStore for KevyStore {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), String> {
        self.hset(&keys::user(uid), "password_hash", hash);
        Ok(())
    }
    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), String> {
        let key = keys::user_sessions(uid);
        let ttl = USER_SESSIONS_TTL_SECS.to_string();
        self.eval_int(TRACK_SESSION_SCRIPT, &[key.as_str()], &[sid, &ttl])?;
        Ok(())
    }
    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, String> {
        Ok(self.session_ids(uid))
    }
    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), String> {
        self.session_forget(uid, sid);
        Ok(())
    }
}
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl ThrottleStore for KevyStore {
    type Error = String;
    async fn fail_count(&self, key: &str) -> Result<u64, String> {
        Ok(self.get(key).and_then(|v| v.parse().ok()).unwrap_or(0))
    }
    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, String> {
        Ok(self.ttl(key))
    }
    #[allow(clippy::cast_sign_loss)] // script count clamped non-negative above; never negative.
    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, String> {
        Ok(self
            .eval_int(INCR_WITH_TTL_SCRIPT, &[key], &[&ttl_secs.to_string()])?
            .max(0) as u64)
    }
}
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl CliAdminStore for KevyStore {
    type Error = String;
    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, String> {
        find_account_by_name(self, username).await
    }
    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), String> {
        self.set_role(uid, role);
        Ok(())
    }
    async fn create_admin(&self, username: &str, hash: &str) -> Result<CreateResult, String> {
        match register_account(self, username, hash).await? {
            RegisterOutcome::Created { uid } => {
                self.set_role(&uid, SITE_ROLE_ADMIN);
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.append_audit(entry_json)
    }
}
