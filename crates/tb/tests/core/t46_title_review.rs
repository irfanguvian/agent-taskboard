use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

use crate::common::test_app;

fn topics(events: &mut Receiver<String>) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        match events.try_recv() {
            Ok(topic) => seen.push(topic),
            Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return seen,
        }
    }
}

fn listed_title(list: &serde_json::Value, pane: &str) -> String {
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["pane"] == pane)
        .map(|row| row["title"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

#[tokio::test]
async fn review1_a_pane_title_tells_the_open_board() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Old", AgentState::Idle)]);
    t.app.poll().await;
    let mut events = t.app.subscribe();

    let (status, _) = t
        .post("/api/title", json!({"pane": "w9:p1", "title": "New task"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(topics(&mut events).contains(&"herdr".to_string()));
}

#[tokio::test]
async fn review2_a_session_rename_tells_the_board_and_reminders() {
    let t = test_app();
    let session = t.started_session("First mate", "/work/repos/shop").await;
    let pane = session["pane_id"].as_str().unwrap().to_string();
    let mut events = t.app.subscribe();

    let (status, _) = t
        .post(
            "/api/title",
            json!({"pane": pane, "title": "Harbor review"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let seen = topics(&mut events);
    assert!(seen.contains(&"sessions".to_string()), "{seen:?}");
    assert!(seen.contains(&"reminders".to_string()), "{seen:?}");
}

#[tokio::test]
async fn review3_a_new_terminal_on_a_reused_pane_id_does_not_get_the_old_title() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Old", AgentState::Idle)]);
    t.herdr.set_terminal("w9:p1", "term_a");
    t.app.poll().await;
    t.post("/api/title", json!({"pane": "w9:p1", "title": "Old task"}))
        .await;
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Old task");

    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "Fresh terminal", AgentState::Idle)]);
    t.herdr.set_terminal("w9:p1", "term_b");
    t.app.poll().await;
    let (_, list) = t.get("/api/herdr").await;
    assert_eq!(listed_title(&list, "w9:p1"), "Fresh terminal");
}
