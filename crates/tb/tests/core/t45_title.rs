use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::test_app;

fn listed_title(list: &serde_json::Value, pane: &str) -> String {
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["pane"] == pane)
        .map(|row| row["title"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

#[tokio::test]
async fn title1_tb_title_renames_a_herdr_pane_card() {
    let t = test_app();
    t.herdr.set_panes(&[(
        "w9:p1",
        "/work/mine",
        "Old terminal title",
        AgentState::Working,
    )]);
    t.app.poll().await;

    let (status, body) = t
        .post(
            "/api/title",
            json!({"pane": "w9:p1", "title": "  Task titles + group filter "}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Task titles + group filter");

    t.app.poll().await;
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Task titles + group filter");
}

#[tokio::test]
async fn title2_tb_title_renames_a_board_session_card() {
    let t = test_app();
    let session = t.started_session("First mate", "/work/repos/shop").await;
    let id = session["id"].as_i64().unwrap();
    let pane = t.session(id).await["pane_id"].as_str().unwrap().to_string();

    let (status, body) = t
        .post(
            "/api/title",
            json!({"pane": pane, "title": "Harbor v2.3 review"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.session(id).await["title"], "Harbor v2.3 review");
}

#[tokio::test]
async fn title3_bad_titles_and_unknown_panes_are_refused() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Mine", AgentState::Idle)]);
    t.app.poll().await;

    for bad in ["   ", "two\nlines", &"x".repeat(81)] {
        let (status, _) = t
            .post("/api/title", json!({"pane": "w9:p1", "title": bad}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}");
    }
    let (status, _) = t
        .post(
            "/api/title",
            json!({"pane": "w9:p1", "title": "y".repeat(80)}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t
        .post("/api/title", json!({"pane": "w8:p1", "title": "Nobody"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn title4_a_closed_pane_forgets_its_title_so_a_reused_id_starts_clean() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Old", AgentState::Idle)]);
    t.app.poll().await;
    t.post("/api/title", json!({"pane": "w9:p1", "title": "Old task"}))
        .await;

    t.herdr.set_panes(&[]);
    t.app.poll().await;
    t.herdr
        .set_panes(&[("w9:p1", "/work/other", "Fresh terminal", AgentState::Idle)]);
    t.app.poll().await;
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Fresh terminal");
}

#[tokio::test]
async fn title5_tb_title_cli_uses_its_own_pane() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Old", AgentState::Idle)]);
    t.app.poll().await;
    let url = t.serve().await;

    let run = t
        .tb(&url, Some("w9:p1"), &["title", "Fix", "the", "filter"])
        .await;
    assert_eq!(run.code, 0, "{}", run.stderr);
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Fix the filter");

    let run = t.tb(&url, None, &["title", "No pane"]).await;
    assert_ne!(run.code, 0);
}

#[tokio::test]
async fn filter1_workers_carry_their_group_id() {
    let t = test_app();
    let (_, lead) = t
        .post(
            "/api/sessions",
            json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Do it", "orchestrator": true}),
        )
        .await;
    let lead_id = lead["id"].as_i64().unwrap();
    t.app.tick().await;
    let pane = t.session(lead_id).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, worker) = t
        .post(
            "/api/sessions",
            json!({"title": "Worker", "repo": "/work/repos/harbor", "prompt": "Part", "pane": pane}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{worker}");

    let lead = t.session(lead_id).await;
    let workers = lead["workers"].as_array().unwrap();
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0]["group_id"], worker["group_id"]);
    assert_ne!(workers[0]["group_id"], lead["group_id"]);
}
