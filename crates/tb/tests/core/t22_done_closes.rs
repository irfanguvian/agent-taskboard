use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app};

#[tokio::test]
async fn e3_done_saves_the_last_screen_and_closes_the_workspace_but_keeps_the_worktree() {
    let t = test_app();
    *t.herdr.screen_text.lock().unwrap() = Some("Verdict: PASS".to_string());
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let before = t.herdr.calls().len();

    let (status, _) = t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t.herdr.calls()[before..].to_vec(),
        vec![
            Call::AgentRead {
                name: "tb-1".into(),
                lines: 200
            },
            Call::WorkspaceClose {
                workspace: "w1".into()
            },
        ]
    );
    let done = t.session(1).await;
    assert_eq!(done["phase"], "done");
    assert_eq!(done["closed"], true);
    assert_eq!(done["last_screen"], "Verdict: PASS");
    assert_eq!(done["branch"], session["branch"]);
    assert_eq!(done["worktree"], session["worktree"]);

    let after_done = t.herdr.calls().len();
    let (status, screen) = t.get("/api/sessions/1/screen").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(screen["text"], "Verdict: PASS");
    assert_eq!(t.herdr.calls().len(), after_done);
}

#[tokio::test]
async fn e3_terminal_of_a_closed_session_is_refused_with_410() {
    let t = test_app();
    *t.herdr.attach.lock().unwrap() = vec!["cat".to_string()];
    t.started_session("Fix login", "/work/repos/shop").await;
    t.post("/api/sessions/1/done", json!({})).await;
    let url = t.serve().await;
    let ws = url.replacen("http://", "ws://", 1);
    match tokio_tungstenite::connect_async(format!("{ws}/api/sessions/1/terminal")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status().as_u16(), 410);
            let body =
                String::from_utf8_lossy(response.body().as_deref().unwrap_or_default()).to_string();
            assert!(body.contains("session is closed"), "body {body}");
        }
        Err(other) => panic!("unexpected error {other}"),
        Ok(_) => panic!("terminal of a closed session was opened"),
    }
}

#[tokio::test]
async fn e3_done_on_a_never_started_session_calls_no_herdr() {
    let t = test_app();
    t.set_free(20);
    t.new_session("Fix login", "/work/repos/shop").await;
    t.app.tick().await;
    let (status, _) = t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(t.herdr.calls().is_empty(), "calls {:?}", t.herdr.calls());
    let done = t.session(1).await;
    assert_eq!(done["phase"], "done");
    assert_eq!(done["closed"], false);
}

#[tokio::test]
async fn e3_a_failed_close_still_finishes_and_keeps_the_error() {
    let t = test_app();
    *t.herdr.fail_close.lock().unwrap() = Some("gone".to_string());
    t.started_session("Fix login", "/work/repos/shop").await;
    let (status, _) = t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let done = t.session(1).await;
    assert_eq!(done["phase"], "done");
    assert_eq!(done["closed"], true);
    assert!(
        done["error"].as_str().unwrap_or("").contains("gone"),
        "{done}"
    );
}

#[tokio::test]
async fn e3_done_on_the_first_mate_closes_its_workspace() {
    let t = test_app();
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let id = mate["id"].as_i64().unwrap();
    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    assert!(t.herdr.calls().contains(&Call::WorkspaceClose {
        workspace: "w1".into()
    }));
    assert_eq!(t.session(id).await["closed"], true);
}
