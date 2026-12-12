use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU8, AtomicUsize, Ordering};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::TryRecvError;

use tb::herdr::{AgentInfo, AgentState, Herdr, HerdrPane, StartOutcome, Worktree};
use tb::{App, Config, Deps};

use crate::common::{
    FakeClock, FakeHerdr, FakeLavish, FakeMemory, FakeNotifier, FakeProcesses, test_app,
};

const MB: u64 = 1024;

fn session_events(events: &mut Receiver<String>) -> usize {
    let mut count = 0;
    loop {
        match events.try_recv() {
            Ok(what) if what == "sessions" => count += 1,
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return count,
        }
    }
}

fn ids(list: &Value) -> Vec<i64> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn g1_a_hook_that_changes_nothing_sends_no_event() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let pane = session["pane_id"].as_str().unwrap().to_string();
    let mut events = t.app.subscribe();

    for name in ["PreToolUse", "PostToolUse"] {
        let status = t
            .hook(&pane, json!({"hook_event_name": name, "tool_name": "Bash"}))
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    assert_eq!(session_events(&mut events), 0);
    assert_eq!(t.session(1).await["waiting"], false);
}

#[tokio::test]
async fn g1_a_hook_that_changes_the_session_sends_one_event() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    let pane = session["pane_id"].as_str().unwrap().to_string();
    let mut events = t.app.subscribe();

    t.hook(
        &pane,
        json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}),
    )
    .await;
    assert_eq!(session_events(&mut events), 1);
    assert_eq!(t.session(1).await["waiting"], true);

    let start = json!({"hook_event_name": "SessionStart", "session_id": "abc-123"});
    t.hook(&pane, start.clone()).await;
    assert_eq!(session_events(&mut events), 1);
    assert_eq!(t.session(1).await["claude_session_id"], "abc-123");

    t.hook(&pane, start).await;
    assert_eq!(session_events(&mut events), 0);
}

#[tokio::test]
async fn g2_ram_alone_refreshes_the_board_at_most_every_15_seconds() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.herdr.shell_pids.lock().unwrap().insert("p1".into(), 100);
    let mut events = t.app.subscribe();

    t.processes.set(&[(100, 1, 100 * MB)]);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 1);

    t.processes.set(&[(100, 1, 200 * MB)]);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 0);
    assert_eq!(t.session(1).await["ram_mb"], 200);

    t.advance(14);
    t.processes.set(&[(100, 1, 300 * MB)]);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 0);
    assert_eq!(t.session(1).await["ram_mb"], 300);
    assert_eq!(t.session(1).await["ram_peak_mb"], 300);

    t.advance(1);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 1);

    t.advance(15);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 0);
}

#[tokio::test]
async fn g2_a_real_change_still_shows_at_once_inside_the_quiet_time() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.herdr.shell_pids.lock().unwrap().insert("p1".into(), 100);
    t.processes.set(&[(100, 1, 100 * MB)]);
    t.app.poll().await;
    let mut events = t.app.subscribe();

    t.processes.set(&[(100, 1, 200 * MB)]);
    t.herdr.set_agent("tb-1", "p1", AgentState::Blocked);
    t.app.poll().await;
    assert_eq!(session_events(&mut events), 1);
    assert_eq!(t.session(1).await["waiting"], true);
}

fn part(title: &str) -> Value {
    json!({"title": title, "scope": "src", "goal": "do it", "done_check": "tests pass"})
}

