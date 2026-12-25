use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;

const PASTE_MARK: &str = "[Pasted text #";
const BOARD_WORDS: &str = "firstmate skill";
const CLAUDE_COMMANDS: [&str; 23] = [
    "/btw",
    "/clear",
    "/compact",
    "/config",
    "/context",
    "/effort",
    "/exit",
    "/fast",
    "/login",
    "/logout",
    "/mcp",
    "/model",
    "/permissions",
    "/plugin",
    "/plugins",
    "/rate-limit-options",
    "/reload-plugins",
    "/reload-skills",
    "/resume",
    "/status",
    "/stickers",
    "/tui",
    "/usage",
];

#[derive(Deserialize)]
struct Paste {
    #[serde(rename = "type")]
    kind: Option<String>,
    content: Option<String>,
    #[serde(rename = "contentHash")]
    hash: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    display: String,
    timestamp: i64,
    project: String,
    #[serde(rename = "sessionId")]
    session: String,
    #[serde(default, rename = "pastedContents")]
    pastes: Option<BTreeMap<String, Paste>>,
}

#[derive(Default)]
pub(crate) struct FolderUse {
    pub(crate) last_used_at: i64,
    pub(crate) prompts: i64,
}

pub(crate) struct FirstPrompt {
    pub(crate) at: i64,
    pub(crate) folder: String,
    pub(crate) text: String,
}

#[derive(Default)]
pub(crate) struct History {
    pub(crate) folders: HashMap<String, FolderUse>,
    pub(crate) first_prompts: Vec<FirstPrompt>,
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn without_paste_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(PASTE_MARK) {
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = rest[start..].split_once(']').map_or("", |(_, after)| after);
    }
    out + rest
}

fn pasted_text(paste: Paste, cache: &Path) -> Option<String> {
    if paste.kind.as_deref() != Some("text") {
        return None;
    }
    if paste.content.is_some() {
        return paste.content;
    }
    let hash = paste.hash?;
    if hash.is_empty() || !hash.chars().all(|letter| letter.is_ascii_alphanumeric()) {
        return None;
    }
    std::fs::read_to_string(cache.join(format!("{hash}.txt"))).ok()
}

fn is_claude_command(text: &str) -> bool {
    text.split_whitespace()
        .next()
        .is_some_and(|word| CLAUDE_COMMANDS.contains(&word))
}

fn prompt_text(display: &str, pastes: Option<BTreeMap<String, Paste>>, cache: &Path) -> String {
    let pasted: Vec<String> = pastes
        .into_iter()
        .flatten()
        .filter_map(|(_, paste)| pasted_text(paste, cache))
        .collect();
    if pasted.is_empty() {
        return one_line(display);
    }
    one_line(&format!(
        "{} {}",
        without_paste_marks(display),
        pasted.join(" ")
    ))
}

pub(crate) fn read_history(file: &Path, since: i64) -> History {
    let mut history = History::default();
    let Ok(opened) = std::fs::File::open(file) else {
        return history;
    };
    let cache = file.with_file_name("paste-cache");
    let mut reader = BufReader::new(opened);
    let mut started = HashSet::new();
    let mut bytes = Vec::new();
    while matches!(reader.read_until(b'\n', &mut bytes), Ok(count) if count > 0) {
        let parsed = serde_json::from_slice::<Line>(&bytes);
        bytes.clear();
        let Ok(line) = parsed else { continue };
        let at = line.timestamp.div_euclid(1000);
        let folder = history.folders.entry(line.project.clone()).or_default();
        folder.last_used_at = folder.last_used_at.max(at);
        folder.prompts += i64::from(at >= since);
        if line.display.trim().is_empty()
            || is_claude_command(&line.display)
            || started.contains(&line.session)
        {
            continue;
        }
        let is_recent = at >= since;
        let text = if is_recent {
            prompt_text(&line.display, line.pastes, &cache)
        } else {
            line.display
        };
        if text.contains(BOARD_WORDS) {
            continue;
        }
        started.insert(line.session);
        if is_recent {
            history.first_prompts.push(FirstPrompt {
                at,
                folder: line.project,
                text,
            });
        }
    }
    history.first_prompts.sort_by_key(|prompt| prompt.at);
    history
}
