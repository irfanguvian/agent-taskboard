use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app_with};

async fn resting_lead(workers: usize, start_failure: Option<&str>) -> TestApp {
    let t = test_app_with(|config| config.max_running = 6);
    t.post(
        "/api/sessions",
        json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
    )
    .await;
    t.app.tick().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "go"}),
    )
    .await;
    let parts: Vec<Value> = (0..workers)
        .map(|n| json!({"title": format!("W{n}"), "scope": format!("{n}/"), "goal": "a", "done_check": "true"}))
        .collect();
    t.post(
        "/api/jobs",
        json!({"title": "J", "repo": "/work/repos/shop", "pane": "p1", "parts": parts}),
    )
    .await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "x"}),
    )
    .await;
    assert_eq!(t.session(1).await["waiting"], false);
    *t.herdr.fail_start_once.lock().unwrap() = start_failure.map(str::to_string);
    t.app.tick().await;
    t
}

#[tokio::test]
async fn e1_quiet_ends_once_when_the_last_worker_is_done_or_stopped() {
    let t = resting_lead(2, None).await;
    t.post("/api/sessions/2/done", json!({})).await;
    assert_eq!(t.notify_count(), 0);
    t.post("/api/sessions/3/stop", json!({})).await;
    assert_eq!(t.session(1).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn e2_a_worker_that_cannot_start_wakes_its_resting_lead() {
    let t = resting_lead(1, Some("no room")).await;
    assert!(!t.session(2).await["error"].is_null());
    assert_eq!(t.session(1).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn e3_a_resting_lead_blocked_in_its_pane_needs_you() {
    let t = resting_lead(1, None).await;
    let name = t.session(1).await["agent_name"]
        .as_str()
        .unwrap()
        .to_string();
    t.herdr.set_agent(&name, "p1", AgentState::Blocked);
    t.app.poll().await;
    let lead = t.session(1).await;
    assert_eq!(lead["waiting"], true);
    assert_eq!(lead["waiting_source"], "herdr");
    assert_eq!(t.notify_count(), 1);
}

fn private_pages_app() -> TestApp {
    test_app_with(|config| {
        config.lavish_state = config.data_dir.join("lavish-state.json");
        config.home_dir = config.data_dir.clone();
    })
}

fn private_page(t: &TestApp) -> PathBuf {
    let page = t.dir.path().join("Documents/plan.html");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "<title>Plan</title>LIVE").unwrap();
    page
}

#[tokio::test]
async fn e4_a_page_under_documents_opens_on_a_click_but_its_listing_never_reads_it() {
    let t = private_pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let page = private_page(&t);
    t.post(
        "/api/waiting",
        json!({"pane": "p1", "on": true, "page": page}),
    )
    .await;
    assert_eq!(t.get("/api/pages").await.1[0]["title"], "plan.html");
    let (status, body) = t.raw("GET", "/api/pages/1", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"<title>Plan</title>LIVE");
}

#[tokio::test]
async fn e5_a_deleted_page_comes_back_only_when_its_file_is_newer() {
    let t = private_pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let page = private_page(&t);
    let lavish_session = "0123456789abcdef";
    std::fs::write(
        t.dir.path().join("lavish-state.json"),
        json!({"sessions": {lavish_session: {"key": lavish_session, "file": page, "status": "ended"}}}).to_string(),
    )
    .unwrap();
    t.post(
        "/api/waiting",
        json!({"pane": "p1", "on": true, "page": page}),
    )
    .await;
    t.post("/api/sessions/1/done", json!({})).await;
    t.post("/api/history/delete", json!({"ids": [1]})).await;
    t.app.copy_lavish_pages().await;
    assert_eq!(t.get("/api/pages").await.1, json!([]));

    std::fs::File::open(&page)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    t.app.copy_lavish_pages().await;
    assert_eq!(
        t.get("/api/pages").await.1[0]["id"],
        format!("l{lavish_session}")
    );
}
