use std::process::{Command, Stdio};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::{AgentLook, AgentState, PromptOutcome};

use crate::common::{Call, TestApp};
use crate::runs::{
    SHOP, finished_run, hook, look_until, pane_hook, runs_app, runs_app_with, set_run_agent,
    start_event, stop_event, until_state, words_event,
};

const FINISHED_AT: i64 = 1_000_000;

fn ends(t: &TestApp) -> usize {
    t.herdr
        .calls()
        .iter()
        .filter(|call| matches!(call, Call::AgentEnd { .. }))
        .count()
}

async fn asleep(t: &TestApp, id: i64) -> Value {
    t.session(id).await["asleep"].clone()
}

async fn sleeping_run(t: &TestApp) -> i64 {
    let id = finished_run(t, "fix the login").await;
    look_until(t, FINISHED_AT + 600).await;
    assert_eq!(asleep(t, id).await, true);
    id
}

async fn send(t: &TestApp, id: i64, words: &str) {
    let (status, reply) = t
        .post(&format!("/api/sessions/{id}/send"), json!({"text": words}))
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
}

#[tokio::test]
async fn s1_a_finished_run_sleeps_after_ten_quiet_minutes_and_keeps_its_place() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    look_until(&t, FINISHED_AT + 599).await;
    assert_eq!(asleep(&t, id).await, false);
    look_until(&t, FINISHED_AT + 600).await;
    let run = t.session(id).await;
    assert_eq!(run["asleep"], true);
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["closed"], false);
    assert_eq!(run["ram_mb"], Value::Null);
    let calls = t.herdr.calls();
    let end = calls
        .iter()
        .position(|call| *call == Call::AgentEnd { pane: "p1".into() })
        .unwrap();
    let Call::PaneRun { pane, command } = &calls[end + 1] else {
        panic!("{:?}", calls[end + 1]);
    };
    assert_eq!(pane, "p1");
    assert!(
        command.ends_with(" rest claude-1 claude-opus-5-6 high"),
        "{command}"
    );

    look_until(&t, FINISHED_AT + 900).await;
    assert_eq!(ends(&t), 1);
    assert_eq!(t.session(id).await["run_state"], "ready");
}

#[tokio::test]
async fn s2_low_ram_or_a_waiting_ticket_makes_it_sleep_at_once() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    t.set_free(11);
    look_until(&t, FINISHED_AT + 30).await;
    assert_eq!(asleep(&t, id).await, true);

    let t = runs_app_with(|config| config.total_ram_mb = 8192);
    let id = finished_run(&t, "fix the login").await;
    t.set_free(18);
    look_until(&t, FINISHED_AT + 30).await;
    assert_eq!(asleep(&t, id).await, false);
    t.new_session("big job", "/work/repos/api").await;
    look_until(&t, FINISHED_AT + 60).await;
    assert_eq!(asleep(&t, id).await, true);
}

#[tokio::test]
async fn s3_it_never_sleeps_while_something_would_be_lost() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    let looks = |focused, has_unsent_words| {
        t.herdr.looks.lock().unwrap().insert(
            format!("tb-{id}"),
            AgentLook {
                focused,
                has_unsent_words,
            },
        );
    };
    looks(true, false);
    look_until(&t, FINISHED_AT + 700).await;
    looks(false, true);
    look_until(&t, FINISHED_AT + 1400).await;
    looks(false, false);

    let stop = |name: &str, tasks: Value| {
        let mut event = json!({"hook_event_name": "Stop", "last_assistant_message": "Verdict: DONE. ok", "background_tasks": [], "session_crons": []});
        event[name] = tasks;
        event
    };
    hook(
        &t,
        id,
        stop(
            "background_tasks",
            json!([{"id": "b", "status": "running"}]),
        ),
    )
    .await;
    look_until(&t, FINISHED_AT + 2100).await;
    hook(&t, id, stop("session_crons", json!([{"id": "c"}]))).await;
    look_until(&t, FINISHED_AT + 2800).await;
    let mut asks = stop("session_crons", json!([]));
    asks["last_assistant_message"] = json!("Shall I go on?");
    hook(&t, id, asks).await;
    look_until(&t, FINISHED_AT + 3500).await;
    assert_eq!(ends(&t), 0);

    let ticket = t.started_session("big job", "/work/repos/api").await;
    let pane = ticket["pane_id"].as_str().unwrap().to_string();
    t.herdr.set_agent("tb-2", &pane, AgentState::Idle);
    t.set_free(5);
    look_until(&t, FINISHED_AT + 4200).await;
    assert_eq!(ends(&t), 0);
}