#[tokio::test]
async fn g3_live_flag_leaves_done_sessions_and_finished_jobs_out() {
    let t = test_app();
    t.started_session("One", "/work/repos/shop").await;
    let two = t.started_session("Two", "/work/repos/api").await;
    t.post("/api/sessions/1/done", json!({})).await;

    assert_eq!(ids(&t.get("/api/sessions?live=1").await.1), vec![2]);
    assert_eq!(ids(&t.get("/api/sessions").await.1), vec![1, 2]);
    assert_eq!(ids(&t.get("/api/sessions?live=0").await.1), vec![1, 2]);
    assert_eq!(ids(&t.get("/api/history").await.1), vec![1]);
    let group = two["group_id"].as_i64().unwrap();
    assert_eq!(
        ids(&t
            .get(&format!("/api/sessions?live=1&group={group}"))
            .await
            .1),
        vec![2]
    );
    let other_group = t.session(1).await["group_id"].as_i64().unwrap();
    assert_eq!(
        ids(&t
            .get(&format!("/api/sessions?live=1&group={other_group}"))
            .await
            .1),
        Vec::<i64>::new()
    );

    let (status, finished) = t
        .post(
            "/api/jobs",
            json!({"title": "Finished", "repo": "/work/repos/shop", "parts": [part("a")]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, open) = t
        .post(
            "/api/jobs",
            json!({"title": "Open", "repo": "/work/repos/shop", "parts": [part("b"), part("c")]}),
        )
        .await;
    let finished_part = finished["sessions"][0].as_i64().unwrap();
    t.post(&format!("/api/sessions/{finished_part}/done"), json!({}))
        .await;

    let (status, live) = t.get("/api/jobs?live=1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&live), vec![open["id"].as_i64().unwrap()]);
    assert_eq!(live[0]["title"], "Open");
    assert_eq!(live[0]["parts_total"], 2);
    assert_eq!(live[0]["parts_final"], 0);
    assert_eq!(live[0]["sessions"], open["sessions"]);

    let (_, all) = t.get("/api/jobs").await;
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!(all[1]["title"], "Finished");
    assert_eq!(all[1]["sessions"][0]["title"], "a");
}

#[tokio::test]
async fn g3_groups_count_task_and_first_mate_sessions_apart() {
    let t = test_app();
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    let task = t.started_session("Fix login", "/work/repos/shop").await;
    t.post(&format!("/api/sessions/{}/done", task["id"]), json!({}))
        .await;

    let (_, groups) = t.get("/api/groups").await;
    let group = |id: &Value| {
        groups
            .as_array()
            .unwrap()
            .iter()
            .find(|group| &group["id"] == id)
            .unwrap()
            .clone()
    };
    let mate_group = group(&mate["group_id"]);
    assert_eq!(mate_group["mate_sessions"], 1);
    assert_eq!(mate_group["task_sessions"], 0);
    let task_group = group(&task["group_id"]);
    assert_eq!(task_group["mate_sessions"], 0);
    assert_eq!(task_group["task_sessions"], 1);
}

#[derive(Default)]
struct CountingHerdr {
    inner: FakeHerdr,
    lists: AtomicUsize,
}

impl Herdr for CountingHerdr {
    fn worktree_create(
        &self,
        repo: &std::path::Path,
        branch: &str,
        label: &str,
    ) -> anyhow::Result<Worktree> {
        self.inner.worktree_create(repo, branch, label)
    }
    fn workspace_create(&self, cwd: &std::path::Path, label: &str) -> anyhow::Result<Worktree> {
        self.inner.workspace_create(cwd, label)
    }
    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String> {
        self.inner.agent_read(name, lines)
    }
    fn agent_start(
        &self,
        name: &str,
        pane_id: &str,
        claude_args: &[String],
    ) -> anyhow::Result<StartOutcome> {
        self.inner.agent_start(name, pane_id, claude_args)
    }
    fn send_keys(&self, pane_id: &str, keys: &[String]) -> anyhow::Result<()> {
        self.inner.send_keys(pane_id, keys)
    }
    fn agent_wait_idle(&self, name: &str) -> anyhow::Result<()> {
        self.inner.agent_wait_idle(name)
    }
    fn agent_prompt(&self, name: &str, text: &str) -> anyhow::Result<()> {
        self.inner.agent_prompt(name, text)
    }
    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        self.inner.agent_list()
    }
    fn attach_command(&self, name: &str) -> Vec<String> {
        self.inner.attach_command(name)
    }
    fn workspace_close(&self, workspace_id: &str) -> anyhow::Result<()> {
        self.inner.workspace_close(workspace_id)
    }
    fn shell_pid(&self, pane_id: &str) -> anyhow::Result<u32> {
        self.inner.shell_pid(pane_id)
    }
    fn pane_list(&self) -> anyhow::Result<Vec<HerdrPane>> {
        self.inner.pane_list()
    }
}

async fn post(app: &App, uri: &str, body: Value) -> Value {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let request = axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let response = app.router().oneshot(request).await.unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn g4_poll_asks_the_first_mate_herdr_only_while_a_first_mate_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mate_herdr = Arc::new(CountingHerdr::default());
    let mut config = Config::new(dir.path());
    config.start_retry_wait = std::time::Duration::ZERO;
    let deps = Deps {
        herdr: Arc::new(FakeHerdr::default()),
        memory: Arc::new(FakeMemory(AtomicU8::new(40))),
        lavish: Arc::new(FakeLavish::default()),
        notifier: Arc::new(FakeNotifier::default()),
        clock: Arc::new(FakeClock(AtomicI64::new(1_000_000))),
        processes: Arc::new(FakeProcesses::default()),
    };
    let app = App::with_mate_herdr(config, deps, mate_herdr.clone()).unwrap();

    post(
        &app,
        "/api/sessions",
        json!({"title": "Fix login", "repo": "/work/repos/shop"}),
    )
    .await;
    app.tick().await;
    app.poll().await;
    app.poll().await;
    assert_eq!(mate_herdr.lists.load(Ordering::SeqCst), 0);

    let mate = post(&app, "/api/firstmate", json!({})).await;
    app.tick().await;
    app.poll().await;
    assert_eq!(mate_herdr.lists.load(Ordering::SeqCst), 1);

    post(
        &app,
        &format!("/api/sessions/{}/done", mate["id"]),
        json!({}),
    )
    .await;
    app.poll().await;
    assert_eq!(mate_herdr.lists.load(Ordering::SeqCst), 1);
}

fn topics(events: &mut Receiver<String>) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        match events.try_recv() {
            Ok(what) => seen.push(what),
            Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return seen,
        }
    }
}

#[tokio::test]
async fn g1_deleting_history_tells_the_reminders_only_when_one_pointed_at_it() {
    let t = test_app();
    let one = t.started_session("One", "/work/repos/shop").await;
    t.started_session("Two", "/work/repos/shop").await;
    let (status, _) = t
        .post(
            "/api/reminders",
            json!({"text": "Push the branch", "pane": one["pane_id"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    t.post("/api/sessions/1/done", json!({})).await;
    t.post("/api/sessions/2/done", json!({})).await;
    let mut events = t.app.subscribe();

    t.post("/api/history/delete", json!({"ids": [2]})).await;
    assert!(!topics(&mut events).contains(&"reminders".to_string()));

    t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert!(topics(&mut events).contains(&"reminders".to_string()));
    let (_, reminders) = t.get("/api/reminders").await;
    assert_eq!(reminders[0]["text"], "Push the branch");
    assert_eq!(reminders[0]["session_id"], Value::Null);
}
