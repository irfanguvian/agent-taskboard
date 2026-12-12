use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app};

fn rows_left(t: &TestApp, table: &str, ids: &[i64]) -> i64 {
    let connection = rusqlite::Connection::open(t.dir.path().join("tb.db")).unwrap();
    let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    connection
        .query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE session_id IN ({list})"),
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn history_ids(history: &Value) -> Vec<i64> {
    history
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect()
}

async fn three_done_and_one_queued(t: &TestApp) -> std::path::PathBuf {
    let page = t.dir.path().join("verdict.html");
    std::fs::write(&page, "LIVE").unwrap();
    for (title, pane) in [("One", "p1"), ("Two", "p2"), ("Three", "p3")] {
        t.started_session(title, "/work/repos/shop").await;
        t.hook(
            pane,
            json!({"hook_event_name": "SessionStart", "session_id": format!("claude-{pane}")}),
        )
        .await;
    }
    let (status, _) = t
        .post(
            "/api/phase",
            json!({"pane": "p1", "phase": "final", "page": page.display().to_string()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t
        .post(
            "/api/reminders",
            json!({"text": "Push three", "pane": "p3"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    for id in 1..=3 {
        let (status, body) = t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    t.new_session("Four", "/work/repos/shop").await;
    let saved = t.session(1).await["pages"][0]["id"].as_i64().unwrap();
    t.dir.path().join("pages").join(format!("{saved}.html"))
}

#[tokio::test]
async fn f1_delete_removes_done_sessions_their_rows_and_saved_page_files() {
    let t = test_app();
    let saved_file = three_done_and_one_queued(&t).await;
    assert!(
        saved_file.exists(),
        "page of session 1 was not saved at Done"
    );

    let (status, body) = t.post("/api/history/delete", json!({"ids": [1, 2]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"deleted": [1, 2]}));
    assert_eq!(history_ids(&t.get("/api/history").await.1), vec![3]);
    assert_eq!(t.get("/api/sessions/1").await.0, StatusCode::NOT_FOUND);
    assert!(
        !saved_file.exists(),
        "saved page file of session 1 is still on disk"
    );
    for table in ["events", "claude_ids", "pages", "updates"] {
        assert_eq!(rows_left(&t, table, &[1, 2]), 0, "rows left in {table}");
    }
}

#[tokio::test]
async fn f1_delete_is_all_or_nothing() {
    let t = test_app();
    three_done_and_one_queued(&t).await;

    let (status, body) = t.post("/api/history/delete", json!({"ids": [3, 4]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "session 4 is not done");
    assert_eq!(history_ids(&t.get("/api/history").await.1), vec![3, 2, 1]);

    let (status, _) = t.post("/api/history/delete", json!({"ids": [3, 99]})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(history_ids(&t.get("/api/history").await.1), vec![3, 2, 1]);

    let (status, body) = t.post("/api/history/delete", json!({"ids": []})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "ids is empty");

    let many: Vec<i64> = (1..=501).collect();
    let (status, body) = t.post("/api/history/delete", json!({"ids": many})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "at most 500 ids");
    assert_eq!(history_ids(&t.get("/api/history").await.1), vec![3, 2, 1]);
}

#[tokio::test]
async fn f1_delete_keeps_a_linked_reminder_and_can_delete_a_done_first_mate() {
    let t = test_app();
    three_done_and_one_queued(&t).await;

    let (status, _) = t.post("/api/history/delete", json!({"ids": [3]})).await;
    assert_eq!(status, StatusCode::OK);
    let reminders = t.get("/api/reminders").await.1;
    assert_eq!(reminders.as_array().unwrap().len(), 1);
    assert_eq!(reminders[0]["text"], "Push three");
    assert_eq!(reminders[0]["session_id"], Value::Null);

    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let mate_id = mate["id"].as_i64().unwrap();
    let pane = t.session(mate_id).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, _) = t
        .post(
            "/api/updates",
            json!({"pane": pane, "text": "all parts final"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    t.post(&format!("/api/sessions/{mate_id}/done"), json!({}))
        .await;
    let (status, body) = t
        .post("/api/history/delete", json!({"ids": [mate_id]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.get("/api/firstmate").await.1["updates"], json!([]));
}