#[tokio::test]
async fn s4_a_message_wakes_it_in_the_same_pane_and_conversation() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    let before = t.herdr.calls().len();
    send(&t, id, "now the form").await;
    let calls = t.herdr.calls()[before..].to_vec();
    assert_eq!(
        calls[0],
        Call::SendKeys {
            pane: "p1".into(),
            keys: vec!["ctrl+c".into()]
        }
    );
    let Call::AgentStart { name, pane, args } = &calls[1] else {
        panic!("{:?}", calls[1]);
    };
    assert_eq!((name.as_str(), pane.as_str()), ("tb-1", "p1"));
    assert_eq!(args[args.len() - 2..], ["--resume", "claude-1"]);
    assert_eq!(
        t.herdr.prompts().last().unwrap().1,
        "now the form".to_string()
    );
    let run = t.session(id).await;
    assert_eq!(run["asleep"], false);
    assert_eq!(run["run_state"], "working");
}

#[tokio::test]
async fn s5_enter_in_herdr_wakes_the_same_run() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    t.herdr.set_agent("p1", "p1", AgentState::Idle);
    t.app.poll().await;
    assert_eq!(asleep(&t, id).await, true);
    pane_hook(&t, "p1", start_event("claude-1", "resume")).await;
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["asleep"], false);
    assert_eq!(run["run_state"], "ready");
    assert_eq!(
        *t.herdr.renamed.lock().unwrap(),
        [("p1".to_string(), "tb-1".to_string())]
    );
    assert_eq!(t.herdr.starts().len(), 1);
}

#[tokio::test]
async fn s6_a_sleeping_run_whose_window_is_gone_comes_back_in_a_new_one() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    t.herdr.closed_panes.lock().unwrap().push("p1".into());
    send(&t, id, "now the form").await;
    t.app.tick().await;
    let run = until_state(&t, id, "working").await;
    assert_eq!(run["asleep"], false);
    assert_eq!(run["pane_id"], "p2");
    let calls = t.herdr.calls();
    assert!(calls.contains(&Call::WorkspaceCreate {
        cwd: SHOP.into(),
        label: "Fix the login".into()
    }));
    let resumed = calls.iter().any(|call| {
        matches!(call, Call::AgentStart { pane, args, .. }
            if pane == "p2" && args.ends_with(&["--resume".into(), "claude-1".into()]))
    });
    assert!(resumed, "{calls:?}");
    assert_eq!(t.herdr.prompts().last().unwrap().1, "now the form");
}

fn rest(words: &str) -> (String, String) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let claude = folder.path().join("claude");
    std::fs::write(
        &claude,
        "#!/bin/sh\nfor word in \"$@\"; do echo \"[$word]\"; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/bin:/usr/bin", folder.path().display());
    let mut child = Command::new(env!("CARGO_BIN_EXE_tb"))
        .args(["rest", "claude-1", "claude-opus-5-6", "high"])
        .env("TB_URL", "http://127.0.0.1:9")
        .env("PATH", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(words.as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    let (line, claude_words) = text.split_once("go on.").unwrap();
    (format!("{line}go on."), claude_words.trim().to_string())
}

#[test]
fn s7_the_waiting_line_wakes_claude_with_enter_also_while_the_board_is_off() {
    let start = "[--dangerously-skip-permissions]\n[--model]\n[claude-opus-5-6]\n[--effort]\n[high]\n[--resume]\n[claude-1]";
    let (line, words) = rest("\n");
    assert!(
        line.contains("This run is asleep. Press Enter to go on."),
        "{line}"
    );
    assert_eq!(words, start);
    assert_eq!(rest("now the form\n").1, format!("{start}\n[now the form]"));
    assert_eq!(rest("").1, "");
}

#[tokio::test]
async fn s8_the_low_ram_answer_counts_the_sleeping_runs() {
    let t = runs_app();
    sleeping_run(&t).await;
    t.set_free(9);
    let (status, reply) = t
        .post("/api/go", json!({"text": "one more", "project_id": 1}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["low_ram"]["asleep"], 1);
}

#[tokio::test]
async fn s9_a_run_whose_claude_was_closed_asks_him_and_starts_again() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    hook(
        &t,
        id,
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "more"}),
    )
    .await;
    t.herdr.agents.lock().unwrap().clear();
    look_until(&t, FINISHED_AT + 120).await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(
        run["question"],
        "Claude was closed before it finished. Your next message starts it again."
    );
    assert_eq!(t.status().await["needs_you"], 1);
    assert_eq!(t.notify_count(), 1);
    send(&t, id, "Continue").await;
    set_run_agent(&t, id, AgentState::Working);
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(t.herdr.starts().len(), 2);
}

