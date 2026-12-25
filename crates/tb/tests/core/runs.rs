use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;
use tb::system::WakeProbe;
use tb::{App, Config, Deps};

use crate::common::{TestApp, test_app_with};

pub const SHOP: &str = "/work/repos/shop";
pub const API: &str = "/work/repos/api";
pub const WINDOW: Duration = Duration::from_millis(300);
const TEST_NOW: i64 = 1_000_000;
const PATIENCE: Duration = Duration::from_secs(5);

pub fn history_line(ago_secs: i64, folder: &str, claude_id: &str, words: &str) -> String {
    json!({
        "display": words,
        "pastedContents": {},
        "timestamp": (TEST_NOW - ago_secs) * 1000,
        "project": folder,
        "sessionId": claude_id,
    })
    .to_string()
}

pub fn write_history(file: &Path, lines: &[String]) {
    std::fs::write(file, lines.join("\n") + "\n").unwrap();
}

struct FakeWake(PathBuf);

impl WakeProbe for FakeWake {
    fn is_fully_awake(&self) -> bool {
        !self.0.exists()
    }
}

pub fn set_awake(t: &TestApp, is_awake: bool) {
    let sign = t.dir.path().join("screen-is-off");
    if is_awake {
        std::fs::remove_file(sign).unwrap();
    } else {
        std::fs::write(sign, "").unwrap();
    }
}

fn set_up_runs(config: &mut Config) {
    config.min_free_percent = 12;
    config.launch_window = WINDOW;
    config.ram_wait_step = Duration::from_millis(50);
    config.wake = Arc::new(FakeWake(config.data_dir.join("screen-is-off")));
    config.start_retry_wait = Duration::ZERO;
    config.history_file = config.data_dir.join("history.jsonl");
}

pub fn runs_app() -> TestApp {
    runs_app_with(|_| {})
}

pub fn runs_app_with(edit: impl FnOnce(&mut Config)) -> TestApp {
    test_app_with(|config| {
        set_up_runs(config);
        write_history(
            &config.history_file,
            &[
                history_line(3600, API, "a1", "token form"),
                history_line(60, SHOP, "s1", "login page"),
            ],
        );
        edit(config);
    })
}

pub struct RealFolders {
    root: tempfile::TempDir,
}

impl RealFolders {
    pub fn path(&self, inside: &str) -> PathBuf {
        self.root.path().canonicalize().unwrap().join(inside)
    }

    pub fn write(&self, file: &str, size: usize) {
        let file = self.path(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "r".repeat(size)).unwrap();
    }
}

pub fn app_with_real_folders(projects: &[&str], files: &[(&str, usize)]) -> (TestApp, RealFolders) {
    let folders = RealFolders {
        root: tempfile::tempdir().unwrap(),
    };
    std::fs::create_dir_all(folders.path("home")).unwrap();
    for project in projects {
        std::fs::create_dir_all(folders.path(project)).unwrap();
    }
    for (file, size) in files {
        folders.write(file, *size);
    }
    let lines: Vec<String> = projects
        .iter()
        .enumerate()
        .map(|(place, project)| {
            let folder = folders.path(project).display().to_string();
            history_line(100 * (place as i64 + 1), &folder, project, "hello")
        })
        .collect();
    let t = runs_app_with(|config| {
        config.home_dir = folders.path("home");
        write_history(&config.history_file, &lines);
    });
    let connection = rusqlite::Connection::open(t.dir.path().join("tb.db")).unwrap();
    for project in projects {
        let folder = folders.path(project).display().to_string();
        let name = project.rsplit('/').next().unwrap();
        connection
            .execute(
                "INSERT INTO projects (name, folder, match_words) VALUES (?1, ?2, ?1)",
                [name, &folder],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO project_folders (path, project_id) SELECT folder, id FROM projects WHERE name = ?1",
                [name],
            )
            .unwrap();
    }
    (t, folders)
}

pub fn restarted(before: &TestApp) -> TestApp {
    restarted_with(before, |_| {})
}

pub fn restarted_with(before: &TestApp, edit: impl FnOnce(&mut Config)) -> TestApp {
    let mut config = Config::new(before.dir.path());
    set_up_runs(&mut config);
    edit(&mut config);
    let deps = Deps {
        herdr: before.herdr.clone(),
        memory: before.memory.clone(),
        lavish: before.lavish.clone(),
        notifier: before.notifier.clone(),
        clock: before.clock.clone(),
        processes: before.processes.clone(),
    };
    TestApp {
        app: App::new(config, deps).unwrap(),
        herdr: before.herdr.clone(),
        memory: before.memory.clone(),
        notifier: before.notifier.clone(),
        lavish: before.lavish.clone(),
        clock: before.clock.clone(),
        processes: before.processes.clone(),
        dir: tempfile::tempdir().unwrap(),
    }
}

