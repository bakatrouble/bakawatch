//! Account rows on SQL: the claim, the reads and writes, and the OIDC claim
//! for [`SqlStore`].
//!
//! The name claim maps to one `INSERT` with the unique `username_lower`
//! index doing the first-claim-wins work; the loser's kind (taken name
//! vs. uid collision) is told apart by re-reading, in the same order as
//! the Valkey Lua scripts (name, then uid, then identity).

use sea_orm::entity::prelude::*;
use sea_orm::{IntoActiveModel, TransactionTrait};
use sea_orm::{QueryOrder, Set};
use time::OffsetDateTime;

use crate::repos::accounts::{
    ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount, new_uid, username_lower,
};
use crate::repos::admin::IdentityLink;
use crate::repos::identities::{ClaimOidcOutcome, NewOidcAccount};
use crate::sql::entities::{account, identity};
use crate::sql::{SqlStore, SqlStoreError, is_unique_violation};
use bakawatch_schema::room::SiteRole;

impl SqlStore {
    /// `true` when a `username_lower` value already belongs to a row.
    async fn name_taken(&self, lower: &str) -> Result<bool, SqlStoreError> {
        Ok(account::Entity::find()
            .filter(account::Column::UsernameLower.eq(lower))
            .one(&self.db)
            .await?
            .is_some())
    }

    /// `true` when the uid already has a row.
    async fn uid_taken(&self, uid: &str) -> Result<bool, SqlStoreError> {
        Ok(account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
            .is_some())
    }

    pub(crate) async fn claim_account(
        &self,
        new: NewAccount<'_>,
    ) -> Result<ClaimOutcome, SqlStoreError> {
        let lower = username_lower(new.username);
        if self.name_taken(&lower).await? {
            return Ok(ClaimOutcome::NameTaken);
        }
        let row = account::ActiveModel {
            uid: Set(new.uid.to_owned()),
            username: Set(new.username.to_owned()),
            username_lower: Set(lower.clone()),
            display_name: Set(None),
            password_hash: Set(new.password_hash.to_owned()),
            site_role: Set(SiteRole::User),
            disabled: Set(false),
            created_at: Set(new.created_at),
        };
        match account::Entity::insert(row).exec(&self.db).await {
            Ok(_) => Ok(ClaimOutcome::Created),
            Err(err) if is_unique_violation(&err) => {
                if self.name_taken(&lower).await? {
                    Ok(ClaimOutcome::NameTaken)
                } else {
                    Ok(ClaimOutcome::UidCollision)
                }
            }
            Err(err) => Err(err.into()),
        }
    }

    pub(crate) async fn lookup_uid(&self, username: &str) -> Result<Option<String>, SqlStoreError> {
        let lower = username_lower(username);
        Ok(account::Entity::find()
            .filter(account::Column::UsernameLower.eq(lower))
            .one(&self.db)
            .await?
            .map(|row| row.uid))
    }

    pub(crate) async fn load_account(
        &self,
        uid: &str,
    ) -> Result<Option<StoredAccount>, SqlStoreError> {
        Ok(account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
            .map(StoredAccount::from))
    }
}

impl SqlStore {
    pub async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, SqlStoreError> {
        Ok(
            identity::Entity::find_by_id((provider.to_owned(), sub.to_owned()))
                .one(&self.db)
                .await?
                .map(|row| row.uid),
        )
    }

    pub(crate) async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, SqlStoreError> {
        let lower = username_lower(new.username);
        if self.name_taken(&lower).await? {
            return Ok(ClaimOidcOutcome::NameTaken);
        }
        if self.uid_taken(new.uid).await? {
            return Ok(ClaimOidcOutcome::UidCollision);
        }
        let (provider, subject) = (new.provider, new.subject);
        if identity::Entity::find_by_id((provider.to_owned(), subject.to_owned()))
            .one(&self.db)
            .await?
            .is_some()
        {
            return Ok(ClaimOidcOutcome::IdentityTaken);
        }
        let account_row = account::ActiveModel {
            uid: Set(new.uid.to_owned()),
            username: Set(new.username.to_owned()),
            username_lower: Set(lower.clone()),
            display_name: Set(None),
            // OIDC-only rows carry no password (same as Valkey).
            password_hash: Set(String::new()),
            site_role: Set(SiteRole::User),
            disabled: Set(false),
            created_at: Set(new.created_at),
        };
        let identity_row = identity::ActiveModel {
            provider: Set(provider.to_owned()),
            subject: Set(subject.to_owned()),
            uid: Set(new.uid.to_owned()),
            created_at: Set(new.created_at),
        };
        let outcome = self
            .db
            .transaction(|txn| {
                Box::pin(async move {
                    account::Entity::insert(account_row).exec(txn).await?;
                    identity::Entity::insert(identity_row).exec(txn).await?;
                    Ok::<_, sea_orm::DbErr>(())
                })
            })
            .await;
        match outcome {
            Ok(()) => Ok(ClaimOidcOutcome::Created),
            Err(transaction) => {
                let db_err = match transaction {
                    sea_orm::TransactionError::Transaction(err)
                    | sea_orm::TransactionError::Connection(err) => err,
                };
                if is_unique_violation(&db_err) {
                    if self.name_taken(&lower).await? {
                        Ok(ClaimOidcOutcome::NameTaken)
                    } else if self.uid_taken(new.uid).await? {
                        Ok(ClaimOidcOutcome::UidCollision)
                    } else {
                        Ok(ClaimOidcOutcome::IdentityTaken)
                    }
                } else {
                    Err(db_err.into())
                }
            }
        }
    }

