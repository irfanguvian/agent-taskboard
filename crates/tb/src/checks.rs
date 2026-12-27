use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::App;
use crate::activity;
use crate::core::Outcome;
use crate::history::one_line;
use crate::shell::{
    is_shell, path_in, program_name, read_script, text_for_shell, without_flags, without_prefixes,
};
use crate::store::SessionRow;

const OTHERS_WORK_SECS: i64 = 3600;
const KEEP_EDITS_SECS: i64 = 86_400;
const SAME_EDIT_SECS: i64 = 30;
const LONGEST_RAM_WAIT_SECS: i64 = 300;
const LONGEST_COMMAND: usize = 120;
const DEEPEST_SHELL: usize = 4;
const GIT_FLAGS_WITH_VALUE: [&str; 5] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace"];
const LIVE_WORDS: [&str; 5] = ["push", "merge", "deploy", "publish", "release"];
const RUNNERS: [&str; 9] = [
    "npm", "pnpm", "yarn", "bun", "make", "just", "task", "nx", "turbo",
];
const SCRIPT_RUNNERS: [&str; 6] = ["python", "python3", "node", "ruby", "deno", "tsx"];
const LIVE_TOOLS: [&str; 34] = [
    "docker",
    "podman",
    "supabase",
    "wrangler",
    "firebase",
    "prisma",
    "helm",
    "gem",
    "twine",
    "netlify",
    "fly",
    "flyctl",
    "railway",
    "render",
    "heroku",
    "eas",
    "fastlane",
    "gcloud",
    "aws",
    "az",
    "serverless",
    "sls",
    "cdk",
    "sam",
    "amplify",
    "surge",
    "gh-pages",
    "semantic-release",
    "lerna",
    "np",
    "release-it",
    "cargo",
    "uv",
    "poetry",
];
const HEAVY_PROGRAMS: [&str; 14] = [
    "vitest",
    "jest",
    "tsc",
    "playwright",
    "cypress",
    "pytest",
    "tox",
    "xcodebuild",
    "gradle",
    "gradlew",
    "mvn",
    "webpack",
    "nextest",
    "ctest",
];
const HEAVY_WORDS: [&str; 6] = ["test", "tests", "build", "e2e", "typecheck", "check"];
pub(crate) enum Check {
    Go,
    Wait,
    Ask(String),
}

pub(crate) struct HookCall<'a> {
    pub(crate) pane: &'a str,
    pub(crate) event: &'a Value,
    pub(crate) root: Option<&'a str>,
    pub(crate) free: Option<u8>,
}

impl HookCall<'_> {
    pub(crate) fn name(&self) -> &str {
        self.event["hook_event_name"].as_str().unwrap_or("")
    }

    pub(crate) fn tool(&self) -> &str {
        self.event["tool_name"].as_str().unwrap_or("")
    }

    pub(crate) fn claude_id(&self) -> &str {
        self.event["session_id"].as_str().unwrap_or("")
    }

    pub(crate) fn is_from_helper(&self) -> bool {
        self.event["agent_id"].is_string()
    }

    pub(crate) fn is_compact(&self) -> bool {
        self.event["source"] == "compact"
    }
}

fn collect_commands(line: &str, depth: usize, found: &mut Vec<Vec<String>>) {
    for step in read_script(line).steps {
        let words = without_prefixes(&step.words);
        if words.is_empty() {
            continue;
        }
        if let Some(text) = text_for_shell(words).filter(|_| depth < DEEPEST_SHELL) {
            collect_commands(&text, depth + 1, found);
        }
        found.push(words.to_vec());
    }
}

pub(crate) fn commands_in(line: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    collect_commands(line, 0, &mut found);
    found
}

fn has_word_of(text: &str, wanted: &[&str]) -> bool {
    text.split(|letter: char| !letter.is_ascii_alphanumeric())
        .any(|part| wanted.contains(&part.to_ascii_lowercase().as_str()))
}

fn plain_words(words: &[String]) -> impl Iterator<Item = &str> {
    words
        .iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('-'))
}

