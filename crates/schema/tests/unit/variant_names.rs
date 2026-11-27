//! `as_str` of the serde-named enums is the spelling serde writes.

use bakawatch_schema::room::SiteRole;
use bakawatch_schema::room::SponsorCategory;
use bakawatch_schema::room::action_detail::TransferReason;
use bakawatch_schema::shared::playlist::command::AdvanceReason;
use serde::Serialize;
use serde_json::json;

fn assert_matches_serde<T: Serialize + Copy>(values: &[T], as_str: impl Fn(T) -> &'static str) {
    for &value in values {
        assert_eq!(
            serde_json::to_value(value).expect("serializes"),
            json!(as_str(value)),
        );
    }
}

#[test]
fn transfer_reason_as_str_is_the_serde_name() {
    assert_matches_serde(
        &[
            TransferReason::Prune,
            TransferReason::Cleanup,
            TransferReason::JoinMissing,
        ],
        TransferReason::as_str,
    );
}

#[test]
fn site_role_as_str_is_the_serde_name() {
    assert_matches_serde(&[SiteRole::User, SiteRole::Admin], SiteRole::as_str);
}

#[test]
fn sponsor_category_as_str_is_the_serde_name() {
    assert_matches_serde(&SponsorCategory::ALL, SponsorCategory::as_str);
}

#[test]
fn advance_reason_as_str_is_the_serde_name() {
    assert_matches_serde(
        &[AdvanceReason::Skip, AdvanceReason::Ended],
        AdvanceReason::as_str,
    );
}
