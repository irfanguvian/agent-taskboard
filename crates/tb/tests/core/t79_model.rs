use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{Call, TestApp};
use crate::runs::{go, restarted, runs_app, until_claude_starts};

async fn chosen(t: &TestApp) -> (Value, Value) {
    let (status, settings) = t.get("/api/settings").await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    (settings["model"].clone(), settings["effort"].clone())
}

fn last_start(t: &TestApp) -> Vec<String> {
    t.herdr
        .calls()
        .into_iter()
        .rev()
        .find_map(|call| match call {
            Call::AgentStart { args, .. } => Some(args[1..5].to_vec()),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn m1_m2_opus_5_6_high_is_the_default_and_a_choice_is_kept() {
    let t = runs_app();
    assert_eq!(chosen(&t).await, (json!("claude-opus-5-6"), json!("high")));
    let names = t.get("/api/settings").await.1["models"].clone();
    assert_eq!(
        names[0],
        json!({"id": "claude-opus-5-6", "name": "Opus 5.6"})
    );
    go(&t, "one", "Shop").await;
    until_claude_starts(&t, 1).await;
    assert_eq!(
        last_start(&t),
        ["--model", "claude-opus-5-6", "--effort", "high"]
    );

    let choice = json!({"model": "claude-sonnet-5-6", "effort": "medium"});
    let (status, reply) = t.post("/api/settings", choice).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let after = restarted(&t);
    assert_eq!(
        chosen(&after).await,
        (json!("claude-sonnet-5-6"), json!("medium"))
    );
    go(&after, "two", "Shop").await;
    until_claude_starts(&after, 2).await;
    assert_eq!(
        last_start(&after),
        ["--model", "claude-sonnet-5-6", "--effort", "medium"]
    );
}

#[tokio::test]
async fn m3_a_model_or_effort_that_cannot_be_is_refused() {
    let t = runs_app();
    for bad in [
        json!({"model": "x; rm", "effort": "high"}),
        json!({"model": "--resume", "effort": "high"}),
        json!({"model": "", "effort": "high"}),
        json!({"model": "claude-opus-5-6", "effort": "huge"}),
    ] {
        let (status, _) = t.post("/api/settings", bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(chosen(&t).await, (json!("claude-opus-5-6"), json!("high")));
}

#[tokio::test]
async fn m4_tb_model_shows_and_changes_it() {
    let t = runs_app();
    let url = t.serve().await;
    let shown = t.tb(&url, None, &["model"]).await;
    assert_eq!(
        (shown.code, shown.stdout.as_str()),
        (0, "claude-opus-5-6 high\n")
    );
    let changed = t
        .tb(&url, None, &["model", "claude-sonnet-5-6", "medium"])
        .await;
    assert_eq!(
        (changed.code, changed.stdout.as_str()),
        (0, "claude-sonnet-5-6 medium\n")
    );
    let only_effort = t.tb(&url, None, &["model", "xhigh"]).await;
    assert_eq!(only_effort.stdout, "claude-sonnet-5-6 xhigh\n");
    assert_eq!(
        chosen(&t).await,
        (json!("claude-sonnet-5-6"), json!("xhigh"))
    );
    assert_eq!(t.tb(&url, None, &["model", "huge", "words"]).await.code, 1);
}
