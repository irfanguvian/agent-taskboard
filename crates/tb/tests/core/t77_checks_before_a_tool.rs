use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, run_tb};
use crate::runs::{
    claude_works, digest_button, end_turn, hook, look_until, monday_at, pane_hook, project_id,
    real_hook, runs_app, set_run_agent, stop_event, working_run,
};

const SHOP_ROOT: &str = "/work/repos/shop";

fn bash(command: &str) -> Value {
    json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_use_id": "tool-1",
        "tool_input": {"command": command},
    })
}

async fn run_that_started_by_itself(t: &TestApp) -> i64 {
    let button = digest_button(t).await;
    let shop = project_id(t, "Shop").await;
    let (status, reply) = t
        .call(
            "PATCH",
            &format!("/api/buttons/{button}"),
            Some(json!({"name": "Digest", "project_id": shop, "prompt": "/digest all", "repeats": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    t.set_now(monday_at(9, 58));
    t.app.poll().await;
    look_until(t, monday_at(10, 0)).await;
    claude_works(t, 1).await;
    1
}

async fn asks(t: &TestApp, id: i64, command: &str) -> bool {
    hook(t, id, bash(command)).await["ask"].is_string()
}

#[tokio::test]
async fn k1_a_run_that_started_by_itself_asks_before_it_goes_live() {
    let t = runs_app();
    let id = run_that_started_by_itself(&t).await;
    for command in [
        "git push",
        "cd /work/repos/shop && git push origin main",
        "git -C /work/repos/shop merge main",
        "GIT_TRACE=1 git push -u origin HEAD 2>&1 | tail -3",
        "npm test; git push",
        "gh pr merge 3 --squash",
        "gh pr create --fill",
        "gh api -X POST repos/a/b/issues",
        "npm publish",
        "npm run deploy",
        "pnpm deploy:prod",
        "make release",
        "./deploy.sh staging",
        "bash scripts/deploy-prod.sh",
        "npx vercel --prod",
        "docker push shop:1",
        "supabase db push",
        "sh -c \"git push\"",
        "echo $(git push)",
        "timeout 60 git push",
        "sudo -u me git push",
        "if git push origin main; then echo ok; fi",
        "while ! git push; do sleep 5; done",
        "until git push; do sleep 5; done",
        "if false; then echo a; elif git push; then echo b; fi",
        "ls | xargs -I {} git -C {} push",
        "pnpm dlx vercel --prod",
        "npm exec -- vercel deploy --prod",
        "time -p git push",
        "eval git push",
        "echo \"done: `git push`\"",
        "cat <<< abc\ngit push",
        "# don't wait\ngit push",
        "cat <<END\n$(git push)\nEND",
        "bash <<'END'\ngit push\nEND",
        "cat <<'END' | sh\ngit push\nEND",
        "case x in x) git push;; esac",
    ] {
        assert!(asks(&t, id, command).await, "{command}");
    }
    for command in [
        "git status",
        "git log --grep=push",
        "git merge-base main HEAD",
        "git merge --abort",
        "git commit -m \"deploy and push\"",
        "npm test",
        "echo push",
        "grep -rn deploy src",
        "gh pr view 3",
        "gh api repos/a/b/pulls",
        "cat > notes.md <<'END'\ngit push\nEND",
        "ls deploy",
        "cat scripts/deploy.sh",
        "# git push\nls",
        "cat <<< 'git push'",
        "echo \"it's fine\" # git push",
        "echo $((1 + 2))",
    ] {
        assert!(!asks(&t, id, command).await, "{command}");
    }
    let tool = json!({"hook_event_name": "PreToolUse", "tool_name": "mcp__github__merge_pull_request", "tool_input": {}});
    assert!(hook(&t, id, tool).await["ask"].is_string());
}

#[tokio::test]
async fn k1_the_question_reaches_the_board_and_a_yes_lets_it_go_on() {
    let t = runs_app();
    let url = t.serve().await;
    let id = run_that_started_by_itself(&t).await;
    let mut event = bash("git push origin main");
    event["session_id"] = json!("claude-1");
    let printed = real_hook(&url, "p1", event).await;
    let reason = "This run started by itself, so it asks before it runs: git push origin main";
    assert_eq!(
        serde_json::from_str::<Value>(&printed).unwrap(),
        json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "ask",
            "permissionDecisionReason": reason,
        }})
    );
    set_run_agent(&t, id, AgentState::Blocked);
    t.app.poll().await;
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(run["question"], reason);
    assert_eq!(run["quick"], json!(["Yes"]));
    assert_eq!(t.notify_count(), 1);

    let uri = format!("/api/sessions/{id}/send");
    assert_eq!(t.post(&uri, json!({"text": "Yes"})).await.0, StatusCode::OK);
    let keys =
        t.herdr.calls().into_iter().any(
            |call| matches!(call, crate::common::Call::SendKeys { keys, .. } if keys == ["1"]),
        );
    assert!(keys);
    assert!(asks(&t, id, "git push origin v2").await);
}

#[tokio::test]
async fn k1_a_picked_answer_is_no_yes_to_a_push() {
    let t = runs_app();
    let id = run_that_started_by_itself(&t).await;
    let box_of_two = json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion", "tool_input": {"questions": [
        {"question": "Which color?", "options": [{"label": "Red"}, {"label": "Blue"}]}
    ]}});
    hook(&t, id, box_of_two).await;
    let uri = format!("/api/sessions/{id}/send");
    assert_eq!(
        t.post(&uri, json!({"text": "Blue"})).await.0,
        StatusCode::OK
    );
    assert!(asks(&t, id, "git push").await);
}

