use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app, test_app_with};

const LOCAL_HOST: (&str, &str) = ("host", "127.0.0.1:7788");

fn pages_app() -> TestApp {
    test_app_with(|config| {
        config.lavish_state = config.data_dir.join("lavish-state.json");
        config.home_dir = config.data_dir.clone();
    })
}

fn page_file(t: &TestApp, name: &str) -> PathBuf {
    let page = t.dir.path().join(name);
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "<title>Page</title>LIVE").unwrap();
    page
}

fn lavish_key(n: usize) -> String {
    format!("{n:016x}")
}

fn lavish_knows(t: &TestApp, files: &[&str], status: &str) {
    let sessions: serde_json::Map<String, Value> = files
        .iter()
        .enumerate()
        .map(|(n, file)| {
            let key = lavish_key(n);
            let url = format!("http://127.0.0.1:4387/session/{key}");
            (
                key.clone(),
                json!({"key": key, "file": file, "url": url, "status": status}),
            )
        })
        .collect();
    std::fs::write(
        t.dir.path().join("lavish-state.json"),
        json!({"sessions": sessions}).to_string(),
    )
    .unwrap();
}

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

fn exports(t: &TestApp) -> Vec<String> {
    t.lavish.0.lock().unwrap().clone()
}

async fn waits_on(t: &TestApp, page: &str) {
    let (status, body) = t
        .post(
            "/api/waiting",
            json!({"pane": "p1", "on": true, "page": page}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn lead_with_workers(count: usize) -> TestApp {
    let t = test_app_with(|config| config.max_running = 6);
    t.post(
        "/api/sessions",
        json!({"title": "Lead", "repo": "/work/repos/shop", "prompt": "Go", "orchestrator": true}),
    )
    .await;
    t.app.tick().await;
    let parts: Vec<Value> = (0..count)
        .map(|n| json!({"title": format!("W{n}"), "scope": format!("{n}/"), "goal": "a", "done_check": "true"}))
        .collect();
    t.post(
        "/api/jobs",
        json!({"title": "J", "repo": "/work/repos/shop", "pane": "p1", "parts": parts}),
    )
    .await;
    t.app.tick().await;
    t
}

async fn rest(t: &TestApp) {
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "x"}),
    )
    .await;
}

async fn timeline(t: &TestApp, id: i64) -> Vec<Value> {
    let (status, story) = t.get(&format!("/api/sessions/{id}/timeline")).await;
    assert_eq!(status, StatusCode::OK);
    story.as_array().unwrap().clone()
}

fn kinds(story: &[Value]) -> Vec<String> {
    story
        .iter()
        .map(|entry| entry["kind"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn f1_a_bad_key_never_reaches_a_file_that_exists() {
    let t = pages_app();
    let pages = t.dir.path().join("pages");
    std::fs::create_dir_all(pages.join("lavish")).unwrap();
    std::fs::write(pages.join("1.html"), "SECRET").unwrap();
    for name in ["0123456789abcde", "0123456789ABCDEF"] {
        std::fs::write(pages.join("lavish").join(format!("{name}.html")), "SECRET").unwrap();
    }
    for key in ["..%2F1", "0123456789abcde", "0123456789ABCDEF"] {
        let (status, _) = t.raw("GET", &format!("/api/lavish/{key}"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{key}");
    }
}

#[tokio::test]
async fn f2_a_failed_copy_waits_for_a_change_and_private_folders_stop_at_the_first_failure() {
    let t = pages_app();
    let first = text(&page_file(&t, "Documents/first.html"));
    let second = text(&page_file(&t, "Documents/second.html"));
    let open = page_file(&t, "open.html");
    lavish_knows(&t, &[&first, &second, &text(&open)], "open");
    t.lavish.1.store(true, Ordering::SeqCst);
    t.app.copy_lavish_pages().await;
    let expected = vec![
        format!("export {}", open.display()),
        format!("export {first}"),
    ];
    assert_eq!(exports(&t), expected);

    t.lavish.1.store(false, Ordering::SeqCst);
    t.app.copy_lavish_pages().await;
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t).len(), 3);
    assert_eq!(exports(&t)[2], format!("export {second}"));

    std::fs::File::open(&open)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t).len(), 4);
}

#[tokio::test]
async fn f3_links_and_parent_paths_are_not_copied() {
    let t = pages_app();
    let page = page_file(&t, "real.html");
    let link = t.dir.path().join("link.html");
    std::os::unix::fs::symlink(&page, &link).unwrap();
    let parent = t.dir.path().join("x").join("..").join("real.html");
    std::fs::create_dir_all(t.dir.path().join("x")).unwrap();
    lavish_knows(&t, &[&text(&link), &text(&parent)], "open");
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t), Vec::<String>::new());
}

