use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use tb::herdr::{AgentInfo, AgentState, Herdr, StartOutcome, Worktree};
use tb::system::{Clock, Lavish, MemoryProbe, Notifier};
use tb::{App, Config, Deps};

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    WorkspaceCreate {
        cwd: PathBuf,
        label: String,
    },
    AgentRead {
        name: String,
        lines: u32,
    },
    WorktreeCreate {
        repo: PathBuf,
        branch: String,
        label: String,
    },
    AgentStart {
        name: String,
        pane: String,
        args: Vec<String>,
    },
    SendKeys {
        pane: String,
        keys: Vec<String>,
    },
    WaitIdle {
        name: String,
    },
    Prompt {
        name: String,
        text: String,
    },
}

#[derive(Default)]
pub struct FakeHerdr {
    pub calls: Mutex<Vec<Call>>,
    pub needs_trust: Mutex<bool>,
    pub fail_worktree: Mutex<Option<String>>,
    pub agents: Mutex<Vec<AgentInfo>>,
    pub attach: Mutex<Vec<String>>,
    pub created: Mutex<u32>,
    pub busy_starts: Mutex<u32>,
    pub fail_start_once: Mutex<Option<String>>,
    pub fail_prompt_once: Mutex<Option<String>>,
}

impl FakeHerdr {
    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    pub fn starts(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::AgentStart { name, .. } => Some(name),
                _ => None,
            })
            .collect()
    }

    pub fn prompts(&self) -> Vec<(String, String)> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Prompt { name, text } => Some((name, text)),
                _ => None,
            })
            .collect()
    }

    pub fn set_agent(&self, name: &str, pane: &str, state: AgentState) {
        let mut agents = self.agents.lock().unwrap();
        agents.retain(|a| a.name != name);
        agents.push(AgentInfo {
            name: name.to_string(),
            pane_id: pane.to_string(),
            state,
        });
    }
}

impl Herdr for FakeHerdr {
    fn worktree_create(&self, repo: &Path, branch: &str, label: &str) -> anyhow::Result<Worktree> {
        self.calls.lock().unwrap().push(Call::WorktreeCreate {
            repo: repo.to_path_buf(),
            branch: branch.to_string(),
            label: label.to_string(),
        });
        if let Some(message) = self.fail_worktree.lock().unwrap().clone() {
            return Err(anyhow::anyhow!(message));
        }
        let mut created = self.created.lock().unwrap();
        *created += 1;
        Ok(Worktree {
            workspace_id: format!("w{created}"),
            pane_id: format!("p{created}"),
            path: PathBuf::from(format!("/work/wt/{branch}")),
        })
    }

    fn workspace_create(&self, cwd: &Path, label: &str) -> anyhow::Result<Worktree> {
        self.calls.lock().unwrap().push(Call::WorkspaceCreate {
            cwd: cwd.to_path_buf(),
            label: label.to_string(),
        });
        let mut created = self.created.lock().unwrap();
        *created += 1;
        Ok(Worktree {
            workspace_id: format!("w{created}"),
            pane_id: format!("p{created}"),
            path: cwd.to_path_buf(),
        })
    }

    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String> {
        self.calls.lock().unwrap().push(Call::AgentRead {
            name: name.to_string(),
            lines,
        });
        Ok(format!("screen of {name}"))
    }

    fn agent_start(
        &self,
        name: &str,
        pane_id: &str,
        claude_args: &[String],
    ) -> anyhow::Result<StartOutcome> {
        self.calls.lock().unwrap().push(Call::AgentStart {
            name: name.to_string(),
            pane: pane_id.to_string(),
            args: claude_args.to_vec(),
        });
        {
            let mut busy = self.busy_starts.lock().unwrap();
            if *busy > 0 {
                *busy -= 1;
                return Err(anyhow::anyhow!(
                    "herdr agent start: agent target pane {pane_id} is not an available shell (agent_pane_busy)"
                ));
            }
        }
        if let Some(message) = self.fail_start_once.lock().unwrap().take() {
            return Err(anyhow::anyhow!(message));
        }
        if *self.needs_trust.lock().unwrap() {
            Ok(StartOutcome::NeedsTrust)
        } else {
            Ok(StartOutcome::Ready)
        }
    }

    fn send_keys(&self, pane_id: &str, keys: &[String]) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(Call::SendKeys {
            pane: pane_id.to_string(),
            keys: keys.to_vec(),
        });
        Ok(())
    }

    fn agent_wait_idle(&self, name: &str) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(Call::WaitIdle {
            name: name.to_string(),
        });
        Ok(())
    }

    fn agent_prompt(&self, name: &str, text: &str) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(Call::Prompt {
            name: name.to_string(),
            text: text.to_string(),
        });
        if let Some(message) = self.fail_prompt_once.lock().unwrap().take() {
            return Err(anyhow::anyhow!(message));
        }
        Ok(())
    }

    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        Ok(self.agents.lock().unwrap().clone())
    }

    fn attach_command(&self, _name: &str) -> Vec<String> {
        self.attach.lock().unwrap().clone()
    }
}

pub struct FakeMemory(pub AtomicU8);

