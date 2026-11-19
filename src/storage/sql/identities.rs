//! OIDC links on SQL: [`OidcLinkStore`] and [`IdentityRepo`] for [`SqlStore`].
//!
//! The `identities` rows are the link plus both index entries at once,
//! so attach/detach are single-row writes with the composite primary key
//! doing the conflict detection.

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, Set};

use super::entities::identity;
use super::{SqlStore, SqlStoreError};
use crate::auth::oidc_link::{LinkOutcome, OidcLinkStore, UnlinkOutcome};
use crate::storage::IdentityRepo;

impl OidcLinkStore for SqlStore {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        let key = (provider.to_owned(), sub.to_owned());
        match identity::Entity::find_by_id(key).one(&self.db).await? {
            Some(row) if row.uid == uid => Ok(LinkOutcome::AlreadyLinked),
            Some(_) => Ok(LinkOutcome::Conflict),
            None => {
                let row = identity::ActiveModel {
                    provider: Set(provider.to_owned()),
                    subject: Set(sub.to_owned()),
                    uid: Set(uid.to_owned()),
                    created_at: Set(crate::auth::accounts::utc_now_secs()),
                };
                match identity::Entity::insert(row).exec(&self.db).await {
                    Ok(_) => Ok(LinkOutcome::Linked),
                    Err(err) if super::is_unique_violation(&err) => {
                        // Lost a concurrent attach: re-read the winner.
                        match identity::Entity::find_by_id((provider.to_owned(), sub.to_owned()))
                            .one(&self.db)
                            .await?
                        {
                            Some(row) if row.uid == uid => Ok(LinkOutcome::AlreadyLinked),
                            Some(_) => Ok(LinkOutcome::Conflict),
                            None => Ok(LinkOutcome::Linked),
                        }
                    }
                    Err(err) => Err(err.into()),
                }
            }
        }
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        // Same scope as the Valkey index scan: this provider's rows
        // pointing at this uid (at most one, by the primary key).
        let removed = identity::Entity::delete_many()
            .filter(
                Condition::all()
                    .add(identity::Column::Provider.eq(provider))
                    .add(identity::Column::Uid.eq(uid)),
            )
            .exec(&self.db)
            .await?;
        Ok(if removed.rows_affected > 0 {
            UnlinkOutcome::Removed
        } else {
            UnlinkOutcome::NoLink
        })
    }
}

impl IdentityRepo for SqlStore {
    type Error = SqlStoreError;

    async fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        crate::auth::oidc_identity::OidcStore::lookup_identity(self, provider, sub).await
    }

    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        OidcLinkStore::link_identity(self, provider, sub, uid).await
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        OidcLinkStore::unlink_identity(self, provider, uid).await
    }

    async fn list_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        crate::auth::oidc_identity::OidcStore::load_identities(self, uid).await
    }
}