#[tokio::test]
async fn k1_a_run_he_started_or_wrote_to_is_not_asked() {
    let t = runs_app();
    let id = run_that_started_by_itself(&t).await;
    let uri = format!("/api/sessions/{id}/send");
    t.post(&uri, json!({"text": "Commit and push it"})).await;
    assert!(!asks(&t, id, "git push").await);

    let own = working_run(&t, "push the fix").await;
    assert!(!asks(&t, own, "git push").await);
}

fn edit_of(claude: &str) -> Value {
    json!({
        "hook_event_name": "PreToolUse",
        "session_id": claude,
        "tool_name": "Edit",
        "tool_input": {"file_path": "/work/repos/shop/a.ts"},
    })
}

async fn note_edit(t: &TestApp, pane: &str, claude: &str, root: &str) {
    let body = json!({"pane": pane, "event": edit_of(claude), "root": root});
    let (status, reply) = t.post("/api/hook", body).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
}

async fn throws_away(t: &TestApp, pane: &str, claude: &str, command: &str) -> bool {
    let mut event = bash(command);
    event["session_id"] = json!(claude);
    let body = json!({"pane": pane, "event": event, "root": SHOP_ROOT});
    t.post("/api/hook", body).await.1["ask"].is_string()
}

#[tokio::test]
async fn k2_a_board_run_asks_before_it_throws_away_the_work_of_another_session() {
    let t = runs_app();
    let id = working_run(&t, "tidy up").await;
    let mine = format!("claude-{id}");
    let hard = "git reset --hard";
    note_edit(&t, "p1", &mine, SHOP_ROOT).await;
    note_edit(&t, "w9:p1", "his", "/work/repos/api").await;
    assert!(!throws_away(&t, "p1", &mine, hard).await);

    note_edit(&t, "w9:p1", "his", SHOP_ROOT).await;
    t.advance(59 * 60);
    for command in [
        hard,
        "git checkout -- .",
        "git checkout .",
        "cd web && git restore src",
        "git clean -fd",
        "git stash",
        "git switch -f main",
    ] {
        assert!(throws_away(&t, "p1", &mine, command).await, "{command}");
    }
    for command in [
        "git restore --staged a.ts",
        "git stash list",
        "git checkout main",
        "git reset HEAD~1",
        "git clean -n",
    ] {
        assert!(!throws_away(&t, "p1", &mine, command).await, "{command}");
    }
    assert!(!throws_away(&t, "w8:p1", "also his", hard).await);
    t.advance(2 * 60);
    assert!(!throws_away(&t, "p1", &mine, hard).await);
}

