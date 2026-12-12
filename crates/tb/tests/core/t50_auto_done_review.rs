use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app, test_app_with};

const HOUR: i64 = 3600;

fn ram_only_app() -> TestApp {
    test_app_with(|config| {
        config.max_running = usize::MAX;
        config.min_free_percent = 12;
        config.total_ram_mb = 8192;
    })
}

async fn is_running(t: &TestApp, id: i64) -> bool {
    let session = t.session(id).await;
    session["queued"] == false && session["stopped"] == false
}

#[tokio::test]
async fn v1_resumed_sessions_count_as_starting_so_a_resume_all_cannot_start_them_all_at_once() {
    let t = ram_only_app();
    t.set_free(90);
    let mut ids = Vec::new();
    for n in 1..=4 {
        ids.push(
            t.new_session(&format!("Task {n}"), "/work/repos/shop")
                .await["id"]
                .as_i64()
                .unwrap(),
        );
    }
    t.app.tick().await;
    t.advance(120);
    for id in &ids {
        let (status, body) = t.post(&format!("/api/sessions/{id}/stop"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    t.set_free(40);
    for id in &ids {
        t.post(&format!("/api/sessions/{id}/resume"), json!({}))
            .await;
    }
    t.app.tick().await;
    let mut running = 0;
    for id in &ids {
        if is_running(&t, *id).await {
            running += 1;
        }
    }
    assert_eq!(running, 2, "40 - 11 - 11 = 18 ok, a third would leave 7");
}

#[tokio::test]
async fn v2_an_orchestrator_with_a_working_worker_is_not_auto_done() {
    let t = test_app();
    let (_, lead) = t
        .post(
            "/api/sessions",
            json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Do it", "orchestrator": true}),
        )
        .await;
    let lead_id = lead["id"].as_i64().unwrap();
    t.app.tick().await;
    let lead_pane = t.session(lead_id).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, worker) = t
        .post(
            "/api/sessions",
            json!({"title": "Worker", "repo": "/work/repos/shop", "prompt": "Part", "pane": lead_pane}),
        )
        .await;
    let worker_id = worker["id"].as_i64().unwrap();
    t.app.tick().await;
    let worker_pane = t.session(worker_id).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    t.post("/api/phase", json!({"pane": lead_pane, "phase": "final"}))
        .await;
    t.post(
        "/api/phase",
        json!({"pane": worker_pane, "phase": "working"}),
    )
    .await;
    t.herdr
        .set_agent(&format!("tb-{lead_id}"), &lead_pane, AgentState::Idle);
    t.herdr
        .set_agent(&format!("tb-{worker_id}"), &worker_pane, AgentState::Idle);
    t.app.poll().await;

    t.advance(6 * HOUR);
    t.app.sweep_pages().await;
    assert_eq!(t.session(lead_id).await["phase"], "final");

    t.post("/api/phase", json!({"pane": worker_pane, "phase": "final"}))
        .await;
    t.advance(6 * HOUR);
    t.app.sweep_pages().await;
    assert_eq!(t.session(lead_id).await["phase"], "done");
}

#[tokio::test]
async fn v3_a_working_session_whose_herdr_agent_is_gone_is_still_auto_done() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let id = session["id"].as_i64().unwrap();
    let pane = session["pane_id"].as_str().unwrap().to_string();
    t.post("/api/phase", json!({"pane": pane, "phase": "final"}))
        .await;
    t.herdr
        .set_agent(&format!("tb-{id}"), &pane, AgentState::Working);
    t.app.poll().await;
    assert_eq!(t.session(id).await["state"], "working");

    t.herdr.agents.lock().unwrap().clear();
    t.app.poll().await;
    t.advance(5 * HOUR + 60);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "done");
}

#[tokio::test]
async fn v4_the_first_mate_in_final_is_never_auto_done() {
    let t = test_app();
    t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let (_, view) = t.get("/api/firstmate").await;
    let mate_id = view["session"]["id"].as_i64().unwrap();
    let pane = t.session(mate_id).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, body) = t
        .post("/api/phase", json!({"pane": pane, "phase": "final"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    t.advance(6 * HOUR);
    t.app.sweep_pages().await;
    assert_eq!(t.session(mate_id).await["phase"], "final");
}
