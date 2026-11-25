use super::*;

// --- validation ---

#[test]
#[allow(
    clippy::cast_sign_loss,
    reason = "heights 100..109 are positive; `as` cannot wrap."
)]
fn publish_rejects_bad_count() {
    let no_variants = publish_payload(PARENT, 120.0, &[]);
    assert_eq!(
        decode_publish(&no_variants).unwrap_err().0,
        "bad_variant_count"
    );
    let nine: Vec<Value> = (0..9)
        .map(|i| variant(&format!("v{i}"), 100 + i as u32, 1_000_000, 1_000_000))
        .collect();
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 120.0, &nine))
            .unwrap_err()
            .0,
        "bad_variant_count"
    );
}

#[test]
fn publish_rejects_duplicates() {
    let dup_height = publish_payload(
        PARENT,
        120.0,
        &[
            variant("a", 720, 1_000_000, 5_000_000),
            variant("b", 720, 2_000_000, 6_000_000),
        ],
    );
    assert_eq!(
        decode_publish(&dup_height).unwrap_err().0,
        "duplicate_height"
    );
    let dup_id = publish_payload(
        PARENT,
        120.0,
        &[
            variant("a", 720, 1_000_000, 5_000_000),
            variant("a", 480, 2_000_000, 6_000_000),
        ],
    );
    assert_eq!(
        decode_publish(&dup_id).unwrap_err().0,
        "duplicate_variant_id"
    );
}

#[test]
fn publish_rejects_bad_bounds() {
    let base = || variant("a", 720, 1_000_000, 5_000_000);
    let mut over_bw = base();
    over_bw["bandwidth"] = json!(200_000_001u64);
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 120.0, &[over_bw]))
            .unwrap_err()
            .0,
        "bad_bandwidth"
    );
    let mut zero_size = base();
    zero_size["sizeBytes"] = json!(0u64);
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 120.0, &[zero_size]))
            .unwrap_err()
            .0,
        "bad_size"
    );
    let mut long_label = base();
    long_label["label"] = json!("x".repeat(65));
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 120.0, &[long_label]))
            .unwrap_err()
            .0,
        "bad_label"
    );
    let mut bad_height = base();
    bad_height["height"] = json!(0u64);
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 120.0, &[bad_height]))
            .unwrap_err()
            .0,
        "bad_height"
    );
    assert_eq!(
        decode_publish(&publish_payload(PARENT, 0.0, &[base()]))
            .unwrap_err()
            .0,
        "bad_duration"
    );
    let mut no_parent = publish_payload(PARENT, 120.0, &[base()]);
    no_parent
        .as_object_mut()
        .unwrap()
        .remove("parentLocalMediaId");
    // A missing parent never reaches the bound checks: the struct decode
    // rejects the shape, and the transport nacks `invalid_payload` either
    // way (the earlier `bad_parent` code was also mapped to `invalid_payload`).
    let missing: Result<bakawatch_schema::ws::AbrPublishMessage, _> =
        serde_json::from_value(no_parent);
    assert!(missing.is_err(), "missing parent is a shape violation");
}

#[test]
fn publish_accepts_valid_and_applies_to_meta() {
    let payload = publish_payload(PARENT, 120.0, &[variant("a", 720, 1_000_000, 5_000_000)]);
    let publish = decode_publish(&payload).unwrap();
    assert_eq!(publish.parent_id, PARENT);
    assert_eq!(publish.variants.len(), 1);
    let mut meta = LocalMediaMeta {
        id: PARENT.to_owned(),
        room_id: ROOM.to_owned(),
        owner_user_id: OWNER.to_owned(),
        name: String::new(),
        size_bytes: None,
        content_type: None,
        ready: true,
        abr: None,
    };
    apply_abr_to_meta(&mut meta, &publish);
    let abr = meta.abr.unwrap();
    assert_eq!(abr.status, "ready");
    assert_eq!(abr.duration_sec, 120.0);
    assert_eq!(abr.variants.len(), 1);
}
