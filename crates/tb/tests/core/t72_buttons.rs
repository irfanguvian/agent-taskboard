use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::TestApp;
use crate::runs::{
    digest_button, project_id, runs_app, runs_app_with, until_claude_starts, until_state,
};

async fn press(t: &TestApp, id: i64, body: Value) -> (StatusCode, Value) {
    t.post(&format!("/api/buttons/{id}/press"), body).await
}

#[tokio::test]
async fn b1_a_button_can_be_made_changed_and_deleted_and_bad_values_are_refused() {
    let t = runs_app();
    let (shop, api) = (project_id(&t, "Shop").await, project_id(&t, "Api").await);
    let id = digest_button(&t).await;
    let (_, buttons) = t.get("/api/buttons").await;
    assert_eq!(
        buttons,
        json!([{"id": id, "name": "Digest", "icon": "case", "kind": "run", "project_id": shop, "prompt": "/digest all", "repeats": false, "every_hours": 3, "from": "10:00", "until": "22:00", "days": [true, true, true, true, true, false, false], "last_run_at": null, "next_run_at": null, "running_session_id": null}])
    );

    let changed =
        json!({"name": "Check", "icon": "chart", "project_id": api, "prompt": "check it"});
    let uri = format!("/api/buttons/{id}");
    let (status, button) = t.call("PATCH", &uri, Some(changed)).await;
    assert_eq!(status, StatusCode::OK, "{button}");
    assert_eq!(button["name"], "Check");
    assert_eq!(button["icon"], "chart");
    assert_eq!(button["project_id"], api);
    assert_eq!(button["prompt"], "check it");

    for bad in [
        json!({"name": " ", "project_id": shop, "prompt": "x"}),
        json!({"name": "A", "project_id": shop, "prompt": " "}),
        json!({"name": "A", "project_id": 99, "prompt": "x"}),
        json!({"name": "A", "project_id": shop, "prompt": "x", "icon": "<svg>"}),
    ] {
        let (status, _) = t.post("/api/buttons", bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        let (status, _) = t.call("PATCH", &uri, Some(bad.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(t.get("/api/buttons").await.1[0]["name"], "Check");

    assert_eq!(t.call("DELETE", &uri, None).await.0, StatusCode::OK);
    assert_eq!(t.get("/api/buttons").await.1, json!([]));
    assert_eq!(t.call("DELETE", &uri, None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn b2_a_press_sends_the_words_as_soon_as_claude_is_ready() {
    let t = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = digest_button(&t).await;
    let (status, reply) = press(&t, id, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    assert_eq!(reply["already_running"], false);
    assert_eq!(reply["session"]["title"], "Digest");
    assert_eq!(reply["session"]["button_id"], id);
    let run = reply["session"]["id"].as_i64().unwrap();
    until_state(&t, run, "working").await;
    assert_eq!(
        t.herdr.prompts(),
        [(format!("tb-{run}"), "/digest all".to_string())]
    );
    let button = &t.get("/api/buttons").await.1[0];
    assert_eq!(button["last_run_at"], 1_000_000);
    assert_eq!(button["running_session_id"], run);
}

#[tokio::test]
async fn b3_a_press_while_its_run_works_opens_that_run() {
    let t = runs_app();
    let id = digest_button(&t).await;
    let (_, first) = press(&t, id, json!({})).await;
    until_claude_starts(&t, 1).await;
    for _ in 0..2 {
        let (status, second) = press(&t, id, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{second}");
        assert_eq!(second["already_running"], true);
        assert_eq!(second["session"]["id"], first["session"]["id"]);
    }
    until_state(&t, first["session"]["id"].as_i64().unwrap(), "working").await;
    assert_eq!(t.herdr.starts().len(), 1);
}

#[tokio::test]
async fn b4_a_press_under_12_percent_asks_first() {
    let t = runs_app();
    let id = digest_button(&t).await;
    t.set_free(11);
    let (status, reply) = press(&t, id, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["low_ram"]["free"], 11);
    assert!(t.herdr.calls().is_empty());
    let (status, reply) = press(&t, id, json!({"force": true})).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
}

#[tokio::test]
async fn b5_a_press_after_a_failed_start_replaces_the_failed_run() {
    let t = runs_app();
    let id = digest_button(&t).await;
    *t.herdr.fail_start_once.lock().unwrap() = Some("herdr is not running".into());
    let (_, first) = press(&t, id, json!({})).await;
    let failed = first["session"]["id"].as_i64().unwrap();
    until_state(&t, failed, "not_started").await;
    let (status, second) = press(&t, id, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    let run = second["session"]["id"].as_i64().unwrap();
    assert_ne!(run, failed);
    until_state(&t, run, "working").await;
    assert_eq!(t.session(failed).await["phase"], "done");
    assert_eq!(t.status().await["needs_you"], 0);
    assert_eq!(
        t.herdr.prompts(),
        [(format!("tb-{run}"), "/digest all".to_string())]
    );
}
