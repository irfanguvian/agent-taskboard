use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU8};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::json;
use tb::herdr::{AgentInfo, AgentState, Herdr, HerdrPane, StartOutcome, Worktree};
use tb::{App, Config, Deps};
use tower::ServiceExt;

use crate::common::{FakeClock, FakeLavish, FakeMemory, FakeNotifier, FakeProcesses, test_app};

#[derive(Default)]
struct SlowHerdr {
    focused: Mutex<Vec<String>>,
}

impl Herdr for SlowHerdr {
    fn worktree_create(&self, repo: &Path, _: &str, label: &str) -> anyhow::Result<Worktree> {
        self.workspace_create(repo, label)
    }
    fn workspace_create(&self, cwd: &Path, _: &str) -> anyhow::Result<Worktree> {
        Ok(Worktree {
            workspace_id: "w1".into(),
            pane_id: "p1".into(),
            path: cwd.to_path_buf(),
        })
    }
    fn agent_read(&self, _: &str, _: u32) -> anyhow::Result<String> {
        Ok(String::new())
    }
    fn agent_start(&self, _: &str, _: &str, _: &[String]) -> anyhow::Result<StartOutcome> {
        Ok(StartOutcome::Ready)
    }
    fn send_keys(&self, _: &str, _: &[String]) -> anyhow::Result<()> {
        Ok(())
    }
    fn agent_wait_idle(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn agent_prompt(&self, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        Ok(Vec::new())
    }
    fn attach_command(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn workspace_close(&self, _: &str) -> anyhow::Result<()> {
        std::thread::sleep(Duration::from_millis(400));
        Ok(())
    }
    fn shell_pid(&self, _: &str) -> anyhow::Result<u32> {
        anyhow::bail!("no pane")
    }
    fn pane_list(&self) -> anyhow::Result<Vec<HerdrPane>> {
        Ok(Vec::new())
    }
    fn pane_terminals(&self) -> anyhow::Result<HashMap<String, String>> {
        Ok(HashMap::new())
    }
    fn agent_focus(&self, name: &str) -> anyhow::Result<()> {
        self.focused.lock().unwrap().push(name.to_string());
        Ok(())
    }
}

struct SlowApp {
    app: App,
    herdr: Arc<SlowHerdr>,
    memory: Arc<FakeMemory>,
    _dir: tempfile::TempDir,
}

impl SlowApp {
    async fn post(&self, uri: &str, body: serde_json::Value) -> StatusCode {
        let request = Request::post(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.app.router().oneshot(request).await.unwrap().status()
    }

    async fn phase_and_paused(&self) -> (String, bool) {
        let session = self.app.session(1).unwrap();
        (
            session["phase"].as_str().unwrap().to_string(),
            session["paused"] == true,
        )
    }

    fn focused(&self) -> Vec<String> {
        self.herdr.focused.lock().unwrap().clone()
    }

    fn set_free(&self, percent: u8) {
        self.memory
            .0
            .store(percent, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn slow_app_with_one_session() -> SlowApp {
    let dir = tempfile::tempdir().unwrap();
    let herdr = Arc::new(SlowHerdr::default());
    let memory = Arc::new(FakeMemory(AtomicU8::new(40)));
    let mut config = Config::new(dir.path());
    config.start_retry_wait = Duration::ZERO;
    let deps = Deps {
        herdr: herdr.clone(),
        memory: memory.clone(),
        lavish: Arc::new(FakeLavish::default()),
        notifier: Arc::new(FakeNotifier::default()),
        clock: Arc::new(FakeClock(AtomicI64::new(1_000_000))),
        processes: Arc::new(FakeProcesses::default()),
    };
    let t = SlowApp {
        app: App::new(config, deps).unwrap(),
        herdr,
        memory,
        _dir: dir,
    };
    t.post(
        "/api/sessions",
        json!({"title": "Fix login", "repo": "/work/repos/shop", "prompt": "Go"}),
    )
    .await;
    t.app.tick().await;
    t
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r1_a_pause_finishes_when_the_terminal_that_asked_for_it_dies() {
    let t = slow_app_with_one_session().await;
    let listener = tb::server::bind(0).await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = t.app.router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let body = json!({"pane": "p1", "note": "vendor"}).to_string();
    tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        write!(
            stream,
            "POST /api/pause HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(100));
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(t.phase_and_paused().await, ("backlog".to_string(), true));
}

#[tokio::test]
async fn r2_resume_from_the_terminal_shows_the_pane_once() {
    let t = slow_app_with_one_session().await;
    t.post("/api/sessions/1/pause", json!({})).await;
    t.post("/api/sessions/1/resume", json!({"focus": true}))
        .await;
    t.app.tick().await;
    assert_eq!(t.focused(), ["tb-1"]);

    t.post("/api/sessions/1/pause", json!({})).await;
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    assert_eq!(t.focused(), ["tb-1"]);
}

#[tokio::test]
async fn r2_a_resume_that_never_started_does_not_move_the_focus_later() {
    let t = slow_app_with_one_session().await;
    t.post("/api/sessions/1/pause", json!({})).await;
    t.set_free(5);
    t.post("/api/sessions/1/resume", json!({"focus": true}))
        .await;
    t.app.tick().await;
    t.post("/api/sessions/1/pause", json!({})).await;
    t.set_free(40);
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    assert!(t.focused().is_empty(), "{:?}", t.focused());
}

#[tokio::test]
async fn r2_resuming_a_stopped_session_does_not_move_the_focus() {
    let t = slow_app_with_one_session().await;
    t.post("/api/sessions/1/stop", json!({})).await;
    t.post("/api/sessions/1/resume", json!({"focus": true}))
        .await;
    t.app.tick().await;
    assert!(t.focused().is_empty());
}

#[tokio::test]
async fn r3_a_final_ticket_still_busy_is_not_auto_done() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.herdr.set_agent("tb-1", "p1", AgentState::Working);
    t.app.poll().await;
    t.post("/api/phase", json!({"pane": "p1", "phase": "final"}))
        .await;
    t.app.poll().await;
    t.advance(6 * 3600);
    t.app.sweep_pages().await;
    assert_eq!(t.session(1).await["phase"], "final");
}

#[tokio::test]
async fn r4_one_unreadable_work_file_does_not_drop_the_others() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let scratch: PathBuf = t.dir.path().join("scratchpad");
    std::fs::create_dir_all(scratch.join("lavish")).unwrap();
    let page = scratch.join("lavish").join("plan.html");
    std::fs::write(&page, "PLAN").unwrap();
    for name in ["a.md", "b.md", "c.md"] {
        std::fs::write(scratch.join(name), name).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(scratch.join("b.md"), std::fs::Permissions::from_mode(0o000)).unwrap();
    std::fs::set_permissions(&page, std::fs::Permissions::from_mode(0o000)).unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "working", "page": page.display().to_string()}),
    )
    .await;
    t.post("/api/sessions/1/pause", json!({})).await;
    let error = t.session(1).await["error"].as_str().unwrap().to_string();
    assert!(error.contains("2 work files"), "{error}");
    std::fs::remove_dir_all(&scratch).unwrap();
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    assert!(scratch.join("a.md").exists());
    assert!(scratch.join("c.md").exists());
    assert_eq!(t.session(1).await["phase"], "working");
}

#[tokio::test]
async fn r5_work_files_survive_a_resume_that_fails_to_start() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let scratch: PathBuf = t.dir.path().join("scratchpad");
    std::fs::create_dir_all(&scratch).unwrap();
    let page = scratch.join("plan.html");
    std::fs::write(&page, "PLAN").unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "working", "page": page.display().to_string()}),
    )
    .await;
    t.post("/api/sessions/1/pause", json!({})).await;
    *t.herdr.fail_start_once.lock().unwrap() = Some("no herdr".into());
    t.post("/api/sessions/1/resume", json!({})).await;
    t.app.tick().await;
    std::fs::remove_dir_all(&scratch).unwrap();
    t.post("/api/sessions/1/retry", json!({})).await;
    t.app.tick().await;
    assert_eq!(std::fs::read_to_string(&page).unwrap(), "PLAN");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r6_a_flag_is_not_sent_to_claude_as_a_message() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let url = t.serve().await;
    t.tb(&url, None, &["pause", "1"]).await;
    for args in [["resume", "1", "--all"], ["resume", "1", "--help"]] {
        assert_eq!(t.tb(&url, None, &args).await.code, 2);
    }
    assert_eq!(t.session(1).await["paused"], true);
}
