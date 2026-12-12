use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn e6_a_message_with_no_live_mate_starts_one_and_ends_its_first_prompt() {
    let t = test_app();
    let (status, mate) = t
        .post("/api/firstmate/message", json!({"text": "work on harbor"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{mate}");
    assert_eq!(mate["first_mate"], true);
    t.app.tick().await;
    let prompts = t.herdr.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].1.contains("firstmate skill"));
    assert!(prompts[0].1.ends_with("work on harbor"), "{}", prompts[0].1);
    for verb in [
        "tb priority",
        "tb stop",
        "tb resume",
        "tb update",
        "tb remind",
    ] {
        assert!(prompts[0].1.contains(verb), "first prompt lacks {verb}");
    }
}

#[tokio::test]
async fn e6_a_message_to_a_live_mate_is_typed_into_it() {
    let t = test_app();
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let name = format!("tb-{}", mate["id"]);
    let (status, _) = t
        .post(
            "/api/firstmate/message",
            json!({"text": "put harbor first"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t.herdr.prompts().last().unwrap(),
        &(name, "put harbor first".to_string())
    );
    assert_eq!(
        t.post("/api/firstmate/message", json!({"text": ""}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn e6_only_the_mate_posts_updates_and_the_newest_comes_first() {
    let t = test_app();
    let (_, empty) = t.get("/api/firstmate").await;
    assert_eq!(empty, json!({"session": null, "updates": []}));

    t.started_session("Fix login", "/work/repos/shop").await;
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    t.set_now(10000);
    let (status, _) = t
        .post(
            "/api/updates",
            json!({"pane": "p2", "text": "Part 1 is Final"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    t.set_now(10060);
    t.post(
        "/api/updates",
        json!({"pane": "p2", "text": "Part 2 is Final"}),
    )
    .await;
    assert_eq!(
        t.post(
            "/api/updates",
            json!({"pane": "p1", "text": "not the mate"})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for n in 0..25 {
        t.post(
            "/api/updates",
            json!({"pane": "p2", "text": format!("n{n}")}),
        )
        .await;
    }
    let (status, body) = t.get("/api/firstmate").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["session"]["id"], mate["id"]);
    let updates = body["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 20);
    assert_eq!(updates[0]["text"], "n24");
    assert_eq!(updates[0]["at"], 10060);
}
