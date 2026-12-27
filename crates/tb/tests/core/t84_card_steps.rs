use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::TestApp;
use crate::runs::{
    SHOP, end_turn, go, hook, pane_hook, restarted, runs_app, start_event, stop_event, words_event,
    working_run,
};

const PANE: &str = "w7:p1";
const HIS: &str = "his";

struct Agent<'a> {
    t: &'a TestApp,
    pane: String,
    claude_id: String,
}

impl Agent<'_> {
    async fn uses(&self, tool: &str, input: Value, root: Option<&str>) {
        for name in ["PreToolUse", "PostToolUse"] {
            let event = json!({"hook_event_name": name, "session_id": self.claude_id, "tool_name": tool, "tool_input": input});
            let body = json!({"pane": self.pane, "event": event, "root": root});
            let (status, reply) = self.t.post("/api/hook", body).await;
            assert_eq!(status, StatusCode::OK, "{reply}");
        }
    }

    async fn changes(&self, file: &str, root: Option<&str>) {
        self.uses("Edit", json!({"file_path": file}), root).await;
    }

    async fn runs(&self, command: &str) {
        let input = json!({"command": command, "run_in_background": true});
        self.uses("Bash", input, None).await;
    }

    async fn starts_helper(&self, kind: &str) {
        self.uses("Agent", json!({"subagent_type": kind}), None)
            .await;
    }

    async fn box_event(&self, name: &str) {
        let input =
            json!({"questions": [{"question": "Which color?", "options": [{"label": "Red"}]}]});
        let event = json!({"hook_event_name": name, "session_id": self.claude_id, "tool_name": "AskUserQuestion", "tool_input": input});
        pane_hook(self.t, &self.pane, event).await;
    }

    async fn asks(&self) {
        self.box_event("PreToolUse").await;
    }

    async fn is_answered(&self) {
        self.box_event("PostToolUse").await;
    }
}

fn run_agent(t: &TestApp, id: i64) -> Agent<'_> {
    Agent {
        t,
        pane: format!("p{id}"),
        claude_id: format!("claude-{id}"),
    }
}

async fn step(t: &TestApp, id: i64) -> Value {
    t.session(id).await["step"].clone()
}

async fn show(t: &TestApp, state: AgentState) {
    t.herdr.set_panes(&[(PANE, SHOP, "Fix the login", state)]);
    t.app.poll().await;
}

async fn own_step(t: &TestApp) -> Value {
    let own = t.get("/api/herdr").await.1[0].clone();
    assert_eq!(own["pane"], PANE);
    own["step"].clone()
}

async fn his_event(t: &TestApp, mut event: Value) {
    event["session_id"] = json!(HIS);
    pane_hook(t, PANE, event).await;
}

#[tokio::test]
async fn v1_a_run_moves_by_itself_from_its_first_question_to_final() {
    let t = runs_app();
    let id = working_run(&t, "fix the search").await;
    let agent = run_agent(&t, id);
    assert_eq!(step(&t, id).await, "working");

    agent.asks().await;
    assert_eq!(step(&t, id).await, "planning");
    agent.is_answered().await;
    assert_eq!(step(&t, id).await, "working");

    agent.changes("/work/repos/shop/src/a.ts", Some(SHOP)).await;
    agent.asks().await;
    assert_eq!(step(&t, id).await, "working");
    agent.is_answered().await;

    agent.starts_helper("file-finder").await;
    assert_eq!(step(&t, id).await, "working");
    agent.starts_helper("code-reviewer").await;
    assert_eq!(step(&t, id).await, "reviewing");
    hook(&t, id, words_event("also the list")).await;
    assert_eq!(step(&t, id).await, "working");

    end_turn(&t, id, "The search and the list work now.").await;
    assert_eq!(step(&t, id).await, "final");
    hook(&t, id, words_event("next: the cart")).await;
    assert_eq!(step(&t, id).await, "working");
    agent.asks().await;
    assert_eq!(step(&t, id).await, "planning");
}

