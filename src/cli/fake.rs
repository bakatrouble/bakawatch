//! Test doubles for [`ensure_admin`]: an in-memory [`AdminStore`] and a
//! canned [`PasswordReader`]. Used by `tests/admin_cli.rs`; not Valkey.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::auth::accounts::{self, StoredAccount};
use crate::store::keys;

use super::admin::{AdminError, AdminStore, CreateResult, PasswordReader, SITE_ROLE_ADMIN};

/// In-memory [`AdminStore`] for tests: no Valkey. Clone shares the same
/// backing maps. Audit entries are kept verbatim for assertions.
#[derive(Debug, Clone, Default)]
pub struct FakeAdminStore {
    inner: Arc<Mutex<FakeAdminInner>>,
}

#[derive(Debug, Default)]
struct FakeAdminInner {
    /// Full `user:name:{lowercase}` key → uid.
    names: HashMap<String, String>,
    /// uid → account row.
    users: HashMap<String, StoredAccount>,
    /// Raw `audit:admin` JSON entries, in order.
    audit: Vec<String>,
}

impl FakeAdminStore {
    /// Seed an existing account row (stands in for A01 registration).
    /// Returns the uid.
    pub fn seed(&self, username: &str, password_hash: &str, role: &str) -> String {
        let uid = accounts::new_uid();
        let mut guard = self.inner.lock().expect("fake admin lock");
        guard.names.insert(keys::user_name(username), uid.clone());
        guard.users.insert(
            uid.clone(),
            StoredAccount {
                uid: uid.clone(),
                username: username.to_owned(),
                password_hash: password_hash.to_owned(),
                site_role: role.to_owned(),
                disabled: false,
                created_at: "0".to_owned(),
            },
        );
        uid
    }

    /// Raw audit entries appended so far, in order.
    #[must_use]
    pub fn audit_entries(&self) -> Vec<String> {
        self.inner.lock().expect("fake admin lock").audit.clone()
    }
}

impl AdminStore for FakeAdminStore {
    type Error = std::convert::Infallible;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        let guard = self.inner.lock().expect("fake admin lock");
        Ok(guard
            .names
            .get(&keys::user_name(username))
            .and_then(|uid| guard.users.get(uid))
            .cloned())
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        if let Some(row) = self
            .inner
            .lock()
            .expect("fake admin lock")
            .users
            .get_mut(uid)
        {
            row.site_role = role.to_owned();
        }
        Ok(())
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        let mut guard = self.inner.lock().expect("fake admin lock");
        let name_key = keys::user_name(username);
        if guard.names.contains_key(&name_key) {
            return Ok(CreateResult::NameTaken);
        }
        let uid = accounts::new_uid();
        guard.names.insert(name_key, uid.clone());
        guard.users.insert(
            uid.clone(),
            StoredAccount {
                uid: uid.clone(),
                username: username.to_owned(),
                password_hash: password_hash.to_owned(),
                site_role: SITE_ROLE_ADMIN.to_owned(),
                disabled: false,
                created_at: "0".to_owned(),
            },
        );
        Ok(CreateResult::Created { uid })
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        // Same bound as the Valkey append script (`RPUSH` + `LTRIM -10000
        // -1`): past `AUDIT_ADMIN_MAX_ENTRIES` the oldest entries are
        // dropped and the newest kept, mirroring the script exactly.
        let mut guard = self.inner.lock().expect("fake admin lock");
        guard.audit.push(entry_json.to_owned());
        let excess = guard
            .audit
            .len()
            .saturating_sub(super::admin::AUDIT_ADMIN_MAX_ENTRIES);
        guard.audit.drain(..excess);
        Ok(())
    }
}

/// Canned [`PasswordReader`] for tests.
#[derive(Debug, Clone)]
pub struct FakePasswordReader(pub Result<String, AdminError>);

impl FakePasswordReader {
    /// Reader that returns `password`.
    pub fn password(password: &str) -> Self {
        Self(Ok(password.to_owned()))
    }

    /// Reader that fails with `err` (e.g. a simulated mismatch).
    pub fn failure(err: AdminError) -> Self {
        Self(Err(err))
    }
}

impl PasswordReader for FakePasswordReader {
    fn read_password(&self) -> Result<String, AdminError> {
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::super::admin::{AUDIT_ADMIN_MAX_ENTRIES, AdminStore};

    #[tokio::test]
    async fn audit_append_is_capped_like_the_valkey_script() {
        let store = super::FakeAdminStore::default();
        for n in 0..(AUDIT_ADMIN_MAX_ENTRIES + 50) {
            store.append_audit(&format!("entry-{n}")).await.unwrap();
        }
        let entries = store.audit_entries();
        assert_eq!(entries.len(), AUDIT_ADMIN_MAX_ENTRIES);
        // The oldest 50 are dropped; the newest entry is always kept.
        assert_eq!(entries.first().unwrap(), "entry-50");
        assert_eq!(
            entries.last().unwrap(),
            &format!("entry-{}", AUDIT_ADMIN_MAX_ENTRIES + 49)
        );
    }
}
