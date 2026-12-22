use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app, test_app_with};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn h1_reopen_a_done_session_restarts_claude_with_resume_and_lands_in_final() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    t.post("/api/sessions/1/done", json!({})).await;
    let after_done = t.herdr.calls().len();

    let (status, body) = t.post("/api/sessions/1/reopen", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["phase"], "backlog");
    assert_eq!(body["queued"], true);
    let (_, history) = t.get("/api/history").await;
    assert_eq!(history, json!([]));

    t.app.tick().await;
    assert_eq!(
        t.herdr.calls()[after_done..].to_vec(),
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
    let reopened = t.session(1).await;
    assert_eq!(reopened["phase"], "final");
    assert_eq!(reopened["ended_at"], json!(null));
    assert_eq!(reopened["closed"], false);
    let (_, timeline) = t.get("/api/sessions/1/timeline").await;
    let kinds: Vec<&str> = timeline
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"reopened"), "timeline {timeline}");
}

#[tokio::test]
async fn h1_reopen_refuses_a_session_that_is_not_done_a_first_mate_and_a_missing_one() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    let mate_id = mate["id"].as_i64().unwrap();
    t.post(&format!("/api/sessions/{mate_id}/done"), json!({}))
        .await;
    assert_eq!(
        t.post("/api/sessions/1/reopen", json!({})).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post(&format!("/api/sessions/{mate_id}/reopen"), json!({}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post("/api/sessions/99/reopen", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn h2_cli_resume_reopens_a_done_session() {
    let t = test_app_with(|config| config.max_running = 2);
    let url = t.serve().await;
    t.started_session("One", "/work/repos/shop").await;
    t.post("/api/sessions/1/done", json!({})).await;

    let resume = t.tb(&url, None, &["resume", "1"]).await;
    assert_eq!(resume.code, 0, "stderr {}", resume.stderr);
    assert_eq!(resume.stdout.trim(), "session 1 reopened");
    assert_eq!(t.session(1).await["queued"], true);

    t.post("/api/sessions/1/done", json!({})).await;
    let with_message = t.tb(&url, None, &["resume", "1", "carry on"]).await;
    assert_eq!(with_message.code, 2, "stdout {}", with_message.stdout);
    assert_eq!(t.session(1).await["phase"], "done");
}
