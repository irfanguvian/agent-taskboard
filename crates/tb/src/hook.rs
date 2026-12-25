use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::audit::FIRST_RULE_OF_AN_AUDIT;
use crate::checks;
use crate::cli::{base_url, pane_from_env, post_json};
use crate::reads;
use crate::shell::program_name;
use crate::system::{ProcessRow, ProcessTable, PsTable};

const MOST_INPUT_BYTES: u64 = 1 << 20;
const BOARD_WAIT: Duration = Duration::from_millis(600);
const BOARD_WAIT_FOR_A_CHECK: Duration = Duration::from_secs(5);
const LONGEST_WAIT: Duration = Duration::from_secs(320);
const LONGEST_STEP_MS: u64 = 30_000;
const GIT_WAIT: Duration = Duration::from_secs(2);
const GIT_LOOK_EVERY: Duration = Duration::from_millis(20);
const EVENTS_OF_A_TURN: [&str; 5] = [
    "SessionStart",
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
    "Notification",
];
const AUDIT_WITHOUT_BOARD: &str = "The taskboard does not answer, and without it this audit may not change anything. Try again in a minute, or name the change in your last message.";

fn commands_above(rows: &[ProcessRow], pid: u32) -> Vec<&str> {
    let mut commands = Vec::new();
    let mut place = pid;
    while let Some(row) = rows.iter().find(|row| row.pid == place) {
        let program = row.command.split_whitespace().next().unwrap_or_default();
        if program_name(program) == "herdr" || commands.len() > rows.len() {
            break;
        }
        commands.push(row.command.as_str());
        place = row.ppid;
    }
    commands
}

fn is_inner_claude(rows: &[ProcessRow], pid: u32) -> bool {
    let is_claude = |command: &&str| {
        let program = command.split_whitespace().next().unwrap_or_default();
        program_name(program) == "claude"
    };
    let claudes = commands_above(rows, pid).into_iter().filter(is_claude);
    claudes.count() > 1
}

fn is_audit_run(rows: &[ProcessRow], pid: u32) -> bool {
    commands_above(rows, pid)
        .iter()
        .any(|command| command.contains(FIRST_RULE_OF_AN_AUDIT))
}

fn processes() -> Vec<ProcessRow> {
    PsTable.rows().unwrap_or_default()
}

fn git_root(folder: &Path) -> Option<PathBuf> {
    let root = folder.ancestors().find(|step| step.join(".git").exists())?;
    Some(std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
}

fn root_of(event: &Value) -> Option<PathBuf> {
    let (tool, input) = (event["tool_name"].as_str()?, &event["tool_input"]);
    if !checks::is_file_change(tool) && !checks::throws_work_away(tool, input) {
        return None;
    }
    let cwd = Path::new(event["cwd"].as_str().unwrap_or("."));
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    git_root(&checks::work_folder(tool, input, cwd, &home)?)
}

fn is_checked(event: &Value) -> bool {
    let (tool, input) = (
        event["tool_name"].as_str().unwrap_or(""),
        &event["tool_input"],
    );
    event["hook_event_name"] == "PreToolUse" && !reads::only_reads(tool, input)
}

fn git_words(folder: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut output = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = output.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + GIT_WAIT;
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => return reader.join().ok(),
            Some(_) => return None,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(GIT_LOOK_EVERY),
        }
    }
}

fn has_code_to_push(folder: &str) -> bool {
    let has_changes =
        git_words(folder, &["status", "--porcelain"]).is_some_and(|text| !text.trim().is_empty());
    has_changes
        || git_words(folder, &["rev-list", "--count", "@{upstream}..HEAD"])
            .is_some_and(|count| count.trim() != "0")
}

fn ask_the_board(event: &Value, body: &Value) -> Option<Value> {
    let board_wait = if is_checked(event) {
        BOARD_WAIT_FOR_A_CHECK
    } else {
        BOARD_WAIT
    };
    let deadline = Instant::now() + LONGEST_WAIT;
    loop {
        let (status, text) = post_json(&base_url(), "/api/hook", body, board_wait).ok()?;
        if status != 200 {
            return None;
        }
        let reply: Value = serde_json::from_str(&text).ok()?;
        let Some(wait_ms) = reply["wait_ms"].as_u64() else {
            return Some(reply);
        };
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(wait_ms.min(LONGEST_STEP_MS)));
    }
}

pub fn hook() -> i32 {
    let Some(pane) = pane_from_env() else {
        return 0;
    };
    let mut input = String::new();
    if std::io::stdin()
        .take(MOST_INPUT_BYTES)
        .read_to_string(&mut input)
        .is_err()
    {
        return 0;
    }
    let Ok(event) = serde_json::from_str::<Value>(&input) else {
        return 0;
    };
    let name = event["hook_event_name"].as_str().unwrap_or_default();
    if EVENTS_OF_A_TURN.contains(&name) && is_inner_claude(&processes(), std::process::id()) {
        return 0;
    }
    let body = json!({"pane": pane, "event": event, "root": root_of(&event)});
    let refuse_without_board = || {
        let is_audit = is_checked(&event) && is_audit_run(&processes(), std::process::id());
        is_audit.then(|| json!({"refuse": AUDIT_WITHOUT_BOARD}))
    };
    let Some(reply) = ask_the_board(&event, &body).or_else(refuse_without_board) else {
        return 0;
    };
    let decision = [("refuse", "deny"), ("ask", "ask")]
        .iter()
        .find_map(|(name, decision)| Some((*decision, reply[*name].as_str()?)));
    if let Some((decision, reason)) = decision {
        println!(
            "{}",
            json!({"hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": decision,
                "permissionDecisionReason": reason,
            }})
        );
    }
    if reply["look"] == "code"
        && let Some(folder) = event["cwd"].as_str()
    {
        let body = json!({"pane": pane, "changes": has_code_to_push(folder)});
        let _ = post_json(&base_url(), "/api/code", &body, BOARD_WAIT);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::{is_audit_run, is_inner_claude};
    use crate::system::ProcessRow;

    fn rows(commands: &[&str]) -> Vec<ProcessRow> {
        commands
            .iter()
            .enumerate()
            .map(|(place, command)| ProcessRow {
                pid: place as u32 + 1,
                ppid: place as u32,
                rss_kb: 0,
                elapsed_secs: None,
                command: command.to_string(),
            })
            .collect()
    }

    #[test]
    fn s11_a_claude_inside_the_claude_of_the_window_is_known() {
        let window = [
            "launchd",
            "claude",
            "zsh",
            "herdr server",
            "-zsh",
            "claude --model a",
        ];
        let hook = ["sh -c tb hook", "tb hook"];
        let own = [&window[..], &hook].concat();
        assert!(!is_inner_claude(&rows(&own), own.len() as u32));
        let inner = ["/bin/zsh -c x", "/usr/local/bin/claude -p hello"];
        let nested = [&window[..], &inner, &hook].concat();
        assert!(is_inner_claude(&rows(&nested), nested.len() as u32));
        assert!(!is_inner_claude(&[], 5));
    }

    #[test]
    fn k6_the_claude_of_an_audit_is_known_by_its_rules() {
        let rules = crate::audit::rules_text(false);
        let audit = format!("claude --model a --append-system-prompt {rules}");
        let chain = ["-zsh", &audit, "tb hook"];
        assert!(is_audit_run(&rows(&chain), 3));
        assert!(!is_audit_run(
            &rows(&["-zsh", "claude --model a", "tb hook"]),
            3
        ));
    }
}