    /// The links of `uid`, oldest first, each with its link time.
    pub(crate) async fn load_identity_links(
        &self,
        uid: &str,
    ) -> Result<Vec<IdentityLink>, SqlStoreError> {
        Ok(identity::Entity::find()
            .filter(identity::Column::Uid.eq(uid))
            .order_by_asc(identity::Column::CreatedAt)
            .order_by_asc(identity::Column::Provider)
            .all(&self.db)
            .await?
            .into_iter()
            .map(IdentityLink::from)
            .collect())
    }

    pub async fn load_identities(&self, uid: &str) -> Result<Vec<String>, SqlStoreError> {
        let mut providers: Vec<String> = identity::Entity::find()
            .filter(identity::Column::Uid.eq(uid))
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| row.provider)
            .collect();
        providers.sort();
        providers.dedup();
        Ok(providers)
    }
}

impl SqlStore {
    /// Every account row, unsorted (the repo sorts).
    pub(crate) async fn list_accounts(&self) -> Result<Vec<StoredAccount>, SqlStoreError> {
        Ok(account::Entity::find()
            .all(&self.db)
            .await?
            .into_iter()
            .map(StoredAccount::from)
            .collect())
    }

    /// Claim `username` for a new account, retrying with a fresh uid on the
    /// (2^-128) uid collision. The username must already pass validation;
    /// this only enforces uniqueness.
    pub(crate) async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, SqlStoreError> {
        let created_at = OffsetDateTime::now_utc();
        loop {
            let uid = new_uid();
            match self
                .claim_account(NewAccount {
                    uid: &uid,
                    username,
                    password_hash,
                    created_at,
                })
                .await?
            {
                ClaimOutcome::Created => return Ok(RegisterOutcome::Created { uid }),
                ClaimOutcome::NameTaken => return Ok(RegisterOutcome::NameTaken),
                ClaimOutcome::UidCollision => {}
            }
        }
    }

    /// Find an account by username (case-insensitive): `username_lower` →
    /// uid → row. `None` for an unclaimed name.
    pub(crate) async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredAccount>, SqlStoreError> {
        let Some(uid) = self.lookup_uid(username).await? else {
            return Ok(None);
        };
        self.load_account(&uid).await
    }

    pub(crate) async fn find_by_uid(
        &self,
        uid: &str,
    ) -> Result<Option<StoredAccount>, SqlStoreError> {
        self.load_account(uid).await
    }

    /// Overwrite the site role (the `admin create` promotion).
    pub(crate) async fn set_site_role(
        &self,
        uid: &str,
        role: SiteRole,
    ) -> Result<(), SqlStoreError> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.site_role = Set(role);
        active.update(&self.db).await?;
        Ok(())
    }

    pub(crate) async fn set_disabled(
        &self,
        uid: &str,
        disabled: bool,
    ) -> Result<(), SqlStoreError> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.disabled = Set(disabled);
        active.update(&self.db).await?;
        Ok(())
    }

    pub(crate) async fn password_hash(&self, uid: &str) -> Result<Option<String>, SqlStoreError> {
        Ok(self.load_account(uid).await?.map(|row| row.password_hash))
    }

    pub(crate) async fn set_password_hash(
        &self,
        uid: &str,
        hash: &str,
    ) -> Result<(), SqlStoreError> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.password_hash = Set(hash.to_owned());
        active.update(&self.db).await?;
        Ok(())
    }

    pub(crate) async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), SqlStoreError> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.display_name = Set(display_name.map(str::to_owned).filter(|s| !s.is_empty()));
        active.update(&self.db).await?;
        Ok(())
    }

    pub(crate) async fn delete_account(&self, uid: &str) -> Result<bool, SqlStoreError> {
        // `identities.uid` references `accounts.uid` with `ON DELETE
        // CASCADE`, so one delete removes the links with the account.
        Ok(account::Entity::delete_by_id(uid.to_owned())
            .exec(&self.db)
            .await?
            .rows_affected
            > 0)
    }
}
