//! Session-revocation methods on [`Store`](crate::valkey::Store).

use crate::valkey::Store;
use crate::valkey::keys::user_sessions;
use crate::valkey::scripts::REVOKE_SESSIONS_SCRIPT;

impl Store {
    /// Revoke every session of `uid` plus the index in one round trip,
    /// returning the revoked count.
    #[allow(
        clippy::cast_sign_loss,
        reason = "DEL count clamped non-negative above; never negative."
    )]
    pub(crate) async fn revoke_sessions(
        &self,
        uid: &str,
    ) -> Result<u64, crate::valkey::StoreError> {
        let key = user_sessions(uid);
        let count: i64 = self
            .eval(REVOKE_SESSIONS_SCRIPT, &[key.as_str()], &[])
            .await?;
        Ok(count.max(0) as u64)
    }
}
