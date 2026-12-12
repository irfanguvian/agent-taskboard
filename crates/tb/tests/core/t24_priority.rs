use axum::http::StatusCode;
use serde_json::json;

use crate::common::{TestApp, test_app_with};

async fn three_queued() -> TestApp {
    let t = test_app_with(|config| config.max_running = 1);
    t.set_free(20);
    t.new_session("One", "/work/repos/shop").await;
    t.new_session("Two", "/work/repos/shop").await;
    t.new_session("Three", "/work/repos/api").await;
    t.app.tick().await;
    assert!(t.herdr.starts().is_empty());
    t
}

async fn start_order(t: &TestApp) -> Vec<String> {
    t.set_free(40);
    for _ in 0..3 {
        t.app.tick().await;
        let started = t.herdr.starts();
        let last = started
            .last()
            .unwrap()
            .trim_start_matches("tb-")
            .to_string();
        t.post(&format!("/api/sessions/{last}/done"), json!({}))
            .await;
    }
    t.herdr.starts()
}

fn names(ids: &[i64]) -> Vec<String> {
    ids.iter().map(|id| format!("tb-{id}")).collect()
}

#[tokio::test]
async fn priority_none_keeps_age_order() {
    let t = three_queued().await;
    assert_eq!(start_order(&t).await, names(&[1, 2, 3]));
}

#[tokio::test]
async fn priority_top_moves_a_session_first() {
    let t = three_queued().await;
    let (status, _) = t
        .post("/api/sessions/3/priority", json!({"to": "top"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(start_order(&t).await, names(&[3, 1, 2]));
}

#[tokio::test]
async fn priority_up_and_down_shift_by_one() {
    let t = three_queued().await;
    t.post("/api/sessions/3/priority", json!({"to": "top"}))
        .await;
    t.post("/api/sessions/2/priority", json!({"to": "up"}))
        .await;
    assert_eq!(t.session(3).await["priority"], 1);
    assert_eq!(t.session(2).await["priority"], 1);
    assert_eq!(t.session(1).await["priority"], 0);
    t.post("/api/sessions/1/priority", json!({"to": "down"}))
        .await;
    assert_eq!(t.session(1).await["priority"], -1);
    assert_eq!(start_order(&t).await, names(&[2, 3, 1]));
}

#[tokio::test]
async fn priority_of_a_whole_group_and_errors() {
    let t = three_queued().await;
    let group = t.session(3).await["group_id"].as_i64().unwrap();
    assert_eq!(
        t.post("/api/sessions/1/priority", json!({"to": "middle"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post("/api/sessions/99/priority", json!({"to": "top"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, _) = t
        .post(
            &format!("/api/groups/{group}/priority"),
            json!({"to": "top"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(start_order(&t).await, names(&[3, 1, 2]));
}
