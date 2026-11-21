//! Typed decode tests for the six room-security commands: each valid
//! envelope decodes, and each invalid shape nacks `invalid_payload` — the
//! same code the earlier field reads produced.

use serde_json::json;

use super::decode_security_command;

fn envelope(msg_type: &str, fields: serde_json::Value) -> serde_json::Value {
    let mut envelope = fields;
    envelope.as_object_mut().expect("fields object").insert(
        "type".to_owned(),
        serde_json::Value::String(msg_type.to_owned()),
    );
    envelope
}

#[test]
fn security_decode_accepts_valid_and_rejects_bad_shapes() {
    // One valid envelope per command.
    for (msg_type, fields) in [
        ("room:password:set", json!({"password": "s3cret"})),
        ("room:password:clear", json!({})),
        ("room:default-role:set", json!({"role": "moderator"})),
        ("room:youtube-iframe:set", json!({"enabled": true})),
        ("room:youtube-iframe:set", json!({})),
        ("room:display-name:set", json!({"displayName": "Lounge"})),
        ("room:display-name:set", json!({})),
        (
            "participant:role:update",
            json!({"userId": "guest-1", "role": "moderator"}),
        ),
    ] {
        decode_security_command(msg_type, &envelope(msg_type, fields.clone()))
            .unwrap_or_else(|_| panic!("valid {msg_type} decodes: {fields}"));
    }
    // Each invalid shape nacks `invalid_payload`.
    for (msg_type, fields) in [
        ("room:password:set", json!({})),
        ("room:password:set", json!({"password": 42})),
        ("room:default-role:set", json!({})),
        ("room:default-role:set", json!({"role": "superadmin"})),
        ("room:youtube-iframe:set", json!({"enabled": "yes"})),
        ("room:display-name:set", json!({"displayName": 42})),
        (
            "participant:role:update",
            json!({"userId": "guest-1", "role": "superadmin"}),
        ),
        (
            "participant:role:update",
            json!({"userId": 42, "role": "moderator"}),
        ),
        (
            "participant:role:update",
            json!({"userId": "guest-1", "role": 42}),
        ),
    ] {
        assert_eq!(
            decode_security_command(msg_type, &envelope(msg_type, fields.clone())).unwrap_err(),
            "invalid_payload",
            "reject {msg_type} {fields}"
        );
    }
}
