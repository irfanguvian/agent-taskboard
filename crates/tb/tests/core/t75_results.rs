use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::{AgentLook, AgentState};

use crate::common::{Call, TestApp};
use crate::runs::{
    SHOP, claude_works, digest_button, end_turn, hook, hook_inside, look_until, pane_hook, press,
    restarted, runs_app, set_run_agent, start_event, stop_event, until_claude_starts, until_state,
    working_run,
};

fn box_event(questions: Value) -> Value {
    json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion", "tool_input": {"questions": questions}})
}

fn color_question() -> Value {
    json!([{"question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]}])
}

fn keys_of(t: &TestApp) -> Vec<Vec<String>> {
    t.herdr
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::SendKeys { keys, .. } => Some(keys),
            _ => None,
        })
        .collect()
}

async fn send(t: &TestApp, id: i64, words: &str) {
    let (status, reply) = t
        .post(&format!("/api/sessions/{id}/send"), json!({"text": words}))
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
}

#[tokio::test]
async fn n1_the_verdict_line_and_the_need_are_read_from_the_last_message() {
    let t = runs_app();
    let id = working_run(&t, "sort the orders").await;
    end_turn(
        &t,
        id,
        "Checked 14 boards.\n\n**Verdict:** DONE, 3 new jobs fit.\n**What I need from you:** 1. Say which one.",
    )
    .await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["verdict"]["word"], "DONE");
    assert_eq!(run["verdict"]["text"], "3 new jobs fit.");
    assert_eq!(run["verdict"]["needs"], "1. Say which one.");
    assert_eq!(run["verdict"]["at"], 1_000_000);
    assert_eq!(run["waiting"], false);
    assert_eq!(t.notify_count(), 0);

    end_turn(
        &t,
        id,
        "**Verdict: FAIL** – 2 of 40 tests fail\n\n## What I need from you\nnothing",
    )
    .await;
    let verdict = t.session(id).await["verdict"].clone();
    assert_eq!(verdict["word"], "FAIL");
    assert_eq!(verdict["text"], "2 of 40 tests fail");
    assert_eq!(verdict["needs"], Value::Null);
}

#[tokio::test]
async fn n2_a_run_without_a_verdict_line_shows_its_first_line() {
    let t = runs_app();
    let id = working_run(&t, "fix the login").await;
    end_turn(&t, id, "## Summary\n\nThe **login** works now.\nMore").await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["verdict"]["word"], Value::Null);
    assert_eq!(run["verdict"]["text"], "The login works now.");
}

#[tokio::test]
async fn n3_n4_a_question_box_can_be_answered_on_the_board_and_in_herdr() {
    let t = runs_app();
    let id = working_run(&t, "paint the page").await;
    hook(&t, id, box_event(color_question())).await;
    set_run_agent(&t, id, AgentState::Blocked);
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(run["question"], "Which color?");
    assert_eq!(run["quick"], json!(["Red", "Blue"]));
    assert_eq!(t.notify_count(), 1);

    send(&t, id, "Blue").await;
    assert_eq!(keys_of(&t), [["2"]]);
    assert_eq!(t.herdr.prompts().len(), 1);

    hook(&t, id, box_event(color_question())).await;
    send(&t, id, "Green, and make it dark").await;
    assert_eq!(keys_of(&t), [["2"], ["esc"]]);
    assert_eq!(t.herdr.prompts()[1].1, "Green, and make it dark");

    hook(&t, id, box_event(color_question())).await;
    hook(
        &t,
        id,
        json!({"hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    let run = t.session(id).await;
    assert_eq!(run["question"], Value::Null);
    assert_eq!(run["quick"], json!([]));
    assert_eq!(run["waiting"], false);
}

#[tokio::test]
async fn n4_a_box_with_two_questions_shows_both_and_takes_only_words() {
    let t = runs_app();
    let id = working_run(&t, "paint the page").await;
    let two = json!([
        {"question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]},
        {"question": "Which size?", "options": [{"label": "Small"}, {"label": "Big"}]},
    ]);
    hook(&t, id, box_event(two)).await;
    let run = t.session(id).await;
    assert_eq!(run["question"], "Which color? Which size?");
    assert_eq!(run["quick"], json!([]));
    send(&t, id, "Red").await;
    assert_eq!(keys_of(&t), [["esc"]]);
}

#[tokio::test]
async fn n5_a_turn_that_ends_with_a_question_or_blocked_needs_him() {
    let t = runs_app();
    let id = working_run(&t, "fix the login").await;
    end_turn(
        &t,
        id,
        "Verdict: DONE. The login works.\n\nShall I push it?",
    )
    .await;
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(run["question"], "Shall I push it?");
    assert_eq!(run["quick"], json!(["Yes"]));
    assert_eq!(t.notify_count(), 1);
    send(&t, id, "Yes").await;
    assert_eq!(t.herdr.prompts()[1].1, "Yes");
    assert!(keys_of(&t).is_empty());
    assert_eq!(t.session(id).await["run_state"], "working");

    end_turn(
        &t,
        id,
        "Verdict: BLOCKED, no login.\nWhat I need from you:\n1. Log in to the shop.",
    )
    .await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(run["question"], "1. Log in to the shop.");
    assert_eq!(t.notify_count(), 2);
}

#[tokio::test]
async fn n6_n7_an_early_note_is_no_result_and_new_words_take_the_result_away() {
    let t = runs_app();
    let id = working_run(&t, "test it all").await;
    let mut early = stop_event("I started the tests, I will report later.");
    early["background_tasks"] = json!([{"id": "b1", "type": "shell", "status": "running"}]);
    hook(&t, id, early.clone()).await;
    set_run_agent(&t, id, AgentState::Idle);
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["verdict"], Value::Null);

    early["last_assistant_message"] = json!("Verdict: DONE. The server runs in the background.");
    hook(&t, id, early).await;
    assert_eq!(t.session(id).await["run_state"], "ready");

    hook(
        &t,
        id,
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "and now the form"}),
    )
    .await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["verdict"], Value::Null);
}