#[tokio::test]
async fn f4_an_ended_lavish_page_opens_as_our_copy() {
    let t = pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let page = text(&page_file(&t, "plan.html"));
    lavish_knows(&t, &[&page], "ended");
    waits_on(&t, &page).await;
    let (_, headers, _) = t
        .send("GET", "/api/pages/1/open", &[LOCAL_HOST], None)
        .await;
    assert_eq!(headers["location"], "/api/pages/1");
    assert_eq!(t.get("/api/pages").await.1[0]["answer_url"], Value::Null);
}

#[tokio::test]
async fn f5_deleting_a_session_removes_its_copies() {
    let t = pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let page = text(&page_file(&t, "plan.html"));
    lavish_knows(&t, &[&page], "open");
    t.app.copy_lavish_pages().await;
    waits_on(&t, &page).await;
    t.app.copy_lavish_pages().await;
    let pages = t.dir.path().join("pages");
    let copies = [
        pages.join("1.html"),
        pages.join("lavish").join(format!("{}.html", lavish_key(0))),
    ];
    assert!(copies.iter().all(|copy| copy.exists()), "{copies:?}");
    t.post("/api/sessions/1/done", json!({})).await;
    t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert!(copies.iter().all(|copy| !copy.exists()), "{copies:?}");
}

#[tokio::test]
async fn f6_pages_come_newest_first() {
    let t = pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let old = text(&page_file(&t, "old.html"));
    let new = text(&page_file(&t, "new.html"));
    let outside = page_file(&t, "outside.html");
    std::fs::File::open(&outside)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_050))
        .unwrap();
    lavish_knows(&t, &[&text(&outside)], "open");
    waits_on(&t, &old).await;
    t.set_now(1_000_100);
    waits_on(&t, &new).await;
    t.app.copy_lavish_pages().await;
    let list = t.get("/api/pages").await.1;
    let order: Vec<i64> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["at"].as_i64().unwrap())
        .collect();
    assert_eq!(order, vec![1_000_100, 1_000_050, 1_000_000]);
}

#[tokio::test]
async fn f7_the_timeline_keeps_the_newest_thirty_and_tells_stops_waits_and_errors() {
    let t = lead_with_workers(1).await;
    for n in 0..20 {
        for phase in ["planning", "working"] {
            t.set_now(1_000_100 + n);
            t.post("/api/phase", json!({"pane": "p1", "phase": phase}))
                .await;
        }
    }
    t.set_now(1_000_200);
    t.post("/api/waiting", json!({"pane": "p2", "on": true}))
        .await;
    t.post("/api/waiting", json!({"pane": "p2", "on": false}))
        .await;
    t.post("/api/sessions/1/stop", json!({})).await;
    t.post("/api/sessions/1/resume", json!({})).await;
    let story = timeline(&t, 1).await;
    assert_eq!(story.len(), 30);
    let newest = kinds(&story);
    for kind in ["stopped", "resumed", "waiting"] {
        assert!(newest[..4].iter().any(|found| found == kind), "{newest:?}");
    }
    let waiting = story
        .iter()
        .find(|entry| entry["kind"] == "waiting")
        .unwrap();
    assert_eq!(waiting["session"]["id"], 2);

    let t = test_app();
    *t.herdr.fail_start_once.lock().unwrap() = Some("no room".to_string());
    t.new_session("A", "/work/repos/shop").await;
    t.app.tick().await;
    assert_eq!(kinds(&timeline(&t, 1).await), vec!["error"]);
}

