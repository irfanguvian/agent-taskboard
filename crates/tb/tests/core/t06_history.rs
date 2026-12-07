use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r8_claude_ids_are_kept_once_each_and_history_keeps_resume_text() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let id = session["id"].as_i64().unwrap();
    let worktree = session["worktree"].as_str().unwrap().to_string();

    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    assert_eq!(
        t.session(id).await["claude_session_ids"],
        json!(["abc-123"])
    );

    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "def-456"}),
    )
    .await;
    let session = t.session(id).await;
    assert_eq!(session["claude_session_ids"], json!(["abc-123", "def-456"]));
    assert_eq!(session["claude_session_id"], "def-456");

    let (_, history) = t.get("/api/history").await;
    assert_eq!(history.as_array().unwrap().len(), 0);

    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    let (_, history) = t.get("/api/history").await;
    let rows = history.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["claude_session_ids"], json!(["abc-123", "def-456"]));
    assert_eq!(
        rows[0]["copy"]["resume"],
        format!("cd {worktree} && claude --dangerously-skip-permissions --resume def-456")
    );
}
