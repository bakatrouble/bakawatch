use bakawatch_store::repos::rooms::*;

#[test]
fn random_slug_charset() {
    for _ in 0..500 {
        let slug = generate_random_slug();
        assert!(is_valid_slug(&slug), "{slug:?} must match [a-z0-9_-]");
        assert_eq!(slug.to_lowercase(), slug, "{slug:?} must be lowercase");
        assert!(looks_like_random_slug(&slug), "{slug:?} must look random");
    }
    // Custom slugs fail the shape check (membership, not dash count).
    for custom in [
        "my-room",
        "a-b-c",
        "my-cool-room",
        "UPPER-X-Y",
        "x-y",
        "a-b-c-d",
    ] {
        assert!(!looks_like_random_slug(custom), "{custom:?} is custom");
    }
}
