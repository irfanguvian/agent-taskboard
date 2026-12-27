use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn a_ticket_is_told_to_work_in_parallel_inside_its_session() {
    let t = test_app();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "CSV export", "repo": "/work/repos/shop", "prompt": "Do: CSV export", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    t.app.tick().await;

    let prompts = t.herdr.prompts();
    let text = &prompts[0].1;
    for part in [
        "Work in parallel by default",
        "its own subagent inside this session, at most 4 at once on the whole machine",
        "Use `tb job --file job.json` only for a part that needs another repo or its own session",
    ] {
        assert!(text.contains(part), "first prompt lacks {part}: {text}");
    }
}
