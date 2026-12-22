use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tb::herdr::{AgentInfo, AgentState, Herdr, HerdrPane, PromptOutcome, StartOutcome, Worktree};
use tb::{App, Config, Deps};

use crate::common::{Call, FakeHerdr, TestApp, test_app};

#[derive(Default)]
struct NamingHerdr {
    inner: Arc<FakeHerdr>,
    names: Mutex<Vec<String>>,
    panes_in_workspace: Mutex<usize>,
    rename_errors: Mutex<Vec<String>>,
}

impl NamingHerdr {
    fn take_names(&self) -> Vec<String> {
        std::mem::take(&mut *self.names.lock().unwrap())
    }

    fn note(&self, text: String) -> anyhow::Result<()> {
        self.names.lock().unwrap().push(text);
        Ok(())
    }
}

impl Herdr for NamingHerdr {
    fn worktree_create(&self, repo: &Path, branch: &str, label: &str) -> anyhow::Result<Worktree> {
        self.inner.worktree_create(repo, branch, label)
    }
    fn workspace_create(&self, cwd: &Path, label: &str) -> anyhow::Result<Worktree> {
        self.inner.workspace_create(cwd, label)
    }
    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String> {
        self.inner.agent_read(name, lines)
    }
    fn agent_start(&self, name: &str, pane: &str, args: &[String]) -> anyhow::Result<StartOutcome> {
        self.inner.agent_start(name, pane, args)
    }
    fn send_keys(&self, pane: &str, keys: &[String]) -> anyhow::Result<()> {
        self.inner.send_keys(pane, keys)
    }
    fn agent_wait_idle(&self, name: &str) -> anyhow::Result<()> {
        self.inner.agent_wait_idle(name)
    }
    fn agent_prompt(&self, name: &str, text: &str) -> anyhow::Result<()> {
        self.inner.agent_prompt(name, text)
    }
    fn agent_prompt_until_working(&self, name: &str, text: &str) -> anyhow::Result<PromptOutcome> {
        self.inner.agent_prompt_until_working(name, text)
    }
    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        self.inner.agent_list()
    }
    fn attach_command(&self, name: &str) -> Vec<String> {
        self.inner.attach_command(name)
    }
    fn workspace_close(&self, workspace: &str) -> anyhow::Result<()> {
        self.inner.workspace_close(workspace)
    }
    fn shell_pid(&self, pane: &str) -> anyhow::Result<u32> {
        self.inner.shell_pid(pane)
    }
    fn pane_list(&self) -> anyhow::Result<Vec<HerdrPane>> {
        self.inner.pane_list()
    }
    fn workspace_rename(&self, workspace: &str, label: &str) -> anyhow::Result<()> {
        if let Some(error) = self.rename_errors.lock().unwrap().pop() {
            anyhow::bail!(error);
        }
        self.note(format!("workspace {workspace} = {label}"))
    }
    fn pane_rename(&self, pane: &str, label: &str) -> anyhow::Result<()> {
        self.note(format!("pane {pane} = {label}"))
    }
    fn agent_rename(&self, pane: &str, name: &str) -> anyhow::Result<()> {
        self.note(format!("agent {pane} = {name}"))
    }
    fn workspace_pane_count(&self, _workspace: &str) -> anyhow::Result<usize> {
        Ok(*self.panes_in_workspace.lock().unwrap())
    }
    fn pane_close(&self, pane: &str) -> anyhow::Result<()> {
        self.note(format!("pane {pane} closed"))
    }
}

fn naming_app() -> (TestApp, Arc<NamingHerdr>) {
    let mut t = test_app();
    let herdr = Arc::new(NamingHerdr {
        inner: t.herdr.clone(),
        panes_in_workspace: Mutex::new(1),
        ..NamingHerdr::default()
    });
    let folder = t.dir.path().join("naming");
    let mut config = Config::new(&folder);
    config.start_retry_wait = std::time::Duration::ZERO;
    t.app = App::new(
        config,
        Deps {
            herdr: herdr.clone(),
            memory: t.memory.clone(),
            lavish: t.lavish.clone(),
            notifier: t.notifier.clone(),
            clock: t.clock.clone(),
            processes: t.processes.clone(),
        },
    )
    .unwrap();
    (t, herdr)
}

fn claude_event(name: &str, claude_id: &str) -> Value {
    json!({"hook_event_name": name, "session_id": claude_id, "tool_name": "Bash"})
}

async fn app_with_done_ticket() -> (TestApp, Arc<NamingHerdr>) {
    let (t, herdr) = naming_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook("p1", claude_event("SessionStart", "abc-123")).await;
    t.post("/api/sessions/1/done", json!({})).await;
    t.advance(3600);
    (t, herdr)
}

fn open_by_hand(t: &TestApp, state: AgentState) {
    t.herdr.set_agent("w9:p1", "w9:p1", state);
    t.herdr
        .set_panes(&[("w9:p1", "/work/wt/tb/1-fix-login", "Fix login", state)]);
}

#[tokio::test]
async fn n1_a_ticket_workspace_is_named_with_its_number_once_and_follows_the_title() {
    let (t, herdr) = naming_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.app.poll().await;
    t.app.poll().await;
    assert_eq!(herdr.take_names(), ["workspace w1 = #1 Fix login"]);

    t.post("/api/title", json!({"pane": "p1", "title": "Fix sign-in"}))
        .await;
    t.app.poll().await;
    assert_eq!(herdr.take_names(), ["workspace w1 = #1 Fix sign-in"]);

    t.post("/api/sessions/1/done", json!({})).await;
    t.app.poll().await;
    assert!(herdr.take_names().is_empty());
}

