use std::path::Path;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app_with};

fn write_skill(root: &Path, folder: &str, front_matter: &str) {
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\n{front_matter}\n---\n\n# Body\n"),
    )
    .unwrap();
}

fn app_with_user_skills() -> (TestApp, tempfile::TempDir) {
    let user = tempfile::tempdir().unwrap();
    write_skill(
        user.path(),
        "grilling",
        "name: grilling\ndescription: Grill the user about a plan.",
    );
    write_skill(
        user.path(),
        "gh-axi",
        "name: gh-axi\ndescription: \"Operate GitHub through the \\\"gh-axi\\\" CLI\"",
    );
    write_skill(
        user.path(),
        "axi",
        "name: axi\ndescription: >\n  Agent ergonomic\n  CLI rules.\nlicense: MIT",
    );
    write_skill(
        user.path(),
        "quoted",
        "name: quoted\ndescription: 'It''s single quoted'",
    );
    std::fs::create_dir_all(user.path().join("no-skill-file")).unwrap();
    std::fs::write(user.path().join("workflow-yaml.zip"), "not a folder").unwrap();
    let path = user.path().to_path_buf();
    let t = test_app_with(move |config| config.user_skills_dir = path);
    (t, user)
}

fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|skill| skill["name"].as_str().unwrap().to_string())
        .collect()
}

fn find<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|skill| skill["name"] == name)
        .unwrap_or_else(|| panic!("no skill {name} in {list}"))
}

#[tokio::test]
async fn k1_user_skills_list_with_name_and_description_sorted() {
    let (t, _user) = app_with_user_skills();
    let (status, list) = t.get("/api/skills").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(names(&list), vec!["axi", "gh-axi", "grilling", "quoted"]);
    assert_eq!(
        find(&list, "grilling"),
        &json!({"name": "grilling", "description": "Grill the user about a plan.", "source": "user"})
    );
    assert_eq!(
        find(&list, "gh-axi")["description"],
        "Operate GitHub through the \"gh-axi\" CLI"
    );
    assert_eq!(
        find(&list, "axi")["description"],
        "Agent ergonomic CLI rules."
    );
    assert_eq!(find(&list, "quoted")["description"], "It's single quoted");
}

#[tokio::test]
async fn k2_repo_skills_join_the_list_and_win_a_name_clash() {
    let (t, _user) = app_with_user_skills();
    let repo = tempfile::tempdir().unwrap();
    let skills = repo.path().join(".claude").join("skills");
    write_skill(
        &skills,
        "deploy-shop",
        "name: deploy-shop\ndescription: Ship the shop.",
    );
    write_skill(
        &skills,
        "grilling",
        "name: grilling\ndescription: The repo's own grilling.",
    );
    let uri = format!("/api/skills?repo={}", repo.path().display());
    let (status, list) = t.get(&uri).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(
        names(&list),
        vec!["axi", "deploy-shop", "gh-axi", "grilling", "quoted"]
    );
    assert_eq!(find(&list, "deploy-shop")["source"], "repo");
    assert_eq!(
        find(&list, "grilling"),
        &json!({"name": "grilling", "description": "The repo's own grilling.", "source": "repo"})
    );
}

#[tokio::test]
async fn k3_missing_repo_folder_gives_user_skills_only() {
    let (t, _user) = app_with_user_skills();
    let (status, list) = t.get("/api/skills?repo=/no/such/folder").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(names(&list), vec!["axi", "gh-axi", "grilling", "quoted"]);
}

#[tokio::test]
async fn k4_relative_repo_is_rejected() {
    let (t, _user) = app_with_user_skills();
    let (status, body) = t.get("/api/skills?repo=../secrets").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn k5_skill_without_a_name_uses_its_folder_name() {
    let user = tempfile::tempdir().unwrap();
    write_skill(user.path(), "folder-name", "description: No name line.");
    let path = user.path().to_path_buf();
    let t = test_app_with(move |config| config.user_skills_dir = path);
    let (_, list) = t.get("/api/skills").await;
    assert_eq!(
        list,
        json!([{"name": "folder-name", "description": "No name line.", "source": "user"}])
    );
}
