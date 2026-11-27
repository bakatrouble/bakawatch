//! The problem body the builders emit must match the schema DTO.

use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};

use bakawatch_api::routes::transport::problem::{problem_response, problem_response_with_members};
use bakawatch_schema::http::system::*;

async fn body_of(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body reads");
    serde_json::from_slice(&bytes).expect("body is JSON")
}

#[tokio::test]
async fn problem_body_matches_the_builder() {
    let served = body_of(problem_response(
        StatusCode::NOT_FOUND,
        "room_not_found",
        Some("no such room"),
    ))
    .await;
    let typed = serde_json::to_value(ProblemBody {
        ty: "bakawatch:problem:room_not_found".to_owned(),
        title: "Not Found".to_owned(),
        status: 404,
        detail: Some("no such room".to_owned()),
        error: "room_not_found".to_owned(),
        rooms: None,
    })
    .expect("typed problem serializes");
    assert_eq!(served, typed);
    assert_eq!(
        served,
        json!({
            "type": "bakawatch:problem:room_not_found",
            "title": "Not Found",
            "status": 404,
            "detail": "no such room",
            "error": "room_not_found",
        })
    );
}

#[tokio::test]
async fn owned_rooms_problem_matches_the_builder() {
    let served = body_of(problem_response_with_members(
        StatusCode::BAD_REQUEST,
        "owned_rooms",
        Some("delete or transfer owned rooms first"),
        &[("rooms", json!(["b", "a"]))],
        &HeaderMap::new(),
    ))
    .await;
    let typed = serde_json::to_value(ProblemBody {
        ty: "bakawatch:problem:owned_rooms".to_owned(),
        title: "Bad Request".to_owned(),
        status: 400,
        detail: Some("delete or transfer owned rooms first".to_owned()),
        error: "owned_rooms".to_owned(),
        rooms: Some(["b".to_owned(), "a".to_owned()].into()),
    })
    .expect("typed problem serializes");
    assert_eq!(served, typed);
    assert_eq!(served["rooms"], json!(["b", "a"]));
}
