use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::Call;
use crate::runs::{
    API, SHOP, WINDOW, go, hook, project_id, restarted, runs_app, runs_app_with, set_held, until,
    until_claude_starts, until_state, words_event,
};

fn closed(workspace: &str) -> Call {
    Call::WorkspaceClose {
        workspace: workspace.into(),
    }
}

fn sent(id: i64, words: &str) -> (String, String) {
    (format!("tb-{id}"), words.to_string())
}

#[tokio::test]
async fn d1_a_run_starts_in_the_project_folder_and_gets_exactly_the_words() {
    let t = runs_app();
    let (shop, api) = (project_id(&t, "Shop").await, project_id(&t, "Api").await);
    let (status, reply) = t
        .post(
            "/api/go",
            json!({"text": "  fix the login\nnow ", "project_id": shop}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    assert_eq!(reply["others"], json!([api]));
    let run = &reply["session"];
    assert_eq!(run["title"], "Fix the login");
    assert_eq!(run["dispatch"], true);
    assert_eq!(run["project_id"], shop);
    assert_eq!(run["held"], true);
    assert_eq!(run["run_state"], "starting");

    let run = until_state(&t, 1, "working").await;
    assert_eq!(run["held"], false);
    assert_eq!(run["phase"], "working");
    let calls = t.herdr.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(
        calls[0],
        Call::WorkspaceCreate {
            cwd: SHOP.into(),
            label: "Fix the login".into()
        }
    );
    assert!(
        matches!(&calls[1], Call::AgentStart { name, pane, args }
            if name == "tb-1" && pane == "p1" && args[0] == "--dangerously-skip-permissions"),
        "{:?}",
        calls[1]
    );
    assert_eq!(
        calls[2],
        Call::Prompt {
            name: "tb-1".into(),
            text: "fix the login\nnow".into()
        }
    );
}

#[tokio::test]
async fn d2_the_words_wait_for_the_window_when_claude_is_ready_at_once() {
    let t = runs_app();
    let pressed = Instant::now();
    go(&t, "fix the login", "Shop").await;
    until_claude_starts(&t, 1).await;
    assert!(t.herdr.prompts().is_empty());
    until("the words", || !t.herdr.prompts().is_empty()).await;
    assert!(pressed.elapsed() >= WINDOW, "{:?}", pressed.elapsed());
}

#[tokio::test]
async fn d2_the_words_wait_for_a_claude_that_needs_longer_than_the_window() {
    let start = Duration::from_millis(500);
    let t = runs_app_with(|config| config.launch_window = Duration::from_millis(50));
    *t.herdr.start_delay.lock().unwrap() = Some(start);
    let pressed = Instant::now();
    go(&t, "fix the login", "Shop").await;
    until("the words", || !t.herdr.prompts().is_empty()).await;
    assert!(pressed.elapsed() >= start, "{:?}", pressed.elapsed());
}

#[tokio::test]
async fn d3_a_change_in_the_window_closes_the_empty_session_and_sends_once_in_the_right_project() {
    let t = runs_app();
    let (shop, api) = (project_id(&t, "Shop").await, project_id(&t, "Api").await);
    let old = go(&t, "fix the login", "Shop").await;
    until_claude_starts(&t, 1).await;
    let (status, reply) = t
        .post(
            &format!("/api/sessions/{old}/move"),
            json!({"project_id": api}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    assert_eq!(reply["others"], json!([shop]));
    assert_eq!(reply["session"]["held"], true);
    let new = reply["session"]["id"].as_i64().unwrap();
    assert_ne!(new, old);

    let run = until_state(&t, new, "working").await;
    assert_eq!(run["project_id"], api);
    assert_eq!(run["repo"], API);
    tokio::time::sleep(WINDOW).await;
    assert_eq!(t.herdr.prompts(), [sent(new, "fix the login")]);
    assert!(t.herdr.calls().contains(&closed("w1")));
    assert_eq!(
        t.get(&format!("/api/sessions/{old}")).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn d3_a_move_after_the_words_ends_the_old_run_and_starts_them_again_there() {
    let t = runs_app();
    let api = project_id(&t, "Api").await;
    let old = go(&t, "fix the login", "Shop").await;
    until_state(&t, old, "working").await;
    let (status, reply) = t
        .post(
            &format!("/api/sessions/{old}/move"),
            json!({"project_id": api}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let new = reply["session"]["id"].as_i64().unwrap();
    until_state(&t, new, "working").await;
    assert_eq!(
        t.herdr.prompts(),
        [sent(old, "fix the login"), sent(new, "fix the login")]
    );
    assert!(t.herdr.calls().contains(&closed("w1")));
    let (_, history) = t.get("/api/history").await;
    assert_eq!(history[0]["id"], old);
}

#[tokio::test]
async fn d4_stop_gives_the_words_back_and_leaves_nothing_behind() {
    let t = runs_app();
    *t.herdr.start_delay.lock().unwrap() = Some(WINDOW / 2);
    let id = go(&t, "fix the login", "Shop").await;
    until_claude_starts(&t, 1).await;
    let (status, reply) = t
        .post(
            &format!("/api/sessions/{id}/take-back"),
            json!({"keep": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(reply, json!({"text": "fix the login", "kept": false}));
    tokio::time::sleep(WINDOW * 2).await;
    assert!(t.herdr.prompts().is_empty());
    let closes = t
        .herdr
        .calls()
        .iter()
        .filter(|call| **call == closed("w1"))
        .count();
    assert_eq!(closes, 1);
    assert_eq!(t.get("/api/sessions").await.1, json!([]));
}

#[tokio::test]
async fn d4_stop_with_keep_puts_the_words_into_history_and_resume_sends_them() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    let (status, reply) = t
        .post(
            &format!("/api/sessions/{id}/take-back"),
            json!({"keep": true}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(reply, json!({"text": "fix the login", "kept": true}));
    tokio::time::sleep(WINDOW * 2).await;
    assert!(t.herdr.prompts().is_empty());
    let (_, history) = t.get("/api/history").await;
    assert_eq!(history[0]["prompt"], "fix the login");

    t.post(&format!("/api/sessions/{id}/reopen"), json!({}))
        .await;
    t.app.tick().await;
    assert_eq!(t.herdr.prompts(), [sent(id, "fix the login")]);
}

#[tokio::test]
async fn d4_words_that_are_out_cannot_be_taken_back() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    let (status, _) = t
        .post(
            &format!("/api/sessions/{id}/take-back"),
            json!({"keep": false}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(t.session(id).await["run_state"], "working");
}

#[tokio::test]
async fn d5_a_typed_prompt_never_waits_in_line() {
    let t = runs_app();
    t.set_free(90);
    for title in ["One", "Two", "Three"] {
        t.started_session(title, SHOP).await;
    }
    t.new_session("Four", SHOP).await;
    t.new_session("Five", SHOP).await;
    t.app.tick().await;
    t.set_free(12);
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    assert_eq!(t.session(4).await["queued"], true);
    assert_eq!(t.session(5).await["queued"], true);
}

#[tokio::test]
async fn d6_under_12_percent_it_names_what_to_close_and_start_anyway_starts() {
    let t = runs_app();
    t.processes.set_commands(&[
        (500, 1, 700 * 1024, "/Applications/Painter.app/Contents/MacOS/Painter"),
        (501, 500, 280 * 1024, "/Applications/Painter.app/Contents/Frameworks/Painter Helper.app/Contents/MacOS/Painter Helper --type=gpu"),
        (600, 1, 400 * 1024, "/Applications/Notes Plus.app/Contents/MacOS/Notes Plus"),
        (700, 1, 900 * 1024, "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal"),
        (800, 1, 900 * 1024, "/bin/zsh -l"),
    ]);
    t.set_free(11);
    let shop = project_id(&t, "Shop").await;
    let body = json!({"text": "fix the login", "project_id": shop});
    let (status, reply) = t.post("/api/go", body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["error"], "RAM is low: 11% free.");
    assert_eq!(
        reply["low_ram"],
        json!({"free": 11, "apps": [{"name": "Painter", "mb": 980}, {"name": "Notes Plus", "mb": 400}], "asleep": 0})
    );
    assert_eq!(t.get("/api/sessions").await.1, json!([]));
    assert!(t.herdr.calls().is_empty());

    let body = json!({"text": "fix the login", "project_id": shop, "force": true});
    let (status, reply) = t.post("/api/go", body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    until_state(&t, 1, "working").await;
}

#[tokio::test]
async fn d7_a_run_that_did_not_start_says_why_and_starts_on_retry() {
    let t = runs_app();
    *t.herdr.fail_start_once.lock().unwrap() = Some("herdr is not running".into());
    let id = go(&t, "fix the login", "Shop").await;
    let run = until_state(&t, id, "not_started").await;
    let why = run["question"].as_str().unwrap();
    assert!(why.contains("herdr is not running"), "{why}");
    assert_eq!(run["held"], false);
    assert_eq!(t.status().await["needs_you"], 1);
    t.app.tick().await;
    assert!(t.herdr.prompts().is_empty());

    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    until_state(&t, id, "working").await;
    assert_eq!(t.herdr.prompts(), [sent(id, "fix the login")]);
    assert_eq!(t.status().await["needs_you"], 0);
}

#[tokio::test]
async fn d8_words_that_waited_at_a_restart_go_out_only_on_retry() {
    let before = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = go(&before, "fix the login", "Shop").await;
    until_claude_starts(&before, 1).await;
    let t = restarted(&before);
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "not_started");
    assert_eq!(run["held"], false);
    assert!(
        run["question"].as_str().unwrap().contains("restarted"),
        "{run}"
    );
    t.app.tick().await;
    t.app.poll().await;
    tokio::time::sleep(WINDOW).await;
    assert!(t.herdr.prompts().is_empty());

    t.post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    until_state(&t, id, "working").await;
    assert_eq!(t.herdr.prompts(), [sent(id, "fix the login")]);
}

#[tokio::test]
async fn d8_words_that_were_going_out_at_a_restart_are_never_sent_again() {
    let before = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = go(&before, "fix the login", "Shop").await;
    until_claude_starts(&before, 1).await;
    rusqlite::Connection::open(before.dir.path().join("tb.db"))
        .unwrap()
        .execute("UPDATE sessions SET held = 2 WHERE id = ?1", [id])
        .unwrap();
    let t = restarted(&before);
    let run = t.session(id).await;
    assert_eq!(run["held"], false);
    assert_ne!(run["run_state"], "not_started");
    t.app.tick().await;
    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    tokio::time::sleep(WINDOW).await;
    assert!(t.herdr.prompts().is_empty());
}

#[tokio::test]
async fn d9_the_queue_never_starts_a_waiting_run_a_second_time() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    for _ in 0..3 {
        t.app.tick().await;
        t.app.poll().await;
    }
    until_state(&t, id, "working").await;
    assert_eq!(t.herdr.starts(), ["tb-1"]);
    assert_eq!(t.herdr.prompts().len(), 1);
}

#[tokio::test]
async fn d10_stop_all_in_the_window_sends_nothing() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    until_claude_starts(&t, 1).await;
    let (status, reply) = t.post("/api/stop-all", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["stopped"], json!([id]));
    tokio::time::sleep(WINDOW * 2).await;
    assert!(t.herdr.prompts().is_empty());
    assert!(t.herdr.calls().contains(&closed("w1")));
    let run = t.session(id).await;
    assert_eq!(run["held"], false);
    assert_eq!(run["run_state"], "paused");
}

#[tokio::test]
async fn d11_a_finished_run_comes_back_in_its_conversation_without_the_words() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    t.post(&format!("/api/sessions/{id}/reopen"), json!({}))
        .await;
    t.app.tick().await;
    let resumed = t.herdr.calls().into_iter().any(|call| {
        matches!(call, Call::AgentStart { args, .. } if args.ends_with(&["--resume".into(), "abc-123".into()]))
    });
    assert!(resumed, "{:?}", t.herdr.calls());
    assert_eq!(t.herdr.prompts().len(), 1);
    assert_eq!(t.session(id).await["phase"], "working");

    t.advance(6 * 3600);
    t.app.sweep_pages().await;
    assert_ne!(t.session(id).await["phase"], "done");
}

#[tokio::test]
async fn d12_only_the_board_itself_can_send_work() {
    let t = runs_app();
    let shop = project_id(&t, "Shop").await;
    let words = json!({"text": "fix the login", "project_id": shop});
    let button = json!({"name": "Digest", "project_id": shop, "prompt": "/digest"});
    let routes = [
        ("POST", "/api/go", words.clone()),
        ("POST", "/api/guess", json!({"text": "fix the login"})),
        ("POST", "/api/sessions/1/move", json!({"project_id": shop})),
        ("POST", "/api/sessions/1/take-back", json!({"keep": false})),
        ("POST", "/api/sessions/1/focus", json!({})),
        ("POST", "/api/herdr/focus", json!({"pane": "w9:p1"})),
        ("POST", "/api/buttons", button.clone()),
        ("PATCH", "/api/buttons/1", button),
        ("DELETE", "/api/buttons/1", json!({})),
        ("POST", "/api/buttons/1/press", json!({})),
        ("POST", "/api/sessions/1/send", json!({"text": "Yes"})),
        (
            "POST",
            "/api/herdr/send",
            json!({"pane": "w9:p1", "text": "Yes"}),
        ),
        ("POST", "/api/herdr/done", json!({"pane": "w9:p1"})),
        ("POST", "/api/code", json!({"pane": "p1", "changes": true})),
        (
            "POST",
            "/api/settings",
            json!({"model": "claude-haiku-5-5", "effort": "low"}),
        ),
        ("POST", "/api/audit", json!({})),
        ("POST", "/api/audit/1/approve", json!({})),
    ];
    for (method, uri, body) in routes {
        for header in [("origin", "http://evil.example"), ("host", "evil.example")] {
            let (status, _, _) = t.send(method, uri, &[header], Some(body.clone())).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri} {header:?}");
        }
    }
    assert_eq!(t.get("/api/sessions").await.1, json!([]));
    assert_eq!(t.get("/api/buttons").await.1, json!([]));
    let own = [
        ("host", "127.0.0.1:7777"),
        ("origin", "http://127.0.0.1:7777"),
    ];
    let (status, _, _) = t.send("POST", "/api/go", &own, Some(words)).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn d13_open_in_herdr_jumps_to_the_run_or_to_his_own_session() {
    let t = runs_app();
    let api = project_id(&t, "Api").await;
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    t.herdr
        .set_panes(&[("w9:p1", API, "Loose check", AgentState::Idle)]);
    t.app.poll().await;
    assert_eq!(t.get("/api/herdr").await.1[0]["project_id"], api);

    let (status, reply) = t
        .post(&format!("/api/sessions/{id}/focus"), json!({}))
        .await;
    assert_eq!((status, reply), (StatusCode::OK, json!({"ok": true})));
    let (status, _) = t.post("/api/herdr/focus", json!({"pane": "w9:p1"})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t.post("/api/herdr/focus", json!({"pane": "w9:p9"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t.post("/api/sessions/99/focus", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(*t.herdr.focused.lock().unwrap(), ["tb-1", "w9:p1"]);
    assert_eq!(*t.herdr.shown.lock().unwrap(), 2);
}

#[tokio::test]
async fn d14_empty_words_and_an_unknown_project_are_refused() {
    let t = runs_app();
    let shop = project_id(&t, "Shop").await;
    for body in [
        json!({"text": " \n ", "project_id": shop}),
        json!({"text": "fix the login", "project_id": 99}),
    ] {
        let (status, _) = t.post("/api/go", body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert!(t.herdr.calls().is_empty());
}

#[tokio::test]
async fn d15_an_idle_run_makes_no_sound_and_a_permission_question_does() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    let mut event = json!({"hook_event_name": "Notification", "notification_type": "idle_prompt"});
    t.hook("p1", event.clone()).await;
    assert_eq!(t.notify_count(), 0);
    assert_eq!(t.session(id).await["waiting"], false);
    event["notification_type"] = json!("permission_prompt");
    t.hook("p1", event).await;
    assert_eq!(t.notify_count(), 1);
    assert_eq!(t.session(id).await["run_state"], "needs_you");
}

#[tokio::test]
async fn d16_typing_into_a_run_that_did_not_start_makes_it_work_and_ends_retry() {
    let before = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = go(&before, "fix the login", "Shop").await;
    until_claude_starts(&before, 1).await;
    let t = restarted(&before);
    assert_eq!(t.session(id).await["run_state"], "not_started");
    t.hook("p1", json!({"hook_event_name": "UserPromptSubmit"}))
        .await;
    assert_eq!(t.session(id).await["run_state"], "working");
    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    tokio::time::sleep(WINDOW).await;
    assert!(t.herdr.prompts().is_empty());
}

#[tokio::test]
async fn d17_the_number_of_a_run_that_was_taken_back_is_never_used_again() {
    let t = runs_app();
    let first = go(&t, "fix the login", "Shop").await;
    t.post(
        &format!("/api/sessions/{first}/take-back"),
        json!({"keep": false}),
    )
    .await;
    let second = go(&t, "fix the login page", "Shop").await;
    assert!(second > first, "{second} came after {first}");
    let ticket = t.new_session("Token form", SHOP).await;
    assert!(ticket["id"].as_i64().unwrap() > second);
}

#[tokio::test]
async fn d18_a_run_that_reports_final_keeps_its_page_and_stays_open() {
    let t = runs_app();
    let id = go(&t, "fix the login", "Shop").await;
    until_state(&t, id, "working").await;
    let page = t.dir.path().join("verdict.html");
    std::fs::write(&page, "<h1>Verdict</h1>").unwrap();
    let (status, reply) = t
        .post(
            "/api/phase",
            json!({"pane": "p1", "phase": "final", "page": page}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    t.advance(6 * 3600);
    t.app.sweep_pages().await;
    assert_eq!(t.session(id).await["phase"], "working");
    let (_, pages) = t.get("/api/pages").await;
    assert_eq!(pages[0]["session_id"], id, "{pages}");
}

#[tokio::test]
async fn d19_a_run_the_restart_was_not_sure_about_asks_him_until_it_works() {
    let before = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = go(&before, "fix the login", "Shop").await;
    until_claude_starts(&before, 1).await;
    rusqlite::Connection::open(before.dir.path().join("tb.db"))
        .unwrap()
        .execute("UPDATE sessions SET held = 2 WHERE id = ?1", [id])
        .unwrap();
    let t = restarted(&before);
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    let line = run["question"].as_str().unwrap();
    assert!(line.contains("Look in the terminal"), "{line}");
    assert_eq!(t.status().await["needs_you"], 1);

    t.herdr.set_agent("tb-1", "p1", AgentState::Working);
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["question"], json!(null));
    assert_eq!(t.status().await["needs_you"], 0);
}

#[tokio::test]
async fn d20_the_board_says_how_many_more_runs_fit() {
    let t = runs_app_with(|config| config.total_ram_mb = 8192);
    for (free, room) in [(40, 4), (19, 1), (18, 0), (11, 0)] {
        t.set_free(free);
        assert_eq!(t.status().await["room_for_runs"], room, "{free}% free");
    }
}

#[tokio::test]
async fn d21_a_message_never_overtakes_the_first_words() {
    let t = runs_app();
    let continue_run = |id: i64| {
        let uri = format!("/api/sessions/{id}/send");
        let t = &t;
        async move { t.post(&uri, json!({"text": "Continue"})).await.0 }
    };
    let id = go(&t, "fix the login", "Shop").await;
    assert_eq!(continue_run(id).await, StatusCode::CONFLICT);
    until_state(&t, id, "working").await;
    assert_eq!(t.herdr.prompts(), [sent(id, "fix the login")]);

    *t.herdr.fail_start_once.lock().unwrap() = Some("herdr is not running".into());
    let failed = go(&t, "fix the form", "Shop").await;
    until_state(&t, failed, "not_started").await;
    assert_eq!(continue_run(failed).await, StatusCode::CONFLICT);
    assert_eq!(t.session(failed).await["run_state"], "not_started");
    t.post(&format!("/api/sessions/{failed}/retry"), json!({}))
        .await;
    until_state(&t, failed, "working").await;
    assert_eq!(t.herdr.prompts()[1..], [sent(failed, "fix the form")]);
}

#[tokio::test]
async fn d22_words_that_arrived_are_never_sent_a_second_time() {
    let t = runs_app_with(|config| config.launch_window = Duration::from_secs(60));
    let id = go(&t, "fix the login", "Shop").await;
    until_claude_starts(&t, 1).await;
    set_held(&t, id, 2);
    hook(&t, id, words_event("fix the login")).await;
    let run = t.session(id).await;
    assert_eq!(run["held"], false);
    assert_eq!(run["run_state"], "working");
    assert_eq!(run["started_at"], 1_000_000);
    let (_, story) = t.get(&format!("/api/sessions/{id}/timeline")).await;
    let starts = story.as_array().unwrap().iter();
    assert_eq!(starts.filter(|entry| entry["kind"] == "started").count(), 1);
    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