#[tokio::test]
async fn l1_a_done_ticket_opened_by_hand_in_herdr_comes_back_to_final_with_its_number() {
    let (t, herdr) = app_with_done_ticket().await;
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("SessionStart", "abc-123"))
        .await;
    t.app.poll().await;

    let ticket = t.session(1).await;
    assert_eq!(ticket["phase"], "final");
    assert_eq!(ticket["pane_id"], "w9:p1");
    assert_eq!(ticket["workspace_id"], "w9");
    assert_eq!(ticket["closed"], false);
    assert_eq!(ticket["ended_at"], Value::Null);
    assert_eq!(
        herdr.take_names(),
        ["agent w9:p1 = tb-1", "workspace w9 = #1 Fix login"]
    );
    assert_eq!(t.get("/api/herdr").await.1, json!([]));
    let (_, timeline) = t.get("/api/sessions/1/timeline").await;
    assert_eq!(timeline[0]["kind"], "linked");

    t.herdr.set_agent("w9:p1", "w9:p1", AgentState::Working);
    t.app.poll().await;
    assert_eq!(t.session(1).await["phase"], "working");

    t.post("/api/sessions/1/done", json!({})).await;
    assert!(t.herdr.calls().contains(&Call::WorkspaceClose {
        workspace: "w9".into()
    }));
}

#[tokio::test]
async fn l2_a_resumed_ticket_that_waits_in_the_queue_is_not_started_twice() {
    let (t, _) = app_with_done_ticket().await;
    t.set_free(5);
    t.post("/api/sessions/1/reopen", json!({})).await;
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("UserPromptSubmit", "abc-123"))
        .await;
    t.app.poll().await;
    let starts = t.herdr.starts().len();

    t.set_free(90);
    t.app.tick().await;
    assert_eq!(t.herdr.starts().len(), starts);
    assert_eq!(t.session(1).await["queued"], false);
}

#[tokio::test]
async fn l3_nothing_is_linked_for_an_unknown_claude_a_tool_event_or_a_dead_pane() {
    let (t, herdr) = app_with_done_ticket().await;
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("SessionStart", "other-id"))
        .await;
    t.hook("w9:p1", claude_event("PostToolUse", "abc-123"))
        .await;
    t.hook("w8:p1", claude_event("SessionStart", "abc-123"))
        .await;
    t.app.poll().await;
    assert_eq!(t.session(1).await["phase"], "done");
    assert!(herdr.take_names().is_empty());
}

#[tokio::test]
async fn l4_a_ticket_with_a_live_claude_keeps_its_own_pane() {
    let (t, _) = naming_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook("p1", claude_event("SessionStart", "abc-123")).await;
    t.herdr.set_agent("tb-1", "p1", AgentState::Idle);
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("SessionStart", "abc-123"))
        .await;
    t.app.poll().await;
    assert_eq!(t.session(1).await["pane_id"], "p1");
}

#[tokio::test]
async fn l5_in_a_shared_workspace_only_the_ticket_pane_is_named_and_closed() {
    let (t, herdr) = app_with_done_ticket().await;
    *herdr.panes_in_workspace.lock().unwrap() = 2;
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("SessionStart", "abc-123"))
        .await;
    t.app.poll().await;
    assert_eq!(
        herdr.take_names(),
        ["agent w9:p1 = tb-1", "pane w9:p1 = #1 Fix login"]
    );

    t.post("/api/sessions/1/done", json!({})).await;
    assert_eq!(herdr.take_names(), ["pane w9:p1 closed"]);
    assert!(!t.herdr.calls().contains(&Call::WorkspaceClose {
        workspace: "w9".into()
    }));
}

#[tokio::test]
async fn n2_a_failed_name_is_tried_again_unless_the_workspace_is_gone() {
    let (t, herdr) = naming_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    *herdr.rename_errors.lock().unwrap() = vec!["herdr workspace rename: slow (timeout)".into()];
    t.app.poll().await;
    assert!(herdr.take_names().is_empty());
    t.app.poll().await;
    assert_eq!(herdr.take_names(), ["workspace w1 = #1 Fix login"]);

    *herdr.rename_errors.lock().unwrap() =
        vec!["herdr workspace rename: no workspace (workspace_not_found)".into()];
    t.post("/api/title", json!({"pane": "p1", "title": "Fix sign-in"}))
        .await;
    t.app.poll().await;
    t.app.poll().await;
    assert!(herdr.take_names().is_empty());
}

#[tokio::test]
async fn l6_the_claude_opened_by_hand_is_the_one_a_later_resume_continues() {
    let (t, _) = naming_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.hook("p1", claude_event("SessionStart", "first-id")).await;
    t.hook("p1", claude_event("SessionStart", "second-id"))
        .await;
    t.post("/api/sessions/1/done", json!({})).await;
    open_by_hand(&t, AgentState::Idle);
    t.hook("w9:p1", claude_event("SessionStart", "first-id"))
        .await;
    t.app.poll().await;
    assert_eq!(t.session(1).await["claude_session_id"], "first-id");
}