pub(crate) fn git_words(words: &[String]) -> &[String] {
    without_flags(&words[1..], &GIT_FLAGS_WITH_VALUE)
}

fn gh_goes_live(words: &[String]) -> bool {
    let mut plain = plain_words(&words[1..]);
    let (what, how) = (plain.next().unwrap_or(""), plain.next().unwrap_or(""));
    match what {
        "pr" | "issue" | "release" | "repo" | "gist" | "secret" | "variable" | "label" => {
            !matches!(
                how,
                "" | "view"
                    | "list"
                    | "status"
                    | "diff"
                    | "checks"
                    | "checkout"
                    | "clone"
                    | "download"
            )
        }
        "workflow" => matches!(how, "run" | "enable" | "disable"),
        "run" => matches!(how, "rerun" | "cancel" | "delete"),
        "api" => words.iter().enumerate().any(|(place, word)| {
            let method = match word.as_str() {
                "-X" | "--method" => words.get(place + 1).map(String::as_str),
                other => other
                    .strip_prefix("--method=")
                    .or_else(|| other.strip_prefix("-X").filter(|rest| !rest.is_empty())),
            };
            method.is_some_and(|method| !method.eq_ignore_ascii_case("GET"))
                || matches!(
                    word.as_str(),
                    "-f" | "-F" | "--field" | "--raw-field" | "--input"
                )
        }),
        _ => false,
    }
}

fn command_goes_live(words: &[String]) -> bool {
    let name = program_name(&words[0]);
    let first = plain_words(&words[1..]).next().unwrap_or("");
    match name {
        "git" => {
            let git = git_words(words);
            let step = git.first().map_or("", String::as_str);
            match step {
                "push" => true,
                "merge" => !git
                    .iter()
                    .any(|word| matches!(word.as_str(), "--abort" | "--quit")),
                "subtree" => git.get(1).is_some_and(|word| word == "push"),
                _ => false,
            }
        }
        "gh" => gh_goes_live(words),
        "vercel" => !matches!(
            first,
            "ls" | "list"
                | "logs"
                | "inspect"
                | "whoami"
                | "dev"
                | "env"
                | "link"
                | "pull"
                | "build"
                | "login"
        ),
        "kubectl" => matches!(
            first,
            "apply" | "delete" | "create" | "replace" | "patch" | "scale" | "rollout" | "set"
        ),
        "terraform" | "tofu" | "pulumi" => {
            matches!(first, "apply" | "destroy" | "up" | "import")
        }
        _ if RUNNERS.contains(&name) || LIVE_TOOLS.contains(&name) => {
            plain_words(&words[1..]).any(|word| has_word_of(word, &LIVE_WORDS))
        }
        _ if is_shell(name) || SCRIPT_RUNNERS.contains(&name) => {
            let is_inline = words.iter().any(|word| word == "-c" || word == "-e");
            !is_inline && has_word_of(program_name(first), &LIVE_WORDS)
        }
        _ => words[0].contains('/') && has_word_of(name, &LIVE_WORDS),
    }
}

fn command_throws_away(words: &[String]) -> bool {
    if program_name(&words[0]) != "git" {
        return false;
    }
    let git = git_words(words);
    let Some((step, rest)) = git.split_first() else {
        return false;
    };
    let has = |wanted: &[&str]| rest.iter().any(|word| wanted.contains(&word.as_str()));
    match step.as_str() {
        "reset" => has(&["--hard", "--merge"]),
        "checkout" => has(&["--", ".", "-f", "--force"]),
        "switch" => has(&["-f", "--force", "--discard-changes"]),
        "restore" => !has(&["--staged", "-S"]) || has(&["--worktree", "-W"]),
        "clean" => rest.iter().any(|word| {
            word == "--force"
                || (word.starts_with('-') && !word.starts_with("--") && word.contains('f'))
        }),
        "stash" => !matches!(
            rest.first().map(String::as_str),
            Some("list" | "show" | "pop" | "apply" | "branch" | "create")
        ),
        "worktree" => has(&["remove"]) && has(&["-f", "--force"]),
        _ => false,
    }
}

