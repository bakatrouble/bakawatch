//! Session-to-account resolution for the WebSocket join path. The socket asks
//! through [`bakasync_ws::AccountResolver`] on every `room:join`; this is the
//! api-side answer, backed by the session and the SQL account rows.

use bakasync_auth::accounts::presence_name;
use bakasync_auth::caller::{account_caller, session_account};
use bakasync_store::sql::SqlStore;
use bakasync_ws::{AccountResolver, AccountSession};
use futures_util::future::BoxFuture;
use tower_sessions::Session;

/// Resolves sessions against the SQL account rows.
#[derive(Clone, Debug)]
pub struct SessionAccounts {
    meta: SqlStore,
}

impl SessionAccounts {
    /// Resolver over the metadata database.
    #[must_use]
    pub fn new(meta: SqlStore) -> Self {
        Self { meta }
    }
}

impl AccountResolver for SessionAccounts {
    fn resolve<'a>(&'a self, session: &'a Session) -> BoxFuture<'a, Option<AccountSession>> {
        Box::pin(async move {
            let account = session_account(&self.meta, session).await.ok().flatten()?;
            Some(AccountSession {
                caller: account_caller(&account),
                presence_name: presence_name(account.display_name.as_deref(), &account.username)
                    .to_owned(),
            })
        })
    }
}
