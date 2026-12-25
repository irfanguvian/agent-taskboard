use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::{AgentLook, AgentState};

use crate::common::{Call, TestApp};
use crate::runs::{
    RealFolders, app_with_real_folders, claude_works, end_turn, hook, hook_inside, look_until,
    real_hook, restarted_with, set_run_agent, until, until_claude_starts,
};

const NOTHING: &str = "Verdict: DONE. Nothing to change.\n\nI read 2 files.";
const THREE: &str =
    "Verdict: BLOCKED. 3 changes wait for your yes.\n\n1. CLAUDE.md line 3: an old model name.";

fn audited() -> (TestApp, RealFolders) {
    app_with_real_folders(
        &["shop", "docs", "api"],
        &[
            ("home/.claude/CLAUDE.md", 4096),
            ("home/.claude/skills/digest/SKILL.md", 10),
            ("shop/CLAUDE.md", 2048),
            ("docs/CLAUDE.md", 1024),
        ],
    )
}

async fn audit(t: &TestApp) -> Value {
    let (status, audit) = t.get("/api/audit").await;
    assert_eq!(status, StatusCode::OK, "{audit}");
    audit
}

async fn place(t: &TestApp, name: &str) -> Value {
    let audit = audit(t).await;
    let places = audit["places"].as_array().unwrap();
    places
        .iter()
        .find(|place| place["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {audit}"))
        .clone()
}

