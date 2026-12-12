use serde_json::json;

use crate::common::test_app_with;

#[tokio::test]
async fn k7_skill_files_without_a_closed_front_matter_block_are_skipped() {
    let user = tempfile::tempdir().unwrap();
    let write = |folder: &str, text: &str| {
        std::fs::create_dir_all(user.path().join(folder)).unwrap();
        std::fs::write(user.path().join(folder).join("SKILL.md"), text).unwrap();
    };
    write(
        "plain-markdown",
        "# Just a heading\n\nname: not front matter\n",
    );
    write(
        "never-closed",
        "---\nname: never-closed\ndescription: No end line.\n",
    );
    write("good", "---\nname: good\ndescription: Fine.\n---\n");
    let path = user.path().to_path_buf();
    let t = test_app_with(move |config| config.user_skills_dir = path);
    let (_, list) = t.get("/api/skills").await;
    assert_eq!(
        list,
        json!([{"name": "good", "description": "Fine.", "source": "user"}])
    );
}
