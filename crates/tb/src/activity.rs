use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::system::ProcessRow;

const SHELL_MARK: &str = "/.claude/shell-snapshots/";
const ACTIVITY_CHARS: usize = 80;
const LABEL_CHARS: usize = 60;
const MAX_SHELLS: usize = 5;
const TOKEN_CHARS: usize = 32;
const SECRET_FLAGS: [&str; 12] = [
    "-H",
    "--header",
    "--token",
    "--password",
    "-p",
    "--key",
    "--api-key",
    "--secret",
    "-u",
    "--user",
    "--auth",
    "Bearer",
];

macro_rules! busy_worker_sql {
    () => {
        "phase NOT IN ('final', 'done') AND stopped = 0 AND error IS NULL AND state IS NOT 'gone'"
    };
}

pub const BUSY_WORKER_SQL: &str = busy_worker_sql!();

pub const WAITING_SHOWN_SQL: &str = concat!(
    "waiting_source IS NOT NULL AND NOT (waiting_source = 'notify' AND (background IS NOT NULL OR EXISTS (SELECT 1 FROM sessions AS worker WHERE worker.parent_id = sessions.id AND ",
    busy_worker_sql!(),
    "))) AND phase != 'done'"
);

pub fn background_shells(rows: &[ProcessRow], root: u32) -> Vec<(u32, String, Option<i64>)> {
    let mut children: HashMap<u32, Vec<&ProcessRow>> = HashMap::new();
    for row in rows {
        children.entry(row.ppid).or_default().push(row);
    }
    let mut seen = HashSet::new();
    let mut pending = vec![root];
    let mut shells = Vec::new();
    while let Some(pid) = pending.pop() {
        if !seen.insert(pid) {
            continue;
        }
        for child in children.get(&pid).into_iter().flatten() {
            if child.command.contains(SHELL_MARK) {
                shells.push((child.pid, shell_label(&child.command), child.elapsed_secs));
            } else {
                pending.push(child.pid);
            }
        }
    }
    shells.sort_by_key(|(pid, _, _)| *pid);
    shells.truncate(MAX_SHELLS);
    shells
}

pub fn shell_label(command: &str) -> String {
    let Some(start) = command.find("eval '") else {
        return "shell".to_string();
    };
    let rest = &command[start + "eval '".len()..];
    let inner = match rest.find("' < /dev/null") {
        Some(end) => &rest[..end],
        None => rest.rsplit_once('\'').map_or(rest, |(head, _)| head),
    };
    let mut words = inner
        .split_whitespace()
        .skip_while(|word| is_assignment(word));
    let Some(program) = words.next() else {
        return "shell".to_string();
    };
    let mut label = vec![program.rsplit('/').next().unwrap_or(program).to_string()];
    let mut hide_next = false;
    for word in words {
        let hidden =
            hide_next || word.contains(':') || word.contains('@') || looks_like_token(word);
        hide_next = SECRET_FLAGS.contains(&word);
        label.push(if hidden {
            "***".to_string()
        } else {
            mask_word(word)
        });
    }
    cut(&label.join(" "), LABEL_CHARS)
}

pub fn tool_activity(tool: &str, input: &Value) -> String {
    let field = |name: &str| input[name].as_str().filter(|text| !text.trim().is_empty());
    let file_name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    let detail = match tool {
        "Bash" => field("description").map(str::to_string),
        "Read" | "Edit" | "Write" | "MultiEdit" => field("file_path").map(file_name),
        "NotebookEdit" => field("notebook_path").map(file_name),
        "Agent" | "Task" => field("description").map(str::to_string),
        "Skill" => field("skill").map(str::to_string),
        _ => None,
    };
    let text = match detail {
        Some(detail) => format!("{tool}: {}", mask(&detail)),
        None => tool.to_string(),
    };
    cut(&text, ACTIVITY_CHARS)
}

pub fn shown_background(stored: Option<&str>, state: Option<&str>) -> Vec<Value> {
    if state == Some("working") {
        return Vec::new();
    }
    stored
        .and_then(|text| serde_json::from_str::<Vec<Value>>(text).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|shell| json!({"label": shell["label"], "since": shell["since"]}))
        .collect()
}

pub fn merge_background(
    stored: Option<&str>,
    found: &[(u32, String, Option<i64>)],
    now: i64,
) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let before: Vec<Value> = stored
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let shells: Vec<Value> = found
        .iter()
        .map(|(pid, label, elapsed)| {
            let started = now - elapsed.unwrap_or(0);
            let since = before
                .iter()
                .find(|shell| shell["pid"].as_u64() == Some(u64::from(*pid)))
                .and_then(|shell| shell["since"].as_i64())
                .map_or(started, |stored| stored.min(started));
            json!({"pid": pid, "label": label, "since": since})
        })
        .collect();
    Some(Value::from(shells).to_string())
}

pub fn state_shown(state: Option<&str>, background: Option<&str>) -> Option<String> {
    match (state, background) {
        (Some("idle" | "unknown") | None, Some(_)) => Some("working".to_string()),
        (state, _) => state.map(str::to_string),
    }
}

pub(crate) fn mask(text: &str) -> String {
    let mut hide_next = false;
    text.split(' ')
        .map(|word| {
            let hidden = hide_next || (word.contains("://") && word.contains('@'));
            hide_next = SECRET_FLAGS.contains(&word);
            if hidden {
                "***".to_string()
            } else {
                mask_word(word)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn mask_word(word: &str) -> String {
    match word.split_once('=') {
        Some((name, _)) if is_setting_name(name) => format!("{name}=***"),
        _ => word.to_string(),
    }
}

fn is_setting_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_' || first == '-')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn looks_like_token(word: &str) -> bool {
    word.chars().count() >= TOKEN_CHARS && !word.contains('/') && !word.contains('.')
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit - 1).collect();
    out.push('…');
    out
}
