use axum::http::StatusCode;
use serde_json::json;

use crate::common::{TestApp, test_app_with};

fn roomy_app() -> TestApp {
    test_app_with(|config| config.max_running = 6)
}

async fn orchestrator_with_workers(t: &TestApp) -> (i64, Vec<i64>) {
    let lead = t
        .post(
            "/api/sessions",
            json!({"title": "CSV export", "repo": "/work/repos/shop", "prompt": "Do it", "orchestrator": true}),
        )
        .await
        .1["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    let pane = t.session(lead).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let job = t
        .post(
            "/api/jobs",
            json!({"title": "Export", "repo": "/work/repos/shop", "pane": pane, "parts": [
                {"title": "Export API", "scope": "api/", "goal": "csv endpoint", "done_check": "cargo test"},
                {"title": "Export UI", "scope": "ui/", "goal": "csv button", "done_check": "npm test"}
            ]}),
        )
        .await
        .1;
    let workers = job["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    t.app.tick().await;
    (lead, workers)
}

#[tokio::test]
async fn r2_first_mate_updates_leave_out_orchestrator_notes() {
    let t = roomy_app();
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let mate_pane = t.session(mate["id"].as_i64().unwrap()).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    t.post(
        "/api/updates",
        json!({"pane": mate_pane, "text": "mate note"}),
    )
    .await;
    let (lead, _) = orchestrator_with_workers(&t).await;
    let lead_pane = t.session(lead).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, _) = t
        .post(
            "/api/updates",
            json!({"pane": lead_pane, "text": "orchestrator note"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (_, view) = t.get("/api/firstmate").await;
    let texts: Vec<&str> = view["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|update| update["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, vec!["mate note"]);
}

#[tokio::test]
async fn r3_stop_all_from_a_worker_pane_is_refused_and_stops_nothing() {
    let t = roomy_app();
    let (lead, workers) = orchestrator_with_workers(&t).await;
    let plain = t.new_session("Plain", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    let worker_pane = t.session(workers[0]).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();

    for path in ["/api/stop-all", "/api/resume-all"] {
        let (status, body) = t.post(path, json!({"pane": worker_pane})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
    }
    for id in [lead, workers[0], workers[1], plain] {
        assert_eq!(t.session(id).await["stopped"], false, "session {id}");
    }
}

#[tokio::test]
async fn r4_a_new_session_reusing_a_deleted_orchestrator_id_has_no_workers() {
    let t = roomy_app();
    for title in ["Old part A", "Old part B", "Old lead"] {
        t.new_session(title, "/work/repos/shop").await;
    }
    let connection = rusqlite::Connection::open(t.dir.path().join("tb.db")).unwrap();
    connection
        .execute("UPDATE sessions SET parent_id = 3 WHERE id IN (1, 2)", [])
        .unwrap();
    assert_eq!(t.session(3).await["workers"].as_array().unwrap().len(), 2);
    let (status, _) = t.post("/api/sessions/3/done", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = t.post("/api/history/delete", json!({"ids": [3]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let reused = t.new_session("New card", "/work/repos/shop").await;
    assert_eq!(reused["id"], 3);
    assert_eq!(t.session(3).await["workers"], json!([]));
    let (_, stopped) = t.post("/api/sessions/3/stop-workers", json!({})).await;
    assert_eq!(stopped, json!({"stopped": []}));
}
