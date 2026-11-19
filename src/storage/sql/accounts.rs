//! Account rows on SQL: [`AccountStore`], [`OidcStore`], [`AccountRepo`],
//! and the CLI [`AdminStore`] for [`SqlStore`].
//!
//! The name claim maps to one `INSERT` with the unique `username_lower`
//! index doing the first-claim-wins work; the loser's kind (taken name
//! vs. uid collision) is told apart by re-reading, in the same order as
//! the Valkey Lua scripts (name, then uid, then identity).

use sea_orm::Set;
use sea_orm::entity::prelude::*;
use sea_orm::{IntoActiveModel, TransactionTrait};

use super::entities::{account, identity};
use super::{SqlStore, SqlStoreError, is_unique_violation};
use crate::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, StoredAccount,
};
use crate::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use crate::cli::admin::{AdminStore as CliAdminStore, CreateResult, SITE_ROLE_ADMIN};
use crate::storage::AccountRepo;

fn row_to_account(row: account::Model) -> StoredAccount {
    StoredAccount {
        uid: row.uid,
        username: row.username,
        display_name: row.display_name.filter(|s| !s.is_empty()),
        password_hash: row.password_hash,
        site_role: row.site_role,
        disabled: row.disabled,
        created_at: row.created_at,
    }
}

/// Lowercase name from a `user:name:{lower}` claim key (the suffix is
/// already lowercased by [`keys::user_name`](crate::storage::valkey::keys::user_name)).
fn lower_from_name_key(name_key: &str) -> String {
    match name_key.strip_prefix("user:name:") {
        Some(lower) => lower.to_owned(),
        None => name_key.to_lowercase(),
    }
}

/// `(provider, sub)` from a `user:identity:{provider}:{sub}` key; the
/// subject keeps everything after the first colon.
fn provider_sub_from_identity_key(identity_key: &str) -> Option<(String, String)> {
    let rest = identity_key.strip_prefix("user:identity:")?;
    let (provider, sub) = rest.split_once(':')?;
    Some((provider.to_owned(), sub.to_owned()))
}

async fn name_taken(db: &DatabaseConnection, lower: &str) -> Result<bool, SqlStoreError> {
    Ok(account::Entity::find()
        .filter(account::Column::UsernameLower.eq(lower))
        .one(db)
        .await?
        .is_some())
}

async fn uid_taken(db: &DatabaseConnection, uid: &str) -> Result<bool, SqlStoreError> {
    Ok(account::Entity::find_by_id(uid.to_owned())
        .one(db)
        .await?
        .is_some())
}

impl AccountStore for SqlStore {
    type Error = SqlStoreError;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        let lower = lower_from_name_key(new.name_key);
        if name_taken(&self.db, &lower).await? {
            return Ok(ClaimOutcome::NameTaken);
        }
        let row = account::ActiveModel {
            uid: Set(new.uid.to_owned()),
            username: Set(new.username.to_owned()),
            username_lower: Set(lower.clone()),
            display_name: Set(None),
            password_hash: Set(new.password_hash.to_owned()),
            site_role: Set(crate::auth::accounts::SITE_ROLE_USER.to_owned()),
            disabled: Set(false),
            created_at: Set(new.created_at.to_owned()),
        };
        match account::Entity::insert(row).exec(&self.db).await {
            Ok(_) => Ok(ClaimOutcome::Created),
            Err(err) if is_unique_violation(&err) => {
                if name_taken(&self.db, &lower).await? {
                    Ok(ClaimOutcome::NameTaken)
                } else {
                    Ok(ClaimOutcome::UidCollision)
                }
            }
            Err(err) => Err(err.into()),
        }
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        let lower = lower_from_name_key(name_key);
        Ok(account::Entity::find()
            .filter(account::Column::UsernameLower.eq(lower))
            .one(&self.db)
            .await?
            .map(|row| row.uid))
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        Ok(account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
            .map(row_to_account))
    }
}

impl OidcStore for SqlStore {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        Ok(
            identity::Entity::find_by_id((provider.to_owned(), sub.to_owned()))
                .one(&self.db)
                .await?
                .map(|row| row.uid),
        )
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        let lower = lower_from_name_key(new.name_key);
        if name_taken(&self.db, &lower).await? {
            return Ok(ClaimOidcOutcome::NameTaken);
        }
        if uid_taken(&self.db, new.uid).await? {
            return Ok(ClaimOidcOutcome::UidCollision);
        }
        let Some((provider, subject)) = provider_sub_from_identity_key(new.identity_key) else {
            return Ok(ClaimOidcOutcome::IdentityTaken);
        };
        if identity::Entity::find_by_id((provider.clone(), subject.clone()))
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
            site_role: Set(crate::auth::accounts::SITE_ROLE_USER.to_owned()),
            disabled: Set(false),
            created_at: Set(new.created_at.to_owned()),
        };
        let identity_row = identity::ActiveModel {
            provider: Set(provider),
            subject: Set(subject),
            uid: Set(new.uid.to_owned()),
            created_at: Set(new.created_at.to_owned()),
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
                    if name_taken(&self.db, &lower).await? {
                        Ok(ClaimOidcOutcome::NameTaken)
                    } else if uid_taken(&self.db, new.uid).await? {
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

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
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

impl AccountRepo for SqlStore {
    type Error = SqlStoreError;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        crate::auth::accounts::register_account(self, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        crate::auth::accounts::find_account_by_name(self, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountStore::load_account(self, uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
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

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        Ok(AccountStore::load_account(self, uid)
            .await?
            .map(|row| row.password_hash))
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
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

    async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), Self::Error> {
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

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(false);
        };
        let uid_owned = row.uid.clone();
        self.db
            .transaction(|txn| {
                Box::pin(async move {
                    identity::Entity::delete_many()
                        .filter(identity::Column::Uid.eq(uid_owned.clone()))
                        .exec(txn)
                        .await?;
                    account::Entity::delete_by_id(uid_owned).exec(txn).await?;
                    Ok::<_, sea_orm::DbErr>(())
                })
            })
            .await
            .map_err(|e| match e {
                sea_orm::TransactionError::Transaction(err)
                | sea_orm::TransactionError::Connection(err) => SqlStoreError::Db(err),
            })?;
        Ok(true)
    }
}

impl CliAdminStore for SqlStore {
    type Error = SqlStoreError;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        crate::auth::accounts::find_account_by_name(self, username).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(&self.db)
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.site_role = Set(role.to_owned());
        active.update(&self.db).await?;
        Ok(())
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        // Same shape as the Valkey impl: the A01 atomic claim (which always
        // writes role `user`), then the role overwrite on the fresh row.
        match crate::auth::accounts::register_account(self, username, password_hash).await? {
            RegisterOutcome::Created { uid } => {
                self.set_site_role(&uid, SITE_ROLE_ADMIN).await?;
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        super::audit_log::append_entry(&self.db, entry_json).await
    }
}
