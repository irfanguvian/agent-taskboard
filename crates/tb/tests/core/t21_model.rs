use serde_json::json;

use crate::common::{Call, test_app, test_app_with};

fn start_args(calls: &[Call]) -> Vec<Vec<String>> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::AgentStart { args, .. } => Some(args.clone()),
            _ => None,
        })
        .collect()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn e2_sessions_and_first_mate_start_on_opus_5_6_high_effort_by_default() {
    assert_eq!(
        tb::Config::new(std::path::Path::new("/work/data")).model,
        "claude-opus-5-6"
    );
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let expected = strings(&[
        "--dangerously-skip-permissions",
        "--model",
        "claude-opus-5-6",
        "--effort",
        "high",
    ]);
    assert_eq!(
        start_args(&t.herdr.calls()),
        vec![expected.clone(), expected]
    );
}

#[tokio::test]
async fn e2_model_comes_from_the_config() {
    let t = test_app_with(|config| config.model = "test-model".to_string());
    t.started_session("Fix login", "/work/repos/shop").await;
    assert_eq!(
        start_args(&t.herdr.calls()),
        vec![strings(&[
            "--dangerously-skip-permissions",
            "--model",
            "test-model",
            "--effort",
            "high"
        ])]
    );
}
