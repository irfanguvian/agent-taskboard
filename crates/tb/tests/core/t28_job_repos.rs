use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, test_app};

fn part(title: &str, repo: Option<&str>) -> serde_json::Value {
    let mut value = json!({"title": title, "scope": format!("{title} only"), "goal": "g", "done_check": "true"});
    if let Some(repo) = repo {
        value["repo"] = json!(repo);
    }
    value
}

#[tokio::test]
async fn e6_each_job_part_can_run_in_its_own_repo() {
    let t = test_app();
    let (status, job) = t
        .post(
            "/api/jobs",
            json!({"title": "Sprint", "parts": [part("a", Some("/work/repos/harbor")), part("p", Some("/work/repos/procure-x"))]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{job}");
    let (_, groups) = t.get("/api/groups").await;
    let names: Vec<&str> = groups
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"harbor") && names.contains(&"procure-x"),
        "{names:?}"
    );
    t.app.tick().await;
    let repos: Vec<std::path::PathBuf> = t
        .herdr
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::WorktreeCreate { repo, .. } => Some(repo),
            _ => None,
        })
        .collect();
    assert_eq!(
        repos,
        vec![
            std::path::PathBuf::from("/work/repos/harbor"),
            "/work/repos/procure-x".into()
        ]
    );
}

#[tokio::test]
async fn e6_job_repo_is_the_default_and_a_part_without_any_repo_is_refused() {
    let t = test_app();
    let (status, job) = t
        .post(
            "/api/jobs",
            json!({"title": "Shop", "repo": "/work/repos/shop", "parts": [part("a", None)]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = job["sessions"][0].as_i64().unwrap();
    assert_eq!(t.session(id).await["repo"], "/work/repos/shop");

    let (status, _) = t
        .post("/api/jobs", json!({"title": "Bad", "parts": [part("a", Some("/work/repos/harbor")), part("b", None)]}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(t.get("/api/sessions").await.1.as_array().unwrap().len(), 1);
}
