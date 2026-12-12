use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn s1_history_delete_removes_the_scratch_folder_so_a_reused_id_starts_clean() {
    let t = test_app();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Plan it", "prompt": "Do X", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_i64().unwrap();
    let folder = t.dir.path().join("orchestrators").join(id.to_string());
    std::fs::write(folder.join("job.json"), "{\"old\": true}").unwrap();

    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    let (status, body) = t.post("/api/history/delete", json!({"ids": [id]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!folder.exists(), "scratch folder still there after delete");

    let (_, again) = t
        .post(
            "/api/sessions",
            json!({"title": "Next", "prompt": "Do Y", "orchestrator": true}),
        )
        .await;
    assert_eq!(again["id"], id);
    assert!(folder.is_dir());
    assert!(
        !folder.join("job.json").exists(),
        "old job.json leaked into the reused id"
    );
}
