use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;
use tb::system::ProcessRow;

use crate::common::{Call, TestApp};
use crate::runs::{SHOP, look_until, pane_hook, restarted, runs_app, stop_event};

const PANE: &str = "w7:p1";

fn event(name: &str) -> Value {
    json!({"hook_event_name": name, "session_id": "his"})
}

fn show(t: &TestApp, state: AgentState) {
    t.herdr.set_panes(&[(PANE, SHOP, "Fix the login", state)]);
}

async fn own_session(t: &TestApp) -> Value {
    t.get("/api/herdr").await.1[0].clone()
}

async fn ask_color(t: &TestApp) {
    let mut asked = event("PreToolUse");
    asked["tool_name"] = json!("AskUserQuestion");
    asked["tool_input"] = json!({"questions": [{"question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]}]});
    pane_hook(t, PANE, asked).await;
    show(t, AgentState::Blocked);
    t.app.poll().await;
}

async fn end_with(t: &TestApp, message: &str) {
    let mut stop = stop_event(message);
    stop["session_id"] = json!("his");
    pane_hook(t, PANE, stop).await;
    show(t, AgentState::Done);
    t.app.poll().await;
}

#[tokio::test]
async fn o1_a_question_in_his_own_session_can_be_answered_on_the_board() {
    let t = runs_app();
    ask_color(&t).await;
    let own = own_session(&t).await;
    assert_eq!(own["question"], "Which color?");
    assert_eq!(own["quick"], json!(["Red", "Blue"]));
    assert_eq!(own["waiting_since"], 1_000_000);
    assert_eq!(t.status().await["needs_you"], 1);
    assert_eq!(t.notify_count(), 0);

    let answer = json!({"pane": PANE, "text": "Blue"});
    let (status, reply) = t.post("/api/herdr/send", answer).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(
        t.herdr.calls(),
        [Call::SendKeys {
            pane: PANE.into(),
            keys: vec!["2".into()]
        }]
    );
    assert_eq!(own_session(&t).await["question"], Value::Null);

    *t.herdr.fail_prompt_once.lock().unwrap() =
        Some("agent is blocked and requires interactive input (agent_blocked)".into());
    let words = json!({"pane": PANE, "text": "Green"});
    assert_eq!(t.post("/api/herdr/send", words).await.0, StatusCode::OK);
    assert_eq!(
        t.herdr.calls()[2],
        Call::SendKeys {
            pane: PANE.into(),
            keys: vec!["esc".into()]
        }
    );
    assert_eq!(t.herdr.prompts().last().unwrap().1, "Green");
}

#[tokio::test]
async fn o2_o3_a_finished_session_is_unread_until_he_looks() {
    let t = runs_app();
    end_with(&t, "Verdict: PASS. The login works.").await;
    let own = own_session(&t).await;
    assert_eq!(own["unread"], true);
    assert_eq!(own["state"], "idle");
    assert_eq!(own["verdict"]["word"], "PASS");
    assert_eq!(own["verdict"]["text"], "The login works.");

    show(&t, AgentState::Idle);
    t.app.poll().await;
    let own = own_session(&t).await;
    assert_eq!(own["unread"], false);
    assert_eq!(own["verdict"]["word"], "PASS");

    end_with(&t, "Verdict: PASS. The form works.").await;
    assert_eq!(own_session(&t).await["unread"], true);
    let (status, _) = t.post("/api/herdr/done", json!({"pane": PANE})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own_session(&t).await["unread"], false);
    let (status, _) = t.post("/api/herdr/done", json!({"pane": "w9:p9"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    ask_color(&t).await;
    pane_hook(&t, PANE, event("UserPromptSubmit")).await;
    show(&t, AgentState::Working);
    t.app.poll().await;
    let own = own_session(&t).await;
    assert_eq!(own["question"], Value::Null);
    assert_eq!(own["verdict"], Value::Null);
    assert_eq!(own["unread"], false);
}

#[tokio::test]
async fn o4_his_session_shows_its_ram_and_start_time() {
    let t = runs_app();
    let row = |pid, ppid, mb: u64, elapsed_secs, command: &str| ProcessRow {
        pid,
        ppid,
        rss_kb: mb * 1024,
        elapsed_secs,
        command: command.into(),
    };
    *t.processes.rows.lock().unwrap() = vec![
        row(100, 1, 4, Some(9000), "-zsh"),
        row(101, 100, 400, Some(600), "claude --resume his"),
        row(102, 101, 96, Some(5), "node server.js"),
        row(200, 1, 900, Some(5), "claude"),
    ];
    t.herdr.shell_pids.lock().unwrap().insert(PANE.into(), 100);
    show(&t, AgentState::Working);
    t.app.poll().await;
    t.app.poll().await;
    let own = own_session(&t).await;
    assert_eq!(own["ram_mb"], 500);
    assert_eq!(own["started_at"], 1_000_000 - 600);
}

#[tokio::test]
async fn o5_o6_his_session_is_never_touched_and_survives_a_restart() {
    let t = runs_app();
    end_with(&t, "Verdict: PASS. The login works.").await;
    t.set_free(5);
    look_until(&t, 1_000_000 + 1800).await;
    assert!(t.herdr.calls().is_empty(), "{:?}", t.herdr.calls());

    let after = restarted(&t);
    after.app.poll().await;
    let own = own_session(&after).await;
    assert_eq!(own["verdict"]["text"], "The login works.");
    assert_eq!(own["unread"], true);
}
