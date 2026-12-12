use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app};

#[tokio::test]
async fn g1_a_folder_that_is_not_a_git_repo_starts_in_a_plain_workspace() {
    let t = test_app();
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("api/.git")).unwrap();
    let repo = folder.path().display().to_string();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Email log", "repo": repo, "prompt": "Find why OTP mail fails", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_i64().unwrap();

    t.app.tick().await;
    let session = t.session(id).await;
    assert_eq!(session["queued"], false, "{session}");
    assert_eq!(session["error"], serde_json::Value::Null);
    let calls = t.herdr.calls();
    assert!(
        calls
            .iter()
            .any(|call| matches!(call, Call::WorkspaceCreate { cwd, .. } if cwd == folder.path())),
        "{calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, Call::WorktreeCreate { .. }))
    );
    let prompt = t
        .herdr
        .prompts()
        .into_iter()
        .map(|(_, text)| text)
        .collect::<String>();
    assert!(prompt.contains("not a git repo"), "{prompt}");
}

#[tokio::test]
async fn g2_a_folder_inside_a_git_repo_still_gets_a_worktree() {
    let t = test_app();
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join(".git")).unwrap();
    std::fs::create_dir_all(folder.path().join("web")).unwrap();
    let repo = folder.path().join("web").display().to_string();
    let (_, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Web fix", "repo": repo, "prompt": "Fix", "orchestrator": true}),
        )
        .await;
    let id = body["id"].as_i64().unwrap();

    t.app.tick().await;
    assert_eq!(t.session(id).await["queued"], false);
    assert!(
        t.herdr
            .calls()
            .iter()
            .any(|call| matches!(call, Call::WorktreeCreate { .. }))
    );
}
