use std::time::Duration;

use axum::http::StatusCode;
use serde_json::json;

use crate::common::{Call, TestApp, test_app};

const V2_0_SCHEMA: &str = "
CREATE TABLE groups (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE folders (id INTEGER PRIMARY KEY, group_id INTEGER NOT NULL REFERENCES groups(id), path TEXT NOT NULL UNIQUE, pos INTEGER NOT NULL);
CREATE TABLE jobs (id INTEGER PRIMARY KEY, title TEXT NOT NULL, repo TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE sessions (
  id INTEGER PRIMARY KEY, title TEXT NOT NULL, repo TEXT NOT NULL,
  group_id INTEGER NOT NULL REFERENCES groups(id), job_id INTEGER REFERENCES jobs(id),
  prompt TEXT NOT NULL DEFAULT '', scope TEXT, goal TEXT, done_check TEXT,
  phase TEXT NOT NULL DEFAULT 'backlog', state TEXT, waiting_source TEXT, error TEXT,
  branch TEXT, worktree TEXT, workspace_id TEXT, pane_id TEXT, agent_name TEXT,
  first_mate INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, started_at INTEGER, ended_at INTEGER
);
INSERT INTO groups (id, name) VALUES (1, 'shop');
INSERT INTO folders (group_id, path, pos) VALUES (1, '/work/repos/shop', 0);
INSERT INTO sessions (id, title, repo, group_id, phase, created_at, started_at, ended_at)
  VALUES (1, 'Old task', '/work/repos/shop', 1, 'done', 100, 200, 500);
";

#[tokio::test]
async fn mig_an_old_v2_0_database_opens_with_its_rows_and_new_defaults() {
    let t = test_app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tb.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(V2_0_SCHEMA)
        .unwrap();
    let mut config = tb::Config::new(dir.path());
    config.db_path = path;
    let deps = tb::Deps {
        herdr: t.herdr.clone(),
        memory: t.memory.clone(),
        lavish: t.lavish.clone(),
        notifier: t.notifier.clone(),
        clock: t.clock.clone(),
        processes: t.processes.clone(),
    };
    let old = TestApp {
        app: tb::App::new(config, deps).unwrap(),
        herdr: t.herdr.clone(),
        memory: t.memory.clone(),
        notifier: t.notifier.clone(),
        lavish: t.lavish.clone(),
        clock: t.clock.clone(),
        processes: t.processes.clone(),
        dir,
    };

    let session = old.session(1).await;
    assert_eq!(session["title"], "Old task");
    assert_eq!(session["phase"], "done");
    assert_eq!(session["stopped"], false);
    assert_eq!(session["closed"], false);
    assert_eq!(session["priority"], 0);
    assert!(session["ram_mb"].is_null());
    assert!(session["last_screen"].is_null());
    assert!(session["eta"].is_null());
    assert_eq!(old.status().await["sessions_ram_mb"], 0);
    let created = old.new_session("New task", "/work/repos/shop").await;
    assert_eq!(created["id"], 2);
}

async fn start_held_then(t: &TestApp, action: &str) {
    *t.herdr.start_delay.lock().unwrap() = Some(Duration::from_millis(300));
    t.new_session("Fix login", "/work/repos/shop").await;
    let app = t.app.clone();
    let ticking = tokio::spawn(async move { app.tick().await });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !t
        .herdr
        .calls()
        .iter()
        .any(|c| matches!(c, Call::AgentStart { .. }))
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "agent_start never called"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (status, _) = t
        .post(&format!("/api/sessions/1/{action}"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    ticking.await.unwrap();
    let calls = t.herdr.calls();
    let started = calls
        .iter()
        .position(|c| matches!(c, Call::AgentStart { .. }))
        .unwrap();
    let closed = calls
        .iter()
        .position(|c| {
            c == &Call::WorkspaceClose {
                workspace: "w1".into(),
            }
        })
        .expect("workspace was never closed");
    assert!(closed > started, "calls {calls:?}");
    assert_eq!(t.status().await["running"], 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn race_stop_during_start_leaves_the_session_stopped_not_running() {
    let t = test_app();
    start_held_then(&t, "stop").await;
    let session = t.session(1).await;
    assert_eq!(session["stopped"], true);
    assert_eq!(session["phase"], "backlog");
    assert_eq!(session["closed"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn race_done_during_start_leaves_the_session_done_and_closed() {
    let t = test_app();
    start_held_then(&t, "done").await;
    let session = t.session(1).await;
    assert_eq!(session["phase"], "done");
    assert_eq!(session["closed"], true);
}