#[tokio::test]
async fn k3_a_test_waits_for_ram_and_asks_after_five_minutes() {
    let t = runs_app();
    let url = t.serve().await;
    let id = working_run(&t, "test it").await;
    for command in [
        "cargo test",
        "npx vitest run",
        "npm run build",
        "cd web && pnpm test",
    ] {
        assert_eq!(hook(&t, id, bash(command)).await["wait_ms"], Value::Null);
    }
    t.set_free(11);
    for command in [
        "cargo test",
        "npx vitest run",
        "npm run build",
        "cd web && pnpm test",
        "pnpm vitest",
    ] {
        assert_eq!(
            hook(&t, id, bash(command)).await["wait_ms"],
            50,
            "{command}"
        );
    }
    assert_eq!(
        hook(&t, id, bash("git status")).await["wait_ms"],
        Value::Null
    );
    let own = pane_hook(&t, "w9:p1", bash("cargo test")).await;
    assert_eq!(own["wait_ms"], Value::Null);

    let mut event = bash("cargo test");
    event["tool_use_id"] = json!("tool-2");
    let waiting = tokio::spawn({
        let (url, event) = (url.clone(), event.clone());
        async move { real_hook(&url, "p1", event).await }
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!waiting.is_finished());
    t.set_free(12);
    assert_eq!(waiting.await.unwrap(), "");

    t.set_free(11);
    assert_eq!(hook(&t, id, event.clone()).await["wait_ms"], 50);
    t.advance(299);
    assert_eq!(hook(&t, id, event.clone()).await["wait_ms"], 50);
    t.advance(1);
    let reply = hook(&t, id, event).await;
    assert_eq!(
        reply["ask"],
        "RAM is still low after 5 minutes (11% free). Run it anyway: cargo test"
    );
}

#[tokio::test]
async fn k4_with_the_board_off_nothing_is_blocked() {
    let event = bash("git push");
    assert_eq!(real_hook("http://127.0.0.1:9", "p1", event).await, "");
}

#[test]
fn k5_the_hooks_get_time_to_wait_and_all_go_away_again() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("settings.json");
    std::fs::write(&file, "{}").unwrap();
    let env = [("TB_CLAUDE_SETTINGS", file.to_str().unwrap())];
    let read = || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "install"]).code,
        0
    );
    let hooks = read()["hooks"].clone();
    for event in [
        "SessionStart",
        "PostToolUse",
        "Notification",
        "UserPromptSubmit",
        "Stop",
        "StopFailure",
    ] {
        assert_eq!(hooks[event][0]["hooks"][0]["timeout"], 5, "{event}");
    }
    assert_eq!(hooks["PreToolUse"][0]["hooks"][0]["timeout"], 330);
    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "uninstall"]).code,
        0
    );
    assert_eq!(read()["hooks"], json!({}));
}

#[tokio::test]
async fn k1_a_quick_answer_is_no_word_he_wrote() {
    let t = runs_app();
    let id = run_that_started_by_itself(&t).await;
    let uri = format!("/api/sessions/{id}/send");
    end_turn(&t, id, "I found 3 jobs.\n\nShall I write the report?").await;
    t.post(&uri, json!({"text": "Yes"})).await;
    assert!(asks(&t, id, "git push").await);
    let stop = json!({"hook_event_name": "StopFailure", "last_assistant_message": "API Error: limit reached"});
    hook(&t, id, stop).await;
    t.post(&uri, json!({"text": "Continue"})).await;
    assert!(asks(&t, id, "git push").await);
    hook(&t, id, stop_event("Verdict: DONE. ok")).await;
    t.post(&uri, json!({"text": "now push it to main"})).await;
    assert!(!asks(&t, id, "git push").await);
}

#[tokio::test]
async fn k2_a_folder_nobody_can_know_counts_as_shared() {
    let t = runs_app();
    working_run(&t, "tidy up").await;
    let unknown = "cd \"$DIR\" && git reset --hard";
    let asks_him = || async {
        let mut event = bash(unknown);
        event["session_id"] = json!("claude-1");
        event["cwd"] = json!(SHOP_ROOT);
        pane_hook(&t, "p1", event).await["ask"].is_string()
    };
    note_edit(&t, "p1", "claude-1", SHOP_ROOT).await;
    assert!(!asks_him().await);
    note_edit(&t, "w9:p1", "his", "/work/repos/api").await;
    assert!(asks_him().await);
    t.advance(61 * 60);
    assert!(!asks_him().await);
}
