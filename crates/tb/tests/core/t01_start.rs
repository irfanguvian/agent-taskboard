use std::path::Path;

use axum::http::StatusCode;

use crate::common::{Call, test_app};

#[tokio::test]
async fn r1_start_runs_claude_with_skip_permissions_in_a_new_worktree() {
    let t = test_app();
    let created = t.new_session("Fix login", "/work/repos/shop").await;
    let id = created["id"].as_i64().unwrap();
    assert_eq!(created["queued"], true);
    assert_eq!(created["phase"], "backlog");

    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(calls.len(), 3, "calls: {calls:?}");
    match &calls[0] {
        Call::WorktreeCreate { repo, branch, .. } => {
            assert_eq!(repo, Path::new("/work/repos/shop"));
            assert!(branch.starts_with("tb/"), "branch {branch}");
        }
        other => panic!("first call {other:?}"),
    }
    match &calls[1] {
        Call::AgentStart { name, pane, args } => {
            assert_eq!(name, &format!("tb-{id}"));
            assert_eq!(pane, "p1");
            assert!(
                args.contains(&"--dangerously-skip-permissions".to_string()),
                "args {args:?}"
            );
            assert!(!args.contains(&"-p".to_string()));
        }
        other => panic!("second call {other:?}"),
    }
    match &calls[2] {
        Call::Prompt { name, text } => {
            assert_eq!(name, &format!("tb-{id}"));
            assert!(text.contains("Do: Fix login"), "prompt {text}");
        }
        other => panic!("third call {other:?}"),
    }

    let session = t.session(id).await;
    assert_eq!(session["phase"], "planning");
    assert_eq!(session["queued"], false);
    assert_eq!(session["pane_id"], "p1");
    assert_eq!(session["agent_name"], format!("tb-{id}"));
    assert!(session["started_at"].is_i64());
}

#[tokio::test]
async fn r1_trust_dialog_is_answered_with_down_enter_before_the_prompt() {
    let t = test_app();
    *t.herdr.needs_trust.lock().unwrap() = true;
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    let calls = t.herdr.calls();
    let name = format!("tb-{id}");
    assert_eq!(calls.len(), 5, "calls: {calls:?}");
    assert_eq!(
        calls[2],
        Call::SendKeys {
            pane: "p1".into(),
            keys: vec!["down".into(), "enter".into()]
        }
    );
    assert_eq!(calls[3], Call::WaitIdle { name: name.clone() });
    assert!(
        matches!(&calls[4], Call::Prompt { name: n, .. } if n == &name),
        "calls: {calls:?}"
    );
    assert_eq!(t.session(id).await["phase"], "planning");
}

#[tokio::test]
async fn r1_herdr_error_keeps_the_session_queued_with_the_error_text() {
    let t = test_app();
    *t.herdr.fail_worktree.lock().unwrap() = Some("herdr down".into());
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    let session = t.session(id).await;
    assert_eq!(session["queued"], true);
    assert_eq!(session["phase"], "backlog");
    assert!(
        session["error"]
            .as_str()
            .unwrap_or("")
            .contains("herdr down"),
        "session {session}"
    );
    assert!(t.herdr.starts().is_empty());
    assert_eq!(t.get("/api/status").await.0, StatusCode::OK);
}
