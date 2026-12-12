use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app_with};

async fn lead_with_two_workers() -> TestApp {
    let t = test_app_with(|config| config.max_running = 6);
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "V2.3 tickets", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    t.app.tick().await;
    let (status, body) = t
        .post(
            "/api/jobs",
            json!({"title": "V2.3", "repo": "/work/repos/shop", "pane": "p1", "parts": [
                {"title": "Entries", "scope": "a/", "goal": "a", "done_check": "true"},
                {"title": "My Child", "scope": "b/", "goal": "b", "done_check": "true"}
            ]}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    t.app.tick().await;
    t
}

async fn rest(t: &TestApp) {
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;
}

async fn phase(t: &TestApp, pane: &str, phase: &str) {
    let (status, body) = t
        .post("/api/phase", json!({"pane": pane, "phase": phase}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn waiting_everywhere(t: &TestApp) -> (Value, Value, Value) {
    let groups = t.get("/api/groups").await.1;
    (
        t.session(1).await["waiting"].clone(),
        t.status().await["waiting"].clone(),
        groups[0]["waiting"].clone(),
    )
}

#[tokio::test]
async fn n1_a_resting_lead_is_quiet_until_its_last_worker_is_final() {
    let t = lead_with_two_workers().await;
    rest(&t).await;
    assert_eq!(
        waiting_everywhere(&t).await,
        (json!(false), json!(0), json!(0))
    );
    assert_eq!(t.session(1).await["waiting_since"], Value::Null);
    assert_eq!(t.notify_count(), 0);

    phase(&t, "p2", "final").await;
    assert_eq!(t.session(1).await["waiting"], false);
    phase(&t, "p3", "final").await;
    assert_eq!(
        waiting_everywhere(&t).await,
        (json!(true), json!(1), json!(1))
    );
    assert_eq!(t.notify_count(), 1);
    phase(&t, "p3", "final").await;
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn n1_a_lead_that_opens_a_page_still_needs_you() {
    let t = lead_with_two_workers().await;
    let now = 1_000_500;
    t.set_now(now);
    let (status, _) = t
        .post("/api/waiting", json!({"pane": "p1", "on": true}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(1).await["waiting"], true);
    assert_eq!(t.session(1).await["waiting_since"], now);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn n1_a_lead_whose_workers_are_stopped_needs_you() {
    let t = lead_with_two_workers().await;
    for id in [2, 3] {
        t.post(&format!("/api/sessions/{id}/stop"), json!({})).await;
    }
    rest(&t).await;
    assert_eq!(t.session(1).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);
}
