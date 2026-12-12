use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::test_app;

fn ids(list: &Value) -> Vec<i64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn q3_reminders_are_listed_by_due_date_and_cleared_one_by_one() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let (status, first) = t
        .post(
            "/api/reminders",
            json!({"pane": "p1", "text": "push harbor", "due": "2026-12-09"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["id"], 1);
    assert_eq!(first["text"], "push harbor");
    assert_eq!(first["due"], "2026-12-09");
    assert_eq!(first["session_id"], 1);
    assert_eq!(first["session_title"], "Fix login");

    let (_, second) = t.post("/api/reminders", json!({"text": "ask team"})).await;
    assert_eq!(second["id"], 2);
    assert!(second["session_id"].is_null());
    assert!(second["due"].is_null());
    let (_, third) = t
        .post(
            "/api/reminders",
            json!({"text": "later", "due": "2026-12-10"}),
        )
        .await;
    assert_eq!(third["id"], 3);

    let (status, list) = t.get("/api/reminders").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&list), vec![1, 3, 2]);

    let (status, _) = t.post("/api/reminders/1/clear", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&t.get("/api/reminders").await.1), vec![3, 2]);
}

#[tokio::test]
async fn q3_bad_reminders_are_refused() {
    let t = test_app();
    for body in [
        json!({"text": "  "}),
        json!({"text": "x", "due": "tomorrow"}),
        json!({"text": "x", "due": "2026-13-01"}),
    ] {
        assert_eq!(
            t.post("/api/reminders", body.clone()).await.0,
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
    assert_eq!(
        t.post("/api/reminders", json!({"pane": "p-none", "text": "x"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.post("/api/reminders/9/clear", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(ids(&t.get("/api/reminders").await.1), Vec::<i64>::new());
}
