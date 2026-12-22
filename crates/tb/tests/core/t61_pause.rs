use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{Call, TestApp, test_app, test_app_with};

async fn busy_session() -> TestApp {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook(
        "p1",
        json!({"hook_event_name": "SessionStart", "session_id": "abc-123"}),
    )
    .await;
    phase(&t, "working").await;
    t
}

async fn phase(t: &TestApp, phase: &str) {
    let (status, body) = t
        .post("/api/phase", json!({"pane": "p1", "phase": phase}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn pause(t: &TestApp, id: i64, note: &str) -> Value {
    let (status, body) = t
        .post(
            &format!("/api/sessions/{id}/pause"),
            json!({ "note": note }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn resume(t: &TestApp, id: i64, body: Option<Value>) {
    let (status, reply) = t
        .call("POST", &format!("/api/sessions/{id}/resume"), body)
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    t.app.tick().await;
}

#[tokio::test]
async fn p1_pause_stops_the_session_and_remembers_what_it_waits_for() {
    let t = busy_session().await;
    let before = t.herdr.calls().len();
    t.set_now(1_000_500);
    pause(&t, 1, "  vendor reply ").await;
    assert_eq!(
        t.herdr.calls()[before..].to_vec(),
        vec![
            Call::AgentRead {
                name: "tb-1".into(),
                lines: 200
            },
            Call::WorkspaceClose {
                workspace: "w1".into()
            },
        ]
    );
    let session = t.session(1).await;
    assert_eq!(session["phase"], "backlog");
    assert_eq!(session["stopped"], true);
    assert_eq!(session["queued"], false);
    assert_eq!(session["paused"], true);
    assert_eq!(session["paused_at"], 1_000_500);
    assert_eq!(session["pause_note"], "vendor reply");
    assert_eq!(session["paused_phase"], "working");
    let (_, story) = t.get("/api/sessions/1/timeline").await;
    assert_eq!(story[0]["kind"], "paused");
    assert_eq!(story[0]["detail"], "vendor reply");
    let calls = t.herdr.calls().len();
    t.app.tick().await;
    assert_eq!(t.herdr.calls().len(), calls);
}

#[tokio::test]
async fn p2_the_note_is_optional_and_short() {
    let t = test_app();
    for title in ["One", "Two", "Three"] {
        t.started_session(title, "/work/repos/shop").await;
    }
    let (status, _) = t.call("POST", "/api/sessions/1/pause", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(1).await["paused"], true);
    assert_eq!(t.session(1).await["pause_note"], Value::Null);
    pause(&t, 2, "   ").await;
    assert_eq!(t.session(2).await["pause_note"], Value::Null);
    pause(&t, 3, &"é".repeat(300)).await;
    assert_eq!(t.session(3).await["pause_note"], "é".repeat(200));
}

#[tokio::test]
async fn p2_pause_errors() {
    let t = test_app();
    for title in ["Done", "Stopped", "Paused"] {
        t.started_session(title, "/work/repos/shop").await;
    }
    t.post("/api/sessions/1/done", json!({})).await;
    t.post("/api/sessions/2/stop", json!({})).await;
    pause(&t, 3, "first").await;
    for id in 1..=3 {
        let (status, _) = t
            .post(
                &format!("/api/sessions/{id}/pause"),
                json!({"note": "again"}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "session {id}");
    }
    assert_eq!(t.session(3).await["pause_note"], "first");
    assert_eq!(t.session(2).await["paused"], false);
    assert_eq!(
        t.post("/api/sessions/99/pause", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn p3_resume_opens_the_same_conversation_and_waits_for_the_user() {
    let t = busy_session().await;
    pause(&t, 1, "vendor reply").await;
    let before = t.herdr.calls().len();
    resume(&t, 1, None).await;
    let calls = t.herdr.calls()[before..].to_vec();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(matches!(&calls[0], Call::WorkspaceCreate { .. }));
    match &calls[1] {
        Call::AgentStart { args, .. } => {
            assert_eq!(args[3..], ["--effort", "high", "--resume", "abc-123"])
        }
        other => panic!("second call {other:?}"),
    }
    let session = t.session(1).await;
    assert_eq!(session["phase"], "working");
    assert_eq!(session["stopped"], false);
    assert_eq!(session["paused"], false);
    assert_eq!(session["pause_note"], Value::Null);
}

#[tokio::test]
async fn p4_resume_with_a_message_sends_it() {
    let t = busy_session().await;
    pause(&t, 1, "").await;
    let before = t.herdr.prompts().len();
    resume(&t, 1, Some(json!({"message": " vendor said yes "}))).await;
    assert_eq!(
        t.herdr.prompts()[before..].to_vec(),
        vec![("tb-1".to_string(), "vendor said yes".to_string())]
    );

    pause(&t, 1, "").await;
    let before = t.herdr.prompts().len();
    resume(&t, 1, Some(json!({"message": "  "}))).await;
    assert_eq!(t.herdr.prompts().len(), before);
}

#[tokio::test]
async fn p4_a_message_is_not_lost_when_there_is_no_conversation_to_resume() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    pause(&t, 1, "").await;
    resume(&t, 1, Some(json!({"message": "vendor said yes"}))).await;
    let (_, text) = t.herdr.prompts().pop().unwrap();
    assert!(text.contains("Do: Fix login"), "{text}");
    assert!(text.contains("vendor said yes"), "{text}");
}

#[tokio::test]
async fn p4_a_final_ticket_resumed_with_a_message_works_again() {
    let t = busy_session().await;
    phase(&t, "final").await;
    pause(&t, 1, "").await;
    resume(&t, 1, Some(json!({"message": "one more fix"}))).await;
    assert_eq!(t.session(1).await["phase"], "working");
    let pane = t.session(1).await["pane_id"].as_str().unwrap().to_string();
    t.herdr.set_agent("tb-1", &pane, AgentState::Working);
    t.app.poll().await;
    t.herdr.set_agent("tb-1", &pane, AgentState::Idle);
    t.app.poll().await;
    assert_eq!(t.session(1).await["phase"], "final");
}

async fn lead_with_workers(count: usize) -> TestApp {
    let t = test_app_with(|config| config.max_running = 6);
    t.post(
        "/api/sessions",
        json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
    )
    .await;
    t.app.tick().await;
    let parts: Vec<Value> = (1..=count)
        .map(|n| json!({"title": format!("Part {n}"), "scope": "a/", "goal": "a", "done_check": "true"}))
        .collect();
    t.post(
        "/api/jobs",
        json!({"title": "Job", "repo": "/work/repos/shop", "pane": "p1", "parts": parts}),
    )
    .await;
    t.app.tick().await;
    t
}

async fn stopped_and_paused(t: &TestApp, id: i64) -> (Value, Value) {
    let session = t.session(id).await;
    (session["stopped"].clone(), session["paused"].clone())
}

#[tokio::test]
async fn p5_pausing_a_lead_pauses_its_workers_and_resume_wakes_only_those() {
    let t = lead_with_workers(3).await;
    t.post("/api/sessions/3/stop", json!({})).await;
    pause(&t, 4, "design").await;
    t.advance(10);
    pause(&t, 1, "vendor reply").await;
    assert_eq!(stopped_and_paused(&t, 1).await, (json!(true), json!(true)));
    assert_eq!(stopped_and_paused(&t, 2).await, (json!(true), json!(true)));
    assert_eq!(stopped_and_paused(&t, 3).await, (json!(true), json!(false)));
    assert_eq!(t.session(1).await["workers"][0]["paused"], true);
    assert_eq!(t.session(1).await["workers"][1]["paused"], false);

    resume(&t, 1, None).await;
    assert_eq!(
        stopped_and_paused(&t, 1).await,
        (json!(false), json!(false))
    );
    assert_eq!(
        stopped_and_paused(&t, 2).await,
        (json!(false), json!(false))
    );
    assert_eq!(stopped_and_paused(&t, 3).await, (json!(true), json!(false)));
    assert_eq!(stopped_and_paused(&t, 4).await, (json!(true), json!(true)));
}

#[tokio::test]
async fn p6_resume_all_leaves_paused_tickets_alone() {
    let t = lead_with_workers(2).await;
    pause(&t, 2, "design").await;
    t.post("/api/sessions/3/stop", json!({})).await;
    let (_, body) = t.post("/api/sessions/1/resume-workers", json!({})).await;
    assert_eq!(body, json!({"resumed": [3]}));
    t.post("/api/sessions/3/stop", json!({})).await;
    let (_, body) = t.post("/api/resume-all", json!({})).await;
    assert_eq!(body, json!({"resumed": [3]}));
    assert_eq!(stopped_and_paused(&t, 2).await, (json!(true), json!(true)));
}

#[tokio::test]
async fn p7_a_paused_ticket_is_not_auto_done_and_done_ends_the_pause() {
    let t = busy_session().await;
    phase(&t, "final").await;
    pause(&t, 1, "vendor reply").await;
    t.advance(6 * 3600);
    t.app.sweep_pages().await;
    assert_eq!(t.session(1).await["phase"], "backlog");
    t.post("/api/sessions/1/done", json!({})).await;
    let session = t.session(1).await;
    assert_eq!(session["phase"], "done");
    assert_eq!(session["paused"], false);
    assert_eq!(session["pause_note"], Value::Null);
}

#[tokio::test]
async fn p8_work_files_lost_during_the_pause_come_back() {
    let t = busy_session().await;
    let scratch = t.dir.path().join("work").join("scratchpad");
    std::fs::create_dir_all(scratch.join("lavish")).unwrap();
    let page = scratch.join("lavish").join("plan.html");
    std::fs::write(&page, "PLAN").unwrap();
    std::fs::write(scratch.join("plan.md"), "- [x] step 1").unwrap();
    let secret = t.dir.path().join("outside.txt");
    std::fs::write(&secret, "OUTSIDE").unwrap();
    std::os::unix::fs::symlink(&secret, scratch.join("link.txt")).unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "working", "page": page.display().to_string()}),
    )
    .await;
    pause(&t, 1, "").await;
    std::fs::remove_dir_all(&scratch).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::write(scratch.join("plan.md"), "NEWER").unwrap();

    resume(&t, 1, None).await;
    assert_eq!(std::fs::read_to_string(&page).unwrap(), "PLAN");
    assert_eq!(
        std::fs::read_to_string(scratch.join("plan.md")).unwrap(),
        "NEWER"
    );
    assert!(std::fs::symlink_metadata(scratch.join("link.txt")).is_err());
    assert!(!t.dir.path().join("paused").join("1").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p9_the_terminal_pauses_and_resumes() {
    let t = busy_session().await;
    let url = t.serve().await;
    let paused = t.tb(&url, None, &["pause", "1", "vendor", "reply"]).await;
    assert_eq!(
        paused.stdout.trim(),
        "session 1 paused (was working). Continue: tb resume 1",
        "stderr {}",
        paused.stderr
    );
    assert_eq!(t.session(1).await["pause_note"], "vendor reply");
    let resumed = t
        .tb(&url, None, &["resume", "1", "vendor", "said", "yes"])
        .await;
    assert_eq!(resumed.stdout.trim(), "session 1 resumed, opening tb-1");
    t.app.tick().await;
    let (_, text) = t.herdr.prompts().pop().unwrap();
    assert_eq!(text, "vendor said yes");

    let pane = t.session(1).await["pane_id"].as_str().unwrap().to_string();
    let own = t.tb(&url, Some(&pane), &["pause", "vendor reply"]).await;
    assert_eq!(own.code, 0, "stderr {}", own.stderr);
    assert_eq!(t.session(1).await["paused"], true);
    assert_eq!(t.session(1).await["pause_note"], "vendor reply");
    let unknown = t.tb(&url, None, &["pause", "99"]).await;
    assert_eq!(unknown.code, 1);
    let outside = t.tb(&url, None, &["pause"]).await;
    assert_ne!(outside.code, 0);
    let help = t.tb(&url, None, &["help"]).await;
    assert!(help.stdout.contains("tb pause"));
}
