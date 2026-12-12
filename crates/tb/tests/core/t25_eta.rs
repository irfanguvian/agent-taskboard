use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app};

#[tokio::test]
async fn e8_a_session_sets_its_own_finish_time() {
    let t = test_app();
    t.set_now(10000);
    t.started_session("Fix login", "/work/repos/shop").await;
    let (status, _) = t.post("/api/eta", json!({"pane": "p1", "at": 13600})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        t.session(1).await["eta"],
        json!({"at": 13600, "guess": false})
    );
    assert_eq!(
        t.post("/api/eta", json!({"pane": "p1", "at": 9000}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post("/api/eta", json!({"pane": "p-none", "at": 13600}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

async fn finished_runs(t: &TestApp, ends: &[i64]) {
    t.set_now(100);
    for (index, _) in ends.iter().enumerate() {
        t.new_session(&format!("Run {index}"), "/work/repos/shop")
            .await;
    }
    t.app.tick().await;
    for (index, end) in ends.iter().enumerate() {
        t.set_now(*end);
        t.post(&format!("/api/sessions/{}/done", index + 1), json!({}))
            .await;
    }
}

async fn started_at_2000(t: &TestApp) -> Value {
    t.set_now(2000);
    let session = t.new_session("Later", "/work/repos/shop").await;
    t.app.tick().await;
    t.session(session["id"].as_i64().unwrap()).await
}

#[tokio::test]
async fn e8_guess_is_start_plus_median_run_time_of_odd_count() {
    let t = test_app();
    finished_runs(&t, &[700, 1300, 1900]).await;
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    t.set_now(1950);
    t.post(&format!("/api/sessions/{}/done", mate["id"]), json!({}))
        .await;
    let later = started_at_2000(&t).await;
    assert_eq!(later["eta"], json!({"at": 3200, "guess": true}));
}

#[tokio::test]
async fn e8_guess_uses_the_mean_of_the_two_middles_for_even_count() {
    let t = test_app();
    finished_runs(&t, &[700, 1300]).await;
    let later = started_at_2000(&t).await;
    assert_eq!(later["eta"], json!({"at": 2900, "guess": true}));
}

#[tokio::test]
async fn e8_no_history_and_queued_sessions_have_no_eta() {
    let t = test_app();
    let started = t.started_session("Fix login", "/work/repos/shop").await;
    assert!(started["eta"].is_null(), "{started}");
    t.set_free(20);
    let queued = t.new_session("Queued", "/work/repos/shop").await;
    assert!(t.session(queued["id"].as_i64().unwrap()).await["eta"].is_null());
}

#[test]
fn e8_cli_turns_a_clock_time_into_the_next_such_moment() {
    let now = 1_796_698_800;
    let offset = 25_200;
    assert_eq!(
        tb::cli::eta_from_clock(now, offset, "16:00").unwrap(),
        1_796_720_400
    );
    assert_eq!(
        tb::cli::eta_from_clock(now, offset, "09:00").unwrap(),
        1_796_781_600
    );
    assert!(tb::cli::eta_from_clock(now, offset, "25:00").is_err());
    assert!(tb::cli::eta_from_clock(now, offset, "9").is_err());
}
