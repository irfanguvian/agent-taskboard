use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn f2_done_saves_a_live_page_at_once() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    let page_text = page.display().to_string();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "planning", "page": page_text}),
    )
    .await;

    let (status, _) = t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t.lavish.0.lock().unwrap().clone(),
        vec![format!("export {page_text}"), format!("end {page_text}")]
    );
    let pages = t.session(1).await["pages"].clone();
    assert_eq!(pages[0]["state"], "saved");
    let page_id = pages[0]["id"].as_i64().unwrap();
    let (status, body) = t.raw("GET", &format!("/api/pages/{page_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"SAVED");
}

#[tokio::test]
async fn f2_done_still_works_when_the_export_fails() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "planning", "page": page.display().to_string()}),
    )
    .await;
    t.lavish.1.store(true, Ordering::SeqCst);

    let (status, body) = t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = t.session(1).await;
    assert_eq!(session["phase"], "done");
    assert_eq!(session["pages"][0]["state"], "live");
}

#[tokio::test]
async fn f3_the_page_sent_with_phase_final_is_the_verdict() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let plan = t.dir.path().join("plan.html");
    let verdict = t.dir.path().join("verdict.html");
    std::fs::write(&plan, "PLAN").unwrap();
    std::fs::write(&verdict, "VERDICT").unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "planning", "page": plan.display().to_string()}),
    )
    .await;
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "final", "page": verdict.display().to_string()}),
    )
    .await;
    let pages = t.session(1).await["pages"].clone();
    assert_eq!(pages[0]["path"], plan.display().to_string());
    assert_eq!(pages[0]["verdict"], false);
    assert_eq!(pages[1]["path"], verdict.display().to_string());
    assert_eq!(pages[1]["verdict"], true);

    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "final", "page": plan.display().to_string()}),
    )
    .await;
    assert_eq!(t.session(1).await["pages"][0]["verdict"], true);
}
