use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app};

const HOUR: i64 = 3600;

async fn final_with_verdict(t: &TestApp) -> (i64, String) {
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let id = session["id"].as_i64().unwrap();
    let pane = session["pane_id"].as_str().unwrap().to_string();
    let page = t.dir.path().join(format!("verdict-{id}.html"));
    std::fs::write(&page, "VERDICT").unwrap();
    let (status, body) = t
        .post(
            "/api/phase",
            json!({"pane": pane, "phase": "final", "page": page.display().to_string()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    t.herdr
        .set_agent(&format!("tb-{id}"), &pane, AgentState::Idle);
    t.app.poll().await;
    (id, pane)
}

#[tokio::test]
async fn d1_final_with_no_action_for_5_hours_is_marked_done_and_its_verdict_is_saved() {
    let t = test_app();
    let (id, _) = final_with_verdict(&t).await;

    t.advance(5 * HOUR - 60);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "final");

    t.advance(120);
    t.app.sweep_pages().await;
    let session = t.session(id).await;
    assert_eq!(session["phase"], "done", "{session}");
    let verdict = session["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|page| page["verdict"] == true)
        .cloned()
        .unwrap();
    assert_eq!(verdict["state"], "saved");
    let (status, _) = t
        .raw("GET", &format!("/api/pages/{}", verdict["id"]), None)
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn d2_any_state_change_restarts_the_5_hours() {
    let t = test_app();
    let (id, pane) = final_with_verdict(&t).await;

    t.advance(4 * HOUR);
    t.herdr
        .set_agent(&format!("tb-{id}"), &pane, AgentState::Working);
    t.app.poll().await;
    t.herdr
        .set_agent(&format!("tb-{id}"), &pane, AgentState::Idle);
    t.app.poll().await;
    t.advance(2 * HOUR);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "final");

    t.advance(3 * HOUR + 60);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "done");
}

#[tokio::test]
async fn d3_a_working_session_and_the_first_mate_are_never_auto_done() {
    let t = test_app();
    let (id, pane) = final_with_verdict(&t).await;
    t.herdr
        .set_agent(&format!("tb-{id}"), &pane, AgentState::Working);
    t.app.poll().await;
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    let mate_id = mate["id"]
        .as_i64()
        .or_else(|| mate["session"]["id"].as_i64());

    t.advance(6 * HOUR);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "working");
    if let Some(mate_id) = mate_id {
        assert_ne!(t.session(mate_id).await["phase"], "done");
    }
}
