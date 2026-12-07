use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::test_app;

#[tokio::test]
async fn r7_ask_user_question_waits_and_its_answer_clears() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(t.session(id).await["waiting"], false);

    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);
    assert!(t.notifier.0.lock().unwrap()[0].1.contains("Fix login"));
    assert_eq!(t.status().await["waiting"], 1);

    t.hook(
        "p1",
        json!({"hook_event_name": "PostToolUse", "tool_name": "Bash"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], true);

    t.hook(
        "p1",
        json!({"hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], false);
    assert_eq!(t.status().await["waiting"], 0);
}

#[tokio::test]
async fn r7_notification_waits_and_next_tool_or_prompt_clears() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], true);
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "again"}),
    )
    .await;
    assert_eq!(t.notify_count(), 1);

    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Read"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], false);

    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "waiting"}),
    )
    .await;
    assert_eq!(t.notify_count(), 2);
    t.hook(
        "p1",
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "go on"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], false);
}

#[tokio::test]
async fn r7_herdr_blocked_waits_until_herdr_unblocks() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let name = format!("tb-{id}");

    t.herdr.set_agent(&name, "p1", AgentState::Blocked);
    t.app.poll().await;
    assert_eq!(t.session(id).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);

    t.app.poll().await;
    assert_eq!(t.notify_count(), 1);

    t.herdr.set_agent(&name, "p1", AgentState::Working);
    t.app.poll().await;
    let session = t.session(id).await;
    assert_eq!(session["waiting"], false);
    assert_eq!(session["state"], "working");
}

#[tokio::test]
async fn r7_tb_waiting_holds_until_turned_off() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    let (status, _) = t
        .post("/api/waiting", json!({"pane": "p1", "on": true}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(id).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);

    t.hook(
        "p1",
        json!({"hook_event_name": "PostToolUse", "tool_name": "Bash"}),
    )
    .await;
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Bash"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], true);

    t.post("/api/waiting", json!({"pane": "p1", "on": false}))
        .await;
    assert_eq!(t.session(id).await["waiting"], false);
}

#[tokio::test]
async fn r7_events_from_a_pane_that_is_no_session_are_ignored() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;

    let status = t
        .hook(
            "p-none",
            json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.notify_count(), 0);
    assert_eq!(t.status().await["waiting"], 0);
    assert_eq!(
        t.post("/api/waiting", json!({"pane": "p-none", "on": true}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn r7_notification_during_an_open_question_keeps_the_question_wait() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "waiting"}),
    )
    .await;
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Read"}),
    )
    .await;
    let session = t.session(id).await;
    assert_eq!(session["waiting"], true);
    assert_eq!(session["waiting_source"], "ask");
    assert_eq!(t.notify_count(), 1);

    t.hook(
        "p1",
        json!({"hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], false);
}
