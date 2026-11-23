//! Session-to-account resolution for the WebSocket join path. The socket asks
//! through [`bakawatch_ws::AccountResolver`] on every `room:join`; this is the
//! api-side answer, backed by the session and the SQL account rows.

use bakawatch_auth::accounts::presence_name;
use bakawatch_auth::caller::{account_caller, session_account};
use bakawatch_store::Store;
use bakawatch_ws::{AccountResolver, AccountSession};
use futures_util::future::BoxFuture;
use tower_sessions::Session;

/// Resolves sessions against the SQL account rows.
#[derive(Clone, Debug)]
pub struct SessionAccounts {
    store: Store,
}

impl SessionAccounts {
    /// Resolver over the connected store.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl AccountResolver for SessionAccounts {
    fn resolve<'a>(&'a self, session: &'a Session) -> BoxFuture<'a, Option<AccountSession>> {
        Box::pin(async move {
            let account = session_account(&self.store.accounts, session)
                .await
                .ok()
                .flatten()?;
            Some(AccountSession {
                caller: account_caller(&account),
                presence_name: presence_name(account.display_name.as_deref(), &account.username)
                    .to_owned(),
            })
        })
    }
}