pub async fn until(what: &str, mut is_true: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_true() {
        assert!(Instant::now() < deadline, "waited too long for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub async fn until_state(t: &TestApp, id: i64, state: &str) -> Value {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let run = t.session(id).await;
        if run["run_state"] == state {
            return run;
        }
        assert!(
            Instant::now() < deadline,
            "run {id} is {} and not {state}: {}",
            run["run_state"],
            run["question"]
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub async fn until_claude_starts(t: &TestApp, count: usize) {
    until("Claude to start", || t.herdr.starts().len() == count).await;
}

pub async fn project_id(t: &TestApp, name: &str) -> i64 {
    let (status, projects) = t.get("/api/projects").await;
    assert_eq!(status, StatusCode::OK, "{projects}");
    projects
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["name"] == name)
        .unwrap_or_else(|| panic!("no project {name} in {projects}"))["id"]
        .as_i64()
        .unwrap()
}

pub async fn go(t: &TestApp, words: &str, project: &str) -> i64 {
    let project_id = project_id(t, project).await;
    let (status, reply) = t
        .post("/api/go", json!({"text": words, "project_id": project_id}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    reply["session"]["id"].as_i64().unwrap()
}

pub async fn hook(t: &TestApp, id: i64, mut event: Value) -> Value {
    event["session_id"] = json!(format!("claude-{id}"));
    pane_hook(t, &format!("p{id}"), event).await
}

pub async fn pane_hook(t: &TestApp, pane: &str, event: Value) -> Value {
    let (status, reply) = t
        .post("/api/hook", json!({"pane": pane, "event": event}))
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    reply
}

pub fn set_run_agent(t: &TestApp, id: i64, state: AgentState) {
    t.herdr
        .set_agent(&format!("tb-{id}"), &format!("p{id}"), state);
}

pub async fn claude_works(t: &TestApp, id: i64) {
    until_state(t, id, "working").await;
    set_run_agent(t, id, AgentState::Working);
    hook(
        t,
        id,
        json!({"hook_event_name": "SessionStart", "source": "startup"}),
    )
    .await;
}

pub async fn working_run(t: &TestApp, words: &str) -> i64 {
    let id = go(t, words, "Shop").await;
    claude_works(t, id).await;
    id
}

pub fn stop_event(message: &str) -> Value {
    json!({
        "hook_event_name": "Stop",
        "last_assistant_message": message,
        "background_tasks": [],
        "session_crons": [],
    })
}

pub async fn end_turn(t: &TestApp, id: i64, message: &str) -> Value {
    set_run_agent(t, id, AgentState::Idle);
    hook(t, id, stop_event(message)).await
}

pub async fn finished_run(t: &TestApp, words: &str) -> i64 {
    let id = working_run(t, words).await;
    end_turn(t, id, "Verdict: DONE. It works.").await;
    t.app.poll().await;
    id
}

pub async fn digest_button(t: &TestApp) -> i64 {
    let shop = project_id(t, "Shop").await;
    let body =
        json!({"name": "Digest", "icon": "case", "project_id": shop, "prompt": "/digest all"});
    let (status, button) = t.post("/api/buttons", body).await;
    assert_eq!(status, StatusCode::CREATED, "{button}");
    button["id"].as_i64().unwrap()
}

pub async fn press(t: &TestApp, id: i64) -> i64 {
    let (_, reply) = t.post(&format!("/api/buttons/{id}/press"), json!({})).await;
    reply["session"]["id"].as_i64().unwrap()
}

pub fn run_real_hook(url: &str, pane: &str, event: &Value) -> std::process::Output {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_tb"))
        .arg("hook")
        .env("TB_URL", url)
        .env("HERDR_PANE_ID", pane)
        .env_remove("HERDR_SOCKET_PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(event.to_string().as_bytes()).unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

pub async fn real_hook(url: &str, pane: &str, event: Value) -> String {
    let (url, pane) = (url.to_string(), pane.to_string());
    let output = tokio::task::spawn_blocking(move || run_real_hook(&url, &pane, &event))
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    String::from_utf8_lossy(&output.stdout).to_string()
}

pub const MONDAY: i64 = 1_797_811_200;

pub fn monday_at(hour: i64, minute: i64) -> i64 {
    MONDAY + hour * 3600 + minute * 60
}

pub async fn look_until(t: &TestApp, moment: i64) {
    use tb::system::Clock;
    while t.clock.now() < moment {
        t.advance((moment - t.clock.now()).min(15));
        t.app.poll().await;
    }
}

pub fn set_held(t: &TestApp, id: i64, held: i64) {
    rusqlite::Connection::open(t.dir.path().join("tb.db"))
        .unwrap()
        .execute("UPDATE sessions SET held = ?2 WHERE id = ?1", [id, held])
        .unwrap();
}

pub fn words_event(words: &str) -> Value {
    json!({"hook_event_name": "UserPromptSubmit", "prompt": words})
}

pub fn start_event(claude_id: &str, source: &str) -> Value {
    json!({"hook_event_name": "SessionStart", "source": source, "session_id": claude_id})
}

const STEP: &str = "case \"$1\" in herdr|claude) name=$1; shift; \"$STEPS/$name\" \"$STEPS/step.sh\" \"$@\";; *) \"$TB\" hook;; esac\nexit 0\n";

pub async fn hook_inside(url: &str, pane: &str, event: Value, parents: &[&str]) -> String {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let folder = tempfile::tempdir().unwrap();
    for name in ["herdr", "claude"] {
        std::os::unix::fs::symlink("/bin/bash", folder.path().join(name)).unwrap();
    }
    std::fs::write(folder.path().join("step.sh"), STEP).unwrap();
    let mut command = Command::new(folder.path().join("herdr"));
    command
        .arg(folder.path().join("step.sh"))
        .args(parents)
        .env("STEPS", folder.path())
        .env("TB", env!("CARGO_BIN_EXE_tb"))
        .env("TB_URL", url)
        .env("HERDR_PANE_ID", pane)
        .env_remove("HERDR_SOCKET_PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let output = tokio::task::spawn_blocking(move || {
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(event.to_string().as_bytes()).unwrap();
        drop(stdin);
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string()
}
