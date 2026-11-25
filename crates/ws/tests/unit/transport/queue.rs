use bakawatch_ws::transport::queue::*;
use tokio::sync::mpsc;

#[test]
fn outbound_cap_is_64() {
    assert_eq!(OUTBOUND_QUEUE_CAP, 64);
}

#[test]
fn queue_rejects_65th_message_without_blocking() {
    let (tx, _rx) = mpsc::channel::<String>(OUTBOUND_QUEUE_CAP);
    for i in 0..OUTBOUND_QUEUE_CAP {
        tx.try_send(i.to_string()).expect("slot available");
    }
    assert!(tx.try_send("overflow".to_string()).is_err());
}

#[test]
fn duplicate_request_id_is_rejected() {
    let mut dedupe = RequestIdDedupe::default();
    assert!(dedupe.insert("abc".to_string()));
    assert!(!dedupe.insert("abc".to_string()));
    assert!(dedupe.insert("def".to_string()));
    assert_eq!(dedupe.len(), 2);
}

#[test]
fn dedupe_set_stays_bounded() {
    let mut dedupe = RequestIdDedupe::new(4);
    for i in 0..10 {
        dedupe.insert(i.to_string());
    }
    assert!(dedupe.len() <= 4);
}
