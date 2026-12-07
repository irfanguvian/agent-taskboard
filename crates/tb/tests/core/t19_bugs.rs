use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app};

fn count(calls: &[Call], kind: fn(&Call) -> bool) -> usize {
    calls.iter().filter(|c| kind(c)).count()
}

#[tokio::test]
async fn bug1_a_busy_new_pane_is_tried_again_until_it_is_ready() {
    let t = test_app();
    *t.herdr.busy_starts.lock().unwrap() = 2;
    let id = t.new_session("Orders part", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(
        count(&calls, |c| matches!(c, Call::WorktreeCreate { .. })),
        1
    );
    assert_eq!(count(&calls, |c| matches!(c, Call::AgentStart { .. })), 3);
    assert_eq!(count(&calls, |c| matches!(c, Call::Prompt { .. })), 1);
    let session = t.session(id).await;
    assert_eq!(session["phase"], "planning");
    assert!(session["error"].is_null(), "session {session}");
}

#[tokio::test]
async fn bug1_a_pane_that_stays_busy_fails_after_ten_tries() {
    let t = test_app();
    *t.herdr.busy_starts.lock().unwrap() = u32::MAX;
    let id = t.new_session("Orders part", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(count(&calls, |c| matches!(c, Call::AgentStart { .. })), 10);
    let session = t.session(id).await;
    assert_eq!(session["queued"], true);
    assert!(
        session["error"]
            .as_str()
            .unwrap_or("")
            .contains("agent_pane_busy"),
        "session {session}"
    );
}

#[tokio::test]
async fn bug2_retry_reuses_the_worktree_and_pane_already_made() {
    let t = test_app();
    *t.herdr.fail_start_once.lock().unwrap() = Some("claude did not start".into());
    let id = t.new_session("Orders part", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;
    let failed = t.session(id).await;
    assert_eq!(failed["queued"], true);
    assert_eq!(failed["pane_id"], "p1");

    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(
        count(&calls, |c| matches!(c, Call::WorktreeCreate { .. })),
        1
    );
    let start_panes: Vec<String> = calls
        .iter()
        .filter_map(|c| match c {
            Call::AgentStart { pane, .. } => Some(pane.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(start_panes, vec!["p1".to_string(), "p1".to_string()]);
    let session = t.session(id).await;
    assert_eq!(session["phase"], "planning");
    assert_eq!(session["worktree"], failed["worktree"]);
}
