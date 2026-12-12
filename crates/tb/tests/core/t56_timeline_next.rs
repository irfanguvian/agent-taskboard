use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app, test_app_with};

async fn lead(t: &TestApp) {
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "V2.3 tickets", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    t.app.tick().await;
}

async fn one_worker(t: &TestApp) {
    let (status, body) = t
        .post(
            "/api/jobs",
            json!({"title": "V2.3", "repo": "/work/repos/shop", "pane": "p1", "parts": [
                {"title": "Entries", "scope": "a/", "goal": "a", "done_check": "true"}
            ]}),
        )
        .await;
    assert!(status.is_success(), "{body}");
    t.app.tick().await;
}

#[tokio::test]
async fn n3_the_timeline_tells_the_lead_and_its_workers_story_newest_first() {
    let t = test_app_with(|config| config.max_running = 6);
    lead(&t).await;
    for (now, pane, phase) in [
        (1_000_010, "p1", "planning"),
        (1_000_020, "p1", "planning"),
        (1_000_030, "p1", "working"),
    ] {
        t.set_now(now);
        t.post("/api/phase", json!({"pane": pane, "phase": phase}))
            .await;
    }
    t.set_now(1_000_040);
    one_worker(&t).await;
    for (now, phase) in [(1_000_050, "working"), (1_000_060, "final")] {
        t.set_now(now);
        t.post("/api/phase", json!({"pane": "p2", "phase": phase}))
            .await;
    }

    let (status, story) = t.get("/api/sessions/1/timeline").await;
    assert_eq!(status, StatusCode::OK, "{story}");
    let worker = json!({"id": 2, "title": "Entries"});
    let told: Vec<(Value, Value, Value)> = story
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let detail = if entry["kind"] == "phase" {
                entry["detail"].clone()
            } else {
                Value::Null
            };
            (entry["kind"].clone(), detail, entry["session"].clone())
        })
        .collect();
    assert_eq!(
        told,
        vec![
            (json!("phase"), json!("final"), worker.clone()),
            (json!("created"), Value::Null, worker),
            (json!("phase"), json!("working"), Value::Null),
            (json!("phase"), json!("planning"), Value::Null),
            (json!("started"), Value::Null, Value::Null),
        ]
    );
    assert_eq!(story[0]["at"], 1_000_060);
    assert_eq!(
        t.get("/api/sessions/99/timeline").await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn n4_up_next_is_replaced_cleared_and_kept_out_of_the_updates() {
    let t = test_app();
    lead(&t).await;
    assert_eq!(t.session(1).await["up_next"], json!([]));
    let first = json!([
        {"title": "SIB-981", "why": "starts after SIB-980"},
        {"title": "SIB-982", "why": ""}
    ]);
    let (status, body) = t
        .post("/api/next", json!({"pane": "p1", "items": first}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.session(1).await["up_next"], first);

    let second = json!([{"title": "SIB-982", "why": "blocked: AI decision"}]);
    t.post("/api/next", json!({"pane": "p1", "items": second}))
        .await;
    assert_eq!(t.session(1).await["up_next"], second);
    assert_eq!(t.get("/api/sessions/1/updates").await.1, json!([]));

    t.post("/api/next", json!({"pane": "p1", "items": []}))
        .await;
    assert_eq!(t.session(1).await["up_next"], json!([]));
}

#[tokio::test]
async fn n4_up_next_refuses_workers_strangers_and_bad_items() {
    let t = test_app_with(|config| config.max_running = 6);
    lead(&t).await;
    one_worker(&t).await;
    let good = json!([{"title": "SIB-981", "why": ""}]);
    for (pane, expected) in [
        ("p2", StatusCode::FORBIDDEN),
        ("p99", StatusCode::NOT_FOUND),
    ] {
        let (status, _) = t
            .post("/api/next", json!({"pane": pane, "items": good}))
            .await;
        assert_eq!(status, expected, "{pane}");
    }
    let eleven: Vec<Value> = (0..11)
        .map(|n| json!({"title": format!("T{n}"), "why": ""}))
        .collect();
    for items in [
        json!([{"title": "  ", "why": ""}]),
        json!([{"title": "x".repeat(121), "why": ""}]),
        json!([{"title": "ok", "why": "y".repeat(121)}]),
        json!([{"title": "two\nlines", "why": ""}]),
        json!(eleven),
    ] {
        let (status, _) = t
            .post("/api/next", json!({"pane": "p1", "items": items}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{items}");
    }
    assert_eq!(t.session(1).await["up_next"], json!([]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn n4_tb_next_sets_and_clears_the_list() {
    let t = test_app();
    lead(&t).await;
    assert!(t.herdr.prompts()[0].1.contains("tb next"));
    let url = t.serve().await;

    let run = t
        .tb(
            &url,
            Some("p1"),
            &["next", "SIB-981 | starts after SIB-980", "SIB-982"],
        )
        .await;
    assert_eq!(run.code, 0, "stderr {}", run.stderr);
    assert_eq!(
        t.session(1).await["up_next"],
        json!([
            {"title": "SIB-981", "why": "starts after SIB-980"},
            {"title": "SIB-982", "why": ""}
        ])
    );

    assert_eq!(t.tb(&url, Some("p1"), &["next"]).await.code, 2);
    assert_eq!(t.session(1).await["up_next"].as_array().unwrap().len(), 2);
    assert_eq!(t.tb(&url, Some("p1"), &["next", "--clear"]).await.code, 0);
    assert_eq!(t.session(1).await["up_next"], json!([]));
}