#[tokio::test]
async fn n8_commit_and_push_is_offered_only_when_the_folder_has_changes() {
    let t = runs_app();
    let url = t.serve().await;
    let id = working_run(&t, "fix the login").await;
    let folder = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(folder.path())
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?} {done:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(folder.path().join("a.txt"), "a").unwrap();
    let mut stop = stop_event("Verdict: DONE. ok");
    stop["cwd"] = json!(folder.path());
    assert_eq!(hook_inside(&url, "p1", stop.clone(), &["claude"]).await, "");
    assert_eq!(t.session(id).await["code"], true);

    git(&["add", "."]);
    git(&["commit", "-q", "-m", "a"]);
    assert_eq!(hook_inside(&url, "p1", stop, &["claude"]).await, "");
    assert_eq!(t.session(id).await["code"], false);
}

#[tokio::test]
async fn n9_older_results_of_a_button_fold_into_the_newest_one() {
    let t = runs_app();
    let button = digest_button(&t).await;
    for message in ["Verdict: DONE. 3 new jobs.", "Verdict: DONE. 1 new job."] {
        let id = press(&t, button).await;
        claude_works(&t, id).await;
        end_turn(&t, id, message).await;
        t.app.poll().await;
    }
    let newest = t.session(2).await;
    assert_eq!(
        newest["older"],
        json!([{"id": 1, "at": 1_000_000, "word": "DONE", "text": "3 new jobs."}])
    );
    assert_eq!(t.session(1).await["phase"], "done");

    t.herdr.looks.lock().unwrap().insert(
        "tb-2".into(),
        AgentLook {
            focused: false,
            has_unsent_words: true,
        },
    );
    let id = press(&t, button).await;
    claude_works(&t, id).await;
    end_turn(&t, id, "Verdict: DONE. Nothing new.").await;
    t.app.poll().await;
    assert_eq!(t.session(2).await["phase"], "working");
    assert_eq!(t.session(3).await["older"], json!([]));

    t.herdr.looks.lock().unwrap().clear();
    t.app.poll().await;
    let newest = t.session(3).await;
    let texts: Vec<&str> = newest["older"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["1 new job.", "3 new jobs."]);
}

