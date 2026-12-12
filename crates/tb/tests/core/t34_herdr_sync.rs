use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::{Call, test_app};

#[tokio::test]
async fn f4_your_own_herdr_panes_show_and_tb_panes_do_not() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.herdr.set_panes(&[
        ("w9:p1", "/work/mine", "My work", AgentState::Working),
        ("p1", "/work/wt/tb/1-fix-login", "tb-1", AgentState::Working),
    ]);
    t.app.poll().await;
    let (status, list) = t.get("/api/herdr").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        list,
        json!([{"pane": "w9:p1", "cwd": "/work/mine", "title": "My work", "state": "working"}])
    );

    t.herdr
        .set_panes(&[("p1", "/work/wt/tb/1-fix-login", "tb-1", AgentState::Working)]);
    t.app.poll().await;
    assert_eq!(t.get("/api/herdr").await.1, json!([]));
}

#[tokio::test]
async fn f4_send_reaches_only_a_listed_pane() {
    let t = test_app();
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "My work", AgentState::Idle)]);
    t.app.poll().await;

    let (status, _) = t
        .post("/api/herdr/send", json!({"pane": "w9:p1", "text": "hi"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t.herdr.calls().last().unwrap(),
        &Call::Prompt {
            name: "w9:p1".into(),
            text: "hi".into()
        }
    );

    let before = t.herdr.calls().len();
    let (status, _) = t
        .post("/api/herdr/send", json!({"pane": "w8:p1", "text": "hi"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t
        .post("/api/herdr/send", json!({"pane": "w9:p1", "text": "  "}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(t.herdr.calls().len(), before);
}

#[tokio::test]
async fn f4_terminal_of_a_pane_not_listed_is_refused() {
    let t = test_app();
    *t.herdr.attach.lock().unwrap() = vec!["cat".to_string()];
    t.herdr
        .set_panes(&[("w9:p1", "/work/mine", "My work", AgentState::Idle)]);
    t.app.poll().await;
    let url = t.serve().await;
    let ws = url.replacen("http://", "ws://", 1);
    match tokio_tungstenite::connect_async(format!("{ws}/api/herdr/terminal?pane=w8:p1")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status().as_u16(), 404);
        }
        Err(other) => panic!("unexpected error {other}"),
        Ok(_) => panic!("terminal of a pane not listed was opened"),
    }
    let opened =
        tokio_tungstenite::connect_async(format!("{ws}/api/herdr/terminal?pane=w9:p1")).await;
    assert!(
        opened.is_ok(),
        "listed pane did not open: {:?}",
        opened.err()
    );
}
