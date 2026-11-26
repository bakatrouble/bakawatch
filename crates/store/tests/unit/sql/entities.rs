//! The entity enums and the values they store.

use bakawatch_store::sql::entities::enums::{
    OwnerKindDb, RoleDb, SiteRoleDb, SourceKindDb, SponsorActionDb, SponsorCategoryDb,
};
use sea_orm::ActiveEnum;
use sea_orm::Iterable;

/// The SponsorBlock categories of the entity enum are the resolver's list, in
/// the same order, so the stored text and `SPONSOR_CATEGORIES` cannot drift.
#[test]
fn sponsor_categories_match_the_schema_vocabulary() {
    let stored: Vec<String> = <SponsorCategoryDb as Iterable>::iter()
        .map(|category| category.to_value())
        .collect();
    assert_eq!(stored, bakawatch_schema::room::SPONSOR_CATEGORIES.to_vec());
}

/// Every enum stores the text the previous code wrote, never a variant name.
#[test]
fn enum_string_values_are_the_stored_text() {
    assert_eq!(OwnerKindDb::User.to_value(), "user");
    assert_eq!(OwnerKindDb::Anonymous.to_value(), "anonymous");
    assert_eq!(RoleDb::Owner.to_value(), "owner");
    assert_eq!(RoleDb::Moderator.to_value(), "moderator");
    assert_eq!(RoleDb::Guest.to_value(), "guest");
    assert_eq!(SiteRoleDb::User.to_value(), "user");
    assert_eq!(SiteRoleDb::Admin.to_value(), "admin");
    assert_eq!(SourceKindDb::RemoteUrl.to_value(), "remote_url");
    assert_eq!(SourceKindDb::LocalFile.to_value(), "local_file");
    assert_eq!(SponsorActionDb::Skip.to_value(), "skip");
}

/// Parsing rejects a value outside the set (the row then fails to decode).
#[test]
fn unknown_text_does_not_parse() {
    assert!(SponsorCategoryDb::try_from("poi_highlight").is_err());
    assert!(SourceKindDb::try_from("url").is_err());
}
