use bakawatch_store::repos::leases::*;

#[test]
fn pending_member_round_trip() {
    assert_eq!(encode_pending_member("r1", "i9"), "r1\ti9");
    assert_eq!(
        parse_pending_member("r1\ti9"),
        Some(("r1".to_owned(), "i9".to_owned()))
    );
    // Malformed members are dropped by the reclaim pass.
    for bad in ["no-tab", "\ti", "r\t", "", "\t"] {
        assert_eq!(parse_pending_member(bad), None, "member={bad:?}");
    }
    // Extra tabs stay in the item half (first tab splits).
    assert_eq!(
        parse_pending_member("r\ti\tx"),
        Some(("r".to_owned(), "i\tx".to_owned()))
    );
}