#[tokio::test]
async fn v1_a_stopped_or_failed_run_waits_in_the_backlog_and_a_ticket_keeps_its_phase() {
    let t = runs_app();
    let id = working_run(&t, "fix the search").await;
    let (status, reply) = t
        .post(&format!("/api/sessions/{id}/pause"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(t.session(id).await["run_state"], "paused");
    assert_eq!(step(&t, id).await, "backlog");

    let ticket = t.new_session("Fix login", "/work/repos/api").await;
    assert_eq!(ticket["step"], Value::Null);

    let unsent = go(&t, "fix the cart", "Shop").await;
    let after = restarted(&t);
    assert_eq!(after.session(unsent).await["run_state"], "not_started");
    assert_eq!(step(&after, unsent).await, "backlog");
}

#[tokio::test]
async fn v2_a_page_is_planning_before_the_first_change_and_reviewing_after_it() {
    let t = runs_app();
    let id = working_run(&t, "plan the search").await;
    let agent = run_agent(&t, id);
    agent
        .runs("command npx -y lavish-axi poll /tmp/a/plan.html --agent-reply \"Read it\"")
        .await;
    agent
        .uses("Read", json!({"file_path": "/work/repos/shop/a.ts"}), None)
        .await;
    assert_eq!(step(&t, id).await, "planning");

    let mut stop = stop_event("The plan is open.");
    stop["background_tasks"] = json!([{"id": "b1"}]);
    hook(&t, id, stop).await;
    assert_eq!(step(&t, id).await, "planning");
    agent
        .uses("Read", json!({"file_path": "/work/repos/shop/a.ts"}), None)
        .await;
    assert_eq!(step(&t, id).await, "working");

    agent.changes("/work/repos/shop/src/a.ts", Some(SHOP)).await;
    for command in [
        "npx -y lavish-axi export /tmp/a/verdict.html --out /tmp/b.html",
        "lavish-axi end /tmp/a/verdict.html",
        "echo lavish-axi /tmp/a/verdict.html",
    ] {
        agent.runs(command).await;
        assert_eq!(step(&t, id).await, "working", "{command}");
    }
    agent
        .runs("cd /tmp/a && command npx -y lavish-axi /tmp/a/verdict.html")
        .await;
    assert_eq!(step(&t, id).await, "reviewing");
    hook(&t, id, words_event("fix the title too")).await;
    assert_eq!(step(&t, id).await, "working");
}

#[tokio::test]
async fn v3_notes_and_files_outside_a_project_are_no_change() {
    let t = runs_app();
    let id = working_run(&t, "plan the search").await;
    let agent = run_agent(&t, id);
    for (file, root, expected) in [
        ("/tmp/a/plan.html", None, "planning"),
        ("/work/repos/shop/.omc/plans/a.md", Some(SHOP), "planning"),
        ("/work/repos/shop/.learning/a.md", Some(SHOP), "planning"),
        ("/work/repos/shop/.lavish/a.html", Some(SHOP), "planning"),
        (
            "/work/repos/shop/.github/workflows/a.yml",
            Some(SHOP),
            "working",
        ),
    ] {
        agent.changes(file, root).await;
        agent.asks().await;
        assert_eq!(step(&t, id).await, expected, "{file}");
        agent.is_answered().await;
    }
}

#[tokio::test]
async fn v4_his_own_session_has_a_card_from_his_first_words_until_he_clears_it() {
    let t = runs_app();
    show(&t, AgentState::Unknown).await;
    assert_eq!(own_step(&t).await, Value::Null, "Claude still starts");
    show(&t, AgentState::Idle).await;
    pane_hook(&t, PANE, start_event(HIS, "startup")).await;
    assert_eq!(own_step(&t).await, Value::Null);
    show(&t, AgentState::Unknown).await;
    assert_eq!(own_step(&t).await, Value::Null);

    his_event(&t, words_event("fix the login")).await;
    for state in [AgentState::Unknown, AgentState::Working] {
        show(&t, state).await;
        assert_eq!(own_step(&t).await, "working");
    }
    let agent = Agent {
        t: &t,
        pane: PANE.into(),
        claude_id: HIS.into(),
    };
    agent.asks().await;
    show(&t, AgentState::Blocked).await;
    assert_eq!(own_step(&t).await, "planning");
    agent.is_answered().await;
    show(&t, AgentState::Working).await;
    assert_eq!(own_step(&t).await, "working");

    agent.changes("/work/repos/shop/src/a.ts", Some(SHOP)).await;
    pane_hook(&t, PANE, start_event(HIS, "compact")).await;
    agent.asks().await;
    show(&t, AgentState::Blocked).await;
    assert_eq!(own_step(&t).await, "working");
    agent.is_answered().await;
    show(&t, AgentState::Working).await;
    agent.starts_helper("Code-Reviewer").await;
    assert_eq!(own_step(&t).await, "reviewing");

    his_event(&t, stop_event("Verdict: PASS. The login works.")).await;
    show(&t, AgentState::Done).await;
    assert_eq!(own_step(&t).await, "final");
    show(&t, AgentState::Idle).await;
    assert_eq!(own_step(&t).await, "final");

    his_event(&t, words_event("now the form")).await;
    show(&t, AgentState::Working).await;
    agent.asks().await;
    show(&t, AgentState::Blocked).await;
    assert_eq!(own_step(&t).await, "planning");

    show(&t, AgentState::Idle).await;
    pane_hook(&t, PANE, start_event("next", "clear")).await;
    assert_eq!(own_step(&t).await, Value::Null);
}

#[tokio::test]
async fn v4_a_session_the_board_never_heard_of_is_shown_by_its_state() {
    let t = runs_app();
    for (state, expected) in [
        (AgentState::Idle, "final"),
        (AgentState::Done, "final"),
        (AgentState::Blocked, "planning"),
    ] {
        show(&t, state).await;
        assert_eq!(own_step(&t).await, expected);
    }
}

#[tokio::test]
async fn v5_a_new_step_is_told_to_the_board_once() {
    let t = runs_app();
    let id = working_run(&t, "fix the search").await;
    show(&t, AgentState::Working).await;
    his_event(&t, words_event("fix the login")).await;
    let own = Agent {
        t: &t,
        pane: PANE.into(),
        claude_id: HIS.into(),
    };
    for (agent, topic) in [(run_agent(&t, id), "sessions"), (own, "herdr")] {
        let mut news = t.app.subscribe();
        agent.starts_helper("code-reviewer").await;
        let mut told = Vec::new();
        while let Ok(topic) = news.try_recv() {
            told.push(topic);
        }
        assert_eq!(told, [topic]);
        agent.starts_helper("code-reviewer").await;
        assert!(news.try_recv().is_err(), "{topic} is told twice");
    }
}
