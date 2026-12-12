use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app};

const WRAPPER: &str = "/bin/zsh -c source /Users/me/.claude/shell-snapshots/snapshot-zsh-1.sh 2>/dev/null || true && eval 'TOKEN=abc123 /tmp/s/xlikes/fetch.sh 7' < /dev/null && pwd -P >| /tmp/claude-adcf-cwd";
const SECRET_WRAPPER: &str = "/bin/zsh -c source /Users/me/.claude/shell-snapshots/snapshot-zsh-1.sh 2>/dev/null || true && eval '/work/bin/deploy.sh --env prod API_KEY=sk-live-9' < /dev/null && pwd -P >| /tmp/claude-1-cwd";

async fn idle_session_with_shell(t: &TestApp, wrapper: &str) -> i64 {
    let id = t
        .started_session("Summarise likes", "/work/repos/shop")
        .await["id"]
        .as_i64()
        .unwrap();
    t.herdr
        .set_agent(&format!("tb-{id}"), "p1", AgentState::Idle);
    t.herdr.shell_pids.lock().unwrap().insert("p1".into(), 100);
    t.processes.set_commands(&[
        (100, 1, 1024, "-zsh"),
        (101, 100, 2048, "claude --dangerously-skip-permissions"),
        (102, 101, 512, wrapper),
        (103, 102, 512, "/bin/zsh /tmp/s/xlikes/fetch.sh 7"),
        (104, 101, 512, "node /opt/homebrew/bin/some-mcp-server"),
    ]);
    id
}

fn without_shell(t: &TestApp) {
    t.processes.set_commands(&[
        (100, 1, 1024, "-zsh"),
        (101, 100, 2048, "claude --dangerously-skip-permissions"),
    ]);
}

#[tokio::test]
async fn b1_idle_turn_with_a_background_shell_shows_working_not_waiting() {
    let t = test_app();
    let id = idle_session_with_shell(&t, WRAPPER).await;
    let started = 1_000_000;
    t.set_now(started);
    t.app.poll().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;

    let session = t.session(id).await;
    assert_eq!(session["waiting"], false);
    assert_eq!(session["state"], "working");
    assert_eq!(
        session["background"],
        json!([{"label": "fetch.sh 7", "since": started}])
    );
    assert_eq!(t.status().await["waiting"], 0);
    assert_eq!(t.notify_count(), 0);

    t.advance(600);
    t.app.poll().await;
    assert_eq!(t.session(id).await["background"][0]["since"], started);
}

#[tokio::test]
async fn b2_shell_gone_then_idle_notification_is_waiting_again() {
    let t = test_app();
    let id = idle_session_with_shell(&t, WRAPPER).await;
    t.app.poll().await;
    without_shell(&t);
    t.app.poll().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;

    let session = t.session(id).await;
    assert_eq!(session["waiting"], true);
    assert_eq!(session["state"], "idle");
    assert_eq!(session["background"], json!([]));
    assert_eq!(t.status().await["waiting"], 1);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn b3_a_page_wait_stays_waiting_even_with_a_background_shell() {
    let t = test_app();
    let id = idle_session_with_shell(&t, WRAPPER).await;
    t.post("/api/waiting", json!({"pane": "p1", "on": true}))
        .await;
    t.app.poll().await;

    let session = t.session(id).await;
    assert_eq!(session["waiting"], true);
    assert_eq!(t.status().await["waiting"], 1);
}

#[tokio::test]
async fn b4_background_label_masks_secret_values() {
    let t = test_app();
    let id = idle_session_with_shell(&t, SECRET_WRAPPER).await;
    t.app.poll().await;

    let session = t.session(id).await;
    assert_eq!(
        session["background"][0]["label"],
        "deploy.sh --env prod API_KEY=***"
    );
    assert!(!session.to_string().contains("sk-live-9"));
}

async fn activity_after(t: &TestApp, id: i64, tool: &str, input: Value) -> Value {
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input}),
    )
    .await;
    t.session(id).await["activity"].clone()
}

#[tokio::test]
async fn b5_activity_is_the_last_step_in_plain_words() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(t.session(id).await["activity"], Value::Null);
    t.set_now(1_000_500);

    let bash = activity_after(
        &t,
        id,
        "Bash",
        json!({"command": "curl -H 'Authorization: Bearer sk-1' https://x", "description": "Run the web tests"}),
    )
    .await;
    assert_eq!(
        bash,
        json!({"text": "Bash: Run the web tests", "at": 1_000_500})
    );
    assert!(!t.session(id).await.to_string().contains("sk-1"));

    let edit = activity_after(
        &t,
        id,
        "Edit",
        json!({"file_path": "/work/repos/shop/src/login.ts"}),
    )
    .await;
    assert_eq!(edit["text"], "Edit: login.ts");

    let bare = activity_after(&t, id, "Bash", json!({"command": "ls"})).await;
    assert_eq!(bare["text"], "Bash");

    let long = activity_after(
        &t,
        id,
        "Bash",
        json!({"command": "x", "description": "a".repeat(200)}),
    )
    .await;
    assert_eq!(long["text"].as_str().unwrap().chars().count(), 80);
    assert!(long["text"].as_str().unwrap().ends_with('…'));
}

#[tokio::test]
async fn b6_tb_list_line_says_working_and_shows_the_background_shell() {
    let t = test_app();
    let id = idle_session_with_shell(&t, WRAPPER).await;
    t.app.poll().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;

    let line = tb::cli::session_line(&t.session(id).await);
    assert_eq!(
        line,
        format!("{id}\tplanning\tworking\tSummarise likes\tbackground: fetch.sh 7")
    );
}
