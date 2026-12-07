use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r3_session_reports_its_phase_by_pane() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    let (status, _) = t
        .post("/api/phase", json!({"pane": "p1", "phase": "working"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(id).await["phase"], "working");

    let (status, _) = t
        .post("/api/phase", json!({"pane": "p1", "phase": "reviewing"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(id).await["phase"], "reviewing");
}

#[tokio::test]
async fn r3_unknown_pane_is_404_and_done_or_unknown_phase_is_400() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    assert_eq!(
        t.post("/api/phase", json!({"pane": "p-none", "phase": "working"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.post("/api/phase", json!({"pane": "p1", "phase": "done"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post("/api/phase", json!({"pane": "p1", "phase": "banana"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(t.session(id).await["phase"], "planning");
}
