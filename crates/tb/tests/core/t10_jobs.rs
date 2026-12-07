use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r5_job_parts_become_queued_sessions_whose_first_prompt_holds_the_scope() {
    let t = test_app();
    let (status, job) = t
        .post(
            "/api/jobs",
            json!({
                "title": "Checkout v2",
                "repo": "/work/repos/shop",
                "parts": [
                    {"title": "API", "scope": "crates/api only", "goal": "price endpoint", "done_check": "cargo test -p api"},
                    {"title": "UI", "scope": "ui/ only", "goal": "price label", "done_check": "npm test"}
                ]
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "job {job}");
    let job_id = job["id"].as_i64().unwrap();
    let ids: Vec<i64> = job["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    for id in &ids {
        let session = t.session(*id).await;
        assert_eq!(session["job_id"], job_id);
        assert_eq!(session["queued"], true);
    }
    assert_eq!(t.session(ids[0]).await["scope"], "crates/api only");

    t.app.tick().await;

    let prompts = t.herdr.prompts();
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[0].0, format!("tb-{}", ids[0]));
    assert!(
        prompts[0].1.contains("crates/api only"),
        "prompt {}",
        prompts[0].1
    );
    assert!(prompts[0].1.contains("cargo test -p api"));
    assert!(prompts[0].1.contains(&format!("job {job_id}")));
    assert!(prompts[1].1.contains("ui/ only"));
    assert!(!prompts[1].1.contains("crates/api only"));
}

#[tokio::test]
async fn r6_job_counts_parts_that_reached_final() {
    let t = test_app();
    let (_, job) = t
        .post(
            "/api/jobs",
            json!({"title": "Checkout v2", "repo": "/work/repos/shop", "parts": [
                {"title": "API", "scope": "a", "goal": "g", "done_check": "c"},
                {"title": "UI", "scope": "b", "goal": "g", "done_check": "c"}
            ]}),
        )
        .await;
    let job_id = job["id"].as_i64().unwrap();
    t.app.tick().await;

    let (status, view) = t.get(&format!("/api/jobs/{job_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["parts_total"], 2);
    assert_eq!(view["parts_final"], 0);

    t.post("/api/phase", json!({"pane": "p1", "phase": "final"}))
        .await;
    assert_eq!(
        t.get(&format!("/api/jobs/{job_id}")).await.1["parts_final"],
        1
    );
}

#[tokio::test]
async fn r5_job_without_parts_is_400() {
    let t = test_app();
    let (status, _) = t
        .post(
            "/api/jobs",
            json!({"title": "Empty", "repo": "/work/repos/shop", "parts": []}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
