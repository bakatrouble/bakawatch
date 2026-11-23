//! The api side of playlist authorization: the session's account, as the
//! realtime pipeline reads it. The decision itself lives in
//! `bakawatch_realtime::playlist::rest`.

use tower_sessions::Session;

use bakawatch_auth::caller;
use bakawatch_schema::room::caller::Caller;
use bakawatch_store::accounts::AccountRepo;

#[allow(clippy::result_unit_err)] // every caller maps a failure to an internal error.
/// The session's account as a caller: `Ok(None)` for an anonymous session,
/// `Err(())` when the account backend fails.
pub async fn session_actor<A: AccountRepo>(
    accounts: &A,
    session: &Session,
) -> Result<Option<Caller>, ()> {
    caller::session_account(accounts, session)
        .await
        .map(|account| account.as_ref().map(caller::account_caller))
        .map_err(|_| ())
}
