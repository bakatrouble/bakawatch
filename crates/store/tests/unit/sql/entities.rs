//! The domain enums as entity columns: the stored text of each value.

use bakawatch_schema::room::{
    ItemSourceKind, OwnerKind, Role, SPONSOR_CATEGORIES, SiteRole, SponsorActionType,
    SponsorCategory,
};
use sea_orm::{ActiveEnum, Iterable};

/// The SponsorBlock categories of the entity enum are the resolver's list, in
/// the same order, so the stored text and `SPONSOR_CATEGORIES` cannot drift.
#[test]
fn sponsor_categories_match_the_schema_vocabulary() {
    let stored: Vec<String> = <SponsorCategory as Iterable>::iter()
        .map(|category| category.to_value())
        .collect();
    assert_eq!(stored, SPONSOR_CATEGORIES.to_vec());
    let named: Vec<&str> = SponsorCategory::ALL
        .into_iter()
        .map(SponsorCategory::as_str)
        .collect();
    assert_eq!(named, SPONSOR_CATEGORIES.to_vec());
}

/// Every enum stores the text the previous code wrote, never a variant name.
#[test]
fn enum_string_values_are_the_stored_text() {
    assert_eq!(OwnerKind::User.to_value(), "user");
    assert_eq!(OwnerKind::Anonymous.to_value(), "anonymous");
    assert_eq!(Role::Owner.to_value(), "owner");
    assert_eq!(Role::Moderator.to_value(), "moderator");
    assert_eq!(Role::Guest.to_value(), "guest");
    assert_eq!(SiteRole::User.to_value(), "user");
    assert_eq!(SiteRole::Admin.to_value(), "admin");
    assert_eq!(ItemSourceKind::RemoteUrl.to_value(), "remote_url");
    assert_eq!(ItemSourceKind::LocalFile.to_value(), "local_file");
    assert_eq!(SponsorActionType::Skip.to_value(), "skip");
    assert_eq!(SponsorCategory::MusicOfftopic.to_value(), "music_offtopic");
}

/// Parsing rejects a value outside the set (the row then fails to decode).
#[test]
fn unknown_text_does_not_parse() {
    assert!(SponsorCategory::try_from_value(&"poi_highlight".to_owned()).is_err());
    assert!(ItemSourceKind::try_from_value(&"url".to_owned()).is_err());
    assert!(SiteRole::try_from_value(&"superuser".to_owned()).is_err());
}
