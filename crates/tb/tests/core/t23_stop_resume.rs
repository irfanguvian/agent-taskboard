use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app, test_app_with};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn q1_stop_frees_the_pane_and_resume_restarts_claude_with_resume() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    t.post("/api/phase", json!({"pane": "p1", "phase": "working"}))
        .await;
    let before = t.herdr.calls().len();

    let (status, _) = t.post("/api/sessions/1/stop", json!({})).await;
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
    let stopped = t.session(1).await;
    assert_eq!(stopped["phase"], "backlog");
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["queued"], false);
    assert_eq!(stopped["worktree"], "/work/wt/tb/1-fix-login");
    assert_eq!(t.status().await["running"], 0);

    let after_stop = t.herdr.calls().len();
    t.app.tick().await;
    assert_eq!(t.herdr.calls().len(), after_stop);

    let (status, _) = t.post("/api/sessions/1/resume", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    t.app.tick().await;
    assert_eq!(
        t.herdr.calls()[after_stop..].to_vec(),
        vec![
            Call::WorkspaceCreate {
                cwd: "/work/wt/tb/1-fix-login".into(),
                label: "Fix login".into()
            },
            Call::AgentStart {
                name: "tb-1".into(),
                pane: "p2".into(),
                args: strings(&[
                    "--dangerously-skip-permissions",
                    "--model",
                    "claude-opus-5-6",
                    "--effort",
                    "high",
                    "--resume",
                    "abc-123"
                ]),
            },
        ]
    );
    let resumed = t.session(1).await;
    assert_eq!(resumed["phase"], "working");
    assert_eq!(resumed["stopped"], false);
}

#[tokio::test]
async fn q1_resume_without_a_claude_id_starts_fresh_in_the_same_worktree() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.post("/api/sessions/1/stop", json!({})).await;
    let after_stop = t.herdr.calls().len();
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    let calls = t.herdr.calls()[after_stop..].to_vec();
    assert_eq!(
        calls[0],
        Call::WorkspaceCreate {
            cwd: "/work/wt/tb/1-fix-login".into(),
            label: "Fix login".into()
        }
    );
    match &calls[1] {
        Call::AgentStart { args, .. } => assert!(!args.contains(&"--resume".to_string())),
        other => panic!("second call {other:?}"),
    }
    assert!(
        matches!(&calls[2], Call::Prompt { name, text } if name == "tb-1" && text.contains("Fix login"))
    );
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::WorktreeCreate { .. }))
    );
}

#[tokio::test]
async fn q1_stop_and_resume_errors() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.started_session("Add search", "/work/repos/shop").await;
    t.post("/api/sessions/2/done", json!({})).await;
    assert_eq!(
        t.post("/api/sessions/2/stop", json!({})).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post("/api/sessions/99/stop", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.post("/api/sessions/99/resume", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.post("/api/sessions/1/resume", json!({})).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn q1_stop_all_holds_every_session_but_the_mate_and_resume_all_restarts_them() {
    let t = test_app_with(|config| config.max_running = 2);
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    t.started_session("Add search", "/work/repos/shop").await;
    t.new_session("Third", "/work/repos/shop").await;
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    assert_eq!(mate["id"], 4);
    assert_eq!(t.session(3).await["queued"], true);

    let (status, body) = t.post("/api/stop-all", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"stopped": [1, 2, 3]}));
    for id in 1..=3 {
        assert_eq!(t.session(id).await["stopped"], true, "session {id}");
    }
    assert_eq!(t.session(4).await["stopped"], false);
    assert!(!t.herdr.calls().contains(&Call::WorkspaceClose {
        workspace: "w3".into()
    }));

    let starts_before = t.herdr.starts().len();
    t.app.tick().await;
    assert_eq!(t.herdr.starts().len(), starts_before);

    let (status, body) = t.post("/api/resume-all", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"resumed": [1, 2, 3]}));
    t.app.tick().await;
    let new_starts: Vec<Call> = t
        .herdr
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::AgentStart { .. }))
        .skip(starts_before)
        .collect();
    assert_eq!(new_starts.len(), 2, "starts {new_starts:?}");
    match &new_starts[0] {
        Call::AgentStart { name, args, .. } => {
            assert_eq!(name, "tb-1");
            assert!(args.ends_with(&strings(&["--resume", "abc-123"])));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&new_starts[1], Call::AgentStart { name, .. } if name == "tb-2"));
    assert_eq!(t.session(3).await["queued"], true);
}
