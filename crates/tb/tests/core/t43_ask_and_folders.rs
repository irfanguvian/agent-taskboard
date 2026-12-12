use std::path::Path;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{Call, TestApp, test_app_with};

fn app_with_home() -> (TestApp, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let home_path = home.path().to_path_buf();
    let t = test_app_with(move |config| config.home_dir = home_path);
    (t, home)
}

fn make_dirs(home: &Path, paths: &[&str]) {
    for path in paths {
        std::fs::create_dir_all(home.join(path)).unwrap();
    }
}

fn paths(body: &Value) -> Vec<String> {
    body.as_array()
        .unwrap_or_else(|| panic!("not a list: {body}"))
        .iter()
        .map(|entry| entry["path"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a1_orchestrator_without_repo_runs_in_its_scratch_folder() {
    let (t, _home) = app_with_home();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Plan it", "prompt": "Do X", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_i64().unwrap();
    let folder = t.dir.path().join("orchestrators").join(id.to_string());
    t.app.tick().await;

    let session = t.session(id).await;
    assert_eq!(session["repo"], folder.display().to_string());
    assert_eq!(session["worktree"], folder.display().to_string());
    assert!(session["branch"].is_null(), "{session}");
    assert!(folder.is_dir(), "scratch folder was not made");
    let calls = t.herdr.calls();
    assert!(
        calls
            .iter()
            .any(|call| matches!(call, Call::WorkspaceCreate { cwd, .. } if cwd == &folder)),
        "{calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, Call::WorktreeCreate { .. })),
        "{calls:?}"
    );
    let prompts = t.herdr.prompts();
    assert!(
        prompts[0].1.contains("No repo was given"),
        "{}",
        prompts[0].1
    );

    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Empty repo", "repo": "", "prompt": "Do Y", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let second = body["id"].as_i64().unwrap();
    assert_eq!(
        t.session(second).await["repo"],
        t.dir
            .path()
            .join("orchestrators")
            .join(second.to_string())
            .display()
            .to_string()
    );
}

#[tokio::test]
async fn a1_plain_session_still_needs_a_repo() {
    let (t, _home) = app_with_home();
    let (status, body) = t
        .post("/api/sessions", json!({"title": "No repo", "prompt": "x"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn a2_tilde_repo_expands_to_home() {
    let (t, home) = app_with_home();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Tilde", "repo": "~/Documents/northwind/harbor", "prompt": "x"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(
        body["repo"],
        home.path()
            .join("Documents/northwind/harbor")
            .display()
            .to_string()
    );
}

#[tokio::test]
async fn a3_folder_search_known_first_then_home() {
    let (t, home) = app_with_home();
    let root = home.path();
    make_dirs(
        root,
        &[
            "Documents/northwind/harbor",
            "Documents/northwind/harbor-api",
            ".hidden/harbor",
            "node_modules/harbor",
            "Library/harbor",
            "Applications/harbor",
            "a/b/c/d/harbor",
        ],
    );
    std::os::unix::fs::symlink(root.join("Documents"), root.join("link")).unwrap();
    t.new_session("Known", "/work/a/harbor").await;

    let expected = vec![
        "/work/a/harbor".to_string(),
        root.join("Documents/northwind/harbor")
            .display()
            .to_string(),
        root.join("Documents/northwind/harbor-api")
            .display()
            .to_string(),
    ];
    let (status, body) = t.get("/api/folders?q=harbor").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(paths(&body), expected);
    assert_eq!(body[0]["known"], true);
    assert_eq!(body[1]["known"], false);

    let (_, upper) = t.get("/api/folders?q=HARBOR").await;
    assert_eq!(paths(&upper), expected);

    let (_, empty) = t.get("/api/folders?q=").await;
    assert_eq!(paths(&empty), vec!["/work/a/harbor".to_string()]);
}

#[tokio::test]
async fn a3_folder_search_caps_and_prefix() {
    let (t, home) = app_with_home();
    let root = home.path();
    make_dirs(root, &["Documents/northwind/harbor", "Documents/scratch"]);
    for n in 0..25 {
        make_dirs(root, &[&format!("Documents/many/match-{n:02}")]);
    }
    let (_, many) = t.get("/api/folders?q=match").await;
    assert_eq!(paths(&many).len(), 20);

    let (status, prefix) = t.get("/api/folders?q=~/Documents/no").await;
    assert_eq!(status, StatusCode::OK, "{prefix}");
    assert_eq!(
        paths(&prefix),
        vec![root.join("Documents/northwind").display().to_string()]
    );

    let long = "a".repeat(101);
    let (status, _) = t.get(&format!("/api/folders?q={long}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a4_first_mate_prompt_is_read_only() {
    let (t, _home) = app_with_home();
    t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let prompts = t.herdr.prompts();
    let text = &prompts[0].1;
    for part in [
        "read only",
        "questions about sessions",
        "tb update",
        "tb remind",
    ] {
        assert!(text.contains(part), "first prompt lacks {part}: {text}");
    }
}