#[tokio::test]
async fn n10_a_turn_that_ended_while_the_board_was_off_still_shows_its_result() {
    let t = runs_app();
    let id = working_run(&t, "fix the login").await;
    let folder = t.dir.path().join("projects").join(SHOP.replace('/', "-"));
    std::fs::create_dir_all(&folder).unwrap();
    let line = |kind: &str, text: &str, why: &str| {
        json!({"type": kind, "message": {"role": kind, "stop_reason": why, "content": [{"type": "text", "text": text}]}})
            .to_string()
    };
    std::fs::write(
        folder.join(format!("claude-{id}.jsonl")),
        [
            line("user", "fix the login", ""),
            "not json".to_string(),
            line("assistant", "Verdict: PASS. The login works.", "end_turn"),
            json!({"type": "system", "subtype": "turn_duration"}).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    let after = restarted(&t);
    set_run_agent(&after, id, AgentState::Idle);
    after.app.poll().await;
    assert_eq!(after.session(id).await["verdict"], Value::Null);
    look_until(&after, 1_000_030).await;
    let run = after.session(id).await;
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["verdict"]["word"], "PASS");
    assert_eq!(run["verdict"]["text"], "The login works.");
}

#[tokio::test]
async fn n10_an_early_note_stays_a_note_until_a_later_message_is_there() {
    let t = runs_app();
    let id = working_run(&t, "test it all").await;
    let folder = t.dir.path().join("projects").join(SHOP.replace('/', "-"));
    std::fs::create_dir_all(&folder).unwrap();
    let write_message = |text: &str, at: &str| {
        let message = json!({"type": "assistant", "timestamp": at, "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}});
        std::fs::write(
            folder.join(format!("claude-{id}.jsonl")),
            message.to_string(),
        )
        .unwrap();
    };
    let note = "I started the tests, I will report later.";
    let mut early = stop_event(note);
    early["background_tasks"] = json!([{"id": "b1", "type": "shell", "status": "running"}]);
    hook(&t, id, early).await;
    set_run_agent(&t, id, AgentState::Idle);
    write_message(note, "1970-01-12T13:46:39.000Z");
    look_until(&t, 1_000_060).await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["verdict"], Value::Null);

    write_message("Verdict: PASS. All green.", "1970-01-12T13:48:20.000Z");
    let after = restarted(&t);
    set_run_agent(&after, id, AgentState::Idle);
    look_until(&after, 1_000_130).await;
    let run = after.session(id).await;
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["verdict"]["text"], "All green.");
}

#[tokio::test]
async fn n11_a_run_that_stops_with_an_error_needs_him() {
    let t = runs_app();
    let id = working_run(&t, "fix the login").await;
    set_run_agent(&t, id, AgentState::Idle);
    hook(
        &t,
        id,
        json!({"hook_event_name": "StopFailure", "error": "rate_limit", "last_assistant_message": "API Error: Rate limit reached"}),
    )
    .await;
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(
        run["question"],
        "Claude stopped: API Error: Rate limit reached"
    );
    assert_eq!(run["quick"], json!(["Continue"]));
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn s10_a_result_he_goes_on_with_himself_is_not_folded() {
    let t = runs_app();
    let button = digest_button(&t).await;
    let first = press(&t, button).await;
    claude_works(&t, first).await;
    end_turn(&t, first, "Verdict: DONE. 3 new jobs.").await;
    t.herdr.agents.lock().unwrap().clear();
    t.app.poll().await;
    pane_hook(&t, "w9:p1", start_event("claude-1", "resume")).await;
    t.herdr.set_agent("his", "w9:p1", AgentState::Idle);
    t.app.poll().await;
    assert_eq!(t.session(first).await["pane_id"], "w9:p1");

    let second = press(&t, button).await;
    until_claude_starts(&t, 2).await;
    t.herdr.set_agent("tb-2", "p2", AgentState::Working);
    let mut ended = stop_event("Verdict: DONE. Nothing new.");
    ended["session_id"] = json!("claude-2");
    pane_hook(&t, "p2", start_event("claude-2", "startup")).await;
    until_state(&t, second, "working").await;
    t.herdr.set_agent("tb-2", "p2", AgentState::Idle);
    pane_hook(&t, "p2", ended).await;
    t.app.poll().await;
    assert_eq!(t.session(second).await["run_state"], "ready");
    assert_eq!(t.session(first).await["phase"], "working");
}

#[tokio::test]
async fn s11_a_small_claude_inside_the_run_changes_nothing() {
    let t = runs_app();
    let url = t.serve().await;
    let id = working_run(&t, "fix the login").await;
    let ends = |claude: &str, message: &str| {
        let mut event = stop_event(message);
        event["session_id"] = json!(claude);
        event
    };
    let small = ends("small", "Verdict: DONE. Small answer.");
    let inside = ["claude", "claude"];
    hook_inside(&url, "p1", start_event("small", "startup"), &inside).await;
    hook_inside(&url, "p1", small, &inside).await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["claude_session_ids"], json!(["claude-1"]));

    set_run_agent(&t, id, AgentState::Idle);
    let own = ends("claude-1", "Verdict: PASS. The login works.");
    hook_inside(&url, "p1", own, &["claude"]).await;
    let run = t.session(id).await;
    assert_eq!(run["verdict"]["text"], "The login works.");
}