#[tokio::test]
async fn s9_a_finished_run_whose_claude_was_closed_stays_quiet() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    t.herdr.agents.lock().unwrap().clear();
    look_until(&t, FINISHED_AT + 120).await;
    assert_eq!(t.session(id).await["run_state"], "ready");
    assert_eq!(t.notify_count(), 0);
    look_until(&t, FINISHED_AT + 900).await;
    assert_eq!(ends(&t), 0);
    assert_eq!(asleep(&t, id).await, false);
}

fn his_claude(t: &TestApp, pane: &str) {
    let mut agents = t.herdr.agents.lock().unwrap();
    agents.push(tb::herdr::AgentInfo {
        name: String::new(),
        pane_id: pane.into(),
        state: AgentState::Idle,
    });
}

#[tokio::test]
async fn s10_a_run_he_goes_on_with_in_his_own_window_is_never_ended() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    t.herdr.agents.lock().unwrap().clear();
    pane_hook(&t, "w9:p1", start_event("claude-1", "resume")).await;
    his_claude(&t, "w9:p1");
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["pane_id"], "w9:p1");
    assert_eq!(run["phase"], "working");

    let mut ended = stop_event("Verdict: DONE. It works.");
    ended["session_id"] = json!("claude-1");
    pane_hook(&t, "w9:p1", ended).await;
    let ends_before = ends(&t);
    t.set_free(5);
    look_until(&t, FINISHED_AT + 1200).await;
    assert_eq!(ends(&t), ends_before);
    t.advance(6 * 3600);
    t.app.sweep_pages().await;
    let run = t.session(id).await;
    assert_eq!(run["phase"], "working");
    assert_eq!(run["closed"], false);
}

#[tokio::test]
async fn s12_the_conversation_he_went_back_to_is_the_one_that_wakes() {
    let t = runs_app();
    finished_run(&t, "fix the login").await;
    pane_hook(&t, "p1", start_event("another", "clear")).await;
    pane_hook(&t, "p1", start_event("claude-1", "resume")).await;
    look_until(&t, FINISHED_AT + 600).await;
    let line = t.herdr.calls().into_iter().find_map(|call| match call {
        Call::PaneRun { command, .. } => Some(command),
        _ => None,
    });
    assert!(line.unwrap().contains(" rest claude-1 "));
}

#[tokio::test]
async fn s13_another_claude_in_the_window_of_a_sleeping_run_is_his_own() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    his_claude(&t, "p1");
    t.app.poll().await;
    assert_eq!(asleep(&t, id).await, true);
    pane_hook(&t, "p1", start_event("his", "startup")).await;
    t.herdr
        .set_panes(&[("p1", SHOP, "his work", AgentState::Idle)]);
    t.app.poll().await;
    assert!(t.herdr.renamed.lock().unwrap().is_empty());
    assert_eq!(t.session(id).await["run_state"], "ready");
    assert_eq!(t.get("/api/herdr").await.1[0]["pane"], "p1");

    let before = t.herdr.calls().len();
    send(&t, id, "now the form").await;
    t.app.tick().await;
    until_state(&t, id, "working").await;
    let calls = t.herdr.calls()[before..].to_vec();
    let is_in_his_window = |call: &Call| match call {
        Call::SendKeys { pane, .. } | Call::AgentEnd { pane } => pane == "p1",
        Call::AgentStart { pane, .. } => pane == "p1",
        Call::WorkspaceClose { workspace } => workspace == "w1",
        _ => false,
    };
    assert!(!calls.iter().any(is_in_his_window), "{calls:?}");
    let run = t.session(id).await;
    assert_eq!(run["pane_id"], "p2");
    assert_eq!(
        t.herdr.prompts().last().unwrap(),
        &("tb-1".to_string(), "now the form".to_string())
    );
}

