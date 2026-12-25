use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, run_tb, test_app_with};

const BOARD_PAGE: [(&str, &str); 2] = [
    ("host", "127.0.0.1:7788"),
    ("origin", "http://127.0.0.1:7788"),
];

async fn app_with_one_running(free: u8) -> TestApp {
    let t = test_app_with(|config| {
        config.max_running = usize::MAX;
        config.min_free_percent = 12;
        config.total_ram_mb = 8192;
    });
    t.set_free(90);
    t.started_session("Busy", "/work/repos/shop").await;
    t.advance(61);
    t.set_free(free);
    t
}

async fn made_on_the_board(t: &TestApp, title: &str) -> i64 {
    let ticket = json!({"title": title, "repo": "/work/repos/shop", "orchestrator": true});
    let (status, _, body) = t
        .send("POST", "/api/sessions", &BOARD_PAGE, Some(ticket))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let ticket: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(ticket["made_by_hand"], true);
    ticket["id"].as_i64().unwrap()
}

async fn made_by_a_session(t: &TestApp, title: &str) -> i64 {
    let ticket = t.new_session(title, "/work/repos/shop").await;
    assert_eq!(ticket["made_by_hand"], false);
    ticket["id"].as_i64().unwrap()
}

async fn is_queued(t: &TestApp, id: i64) -> bool {
    t.session(id).await["queued"] == true
}

#[tokio::test]
async fn w1_a_ticket_from_the_board_starts_at_18_percent_while_one_from_a_session_waits() {
    let t = app_with_one_running(18).await;
    let other = made_by_a_session(&t, "From a session").await;
    let mine = made_on_the_board(&t, "Mine").await;
    t.app.tick().await;
    assert!(!is_queued(&t, mine).await);
    assert!(is_queued(&t, other).await);
}

#[tokio::test]
async fn w2_below_12_percent_it_waits_and_at_12_percent_it_starts() {
    let t = app_with_one_running(11).await;
    let mine = made_on_the_board(&t, "Mine").await;
    t.app.tick().await;
    assert!(is_queued(&t, mine).await);
    t.set_free(12);
    t.app.tick().await;
    assert!(!is_queued(&t, mine).await);
}

#[tokio::test]
async fn w3_two_of_them_start_a_minute_apart_when_ram_is_short() {
    let t = app_with_one_running(18).await;
    let first = made_on_the_board(&t, "First").await;
    let second = made_on_the_board(&t, "Second").await;
    t.app.tick().await;
    t.app.tick().await;
    assert!(!is_queued(&t, first).await);
    assert!(is_queued(&t, second).await);
    t.advance(61);
    t.app.tick().await;
    assert!(!is_queued(&t, second).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn w4_tb_new_typed_by_him_starts_at_18_percent_and_one_typed_by_claude_waits() {
    let t = app_with_one_running(18).await;
    let url = t.serve().await;
    let made = tokio::task::spawn_blocking(move || {
        [("Claude", "1"), ("He", "")].map(|(title, claude)| {
            let args = ["new", title, "--repo", "/work/repos/shop"];
            let run = run_tb(&url, None, &[("CLAUDECODE", claude)], &args);
            assert_eq!(run.code, 0, "{}", run.stderr);
            let id = run.stdout.split_whitespace().nth(1).unwrap();
            id.parse::<i64>().unwrap()
        })
    });
    let [by_claude, by_him] = made.await.unwrap();
    t.app.tick().await;
    assert!(!is_queued(&t, by_him).await);
    assert!(is_queued(&t, by_claude).await);
}

#[tokio::test]
async fn w5_after_resume_all_it_waits_for_19_percent_like_every_other_ticket() {
    let t = app_with_one_running(90).await;
    let mine = made_on_the_board(&t, "Mine").await;
    t.app.tick().await;
    t.post(&format!("/api/sessions/{mine}/stop"), json!({}))
        .await;
    t.advance(61);
    t.set_free(18);
    t.post("/api/resume-all", json!({})).await;
    t.app.tick().await;
    assert!(is_queued(&t, mine).await);
    t.set_free(19);
    t.app.tick().await;
    assert!(!is_queued(&t, mine).await);
}

#[tokio::test]
async fn w6_the_queue_looks_at_once_when_ram_is_back_at_12_percent() {
    let t = app_with_one_running(11).await;
    made_on_the_board(&t, "Mine").await;
    t.app.kicked().await;
    let is_kicked = || async {
        tokio::time::timeout(Duration::from_millis(50), t.app.kicked())
            .await
            .is_ok()
    };
    t.app.poll().await;
    assert!(!is_kicked().await);
    t.set_free(12);
    t.app.poll().await;
    assert!(is_kicked().await);
}