impl MemoryProbe for FakeMemory {
    fn free_percent(&self) -> u8 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct FakeNotifier(pub Mutex<Vec<(String, String)>>);

impl Notifier for FakeNotifier {
    fn notify(&self, title: &str, body: &str) {
        self.0
            .lock()
            .unwrap()
            .push((title.to_string(), body.to_string()));
    }
}

#[derive(Default)]
pub struct FakeLavish(pub Mutex<Vec<String>>, pub std::sync::atomic::AtomicBool);

impl Lavish for FakeLavish {
    fn export(&self, page: &Path, dest: &Path) -> anyhow::Result<()> {
        self.0
            .lock()
            .unwrap()
            .push(format!("export {}", page.display()));
        if self.1.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("lavish export failed"));
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(dest, "SAVED")?;
        Ok(())
    }

    fn end(&self, page: &Path) -> anyhow::Result<()> {
        self.0
            .lock()
            .unwrap()
            .push(format!("end {}", page.display()));
        Ok(())
    }
}

pub struct FakeClock(pub AtomicI64);

impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub struct TestApp {
    pub app: App,
    pub herdr: Arc<FakeHerdr>,
    pub memory: Arc<FakeMemory>,
    pub notifier: Arc<FakeNotifier>,
    pub lavish: Arc<FakeLavish>,
    pub clock: Arc<FakeClock>,
    pub dir: tempfile::TempDir,
}

pub fn test_app() -> TestApp {
    let dir = tempfile::tempdir().unwrap();
    let herdr = Arc::new(FakeHerdr::default());
    let memory = Arc::new(FakeMemory(AtomicU8::new(40)));
    let notifier = Arc::new(FakeNotifier::default());
    let lavish = Arc::new(FakeLavish::default());
    let clock = Arc::new(FakeClock(AtomicI64::new(1_000_000)));
    let mut config = Config::new(dir.path());
    config.start_retry_wait = std::time::Duration::ZERO;
    let deps = Deps {
        herdr: herdr.clone(),
        memory: memory.clone(),
        lavish: lavish.clone(),
        notifier: notifier.clone(),
        clock: clock.clone(),
    };
    let app = App::new(config, deps).unwrap();
    TestApp {
        app,
        herdr,
        memory,
        notifier,
        lavish,
        clock,
        dir,
    }
}

impl TestApp {
    pub fn set_free(&self, percent: u8) {
        self.memory.0.store(percent, Ordering::SeqCst);
    }

    pub fn advance(&self, secs: i64) {
        self.clock.0.fetch_add(secs, Ordering::SeqCst);
    }

    pub fn notify_count(&self) -> usize {
        self.notifier.0.lock().unwrap().len()
    }

    pub async fn raw(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let builder = Request::builder().method(method).uri(uri);
        let request = match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = self.app.router().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, bytes)
    }

    pub async fn send(
        &self,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let request = match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = self.app.router().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, bytes)
    }

    pub async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, bytes) = self.raw(method, uri, body).await;
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, value)
    }

    pub async fn get(&self, uri: &str) -> (StatusCode, Value) {
        self.call("GET", uri, None).await
    }

    pub async fn post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.call("POST", uri, Some(body)).await
    }

    pub async fn new_session(&self, title: &str, repo: &str) -> Value {
        let (status, session) = self
            .post(
                "/api/sessions",
                json!({"title": title, "repo": repo, "prompt": format!("Do: {title}")}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create session: {session}");
        session
    }

    pub async fn started_session(&self, title: &str, repo: &str) -> Value {
        let created = self.new_session(title, repo).await;
        self.app.tick().await;
        self.session(created["id"].as_i64().unwrap()).await
    }

    pub async fn session(&self, id: i64) -> Value {
        let (status, session) = self.get(&format!("/api/sessions/{id}")).await;
        assert_eq!(status, StatusCode::OK, "get session {id}: {session}");
        session
    }

    pub async fn hook(&self, pane: &str, event: Value) -> StatusCode {
        self.post("/api/hook", json!({"pane": pane, "event": event}))
            .await
            .0
    }

    pub async fn status(&self) -> Value {
        let (status, body) = self.get("/api/status").await;
        assert_eq!(status, StatusCode::OK);
        body
    }
}

pub struct TbRun {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn run_tb(url: &str, pane: Option<&str>, envs: &[(&str, &str)], args: &[&str]) -> TbRun {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_tb"));
    command
        .args(args)
        .env("TB_URL", url)
        .env_remove("HERDR_PANE_ID");
    if let Some(pane) = pane {
        command.env("HERDR_PANE_ID", pane);
    }
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command.output().unwrap();
    TbRun {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    }
}

impl TestApp {
    pub async fn serve(&self) -> String {
        let listener = tb::server::bind(0).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = self.app.router();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    pub async fn tb(&self, url: &str, pane: Option<&str>, args: &[&str]) -> TbRun {
        let url = url.to_string();
        let pane = pane.map(str::to_string);
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        tokio::task::spawn_blocking(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            run_tb(&url, pane.as_deref(), &[], &args)
        })
        .await
        .unwrap()
    }
}
