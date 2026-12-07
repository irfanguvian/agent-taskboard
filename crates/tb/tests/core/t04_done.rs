use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r12_only_the_user_marks_done_and_it_sets_ended_at() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.post("/api/phase", json!({"pane": "p1", "phase": "final"}))
        .await;
    assert!(t.session(id).await["ended_at"].is_null());

    let (status, _) = t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    assert_eq!(status, StatusCode::OK);

    let session = t.session(id).await;
    assert_eq!(session["phase"], "done");
    assert!(session["ended_at"].is_i64());
}

#[tokio::test]
async fn r12_done_on_unknown_session_is_404() {
    let t = test_app();
    assert_eq!(
        t.post("/api/sessions/999/done", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
}
