use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

use crate::common::test_app;

#[tokio::test]
async fn r3_events_stream_tells_the_board_when_sessions_change() {
    let t = test_app();
    let response = t
        .app
        .router()
        .oneshot(
            Request::builder()
                .uri("/api/events")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let mut body = response.into_body();

    let (status, _) = t
        .post(
            "/api/sessions",
            json!({"title": "Fix login", "repo": "/work/repos/shop"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while !seen.contains("event: changed") {
        match tokio::time::timeout_at(deadline, body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    seen.push_str(&String::from_utf8_lossy(data));
                }
            }
            _ => break,
        }
    }
    assert!(seen.contains("event: changed"), "stream: {seen}");
}

#[tokio::test]
async fn r10_board_page_is_served_from_the_binary_and_api_misses_stay_json() {
    let t = test_app();
    let (status, body) = t.raw("GET", "/", None).await;
    assert_eq!(status, StatusCode::OK);
    let html = String::from_utf8_lossy(&body);
    assert!(html.contains("<div id=\"root\">"), "index: {html}");

    let (status, _) = t.get("/api/nothing-here").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
