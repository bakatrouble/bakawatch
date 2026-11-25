use bakawatch_auth::local::*;

#[test]
fn username_rule_table() {
    // (input, expected)
    let cases: &[(String, Result<(), UsernameError>)] = &[
        ("ab".to_owned(), Err(UsernameError::TooShort)),
        (String::new(), Err(UsernameError::TooShort)),
        ("abc".to_owned(), Ok(())),
        ("alice_99.-x".to_owned(), Ok(())),
        ("ABC-_.9".to_owned(), Ok(())),
        ("a-b_c.d9".to_owned(), Ok(())),
        ("with space".to_owned(), Err(UsernameError::InvalidChars)),
        ("semi;colon".to_owned(), Err(UsernameError::InvalidChars)),
        ("slash/x".to_owned(), Err(UsernameError::InvalidChars)),
        ("at@x".to_owned(), Err(UsernameError::InvalidChars)),
        ("ünïcode".to_owned(), Err(UsernameError::InvalidChars)),
        ("a".repeat(32), Ok(())),
        ("a".repeat(33), Err(UsernameError::TooLong)),
    ];
    for (input, expected) in cases {
        assert_eq!(&validate_username(input), expected, "input: {input:?}");
    }
}

#[test]
fn password_floor_from_config() {
    assert_eq!(effective_password_min(12), 12);
    assert_eq!(effective_password_min(20), 20);
    assert_eq!(effective_password_min(8), 8);
    assert_eq!(effective_password_min(7), 8, "floor 8 applies");
    assert_eq!(effective_password_min(0), 8, "floor 8 applies");
}

#[test]
fn hash_then_verify_roundtrip() {
    let hash = hash_password("correct horse battery staple").unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(verify_password("correct horse battery staple", &hash));
    assert!(!verify_password("wrong password", &hash));
}

#[test]
fn malformed_hash_verifies_false() {
    assert!(!verify_password("secret", "not-a-phc-string"));
    assert!(!verify_password("secret", ""));
}
