use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app, test_app_with};

async fn agent(t: &TestApp, id: i64, pane: &str, state: AgentState) {
    t.herdr.set_agent(&format!("tb-{id}"), pane, state);
    t.app.poll().await;
}

async fn phase(t: &TestApp, pane: &str, phase: &str) {
    let (status, body) = t
        .post("/api/phase", json!({"pane": pane, "phase": phase}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn works_again_after_final() -> TestApp {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    phase(&t, "p1", "final").await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    assert_eq!(t.session(1).await["phase"], "final");
    agent(&t, 1, "p1", AgentState::Working).await;
    assert_eq!(t.session(1).await["phase"], "working");
    t
}

#[tokio::test]
async fn w1_a_final_ticket_that_works_again_is_working_then_final_again() {
    let t = works_again_after_final().await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    assert_eq!(t.session(1).await["phase"], "final");
    agent(&t, 1, "p1", AgentState::Working).await;
    assert_eq!(t.session(1).await["phase"], "working");
}

#[tokio::test]
async fn w1_a_ticket_still_finishing_its_final_turn_stays_final() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    agent(&t, 1, "p1", AgentState::Working).await;
    phase(&t, "p1", "final").await;
    agent(&t, 1, "p1", AgentState::Working).await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn w2_a_ticket_that_waits_on_the_user_stays_working() {
    let t = works_again_after_final().await;
    t.post("/api/waiting", json!({"pane": "p1", "on": true}))
        .await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    assert_eq!(t.session(1).await["phase"], "working");
}

#[tokio::test]
async fn w2_a_reported_step_wins() {
    for step in ["reviewing", "working"] {
        let t = works_again_after_final().await;
        phase(&t, "p1", step).await;
        agent(&t, 1, "p1", AgentState::Idle).await;
        assert_eq!(t.session(1).await["phase"], step);
    }
}

#[tokio::test]
async fn w2_a_background_shell_keeps_it_working_until_it_ends() {
    let t = works_again_after_final().await;
    t.herdr
        .shell_pids
        .lock()
        .unwrap()
        .insert("p1".to_string(), 100);
    t.processes.set_commands(&[
        (100, 1, 1024, "claude"),
        (
            101,
            100,
            1024,
            "/bin/zsh -c source /Users/x/.claude/shell-snapshots/snapshot-zsh-1.sh && eval 'cargo test' < /dev/null",
        ),
    ]);
    t.app.poll().await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    assert_eq!(t.session(1).await["phase"], "working");

    t.processes.set_commands(&[(100, 1, 1024, "claude")]);
    t.app.poll().await;
    t.app.poll().await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn w3_a_ticket_whose_agent_is_gone_goes_back_to_final() {
    let t = works_again_after_final().await;
    t.herdr.agents.lock().unwrap().clear();
    t.app.poll().await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn w3_a_stop_while_it_works_again_remembers_final() {
    let t = works_again_after_final().await;
    t.post("/api/sessions/1/stop", json!({})).await;
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn w4_the_first_mate_does_not_move() {
    let t = test_app();
    t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    phase(&t, "p1", "final").await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    agent(&t, 1, "p1", AgentState::Working).await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn w4_a_worker_that_works_again_keeps_its_resting_lead_quiet() {
    let t = test_app_with(|config| config.max_running = 6);
    t.post(
        "/api/sessions",
        json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
    )
    .await;
    t.app.tick().await;
    t.post(
        "/api/jobs",
        json!({"title": "Job", "repo": "/work/repos/shop", "pane": "p1", "parts": [
            {"title": "Part", "scope": "a/", "goal": "a", "done_check": "true"}
        ]}),
    )
    .await;
    t.app.tick().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;
    phase(&t, "p2", "final").await;
    agent(&t, 1, "p1", AgentState::Idle).await;
    agent(&t, 2, "p2", AgentState::Idle).await;
    assert_eq!(t.session(1).await["waiting"], true);
    agent(&t, 2, "p2", AgentState::Working).await;
    assert_eq!(t.session(1).await["waiting"], false);
    agent(&t, 2, "p2", AgentState::Idle).await;
    assert_eq!(t.session(1).await["waiting"], true);
}
