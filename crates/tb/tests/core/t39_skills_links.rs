use serde_json::json;

use crate::common::test_app_with;

#[tokio::test]
async fn k6_a_symlinked_skill_folder_is_listed() {
    let store = tempfile::tempdir().unwrap();
    let real = store.path().join("lavish-source");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(
        real.join("SKILL.md"),
        "---\nname: lavish\ndescription: Rich HTML pages.\n---\n",
    )
    .unwrap();
    let user = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&real, user.path().join("lavish")).unwrap();
    let path = user.path().to_path_buf();
    let t = test_app_with(move |config| config.user_skills_dir = path);
    let (_, list) = t.get("/api/skills").await;
    assert_eq!(
        list,
        json!([{"name": "lavish", "description": "Rich HTML pages.", "source": "user"}])
    );
}