fn command_is_heavy(words: &[String]) -> bool {
    let name = program_name(&words[0]);
    let plain: Vec<&str> = plain_words(&words[1..]).collect();
    let first = plain.first().copied().unwrap_or("");
    match name {
        "cargo" => matches!(
            first,
            "test" | "build" | "clippy" | "run" | "bench" | "check" | "nextest" | "doc" | "install"
        ),
        "go" | "swift" | "flutter" | "dotnet" => matches!(first, "test" | "build" | "run"),
        "docker" | "podman" => plain
            .iter()
            .any(|word| matches!(*word, "build" | "buildx" | "up")),
        "next" | "vite" | "astro" | "nuxt" => first == "build",
        _ if RUNNERS.contains(&name) => plain
            .iter()
            .any(|word| has_word_of(word, &HEAVY_WORDS) || HEAVY_PROGRAMS.contains(word)),
        _ => HEAVY_PROGRAMS.contains(&name),
    }
}

pub(crate) fn command_text<'a>(tool: &str, input: &'a Value) -> Option<&'a str> {
    (tool == "Bash")
        .then(|| input["command"].as_str())
        .flatten()
}

pub(crate) fn goes_live(tool: &str, input: &Value) -> bool {
    if tool.starts_with("mcp__") {
        return has_word_of(tool, &LIVE_WORDS);
    }
    command_text(tool, input).is_some_and(|text| {
        commands_in(text)
            .iter()
            .any(|words| command_goes_live(words))
    })
}

pub(crate) fn throws_work_away(tool: &str, input: &Value) -> bool {
    command_text(tool, input).is_some_and(|text| {
        commands_in(text)
            .iter()
            .any(|words| command_throws_away(words))
    })
}

pub(crate) fn needs_much_ram(tool: &str, input: &Value) -> bool {
    command_text(tool, input).is_some_and(|text| {
        commands_in(text)
            .iter()
            .any(|words| command_is_heavy(words))
    })
}

pub(crate) fn is_file_change(tool: &str) -> bool {
    matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
}

pub(crate) fn edited_file(input: &Value) -> Option<&str> {
    ["file_path", "notebook_path"]
        .iter()
        .find_map(|name| input[*name].as_str())
}

fn folder_after(folder: Option<PathBuf>, word: &str, home: &Path) -> Option<PathBuf> {
    let folder = folder.unwrap_or_default();
    path_in(&folder, word, home).filter(|path| word != "-" && path.is_absolute())
}

pub(crate) fn work_folder(tool: &str, input: &Value, cwd: &Path, home: &Path) -> Option<PathBuf> {
    if is_file_change(tool) {
        let file = cwd.join(edited_file(input)?);
        return file.parent().map(Path::to_path_buf);
    }
    let mut folder = Some(cwd.to_path_buf());
    for words in commands_in(command_text(tool, input)?) {
        if matches!(words[0].as_str(), "cd" | "pushd") {
            let word = without_flags(&words[1..], &[]).first();
            folder = folder_after(folder, word.map_or("~", String::as_str), home);
        } else if command_throws_away(&words) {
            let flags = &words[1..words.len() - git_words(&words).len()];
            for pair in flags.windows(2).filter(|pair| pair[0] == "-C") {
                folder = folder_after(folder, &pair[1], home);
            }
            break;
        }
    }
    folder
}

fn command_shown(tool: &str, input: &Value) -> String {
    let text = command_text(tool, input).unwrap_or(tool);
    let line = activity::mask(&one_line(text));
    if line.chars().count() <= LONGEST_COMMAND {
        return line;
    }
    let kept: String = line.chars().take(LONGEST_COMMAND - 1).collect();
    format!("{kept}…")
}

