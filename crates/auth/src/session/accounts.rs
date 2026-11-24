//! Session-to-account resolution for the WebSocket join path. The socket asks
//! through [`AccountResolver`] on every `room:join`; [`SessionAccounts`] is the
//! answer, backed by the session and the SQL account rows.

use bakawatch_store::Store;
use futures_util::future::BoxFuture;
use tower_sessions::Session;

use crate::accounts::presence_name;
use crate::caller::{account_caller, session_account};

/// The account a session resolves to, as a socket uses it.
#[derive(Clone, Debug)]
pub struct AccountSession {
    /// The caller for rights checks.
    pub caller: bakawatch_schema::room::caller::Caller,
    /// Presence name: the display name when set, else the username.
    pub presence_name: String,
}

/// Resolves a session to its live account. The socket only asks; the
/// implementation is [`SessionAccounts`].
pub trait AccountResolver: std::fmt::Debug + Send + Sync {
    /// The account for `session`, or `None` when it is anonymous, unknown,
    /// or disabled.
    fn resolve<'a>(&'a self, session: &'a Session) -> BoxFuture<'a, Option<AccountSession>>;
}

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