async fn results(t: &TestApp) -> Vec<String> {
    audit(t).await["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|place| place["result"].as_str().unwrap().to_string())
        .collect()
}

async fn audit_all(t: &TestApp) -> Value {
    let (status, reply) = t.post("/api/audit", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    reply["in_line"].clone()
}

async fn approve(t: &TestApp, name: &str) -> (StatusCode, Value) {
    let id = place(t, name).await["project_id"].clone();
    t.post(&format!("/api/audit/{id}/approve"), json!({})).await
}

async fn look(t: &TestApp, times: i64) {
    use tb::system::Clock;
    look_until(t, t.clock.now() + 15 * times).await;
}

async fn starts_after_a_look(t: &TestApp, id: i64) {
    look(t, 1).await;
    until_claude_starts(t, id as usize).await;
    claude_works(t, id).await;
}

async fn only_place(t: &TestApp, name: &str) -> i64 {
    let project_id = place(t, name).await["project_id"].clone();
    let (status, reply) = t
        .post("/api/audit", json!({"project_id": project_id}))
        .await;
    assert_eq!((status, reply), (StatusCode::OK, json!({"in_line": 1})));
    let id = t.herdr.starts().len() as i64 + 1;
    starts_after_a_look(t, id).await;
    id
}

fn tool(name: &str, input: Value) -> Value {
    json!({"hook_event_name": "PreToolUse", "tool_name": name, "tool_use_id": "u1", "tool_input": input})
}

async fn is_refused(t: &TestApp, id: i64, name: &str, input: Value) -> bool {
    let reply = hook(t, id, tool(name, input)).await;
    assert_eq!(reply["ask"], Value::Null, "{reply}");
    reply["refuse"].is_string()
}

async fn edit_is_refused(t: &TestApp, id: i64, folders: &RealFolders, file: &str) -> bool {
    let input = json!({"file_path": folders.path(file), "old_string": "r", "new_string": "s"});
    is_refused(t, id, "Edit", input).await
}

#[tokio::test]
async fn a1_the_places_are_the_global_rules_and_every_project_with_rules() {
    let (t, _folders) = audited();
    let audit = audit(&t).await;
    assert_eq!(audit["model"], "Opus 5.6");
    assert_eq!(audit["is_new_model"], false);
    let places = audit["places"].as_array().unwrap();
    let shown: Vec<(&Value, &Value, &Value)> = places
        .iter()
        .map(|place| (&place["name"], &place["is_global"], &place["rules"]))
        .collect();
    assert_eq!(
        shown,
        [
            (
                &json!("Global Rules"),
                &json!(true),
                &json!("Global rules, 1 skill")
            ),
            (&json!("shop"), &json!(false), &json!("2 KB")),
            (&json!("docs"), &json!(false), &json!("1 KB")),
        ]
    );
    for place in places {
        assert_eq!(place["result"], "not_checked");
        assert_eq!(place["checked_at"], Value::Null);
        assert_eq!(place["session_id"], Value::Null);
    }
}

#[tokio::test]
async fn a2_two_places_are_checked_at_a_time_each_in_its_own_run() {
    let (t, folders) = audited();
    assert_eq!(audit_all(&t).await, 3);
    assert_eq!(results(&t).await, ["in_line", "in_line", "in_line"]);
    starts_after_a_look(&t, 1).await;
    starts_after_a_look(&t, 2).await;
    look(&t, 2).await;
    assert_eq!(t.herdr.starts().len(), 2);
    assert_eq!(results(&t).await, ["checking", "checking", "in_line"]);
    assert_eq!(audit_all(&t).await, 0);

    end_turn(&t, 1, NOTHING).await;
    starts_after_a_look(&t, 3).await;
    assert_eq!(
        results(&t).await,
        ["nothing_to_change", "checking", "checking"]
    );
    look(&t, 2).await;
    let calls = t.herdr.calls();
    let made: Vec<_> = calls
        .iter()
        .filter_map(|call| match call {
            Call::WorkspaceCreate { cwd, .. } => Some(cwd.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        made,
        [
            folders.path("home/.claude"),
            folders.path("shop"),
            folders.path("docs")
        ]
    );
    let words: Vec<String> = t
        .herdr
        .prompts()
        .into_iter()
        .map(|(_, words)| words)
        .collect();
    assert_eq!(words, ["/doctor prompt-audit"; 3]);
    for call in calls {
        if let Call::AgentStart { args, .. } = call {
            let flags = args.iter().filter(|arg| *arg == "--append-system-prompt");
            assert_eq!(flags.count(), 1);
            let place = args.iter().position(|arg| arg == "--append-system-prompt");
            assert!(args[place.unwrap() + 1].contains("Change nothing"));
        }
    }
}

#[tokio::test]
async fn a3_places_wait_in_line_while_ram_is_low() {
    let (t, _folders) = audited();
    t.set_free(11);
    audit_all(&t).await;
    look(&t, 4).await;
    assert_eq!(t.herdr.starts().len(), 0);
    assert_eq!(results(&t).await, ["in_line"; 3]);
    t.set_free(40);
    starts_after_a_look(&t, 1).await;
    assert_eq!(results(&t).await, ["checking", "in_line", "in_line"]);
}

#[tokio::test]
async fn a4_nothing_to_change_is_done_and_leaves_to_history() {
    use tb::system::Clock;
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, NOTHING).await;
    let ended_at = t.clock.now();
    look(&t, 1).await;
    let shop = place(&t, "shop").await;
    assert_eq!(shop["result"], "nothing_to_change");
    assert_eq!(shop["checked_at"], ended_at);
    assert_eq!(shop["session_id"], id);
    assert_eq!(t.session(id).await["phase"], "done");
    assert_eq!(place(&t, "docs").await["result"], "not_checked");
}

#[tokio::test]
async fn a4_a_report_with_changes_waits_quietly_for_his_yes() {
    let (t, _folders) = audited();
    for (message, name) in [
        (THREE, "shop"),
        (
            "Verdict: DONE. I found 4 issues. Nothing is applied.",
            "docs",
        ),
        (
            "Verdict: DONE. Nothing to change here.\n\nWhat I need from you:\n1. Keep line 6 or line 7?",
            "Global Rules",
        ),
    ] {
        let id = only_place(&t, name).await;
        end_turn(&t, id, message).await;
        look(&t, 1).await;
        assert_eq!(place(&t, name).await["result"], "needs_yes", "{message}");
        let run = t.session(id).await;
        assert_eq!(run["run_state"], "ready");
        assert_eq!(run["audit"], "report");
        assert_eq!(run["asleep"], true, "{message}");
        assert_eq!(t.status().await["needs_you"], 0);
    }
}

#[tokio::test]
async fn a5_a_round_rings_once_and_only_when_a_yes_is_needed() {
    let (t, _folders) = audited();
    audit_all(&t).await;
    starts_after_a_look(&t, 1).await;
    starts_after_a_look(&t, 2).await;
    end_turn(&t, 1, THREE).await;
    end_turn(&t, 2, THREE).await;
    starts_after_a_look(&t, 3).await;
    look(&t, 1).await;
    assert_eq!(t.notify_count(), 0);
    end_turn(&t, 3, NOTHING).await;
    look(&t, 3).await;
    assert_eq!(t.notify_count(), 1);

    let (quiet, _folders) = audited();
    let id = only_place(&quiet, "shop").await;
    end_turn(&quiet, id, NOTHING).await;
    look(&quiet, 3).await;
    assert_eq!(quiet.notify_count(), 0);
}

#[tokio::test]
async fn a6_before_the_yes_an_audit_can_only_read() {
    let (t, folders) = audited();
    let id = only_place(&t, "shop").await;
    let file = folders.path("shop/CLAUDE.md");
    for (name, input) in [
        (
            "Edit",
            json!({"file_path": file, "old_string": "r", "new_string": "s"}),
        ),
        ("Write", json!({"file_path": file, "content": "s"})),
        (
            "NotebookEdit",
            json!({"notebook_path": file, "new_source": "s"}),
        ),
        ("mcp__notes__save", json!({"text": "s"})),
        ("AskUserQuestion", json!({"questions": []})),
        ("EnterWorktree", json!({"name": "a"})),
        ("CronCreate", json!({"cron": "* * * * *"})),
        ("Artifact", json!({"file_path": file})),
    ] {
        assert!(is_refused(&t, id, name, input).await, "{name}");
    }
    for command in [
        "rm CLAUDE.md",
        "ls && rm -rf .claude",
        "sed -i '' 's/a/b/' CLAUDE.md",
        "sed -n -i.bak 1p CLAUDE.md",
        "cat > CLAUDE.md <<'END'\nnew\nEND",
        "echo new >> CLAUDE.md",
        "echo new >CLAUDE.md",
        "ls | tee list.txt",
        "git commit -am x",
        "git checkout -- .",
        "git -C .. reset --hard",
        "python3 -c 'open(\"a\",\"w\")'",
        "curl -X POST http://127.0.0.1:7777/api/go",
        "tb send 3 yes",
        "find . -name '*.md' -delete",
        "find . -name '*.md' -exec rm {} +",
        "find . -name '*.md' | xargs rm",
        "for f in *.md; do rm \"$f\"; done",
        "if true; then mv a b; fi",
        "echo $(rm a)",
        "sort -o CLAUDE.md CLAUDE.md",
        "awk '{print > \"a\"}' CLAUDE.md",
        "bash fix.sh",
        "$TOOL CLAUDE.md",
        "# don't lose this\ncat new.md > CLAUDE.md",
        "cat <<END\nit's fine\nEND\necho x > b.md",
        "cat <<END\n$(rm a)\nEND",
        "cat <<< abc\nrm a",
        "echo $'it\\'s' > b.md",
    ] {
        let is_refused = is_refused(&t, id, "Bash", json!({"command": command})).await;
        assert!(is_refused, "{command}");
    }
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "working");
    assert_eq!(t.notify_count(), 0);
}

#[tokio::test]
async fn a6_reading_goes_on_and_a_refusal_reaches_claude() {
    let (t, _folders) = audited();
    let url = t.serve().await;
    let id = only_place(&t, "shop").await;
    for command in [
        "git status --short --branch && ls -la .claude 2>/dev/null; echo ---",
        "grep -rlE 'step by step|<thinking>|a > b' CLAUDE.md 2>/dev/null | head -40",
        "GIT_DIR=.git git --no-pager -c core.fsmonitor= -c core.hooksPath= log -5 --format='%h %s'",
        "git -C .. blame -L 1,9 CLAUDE.md 2>&1 | cut -c1-80",
        "git branch --show-current; git remote -v; git config --get user.name",
        "for f in a b; do wc -c \"$f\"; done",
        "while read -r f; do head -2 \"$f\"; done < list",
        "find . \\( -name .git -o -name node_modules \\) -prune -o -type l -print",
        "find . -name SKILL.md -exec wc -c {} +",
        "find .claude -type f | sed 's|^|  |' | sort | uniq -c",
        "cat CLAUDE.md | awk '{ print length }' | tail -1",
        "echo \"files: $(ls | wc -l)\" >/dev/null",
        "test -f AGENTS.md && cat AGENTS.md || true",
        "diff <(ls a) <(ls b)",
        "claude --version",
    ] {
        let is_refused = is_refused(&t, id, "Bash", json!({"command": command})).await;
        assert!(!is_refused, "{command}");
    }
    for name in ["Read", "Grep", "Glob", "Skill", "Agent"] {
        assert!(!is_refused(&t, id, name, json!({})).await, "{name}");
    }
    let mut event = tool("Write", json!({"file_path": "/work/a.md", "content": "s"}));
    event["session_id"] = json!(format!("claude-{id}"));
    let printed: Value =
        serde_json::from_str(&real_hook(&url, &format!("p{id}"), event).await).unwrap();
    let decision = &printed["hookSpecificOutput"];
    assert_eq!(decision["permissionDecision"], "deny");
    let reason = decision["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.contains("only reports"), "{reason}");
}

#[tokio::test]
async fn a7_approve_wakes_the_run_and_only_this_place_can_change() {
    let (t, folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    look(&t, 1).await;
    assert_eq!(t.session(id).await["asleep"], true);

    let (status, reply) = approve(&t, "shop").await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let calls = t.herdr.calls();
    let resumed = calls.iter().any(|call| {
        matches!(call, Call::AgentStart { args, .. } if args.windows(2).any(|pair| pair[0] == "--resume" && pair[1] == format!("claude-{id}")))
    });
    assert!(resumed, "{calls:?}");
    let (_, words) = t.herdr.prompts().pop().unwrap();
    assert!(words.starts_with("Yes"), "{words}");
    set_run_agent(&t, id, AgentState::Working);
    hook(
        &t,
        id,
        json!({"hook_event_name": "UserPromptSubmit", "prompt": words}),
    )
    .await;
    assert_eq!(place(&t, "shop").await["result"], "changing");

    assert!(!edit_is_refused(&t, id, &folders, "shop/CLAUDE.md").await);
    assert!(!edit_is_refused(&t, id, &folders, "shop/.claude/skills/new/SKILL.md").await);
    assert!(edit_is_refused(&t, id, &folders, "home/.claude/CLAUDE.md").await);
    assert!(edit_is_refused(&t, id, &folders, "docs/CLAUDE.md").await);
    assert!(edit_is_refused(&t, id, &folders, "shop/../docs/CLAUDE.md").await);
    let global = json!({"command": "sed -i '' s/a/b/ ~/.claude/CLAUDE.md"});
    assert!(is_refused(&t, id, "Bash", global).await);
    let own = json!({"command": "sed -i '' s/a/b/ CLAUDE.md"});
    assert!(!is_refused(&t, id, "Bash", own).await);

    end_turn(&t, id, "Verdict: DONE. I changed 2 lines.").await;
    look(&t, 1).await;
    assert_eq!(place(&t, "shop").await["result"], "changed");
    let run = t.session(id).await;
    assert_eq!(run["run_state"], "ready");
    assert_eq!(run["phase"], "working");
    assert_eq!(run["audit"], Value::Null);
    assert_eq!(run["verdict"]["text"], "I changed 2 lines.");
    let push = tool("Bash", json!({"command": "git push"}));
    assert!(hook(&t, id, push).await["ask"].is_string());
}

#[tokio::test]
async fn a7_the_yes_for_the_global_rules_covers_only_the_claude_folder() {
    let (t, folders) = audited();
    let id = only_place(&t, "Global Rules").await;
    end_turn(&t, id, THREE).await;
    look(&t, 1).await;
    assert_eq!(approve(&t, "Global Rules").await.0, StatusCode::OK);
    assert!(!edit_is_refused(&t, id, &folders, "home/.claude/skills/digest/SKILL.md").await);
    assert!(edit_is_refused(&t, id, &folders, "home/notes.md").await);
    assert!(edit_is_refused(&t, id, &folders, "shop/CLAUDE.md").await);

    folders.write("code/skills/plan/SKILL.md", 10);
    let link = |to: &str, name: &str| {
        std::os::unix::fs::symlink(folders.path(to), folders.path(name)).unwrap();
    };
    link("code/skills/plan", "home/.claude/skills/plan");
    link("shop", "home/.claude/shop");
    assert!(!edit_is_refused(&t, id, &folders, "home/.claude/skills/plan/SKILL.md").await);
    assert!(edit_is_refused(&t, id, &folders, "home/.claude/shop/CLAUDE.md").await);
}

#[tokio::test]
async fn a7_his_own_yes_counts_and_a_question_does_not() {
    let (t, folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    let says = |words: &str| json!({"hook_event_name": "UserPromptSubmit", "prompt": words});
    hook(&t, id, says("why number 2? is it yes or no")).await;
    assert!(edit_is_refused(&t, id, &folders, "shop/CLAUDE.md").await);
    assert_eq!(place(&t, "shop").await["result"], "checking");
    end_turn(&t, id, THREE).await;
    assert_eq!(place(&t, "shop").await["result"], "needs_yes");
    hook(&t, id, says("Yes, but only 1 and 3")).await;
    assert!(!edit_is_refused(&t, id, &folders, "shop/CLAUDE.md").await);
    assert_eq!(place(&t, "shop").await["result"], "changing");
}

#[tokio::test]
async fn a7_only_a_report_can_be_approved() {
    let (t, _folders) = audited();
    assert_eq!(approve(&t, "shop").await.0, StatusCode::CONFLICT);
    let id = only_place(&t, "shop").await;
    assert_eq!(approve(&t, "shop").await.0, StatusCode::CONFLICT);
    end_turn(&t, id, NOTHING).await;
    look(&t, 1).await;
    assert_eq!(approve(&t, "shop").await.0, StatusCode::CONFLICT);
    let (status, _) = t.post("/api/audit/999/approve", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t.post("/api/audit", json!({"project_id": 999})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a8_another_model_makes_every_place_not_checked() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, NOTHING).await;
    look(&t, 1).await;
    let id = only_place(&t, "docs").await;
    end_turn(&t, id, THREE).await;
    look(&t, 1).await;
    let haiku = json!({"model": "claude-haiku-5-5", "effort": "high"});
    assert_eq!(t.post("/api/settings", haiku).await.0, StatusCode::OK);
    let now = audit(&t).await;
    assert_eq!(now["model"], "Haiku 5.5");
    assert_eq!(now["is_new_model"], true);
    assert_eq!(results(&t).await, ["not_checked"; 3]);
    assert_eq!(approve(&t, "docs").await.0, StatusCode::CONFLICT);

    for name in ["shop", "docs"] {
        let id = only_place(&t, name).await;
        end_turn(&t, id, NOTHING).await;
        look(&t, 1).await;
    }
    assert_eq!(audit(&t).await["is_new_model"], false);
    assert_eq!(
        results(&t).await,
        ["not_checked", "nothing_to_change", "nothing_to_change"]
    );
}

#[tokio::test]
async fn a9_a_place_that_does_not_start_is_marked_and_the_next_goes_on() {
    let (t, _folders) = audited();
    *t.herdr.fail_start_once.lock().unwrap() = Some("herdr is away".into());
    audit_all(&t).await;
    look(&t, 1).await;
    until_claude_starts(&t, 1).await;
    starts_after_a_look(&t, 2).await;
    assert_eq!(results(&t).await, ["failed", "checking", "in_line"]);
    assert_eq!(audit_all(&t).await, 1);
    assert_eq!(results(&t).await, ["in_line", "checking", "in_line"]);
}

#[tokio::test]
async fn a9_an_api_error_empties_the_line_and_asks_him_once() {
    let (t, _folders) = audited();
    audit_all(&t).await;
    starts_after_a_look(&t, 1).await;
    set_run_agent(&t, 1, AgentState::Idle);
    let stop = json!({"hook_event_name": "StopFailure", "error": "rate_limit", "last_assistant_message": "API Error: limit reached"});
    hook(&t, 1, stop).await;
    look(&t, 2).await;
    assert_eq!(t.herdr.starts().len(), 1);
    assert_eq!(results(&t).await, ["failed", "not_checked", "not_checked"]);
    let run = t.session(1).await;
    assert_eq!(run["run_state"], "needs_you");
    assert_eq!(run["quick"], json!(["Continue"]));
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn a9_a_place_that_fails_by_itself_does_not_stop_the_others() {
    let (t, _folders) = audited();
    audit_all(&t).await;
    starts_after_a_look(&t, 1).await;
    set_run_agent(&t, 1, AgentState::Idle);
    let stop = json!({"hook_event_name": "StopFailure", "error": "invalid_request", "last_assistant_message": "API Error: it can't help with this"});
    hook(&t, 1, stop).await;
    assert_eq!(results(&t).await, ["failed", "in_line", "in_line"]);
    starts_after_a_look(&t, 2).await;
    assert_eq!(results(&t).await, ["failed", "checking", "in_line"]);
    assert_eq!(t.session(1).await["run_state"], "needs_you");
    assert_eq!(t.notify_count(), 1);
}

#[tokio::test]
async fn a10_the_line_goes_on_after_a_restart_and_nothing_starts_twice() {
    let (t, folders) = audited();
    audit_all(&t).await;
    starts_after_a_look(&t, 1).await;
    let after = restarted_with(&t, |config| config.home_dir = folders.path("home"));
    assert_eq!(results(&after).await, ["checking", "in_line", "in_line"]);
    starts_after_a_look(&after, 2).await;
    look(&after, 2).await;
    assert_eq!(after.herdr.starts(), ["tb-1", "tb-2"]);
    assert_eq!(results(&after).await, ["checking", "checking", "in_line"]);
}

#[tokio::test]
async fn a11_the_audit_button_has_no_project() {
    let (t, _folders) = audited();
    let connection = rusqlite::Connection::open(t.dir.path().join("tb.db")).unwrap();
    connection
        .execute(
            "INSERT INTO buttons (name, icon, kind, prompt) VALUES ('Prompt Audit', 'checks', 'audit', '/doctor prompt-audit')",
            [],
        )
        .unwrap();
    let body =
        json!({"name": "Check Prompts", "project_id": null, "prompt": "/doctor prompt-audit"});
    let (status, button) = t.call("PATCH", "/api/buttons/1", Some(body.clone())).await;
    assert_eq!(status, StatusCode::OK, "{button}");
    assert_eq!(button["name"], "Check Prompts");
    assert_eq!(button["project_id"], Value::Null);
    let (status, _) = t.post("/api/buttons/1/press", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t.post("/api/buttons", body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    audit_all(&t).await;
    let (_, buttons) = t.get("/api/buttons").await;
    assert_eq!(buttons[0]["last_run_at"], 1_000_000);
}

#[tokio::test]
async fn a12_an_audit_stays_in_its_place() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    let docs = place(&t, "docs").await["project_id"].clone();
    let (status, _) = t
        .post(
            &format!("/api/sessions/{id}/move"),
            json!({"project_id": docs}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(place(&t, "shop").await["result"], "checking");
}

#[tokio::test]
async fn a13_a_new_audit_takes_the_place_of_the_old_report() {
    let (t, _folders) = audited();
    let old = only_place(&t, "shop").await;
    end_turn(&t, old, THREE).await;
    look(&t, 1).await;
    let new = only_place(&t, "shop").await;
    assert_eq!(t.session(old).await["phase"], "done");
    let shop = place(&t, "shop").await;
    assert_eq!(shop["session_id"], new);
    assert_eq!(shop["result"], "checking");
}

#[tokio::test]
async fn a14_the_whole_report_can_be_read_before_the_yes() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    let report = format!("/api/sessions/{id}/report");
    assert_eq!(
        t.get(&report).await,
        (StatusCode::OK, json!({"text": null}))
    );
    end_turn(&t, id, THREE).await;
    look(&t, 1).await;
    let session = t.session(id).await;
    assert_eq!(session["asleep"], true);
    assert_eq!(session["verdict"]["text"], "3 changes wait for your yes.");
    assert_eq!(session["verdict"]["message"], Value::Null);
    assert_eq!(
        t.get(&report).await,
        (StatusCode::OK, json!({"text": THREE}))
    );
    let (status, _) = t.get("/api/sessions/99/report").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a15_a_later_answer_never_hides_the_list_of_changes() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    let question =
        json!({"hook_event_name": "UserPromptSubmit", "prompt": "is number 2 still true?"});
    hook(&t, id, question).await;
    end_turn(&t, id, NOTHING).await;
    look(&t, 1).await;
    assert_eq!(place(&t, "shop").await["result"], "needs_yes");
    let (_, report) = t.get(&format!("/api/sessions/{id}/report")).await;
    assert_eq!(report["text"], format!("{NOTHING}\n\n---\n\n{THREE}"));

    assert_eq!(approve(&t, "shop").await.0, StatusCode::OK);
    until_claude_starts(&t, 2).await;
    claude_works(&t, id).await;
    let done = "Verdict: DONE. I made 3 changes.";
    end_turn(&t, id, done).await;
    let (_, report) = t.get(&format!("/api/sessions/{id}/report")).await;
    assert_eq!(
        report["text"],
        format!("{done}\n\n---\n\n{NOTHING}\n\n---\n\n{THREE}")
    );
}

#[tokio::test]
async fn a14_an_end_that_is_told_twice_counts_once() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, NOTHING).await;
    end_turn(&t, id, NOTHING).await;
    assert_eq!(place(&t, "shop").await["result"], "nothing_to_change");
    let (_, report) = t.get(&format!("/api/sessions/{id}/report")).await;
    assert_eq!(report["text"], NOTHING);

    let id = only_place(&t, "docs").await;
    end_turn(&t, id, THREE).await;
    assert_eq!(approve(&t, "docs").await.0, StatusCode::OK);
    end_turn(&t, id, THREE).await;
    assert_eq!(place(&t, "docs").await["result"], "changing");
}

async fn shell_is_refused(t: &TestApp, id: i64, line: &str) -> bool {
    is_refused(t, id, "Bash", json!({"command": line})).await
}

fn yes_messages(t: &TestApp, id: i64) -> usize {
    let name = format!("tb-{id}");
    let prompts = t.herdr.prompts();
    prompts
        .iter()
        .filter(|(agent, words)| *agent == name && words.starts_with("Yes"))
        .count()
}

async fn three_reports(t: &TestApp) {
    assert_eq!(audit_all(t).await, 3);
    for id in 1..=3 {
        starts_after_a_look(t, id).await;
        end_turn(t, id, THREE).await;
    }
    look(t, 3).await;
    assert_eq!(results(t).await, ["needs_yes"; 3]);
}

#[tokio::test]
async fn a7_a_shell_command_can_only_change_this_place() {
    let (t, folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    assert_eq!(approve(&t, "shop").await.0, StatusCode::OK);
    let (shop, docs) = (folders.path("shop"), folders.path("docs"));
    let (shop, docs) = (shop.display(), docs.display());
    for line in [
        format!("sed -i '' s/a/b/ {docs}/CLAUDE.md"),
        format!("cd {docs} && sed -i '' s/a/b/ CLAUDE.md"),
        format!("python3 -c \"open('{docs}/CLAUDE.md', 'w')\""),
        "cd ../docs && rm CLAUDE.md".to_string(),
        "cp CLAUDE.md ~/.claude/CLAUDE.md".to_string(),
        "cp CLAUDE.md \"$HOME/.claude/CLAUDE.md\"".to_string(),
        "cp CLAUDE.md ${HOME}/.claude/CLAUDE.md".to_string(),
        "cd ~ && rm -r .claude".to_string(),
        "(cd .claude); rm ../CLAUDE.md".to_string(),
        "rm \"$OTHER/CLAUDE.md\"".to_string(),
        "echo x > ../docs/CLAUDE.md".to_string(),
        "python3 fix.py".to_string(),
        "git commit -am audit".to_string(),
        "git push".to_string(),
    ] {
        assert!(shell_is_refused(&t, id, &line).await, "{line}");
    }
    let save = json!({"text": "s"});
    assert!(is_refused(&t, id, "mcp__notes__save", save).await);
    for line in [
        format!("sed -i '' s/a/b/ {shop}/CLAUDE.md"),
        format!("cat {docs}/CLAUDE.md ~/.claude/CLAUDE.md"),
        "cd .claude && mkdir -p rules && mv old.md rules/new.md".to_string(),
        "echo new >> CLAUDE.md".to_string(),
        "sed -i '' 's#/old/path#~/new/path#' CLAUDE.md".to_string(),
        "rm old.md > /dev/null 2>&1".to_string(),
    ] {
        assert!(!shell_is_refused(&t, id, &line).await, "{line}");
    }
}

#[tokio::test]
async fn a7_a_link_to_a_file_of_another_place_is_refused() {
    let (t, folders) = audited();
    let link = folders.path("shop/AGENTS.md");
    std::os::unix::fs::symlink(folders.path("home/.claude/CLAUDE.md"), link).unwrap();
    let own_link = folders.path("shop/CLAUDE.local.md");
    std::os::unix::fs::symlink(folders.path("shop/CLAUDE.md"), own_link).unwrap();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    assert_eq!(approve(&t, "shop").await.0, StatusCode::OK);
    assert!(edit_is_refused(&t, id, &folders, "shop/AGENTS.md").await);
    assert!(!edit_is_refused(&t, id, &folders, "shop/CLAUDE.local.md").await);
}

#[tokio::test]
async fn a7_a_yes_before_the_report_does_not_count() {
    let (t, folders) = audited();
    let id = only_place(&t, "shop").await;
    let yes = json!({"hook_event_name": "UserPromptSubmit", "prompt": "yes"});
    hook(&t, id, yes).await;
    assert!(edit_is_refused(&t, id, &folders, "shop/CLAUDE.md").await);
    assert_eq!(place(&t, "shop").await["result"], "checking");
}

#[tokio::test]
async fn a9_runs_that_wait_for_him_do_not_hold_the_line() {
    let (t, _folders) = audited();
    audit_all(&t).await;
    starts_after_a_look(&t, 1).await;
    starts_after_a_look(&t, 2).await;
    for id in [1, 2] {
        set_run_agent(&t, id, AgentState::Idle);
        let stop = json!({"hook_event_name": "StopFailure", "error": "rate_limit", "last_assistant_message": "API Error: limit reached"});
        hook(&t, id, stop).await;
    }
    assert_eq!(results(&t).await, ["failed", "failed", "not_checked"]);
    assert_eq!(audit_all(&t).await, 3);
    starts_after_a_look(&t, 3).await;
    starts_after_a_look(&t, 4).await;
    assert_eq!(results(&t).await, ["checking", "checking", "in_line"]);
}

#[tokio::test]
async fn a16_approved_places_change_two_at_a_time() {
    let (t, _folders) = audited();
    three_reports(&t).await;
    for name in ["Global Rules", "shop", "docs", "docs"] {
        let (status, reply) = approve(&t, name).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
    }
    assert_eq!(results(&t).await, ["changing", "changing", "in_line"]);
    look(&t, 2).await;
    assert_eq!(results(&t).await, ["changing", "changing", "in_line"]);
    set_run_agent(&t, 1, AgentState::Working);
    end_turn(&t, 1, "Verdict: DONE. I made 3 changes.").await;
    look(&t, 1).await;
    until_claude_starts(&t, 6).await;
    assert_eq!(results(&t).await, ["changed", "changing", "changing"]);
    look(&t, 2).await;
    let sent = [1, 2, 3].map(|id| yes_messages(&t, id));
    assert_eq!(sent, [1, 1, 1]);
}

#[tokio::test]
async fn a16_an_approved_place_waits_for_ram_and_goes_before_the_checks() {
    let (t, _folders) = audited();
    let id = only_place(&t, "docs").await;
    end_turn(&t, id, THREE).await;
    look(&t, 5).await;
    t.set_free(11);
    let shop = place(&t, "shop").await["project_id"].clone();
    t.post("/api/audit", json!({"project_id": shop})).await;
    assert_eq!(approve(&t, "docs").await.0, StatusCode::OK);
    look(&t, 2).await;
    assert_eq!(results(&t).await, ["not_checked", "in_line", "in_line"]);
    assert_eq!(yes_messages(&t, id), 0);
    t.set_free(13);
    look(&t, 1).await;
    until_claude_starts(&t, 2).await;
    assert_eq!(results(&t).await, ["not_checked", "in_line", "changing"]);
}

#[tokio::test]
async fn a16_a_question_after_the_yes_does_not_lose_the_yes() {
    let (t, _folders) = audited();
    three_reports(&t).await;
    for name in ["Global Rules", "shop", "docs"] {
        approve(&t, name).await;
    }
    let question = json!({"hook_event_name": "UserPromptSubmit", "prompt": "why number 2?"});
    hook(&t, 3, question).await;
    for id in [1, 2] {
        set_run_agent(&t, id, AgentState::Working);
        end_turn(&t, id, "Verdict: DONE. I made 3 changes.").await;
    }
    look(&t, 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(yes_messages(&t, 3), 0);
    end_turn(&t, 3, "Because the model changed.").await;
    look(&t, 1).await;
    let is_sent = || yes_messages(&t, 3) == 1;
    until("the yes to go out", is_sent).await;
    assert_eq!(results(&t).await, ["changed", "changed", "changing"]);
}

#[tokio::test]
async fn a4_nothing_to_change_with_a_question_or_a_need_waits_for_him() {
    let (t, _folders) = audited();
    for (message, name) in [
        (
            "Verdict: DONE. Nothing to change.\n\nShall I look at the docs too?",
            "shop",
        ),
        (
            "Verdict: DONE. Nothing to change.\n\nWhat I need from you: choose line 6 or line 7.",
            "docs",
        ),
    ] {
        let id = only_place(&t, name).await;
        end_turn(&t, id, message).await;
        assert_eq!(place(&t, name).await["result"], "needs_yes", "{message}");
    }
}

#[tokio::test]
async fn a13_an_old_run_he_still_works_in_stays() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    let words = |text: &str| json!({"hook_event_name": "UserPromptSubmit", "prompt": text});
    hook(&t, id, words("yes")).await;
    end_turn(&t, id, "Verdict: DONE. I changed 2 lines.").await;
    hook(&t, id, words("now tidy up the readme too")).await;
    set_run_agent(&t, id, AgentState::Working);
    let shop = place(&t, "shop").await["project_id"].clone();
    t.post("/api/audit", json!({"project_id": shop})).await;
    starts_after_a_look(&t, 2).await;
    look(&t, 1).await;
    let run = t.session(id).await;
    assert_eq!(run["phase"], "working");
    assert_eq!(run["closed"], false);

    let unsent = only_place(&t, "docs").await;
    end_turn(&t, unsent, THREE).await;
    t.herdr.looks.lock().unwrap().insert(
        format!("tb-{unsent}"),
        AgentLook {
            focused: false,
            has_unsent_words: true,
        },
    );
    only_place(&t, "docs").await;
    assert_eq!(t.session(unsent).await["closed"], false);
}

#[tokio::test]
async fn s14_a_message_to_a_report_never_meets_an_ended_claude() {
    let (t, _folders) = audited();
    let id = only_place(&t, "shop").await;
    end_turn(&t, id, THREE).await;
    *t.herdr.fail_prompt_once.lock().unwrap() = Some("busy (agent_blocked)".into());
    let uri = format!("/api/sessions/{id}/send");
    let looking = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        t.app.poll().await;
    };
    let (answer, ()) = tokio::join!(t.post(&uri, json!({"text": "why number 2?"})), looking);
    assert_eq!(answer.0, StatusCode::OK);
    let ended = t
        .herdr
        .calls()
        .iter()
        .any(|call| matches!(call, Call::AgentEnd { .. }));
    assert!(!ended);
}

#[tokio::test]
async fn k6_without_the_board_an_audit_cannot_change_anything() {
    let (t, _folders) = audited();
    only_place(&t, "shop").await;
    let calls = t.herdr.calls();
    let rules = calls.iter().find_map(|call| match call {
        Call::AgentStart { args, .. } => args.last().cloned(),
        _ => None,
    });
    let rules = rules.unwrap();
    let nobody = "http://127.0.0.1:9";
    let edit = || tool("Edit", json!({"file_path": "/work/a.md"}));
    let audit = ["claude", rules.as_str()];
    let printed = hook_inside(nobody, "p1", edit(), &audit).await;
    let printed: Value = serde_json::from_str(&printed).unwrap();
    let decision = &printed["hookSpecificOutput"];
    assert_eq!(decision["permissionDecision"], "deny");
    let reading = tool("Read", json!({"file_path": "/work/a.md"}));
    assert_eq!(hook_inside(nobody, "p1", reading, &audit).await, "");
    assert_eq!(hook_inside(nobody, "p1", edit(), &["claude"]).await, "");
}