impl App {
    pub(crate) fn note_file_change(&self, connection: &Connection, call: &HookCall) -> Outcome<()> {
        let Some(root) = call.root else { return Ok(()) };
        if call.name() != "PreToolUse"
            || !is_file_change(call.tool())
            || call.claude_id().is_empty()
        {
            return Ok(());
        }
        connection.execute(
            "DELETE FROM file_edits WHERE at < ?1",
            params![self.now() - KEEP_EDITS_SECS],
        )?;
        connection.execute(
            "INSERT INTO file_edits (root, claude_id, at) VALUES (?1, ?2, ?3) ON CONFLICT(root, claude_id) DO UPDATE SET at = excluded.at WHERE excluded.at >= at + ?4",
            params![root, call.claude_id(), self.now(), SAME_EDIT_SECS],
        )?;
        Ok(())
    }

    fn others_work_in_folder(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<bool> {
        let cwd = Path::new(call.event["cwd"].as_str().unwrap_or(&row.repo));
        let home = &self.inner.config.home_dir;
        let folder = work_folder(call.tool(), &call.event["tool_input"], cwd, home);
        Ok(connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM file_edits WHERE (root = ?1 OR ?5) AND at >= ?2 AND claude_id != ?3 AND claude_id NOT IN (SELECT claude_id FROM claude_ids WHERE session_id = ?4))",
            params![
                call.root,
                self.now() - OTHERS_WORK_SECS,
                call.claude_id(),
                row.id,
                folder.is_none()
            ],
            |found| found.get(0),
        )?)
    }

    fn check_ram_for_tool(&self, call: &HookCall) -> Check {
        let Some(free) = call.free else {
            return Check::Go;
        };
        let now = self.now();
        let tool_use = call.event["tool_use_id"].as_str().unwrap_or("");
        let key = format!("{} {tool_use}", call.pane);
        let Ok(mut waits) = self.inner.tool_waits.lock() else {
            return Check::Go;
        };
        waits.retain(|_, since| now - *since <= 2 * LONGEST_RAM_WAIT_SECS);
        if free >= self.inner.config.min_free_percent {
            waits.remove(&key);
            return Check::Go;
        }
        let since = *waits.entry(key.clone()).or_insert(now);
        if now - since < LONGEST_RAM_WAIT_SECS {
            return Check::Wait;
        }
        waits.remove(&key);
        let command = command_shown(call.tool(), &call.event["tool_input"]);
        Check::Ask(format!(
            "RAM is still low after 5 minutes ({free}% free). Run it anyway: {command}"
        ))
    }

    pub(crate) fn check_tool(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<Check> {
        let (tool, input) = (call.tool(), &call.event["tool_input"]);
        if row.by_itself && goes_live(tool, input) {
            return Ok(Check::Ask(format!(
                "This run started by itself, so it asks before it runs: {}",
                command_shown(tool, input)
            )));
        }
        if throws_work_away(tool, input) && self.others_work_in_folder(connection, row, call)? {
            return Ok(Check::Ask(format!(
                "Another session changed files in this folder in the last hour, and this throws work away: {}",
                command_shown(tool, input)
            )));
        }
        Ok(self.check_ram_for_tool(call))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::work_folder;

    #[test]
    fn k2_the_folder_of_a_command_is_found() {
        for (line, folder) in [
            ("git reset --hard", Some("/work/a")),
            ("cd ~/shop && git reset --hard", Some("/home/me/shop")),
            ("cd $HOME/shop && git stash", Some("/home/me/shop")),
            ("cd \"${HOME}/shop\" && git stash", Some("/home/me/shop")),
            ("cd ../b && git clean -fd", Some("/work/b")),
            ("git -C ~/shop checkout .", Some("/home/me/shop")),
            ("cd \"$DIR\" && git reset --hard", None),
            ("git -C \"$DIR\" reset --hard", None),
        ] {
            let input = json!({"command": line});
            let found = work_folder("Bash", &input, Path::new("/work/a"), Path::new("/home/me"));
            assert_eq!(found.as_deref(), folder.map(Path::new), "{line}");
        }
    }
}