#[tokio::test]
async fn s16_words_that_arrived_after_all_are_not_sent_again() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    t.herdr.closed_panes.lock().unwrap().push("p1".into());
    send(&t, id, "now the form").await;
    *t.herdr.prompt_outcomes.lock().unwrap() = vec![PromptOutcome::Stalled; 5];
    *t.herdr.wait_working_results.lock().unwrap() = vec![false; 5];
    t.app.tick().await;
    assert!(t.session(id).await["error"].is_string());
    t.herdr.prompt_outcomes.lock().unwrap().clear();
    t.herdr.wait_working_results.lock().unwrap().clear();
    let mut typed = words_event("now the form");
    typed["session_id"] = json!("claude-1");
    pane_hook(&t, "p2", typed).await;
    assert_eq!(t.session(id).await["run_state"], "working");

    let typed_before = t.herdr.prompts().len();
    t.post(&format!("/api/sessions/{id}/stop"), json!({})).await;
    t.post(&format!("/api/sessions/{id}/resume"), json!({}))
        .await;
    t.app.tick().await;
    until_state(&t, id, "working").await;
    assert_eq!(t.herdr.prompts().len(), typed_before);
}

#[tokio::test]
async fn s13_a_message_never_goes_to_a_claude_nobody_knows() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    his_claude(&t, "p1");
    let before = t.herdr.calls().len();
    send(&t, id, "now the form").await;
    t.app.tick().await;
    until_state(&t, id, "working").await;
    let calls = t.herdr.calls()[before..].to_vec();
    let in_his_window = |call: &&Call| match call {
        Call::SendKeys { pane, .. } | Call::AgentStart { pane, .. } => pane == "p1",
        Call::WorkspaceClose { workspace } => workspace == "w1",
        _ => false,
    };
    assert_eq!(calls.iter().filter(in_his_window).count(), 0, "{calls:?}");
    assert!(t.herdr.renamed.lock().unwrap().is_empty());
    assert_eq!(t.session(id).await["pane_id"], "p2");
}

#[tokio::test]
async fn s17_a_late_copy_of_the_last_event_does_not_wake_it() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    t.advance(3);
    hook(&t, id, stop_event("Verdict: DONE. It works.")).await;
    let waits = json!({"hook_event_name": "Notification", "message": "Claude is waiting"});
    hook(&t, id, waits).await;
    let run = t.session(id).await;
    assert_eq!(run["asleep"], true);
    assert_eq!(run["run_state"], "ready");
    send(&t, id, "now the form").await;
    until_state(&t, id, "working").await;
    assert_eq!(t.session(id).await["pane_id"], "p1");
}

#[tokio::test]
async fn s17_an_event_long_after_it_fell_asleep_shows_that_it_is_awake() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    t.advance(60);
    hook(&t, id, stop_event("Verdict: PASS. The form works.")).await;
    let run = t.session(id).await;
    assert_eq!(run["asleep"], false);
    assert_eq!(run["verdict"]["text"], "The form works.");
}

fn forget_that_it_sleeps(t: &TestApp, id: i64) {
    rusqlite::Connection::open(t.dir.path().join("tb.db"))
        .unwrap()
        .execute(
            "UPDATE sessions SET asleep_at = NULL, state = 'gone' WHERE id = ?1",
            [id],
        )
        .unwrap();
}

#[tokio::test]
async fn s18_a_window_that_still_shows_the_sleeping_line_is_used_again() {
    let t = runs_app();
    let id = sleeping_run(&t).await;
    forget_that_it_sleeps(&t, id);
    send(&t, id, "now the form").await;
    until_state(&t, id, "working").await;
    let run = t.session(id).await;
    assert_eq!(run["pane_id"], "p1");
    assert_eq!(run["error"], Value::Null);
}

#[tokio::test]
async fn s19_a_program_of_his_in_the_window_is_left_alone() {
    let t = runs_app();
    let id = finished_run(&t, "fix the login").await;
    t.herdr.agents.lock().unwrap().clear();
    look_until(&t, FINISHED_AT + 120).await;
    t.herdr.busy_panes.lock().unwrap().push("p1".into());
    send(&t, id, "now the form").await;
    t.app.tick().await;
    until_state(&t, id, "working").await;
    assert_eq!(t.session(id).await["pane_id"], "p2");
    let calls = t.herdr.calls();
    let is_touched = |call: &&Call| match call {
        Call::SendKeys { pane, .. } | Call::PaneRun { pane, .. } => pane == "p1",
        Call::WorkspaceClose { workspace } => workspace == "w1",
        _ => false,
    };
    assert_eq!(calls.iter().filter(is_touched).count(), 0, "{calls:?}");
}
