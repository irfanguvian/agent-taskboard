use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app_with};

const ONE_RUNNING_NEEDS: u8 = 19;

fn low_ram_app() -> TestApp {
    test_app_with(|config| {
        config.max_running = usize::MAX;
        config.min_free_percent = 12;
        config.total_ram_mb = 8192;
    })
}

async fn app_with_one_running(finished: usize) -> TestApp {
    let t = low_ram_app();
    t.set_free(90);
    for n in 1..=finished {
        t.started_session(&format!("Finished {n}"), "/work/repos/shop")
            .await;
        t.post(&format!("/api/sessions/{n}/done"), json!({})).await;
    }
    t.started_session("Busy", "/work/repos/shop").await;
    t.advance(61);
    t.set_free(18);
    t
}

async fn is_queued(t: &TestApp, id: i64) -> bool {
    t.session(id).await["queued"] == true
}

#[tokio::test]
async fn s1_a_reopened_ticket_starts_at_18_percent_while_a_new_one_waits() {
    let t = app_with_one_running(1).await;
    let new = t.new_session("New", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let (status, reopened) = t.post("/api/sessions/1/reopen", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reopened["resumed_by_hand"], true);
    assert_eq!(t.session(new).await["resumed_by_hand"], false);
    assert_eq!(t.status().await["queue_needs_percent"], ONE_RUNNING_NEEDS);

    t.app.tick().await;
    assert_eq!(t.session(1).await["phase"], "final");
    assert!(is_queued(&t, new).await);
}

#[tokio::test]
async fn s2_a_paused_ticket_resumed_by_hand_starts_but_resume_all_keeps_the_ram_guess() {
    let t = app_with_one_running(0).await;
    t.set_free(90);
    t.started_session("Paused", "/work/repos/shop").await;
    t.started_session("Stopped", "/work/repos/shop").await;
    t.post("/api/sessions/2/pause", json!({})).await;
    t.post("/api/sessions/3/stop", json!({})).await;
    t.advance(61);
    t.set_free(18);

    t.post("/api/resume-all", json!({})).await;
    t.app.tick().await;
    assert!(is_queued(&t, 3).await, "resume all still needs the guess");

    t.post("/api/sessions/2/resume", json!({})).await;
    t.app.tick().await;
    assert!(!is_queued(&t, 2).await);
    assert!(is_queued(&t, 3).await);
}

#[tokio::test]
async fn s3_below_the_12_percent_floor_a_resumed_ticket_waits_and_starts_at_the_floor() {
    let t = app_with_one_running(1).await;
    t.set_free(11);
    t.post("/api/sessions/1/reopen", json!({})).await;
    t.app.tick().await;
    assert!(is_queued(&t, 1).await);

    t.set_free(12);
    t.app.tick().await;
    assert!(!is_queued(&t, 1).await);
}

#[tokio::test]
async fn s4_two_resumed_tickets_start_a_minute_apart_when_ram_is_short() {
    let t = app_with_one_running(2).await;
    t.post("/api/sessions/1/reopen", json!({})).await;
    t.post("/api/sessions/2/reopen", json!({})).await;
    t.app.tick().await;
    t.app.tick().await;
    assert!(!is_queued(&t, 1).await);
    assert!(is_queued(&t, 2).await);

    t.advance(61);
    t.app.tick().await;
    assert!(!is_queued(&t, 2).await);
}

#[tokio::test]
async fn s5_a_ticket_whose_claude_has_exited_does_not_hold_the_queue() {
    let t = app_with_one_running(0).await;
    t.herdr.set_agent("tb-1", "p1", AgentState::Idle);
    t.app.poll().await;
    let new = t.new_session("New", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    assert!(is_queued(&t, new).await, "a live Claude holds the queue");

    t.herdr.agents.lock().unwrap().clear();
    t.app.poll().await;
    assert_eq!(t.status().await["queue_needs_percent"], 12);
    t.app.tick().await;
    assert!(!is_queued(&t, new).await);
}

#[tokio::test]
async fn s6_a_ticket_resumed_long_after_its_first_start_is_not_called_dead_right_away() {
    let t = app_with_one_running(1).await;
    t.advance(3600);
    t.post("/api/sessions/1/reopen", json!({})).await;
    t.app.tick().await;
    t.herdr.set_agent("tb-2", "p2", AgentState::Idle);
    t.app.poll().await;
    assert_ne!(t.session(1).await["state"], Value::from("gone"));

    t.advance(61);
    t.app.poll().await;
    assert_eq!(t.session(1).await["state"], "gone");
}