#[tokio::test]
async fn f8_the_first_mate_can_post_up_next_and_its_updates_do_not_show_it() {
    let t = test_app();
    t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let pane = t.session(1).await["pane_id"].as_str().unwrap().to_string();
    let item = json!([{"title": "A", "why": ""}]);
    let (status, _) = t
        .post("/api/next", json!({"pane": pane, "items": item}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, mate) = t.get("/api/firstmate").await;
    assert_eq!(mate["updates"], json!([]));
    assert_eq!(mate["session"]["up_next"], item);
}

#[tokio::test]
async fn f9_a_question_from_a_lead_with_busy_workers_needs_you() {
    let t = lead_with_workers(1).await;
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    assert_eq!(t.session(1).await["waiting"], true);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn f10_a_worker_whose_pane_is_gone_wakes_its_resting_lead() {
    let t = lead_with_workers(1).await;
    rest(&t).await;
    let name = |session: &Value| session["agent_name"].as_str().unwrap().to_string();
    let lead = name(&t.session(1).await);
    let worker = name(&t.session(2).await);
    t.herdr.set_agent(&lead, "p1", AgentState::Idle);
    t.herdr.set_agent(&worker, "p2", AgentState::Working);
    t.advance(120);
    t.app.poll().await;
    assert_eq!(t.session(1).await["waiting"], false);

    t.herdr
        .agents
        .lock()
        .unwrap()
        .retain(|agent| agent.pane_id != "p2");
    t.app.poll().await;
    assert_eq!(t.session(1).await["waiting"], true);
    t.app.poll().await;
    assert_eq!(t.notify_count(), 1);

    t.herdr.set_agent(&worker, "p2", AgentState::Working);
    t.app.poll().await;
    assert_eq!(t.session(1).await["waiting"], false);
}

#[tokio::test]
async fn f11_a_worker_that_just_started_is_not_called_gone() {
    let t = lead_with_workers(1).await;
    rest(&t).await;
    t.herdr.agents.lock().unwrap().clear();
    t.advance(30);
    t.app.poll().await;
    assert_eq!(t.session(1).await["waiting"], false);
}

#[tokio::test]
async fn f12_a_quiet_rest_is_not_told_as_needs_you() {
    let t = lead_with_workers(1).await;
    rest(&t).await;
    t.hook(
        "p1",
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "worker says hi"}),
    )
    .await;
    let story = kinds(&timeline(&t, 1).await);
    for kind in ["waiting", "answered"] {
        assert!(!story.iter().any(|found| found == kind), "{story:?}");
    }

    rest(&t).await;
    t.set_now(1_000_900);
    t.post("/api/phase", json!({"pane": "p2", "phase": "final"}))
        .await;
    assert_eq!(t.session(1).await["waiting_since"], 1_000_900);
    assert!(kinds(&timeline(&t, 1).await).contains(&"waiting".to_string()));
}

#[tokio::test]
async fn f13_a_half_written_lavish_state_keeps_the_known_pages() {
    let t = pages_app();
    let page = text(&page_file(&t, "plan.html"));
    lavish_knows(&t, &[&page], "open");
    t.app.copy_lavish_pages().await;
    assert_eq!(t.get("/api/pages").await.1.as_array().unwrap().len(), 1);
    std::fs::write(t.dir.path().join("lavish-state.json"), "{\"sessions\": {").unwrap();
    assert_eq!(t.get("/api/pages").await.1.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn f14_deleting_a_session_whose_last_save_failed_removes_its_early_copy() {
    let t = pages_app();
    t.started_session("A", "/work/repos/shop").await;
    let page = text(&page_file(&t, "plan.html"));
    lavish_knows(&t, &[&page], "open");
    waits_on(&t, &page).await;
    t.app.copy_lavish_pages().await;
    t.lavish.1.store(true, Ordering::SeqCst);
    t.post("/api/sessions/1/done", json!({})).await;
    let copy = t.dir.path().join("pages").join("1.html");
    assert!(copy.exists());
    t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert!(!copy.exists());
}
