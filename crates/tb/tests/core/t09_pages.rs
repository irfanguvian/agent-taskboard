use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r13_idle_page_is_exported_ended_and_then_served_from_the_saved_copy() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    let page_text = page.display().to_string();

    let (status, _) = t
        .post(
            "/api/phase",
            json!({"pane": "p1", "phase": "planning", "page": page_text}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let pages = t.session(id).await["pages"].clone();
    assert_eq!(pages.as_array().unwrap().len(), 1);
    assert_eq!(pages[0]["path"], page_text);
    assert_eq!(pages[0]["state"], "live");
    let page_id = pages[0]["id"].as_i64().unwrap();
    assert_eq!(
        t.raw("GET", &format!("/api/pages/{page_id}"), None).await.1,
        b"LIVE"
    );

    t.advance(10 * 60);
    t.app.sweep_pages().await;
    assert!(t.lavish.0.lock().unwrap().is_empty());

    t.advance(21 * 60);
    t.app.sweep_pages().await;
    assert_eq!(
        t.lavish.0.lock().unwrap().clone(),
        vec![format!("export {page_text}"), format!("end {page_text}")]
    );
    assert_eq!(t.session(id).await["pages"][0]["state"], "saved");
    let (status, body) = t.raw("GET", &format!("/api/pages/{page_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"SAVED");

    t.advance(60 * 60);
    t.app.sweep_pages().await;
    assert_eq!(t.lavish.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn r13_page_named_again_restarts_its_idle_clock_and_unknown_page_is_404() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("verdict.html");
    std::fs::write(&page, "LIVE").unwrap();
    let page_text = page.display().to_string();

    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "final", "page": page_text}),
    )
    .await;
    t.advance(25 * 60);
    t.post(
        "/api/waiting",
        json!({"pane": "p1", "on": true, "page": page_text}),
    )
    .await;
    t.advance(25 * 60);
    t.app.sweep_pages().await;
    assert!(t.lavish.0.lock().unwrap().is_empty());

    assert_eq!(
        t.raw("GET", "/api/pages/999", None).await.0,
        StatusCode::NOT_FOUND
    );
}
