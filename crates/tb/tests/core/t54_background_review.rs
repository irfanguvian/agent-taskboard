use serde_json::{Value, json};
use tb::activity::shell_label;
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app};

fn wrap(inner: &str) -> String {
    format!(
        "/bin/zsh -c source /Users/me/.claude/shell-snapshots/snapshot-zsh-1.sh 2>/dev/null || true && eval '{inner}' < /dev/null && pwd -P >| /tmp/claude-1-cwd"
    )
}

async fn session_with_shell(t: &TestApp, state: AgentState) -> i64 {
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.herdr.set_agent(&format!("tb-{id}"), "p1", state);
    t.herdr.shell_pids.lock().unwrap().insert("p1".into(), 100);
    let wrapper = wrap("npm run dev");
    t.processes.set_commands(&[
        (100, 1, 1024, "-zsh"),
        (101, 100, 2048, "claude"),
        (102, 101, 512, wrapper.as_str()),
    ]);
    id
}

fn shell_ends(t: &TestApp) {
    t.processes
        .set_commands(&[(100, 1, 1024, "-zsh"), (101, 100, 2048, "claude")]);
}

#[test]
fn r1_shell_label_hides_flag_values_bearer_tokens_and_url_passwords() {
    assert_eq!(
        shell_label(&wrap("./deploy.sh --api-key=sk-live-9 --env prod")),
        "deploy.sh --api-key=*** --env prod"
    );
    assert_eq!(
        shell_label(&wrap(
            "curl -H Authorization:Bearer-sk-1 https://api.example.com/v1"
        )),
        "curl -H *** ***"
    );
    assert_eq!(
        shell_label(&wrap("psql postgres://user:pass@host/db")),
        "psql ***"
    );
    assert_eq!(
        shell_label(&wrap(
            "gh auth login --token ghp_abcdefghijklmnopqrstuvwxyz0123"
        )),
        "gh auth login --token ***"
    );
}

#[tokio::test]
async fn r2_mid_turn_a_running_shell_is_not_called_background_and_the_last_step_shows() {
    let t = test_app();
    let id = session_with_shell(&t, AgentState::Working).await;
    t.app.poll().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Edit", "tool_input": {"file_path": "/w/login.ts"}}),
    )
    .await;

    let session = t.session(id).await;
    assert_eq!(session["background"], json!([]));
    assert_eq!(session["state"], "working");
    assert_eq!(
        tb::cli::session_line(&session),
        format!("{id}\tplanning\tworking\tFix login\tEdit: login.ts")
    );

    t.herdr
        .set_agent(&format!("tb-{id}"), "p1", AgentState::Idle);
    t.app.poll().await;
    assert_eq!(t.session(id).await["background"][0]["label"], "npm run dev");
}

#[tokio::test]
async fn r3_idle_notice_during_a_shell_turns_into_waiting_when_the_shell_ends_without_a_new_turn() {
    let t = test_app();
    let id = session_with_shell(&t, AgentState::Idle).await;
    t.app.poll().await;
    t.hook(
        "p1",
        json!({"hook_event_name": "Notification", "message": "Claude is waiting for your input"}),
    )
    .await;
    assert_eq!(t.session(id).await["waiting"], false);
    assert_eq!(t.notify_count(), 0);

    shell_ends(&t);
    t.app.poll().await;
    let session = t.session(id).await;
    assert_eq!(session["waiting"], true);
    assert_eq!(session["state"], "idle");
    assert_eq!(t.status().await["waiting"], 1);
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn r4_activity_text_masks_a_secret_in_the_description() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "x", "description": "Deploy with API_KEY=sk-9"}}),
    )
    .await;
    let session = t.session(id).await;
    assert_eq!(session["activity"]["text"], "Bash: Deploy with API_KEY=***");
    assert!(!session.to_string().contains("sk-9"));
}

#[tokio::test]
async fn r5_stop_clears_the_shells_and_tb_list_shows_no_old_step() {
    let t = test_app();
    let id = session_with_shell(&t, AgentState::Idle).await;
    t.hook(
        "p1",
        json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"description": "Start dev server"}}),
    )
    .await;
    t.app.poll().await;
    assert_eq!(t.session(id).await["background"][0]["label"], "npm run dev");

    t.post(&format!("/api/sessions/{id}/stop"), json!({})).await;
    let session: Value = t.session(id).await;
    assert_eq!(session["background"], json!([]));
    assert_eq!(
        tb::cli::session_line(&session),
        format!("{id}\tbacklog\tidle\tFix login")
    );
}
