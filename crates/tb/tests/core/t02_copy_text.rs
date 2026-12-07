use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r4_copy_text_gives_focus_and_resume_with_skip_permissions() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let id = session["id"].as_i64().unwrap();
    let branch = session["branch"].as_str().unwrap().to_string();
    assert_eq!(session["worktree"], format!("/work/wt/{branch}"));
    assert_eq!(
        session["copy"]["focus"],
        format!("herdr agent focus tb-{id}")
    );
    assert!(
        session["copy"]["resume"].is_null(),
        "no claude id yet: {session}"
    );

    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;

    let session = t.session(id).await;
    assert_eq!(
        session["copy"]["resume"],
        format!("cd /work/wt/{branch} && claude --dangerously-skip-permissions --resume abc-123")
    );
    assert_eq!(session["claude_session_id"], "abc-123");
}
