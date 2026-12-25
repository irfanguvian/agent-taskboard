use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::system::{ProcessRow, ProcessTable, PsTable};

#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub workspace_id: String,
    pub pane_id: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StartOutcome {
    Ready,
    NeedsTrust,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PromptOutcome {
    Working,
    Stalled,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AgentState {
    Idle,
    Working,
    Blocked,
    Done,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentInfo {
    pub name: String,
    pub pane_id: String,
    pub state: AgentState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HerdrPane {
    pub pane_id: String,
    pub cwd: String,
    pub title: String,
    pub state: AgentState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AgentLook {
    pub focused: bool,
    pub has_unsent_words: bool,
}

pub fn session_pane(session: &str, pane: &str) -> String {
    format!("{session}/{pane}")
}

pub fn herdr_pane(session: &str, pane: &str) -> String {
    pane.strip_prefix(&format!("{session}/"))
        .unwrap_or(pane)
        .to_string()
}

pub trait Herdr: Send + Sync {
    fn worktree_create(&self, repo: &Path, branch: &str, label: &str) -> anyhow::Result<Worktree>;
    fn workspace_create(&self, cwd: &Path, label: &str) -> anyhow::Result<Worktree>;
    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String>;
    fn agent_start(
        &self,
        name: &str,
        pane_id: &str,
        claude_args: &[String],
    ) -> anyhow::Result<StartOutcome>;
    fn send_keys(&self, pane_id: &str, keys: &[String]) -> anyhow::Result<()>;
    fn agent_wait_idle(&self, name: &str) -> anyhow::Result<()>;
    fn agent_prompt(&self, name: &str, text: &str) -> anyhow::Result<()>;
    fn agent_prompt_until_working(&self, name: &str, text: &str) -> anyhow::Result<PromptOutcome> {
        self.agent_prompt(name, text)?;
        Ok(PromptOutcome::Working)
    }
    fn agent_wait_working(&self, _name: &str) -> anyhow::Result<bool> {
        Ok(true)
    }
    fn agent_focus(&self, _name: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn show(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn workspace_focus(&self, _workspace_id: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn agent_look(&self, _name: &str) -> anyhow::Result<AgentLook> {
        Ok(AgentLook::default())
    }
    fn agent_end(&self, _pane_id: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn pane_run(&self, _pane_id: &str, _command: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn has_pane(&self, _pane_id: &str) -> bool {
        true
    }
    fn has_waiting_line(&self, _pane_id: &str) -> bool {
        false
    }
    fn is_pane_focused(&self, _pane_id: &str) -> bool {
        false
    }
    fn attach_pane_command(&self, _pane_id: &str) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>>;
    fn attach_command(&self, name: &str) -> Vec<String>;
    fn workspace_close(&self, workspace_id: &str) -> anyhow::Result<()>;
    fn workspace_rename(&self, _workspace_id: &str, _label: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn workspace_pane_count(&self, _workspace_id: &str) -> anyhow::Result<usize> {
        Ok(1)
    }
    fn shares_workspace(&self, workspace_id: &str) -> bool {
        self.workspace_pane_count(workspace_id)
            .map_or(true, |count| count > 1)
    }
    fn pane_rename(&self, _pane_id: &str, _label: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn pane_close(&self, _pane_id: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn agent_rename(&self, _pane_id: &str, _name: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn shell_pid(&self, pane_id: &str) -> anyhow::Result<u32>;
    fn pane_list(&self) -> anyhow::Result<Vec<HerdrPane>>;
    fn pane_terminals(&self) -> anyhow::Result<HashMap<String, String>> {
        Ok(HashMap::new())
    }
}

pub struct CliHerdr {
    program: String,
    session: Option<String>,
    agent_list_kept: Mutex<Option<(Instant, Value)>>,
    shell_pids_kept: Mutex<HashMap<String, (Instant, u32)>>,
    opener: String,
    open_after: Duration,
    opened_at: Mutex<Option<Instant>>,
}

const OPEN_AFTER: Duration = Duration::from_secs(10);
const OPEN_WAIT: Duration = Duration::from_secs(20);
const OPEN_AGAIN_AFTER: Duration = Duration::from_secs(60);
const SERVER_CHECK_EVERY: Duration = Duration::from_millis(250);
const SERVER_WAIT_TRIES: u32 = 50;
const AGENT_LIST_KEEP: Duration = Duration::from_secs(1);
const SHELL_PID_KEEP: Duration = Duration::from_secs(60);
const PROMPT_WORKING_TIMEOUT_MS: u32 = 15000;
const END_WAIT: Duration = Duration::from_secs(8);
const END_CHECK_EVERY: Duration = Duration::from_millis(200);
const PROMPT_MARK: char = '❯';
const LINE_MARK: char = '─';
const DIM_TEXT: &str = "\x1b[2m";

impl CliHerdr {
    pub fn new() -> CliHerdr {
        CliHerdr {
            program: std::env::var("TB_HERDR").unwrap_or_else(|_| "herdr".to_string()),
            session: None,
            agent_list_kept: Mutex::new(None),
            shell_pids_kept: Mutex::new(HashMap::new()),
            opener: "/usr/bin/open".to_string(),
            open_after: OPEN_AFTER,
            opened_at: Mutex::new(None),
        }
    }

    pub fn with_session(session: &str) -> CliHerdr {
        CliHerdr {
            session: Some(session.to_string()),
            ..CliHerdr::new()
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        if let Some(session) = &self.session {
            command.args(["--session", session]);
        }
        command
    }

    fn outside_pane(&self, pane: &str) -> String {
        match &self.session {
            Some(session) => session_pane(session, pane),
            None => pane.to_string(),
        }
    }

    fn inside_pane(&self, pane: &str) -> String {
        match &self.session {
            Some(session) => herdr_pane(session, pane),
            None => pane.to_string(),
        }
    }

    fn server_running(&self) -> bool {
        self.command()
            .args(["status", "server"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).contains("status: running"))
            .unwrap_or(false)
    }

    fn ensure_server(&self) -> anyhow::Result<()> {
        if self.session.is_none() || self.server_running() {
            return Ok(());
        }
        self.command()
            .arg("server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        for _ in 0..SERVER_WAIT_TRIES {
            if self.server_running() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        anyhow::bail!("herdr server for session did not start")
    }

    fn program_path(&self) -> PathBuf {
        let program = PathBuf::from(&self.program);
        if program.components().count() > 1 {
            return program;
        }
        std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|folder| folder.join(&program))
                    .find(|candidate| candidate.is_file())
            })
            .unwrap_or(program)
    }

    fn server_running_within(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if self.server_running() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(SERVER_CHECK_EVERY);
        }
    }

    fn open_in_terminal(&self) -> bool {
        let Ok(mut opened_at) = self.opened_at.lock() else {
            return false;
        };
        if opened_at.is_some_and(|at| at.elapsed() < OPEN_AGAIN_AFTER) {
            return self.server_running();
        }
        if self.server_running_within(self.open_after) {
            return true;
        }
        *opened_at = Some(Instant::now());
        eprintln!("tb: herdr is not running, opening it in Terminal");
        let opened = Command::new(&self.opener)
            .args(["-g", "-a", "Terminal"])
            .arg(self.program_path())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        let running = opened && self.server_running_within(OPEN_WAIT);
        if !running {
            eprintln!("tb: herdr did not open in Terminal");
        }
        running
    }

    fn open(&self, args: &[&str]) -> anyhow::Result<()> {
        let status = Command::new(&self.opener).args(args).status()?;
        anyhow::ensure!(status.success(), "the herdr window did not open");
        Ok(())
    }

    fn run(&self, args: &[&str]) -> anyhow::Result<Value> {
        match self.run_once(args) {
            Err(error)
                if self.session.is_none()
                    && error.to_string().contains("(server_not_running)")
                    && self.open_in_terminal() =>
            {
                self.run_once(args)
            }
            reply => reply,
        }
    }

    fn run_once(&self, args: &[&str]) -> anyhow::Result<Value> {
        let output = self.command().args(args).output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(message) = herdr_error(&stdout, &stderr) {
            anyhow::bail!(
                "herdr {} {}: {message}",
                args.first().unwrap_or(&""),
                args.get(1).unwrap_or(&"")
            );
        }
        let parsed = last_json(&stdout);
        if !output.status.success() {
            anyhow::bail!(
                "herdr {} {} failed: {}",
                args.first().unwrap_or(&""),
                args.get(1).unwrap_or(&""),
                stderr.trim()
            );
        }
        Ok(parsed.unwrap_or(Value::Null))
    }

    fn agent_list_reply(&self) -> anyhow::Result<Value> {
        let mut kept = self
            .agent_list_kept
            .lock()
            .map_err(|_| anyhow::anyhow!("herdr agent list lock poisoned"))?;
        if let Some((at, reply)) = kept.as_ref()
            && at.elapsed() < AGENT_LIST_KEEP
        {
            return Ok(reply.clone());
        }
        let reply = self.run(&["agent", "list"])?;
        *kept = Some((Instant::now(), reply.clone()));
        Ok(reply)
    }

    fn forget_agent_list(&self) {
        if let Ok(mut kept) = self.agent_list_kept.lock() {
            *kept = None;
        }
    }

    fn agent_row(&self, name: &str) -> anyhow::Result<Option<Value>> {
        let name = self.inside_pane(name);
        let reply = self.agent_list_reply()?;
        Ok(reply["result"]["agents"].as_array().and_then(|agents| {
            agents
                .iter()
                .find(|agent| agent["name"] == name.as_str() || agent["pane_id"] == name.as_str())
                .cloned()
        }))
    }

    fn visible_screen(&self, name: &str) -> anyhow::Result<String> {
        let name = self.inside_pane(name);
        let output = self
            .command()
            .args([
                "agent", "read", &name, "--source", "visible", "--format", "ansi",
            ])
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        if let Some(message) = herdr_error(&stdout, &String::from_utf8_lossy(&output.stderr)) {
            anyhow::bail!("herdr agent read: {message}");
        }
        Ok(stdout)
    }

    fn claude_pid(&self, pane_id: &str) -> anyhow::Result<Option<libc::pid_t>> {
        let pane_id = self.inside_pane(pane_id);
        let reply = self.run(&["pane", "process-info", "--pane", &pane_id])?;
        Ok(reply["result"]["process_info"]["foreground_processes"]
            .as_array()
            .and_then(|processes| processes.iter().find(|process| process["name"] == "claude"))
            .and_then(|process| process["pid"].as_i64())
            .and_then(|pid| libc::pid_t::try_from(pid).ok())
            .filter(|pid| *pid > 1))
    }

    fn forget_shell_pid_of_pane(&self, pane_id: &str) {
        if let Ok(mut kept) = self.shell_pids_kept.lock() {
            kept.remove(pane_id);
        }
    }

    fn forget_shell_pids_of_workspace(&self, workspace_id: &str) {
        let pane_prefix = format!("{workspace_id}:");
        if let Ok(mut kept) = self.shell_pids_kept.lock() {
            kept.retain(|pane_id, _| !self.inside_pane(pane_id).starts_with(&pane_prefix));
        }
    }
}

impl Default for CliHerdr {
    fn default() -> Self {
        CliHerdr::new()
    }
}

fn without_colors(line: &str) -> String {
    let mut text = String::new();
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        if letter != '\x1b' {
            text.push(letter);
            continue;
        }
        if letters.next() == Some('[') {
            for inside in letters.by_ref() {
                if inside.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    text
}

pub fn has_unsent_words(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let is_border = |line: &str| {
        let text = without_colors(line);
        let text = text.trim();
        !text.is_empty()
            && text.chars().filter(|letter| *letter == LINE_MARK).count() * 2 > text.chars().count()
    };
    let Some(place) = (1..lines.len()).rev().find(|place| {
        without_colors(lines[*place])
            .trim_start()
            .starts_with(PROMPT_MARK)
            && is_border(lines[place - 1])
    }) else {
        return true;
    };
    let is_one_line = lines.get(place + 1).is_some_and(|line| is_border(line));
    let Some((_, typed)) = lines[place].split_once(PROMPT_MARK) else {
        return true;
    };
    let is_only_a_hint = typed.contains(DIM_TEXT)
        && typed
            .split_once(DIM_TEXT)
            .is_some_and(|(before, _)| is_blank(&without_colors(before)));
    !is_one_line || !(is_only_a_hint || is_blank(&without_colors(typed)))
}

fn is_blank(text: &str) -> bool {
    text.chars()
        .all(|letter| letter.is_whitespace() || letter == '\u{a0}')
}

fn is_herdr(command: &str) -> bool {
    let program = command.split_whitespace().next().unwrap_or_default();
    program.rsplit('/').next() == Some("herdr")
}

fn app_folder(command: &str) -> Option<&str> {
    let end = command.find(".app/Contents/MacOS/")?;
    Some(&command[..end + ".app".len()])
}

fn app_that_shows_herdr(rows: &[ProcessRow]) -> Option<String> {
    let by_pid: HashMap<u32, &ProcessRow> = rows.iter().map(|row| (row.pid, row)).collect();
    rows.iter()
        .filter(|row| is_herdr(&row.command))
        .find_map(|row| {
            std::iter::successors(by_pid.get(&row.ppid), |parent| by_pid.get(&parent.ppid))
                .take(rows.len())
                .find_map(|parent| app_folder(&parent.command))
        })
        .map(str::to_string)
}

fn last_json(text: &str) -> Option<Value> {
    text.lines()
        .rev()
        .find_map(|line| serde_json::from_str(line.trim()).ok())
}

pub fn herdr_error(stdout: &str, stderr: &str) -> Option<String> {
    [stdout, stderr].into_iter().find_map(|text| {
        let error = last_json(text)?.get("error")?.clone();
        let code = error["code"].as_str().unwrap_or("error").to_string();
        let message = error["message"].as_str().unwrap_or("").to_string();
        Some(format!("{message} ({code})"))
    })
}

pub fn parse_state(text: &str) -> AgentState {
    match text {
        "idle" => AgentState::Idle,
        "working" => AgentState::Working,
        "blocked" => AgentState::Blocked,
        "done" => AgentState::Done,
        _ => AgentState::Unknown,
    }
}

pub fn parse_agent_list(value: &Value) -> Vec<AgentInfo> {
    value["result"]["agents"]
        .as_array()
        .map(|agents| {
            agents
                .iter()
                .filter_map(|agent| {
                    let pane_id = agent["pane_id"].as_str()?.to_string();
                    let name = agent["name"]
                        .as_str()
                        .or_else(|| agent["agent_name"].as_str())
                        .unwrap_or(&pane_id)
                        .to_string();
                    let state = parse_state(agent["agent_status"].as_str().unwrap_or(""));
                    Some(AgentInfo {
                        name,
                        pane_id,
                        state,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_pane_list(value: &Value) -> Vec<HerdrPane> {
    value["result"]["agents"]
        .as_array()
        .map(|agents| {
            agents
                .iter()
                .filter_map(|agent| {
                    Some(HerdrPane {
                        pane_id: agent["pane_id"].as_str()?.to_string(),
                        cwd: agent["cwd"].as_str().unwrap_or("").to_string(),
                        title: agent["terminal_title_stripped"]
                            .as_str()
                            .unwrap_or("")
                            .to_string(),
                        state: parse_state(agent["agent_status"].as_str().unwrap_or("")),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_worktree(value: &Value) -> anyhow::Result<Worktree> {
    let result = &value["result"];
    let pane_id = result["root_pane"]["pane_id"].as_str();
    let workspace_id = result["workspace"]["workspace_id"]
        .as_str()
        .or_else(|| result["root_pane"]["workspace_id"].as_str());
    let path = result["worktree"]["path"]
        .as_str()
        .or_else(|| result["workspace"]["worktree"]["checkout_path"].as_str());
    match (pane_id, workspace_id, path) {
        (Some(pane_id), Some(workspace_id), Some(path)) => Ok(Worktree {
            workspace_id: workspace_id.to_string(),
            pane_id: pane_id.to_string(),
            path: PathBuf::from(path),
        }),
        _ => anyhow::bail!("herdr worktree create: unexpected reply"),
    }
}

impl Herdr for CliHerdr {
    fn workspace_create(&self, cwd: &Path, label: &str) -> anyhow::Result<Worktree> {
        self.ensure_server()?;
        let cwd_text = cwd.to_string_lossy();
        let value = self.run(&[
            "workspace",
            "create",
            "--cwd",
            &cwd_text,
            "--label",
            label,
            "--no-focus",
        ])?;
        let result = &value["result"];
        match (
            result["root_pane"]["pane_id"].as_str(),
            result["workspace"]["workspace_id"].as_str(),
        ) {
            (Some(pane_id), Some(workspace_id)) => {
                let pane_id = self.outside_pane(pane_id);
                self.forget_shell_pid_of_pane(&pane_id);
                Ok(Worktree {
                    workspace_id: workspace_id.to_string(),
                    pane_id,
                    path: cwd.to_path_buf(),
                })
            }
            _ => anyhow::bail!("herdr workspace create: unexpected reply"),
        }
    }

    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String> {
        let output = self
            .command()
            .args([
                "agent",
                "read",
                name,
                "--source",
                "recent",
                "--lines",
                &lines.to_string(),
            ])
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        if let Some(message) = herdr_error(&stdout, &String::from_utf8_lossy(&output.stderr)) {
            anyhow::bail!("herdr agent read: {message}");
        }
        Ok(stdout)
    }

    fn worktree_create(&self, repo: &Path, branch: &str, label: &str) -> anyhow::Result<Worktree> {
        let repo = repo.to_string_lossy();
        let value = self.run(&[
            "worktree",
            "create",
            "--cwd",
            &repo,
            "--branch",
            branch,
            "--label",
            label,
            "--no-focus",
            "--trust-repository",
        ])?;
        let mut worktree = parse_worktree(&value)?;
        worktree.pane_id = self.outside_pane(&worktree.pane_id);
        self.forget_shell_pid_of_pane(&worktree.pane_id);
        Ok(worktree)
    }

    fn agent_start(
        &self,
        name: &str,
        pane_id: &str,
        claude_args: &[String],
    ) -> anyhow::Result<StartOutcome> {
        let pane_id = self.inside_pane(pane_id);
        let mut args = vec![
            "agent",
            "start",
            name,
            "--kind",
            "claude",
            "--pane",
            &pane_id,
            "--timeout",
            "60000",
            "--",
        ];
        args.extend(claude_args.iter().map(String::as_str));
        match self.run(&args) {
            Ok(_) => Ok(StartOutcome::Ready),
            Err(error) if error.to_string().contains("agent_not_ready") => {
                Ok(StartOutcome::NeedsTrust)
            }
            Err(error) => Err(error),
        }
    }

    fn send_keys(&self, pane_id: &str, keys: &[String]) -> anyhow::Result<()> {
        let pane_id = self.inside_pane(pane_id);
        let mut args = vec!["pane", "send-keys", &pane_id];
        args.extend(keys.iter().map(String::as_str));
        self.run(&args).map(|_| ())
    }

    fn agent_wait_idle(&self, name: &str) -> anyhow::Result<()> {
        self.run(&[
            "agent",
            "wait",
            name,
            "--until",
            "idle",
            "--timeout",
            "60000",
        ])
        .map(|_| ())
    }

    fn agent_prompt(&self, name: &str, text: &str) -> anyhow::Result<()> {
        let name = self.inside_pane(name);
        self.run(&["agent", "prompt", &name, text]).map(|_| ())
    }

    fn agent_prompt_until_working(&self, name: &str, text: &str) -> anyhow::Result<PromptOutcome> {
        let name = self.inside_pane(name);
        let timeout = PROMPT_WORKING_TIMEOUT_MS.to_string();
        let reply = self.run(&[
            "agent",
            "prompt",
            &name,
            text,
            "--wait",
            "--until",
            "working",
            "--until",
            "blocked",
            "--timeout",
            &timeout,
        ]);
        match reply {
            Ok(_) => Ok(PromptOutcome::Working),
            Err(error) => {
                let message = error.to_string();
                if message.contains("(agent_blocked)") {
                    Ok(PromptOutcome::Blocked)
                } else if message.contains("(agent_prompt_stalled)")
                    || message.contains("(timeout)")
                {
                    Ok(PromptOutcome::Stalled)
                } else {
                    Err(error)
                }
            }
        }
    }

    fn agent_wait_working(&self, name: &str) -> anyhow::Result<bool> {
        let name = self.inside_pane(name);
        let timeout = PROMPT_WORKING_TIMEOUT_MS.to_string();
        let reply = self.run(&[
            "agent",
            "wait",
            &name,
            "--until",
            "working",
            "--until",
            "blocked",
            "--timeout",
            &timeout,
        ]);
        match reply {
            Ok(_) => Ok(true),
            Err(error) if error.to_string().contains("(timeout)") => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn agent_focus(&self, name: &str) -> anyhow::Result<()> {
        let name = self.inside_pane(name);
        self.run(&["agent", "focus", &name]).map(|_| ())
    }

    fn workspace_focus(&self, workspace_id: &str) -> anyhow::Result<()> {
        self.run(&["workspace", "focus", workspace_id]).map(|_| ())
    }

    fn agent_look(&self, name: &str) -> anyhow::Result<AgentLook> {
        let row = self
            .agent_row(name)?
            .ok_or_else(|| anyhow::anyhow!("herdr does not list {name}"))?;
        let focused = row["focused"] == true;
        Ok(AgentLook {
            focused,
            has_unsent_words: !focused && has_unsent_words(&self.visible_screen(name)?),
        })
    }

    fn agent_end(&self, pane_id: &str) -> anyhow::Result<()> {
        let pid = self
            .claude_pid(pane_id)?
            .ok_or_else(|| anyhow::anyhow!("no Claude in {pane_id}"))?;
        anyhow::ensure!(
            unsafe { libc::kill(pid, libc::SIGTERM) } == 0,
            "Claude in {pane_id} did not take the signal"
        );
        let deadline = Instant::now() + END_WAIT;
        loop {
            self.forget_agent_list();
            let is_listed = self
                .agent_list()?
                .iter()
                .any(|agent| agent.pane_id == pane_id);
            if !is_listed {
                return Ok(());
            }
            anyhow::ensure!(Instant::now() < deadline, "Claude in {pane_id} did not end");
            std::thread::sleep(END_CHECK_EVERY);
        }
    }

    fn pane_run(&self, pane_id: &str, command: &str) -> anyhow::Result<()> {
        let pane_id = self.inside_pane(pane_id);
        self.run(&["pane", "run", &pane_id, command]).map(|_| ())
    }

    fn has_pane(&self, pane_id: &str) -> bool {
        let pane_id = self.inside_pane(pane_id);
        match self.run(&["pane", "get", &pane_id]) {
            Ok(_) => true,
            Err(error) => !error.to_string().contains("_not_found)"),
        }
    }

    fn has_waiting_line(&self, pane_id: &str) -> bool {
        let pane_id = self.inside_pane(pane_id);
        self.run(&["pane", "process-info", "--pane", &pane_id])
            .is_ok_and(|reply| {
                reply["result"]["process_info"]["foreground_processes"]
                    .as_array()
                    .is_some_and(|processes| processes.iter().any(is_waiting_line))
            })
    }

    fn is_pane_focused(&self, pane_id: &str) -> bool {
        let pane_id = self.inside_pane(pane_id);
        self.run(&["pane", "get", &pane_id])
            .is_ok_and(|reply| reply["result"]["pane"]["focused"] == true)
    }

    fn attach_pane_command(&self, pane_id: &str) -> anyhow::Result<Vec<String>> {
        let inside_pane_id = self.inside_pane(pane_id);
        let reply = self.run(&["pane", "get", &inside_pane_id])?;
        let terminal = reply["result"]["pane"]["terminal_id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("herdr pane get: unexpected reply"))?;
        let mut argv = vec![self.program.clone()];
        if let Some(session) = &self.session {
            argv.push("--session".into());
            argv.push(session.clone());
        }
        argv.extend(["terminal".into(), "attach".into(), terminal.to_string()]);
        Ok(argv)
    }

    fn show(&self) -> anyhow::Result<()> {
        match app_that_shows_herdr(&PsTable.rows()?) {
            Some(app) => self.open(&["-a", &app]),
            None => self.open(&["-a", "Terminal", &self.program_path().to_string_lossy()]),
        }
    }

    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        if self.session.is_some() && !self.server_running() {
            return Ok(Vec::new());
        }
        Ok(parse_agent_list(&self.agent_list_reply()?)
            .into_iter()
            .map(|agent| AgentInfo {
                name: if agent.name == agent.pane_id {
                    self.outside_pane(&agent.name)
                } else {
                    agent.name
                },
                pane_id: self.outside_pane(&agent.pane_id),
                state: agent.state,
            })
            .collect())
    }

    fn attach_command(&self, name: &str) -> Vec<String> {
        let mut argv = vec![self.program.clone()];
        if let Some(session) = &self.session {
            argv.push("--session".into());
            argv.push(session.clone());
        }
        argv.extend(["agent".into(), "attach".into(), self.inside_pane(name)]);
        argv
    }

    fn workspace_close(&self, workspace_id: &str) -> anyhow::Result<()> {
        self.forget_shell_pids_of_workspace(workspace_id);
        self.run(&["workspace", "close", workspace_id]).map(|_| ())
    }

    fn workspace_rename(&self, workspace_id: &str, label: &str) -> anyhow::Result<()> {
        self.run(&["workspace", "rename", workspace_id, label])
            .map(|_| ())
    }

    fn workspace_pane_count(&self, workspace_id: &str) -> anyhow::Result<usize> {
        let value = self.run(&["workspace", "get", workspace_id])?;
        value["result"]["workspace"]["pane_count"]
            .as_u64()
            .and_then(|count| usize::try_from(count).ok())
            .ok_or_else(|| anyhow::anyhow!("herdr workspace get: unexpected reply"))
    }

    fn pane_rename(&self, pane_id: &str, label: &str) -> anyhow::Result<()> {
        let pane_id = self.inside_pane(pane_id);
        self.run(&["pane", "rename", &pane_id, label]).map(|_| ())
    }

    fn pane_close(&self, pane_id: &str) -> anyhow::Result<()> {
        self.forget_shell_pid_of_pane(pane_id);
        let pane_id = self.inside_pane(pane_id);
        self.run(&["pane", "close", &pane_id]).map(|_| ())
    }

    fn agent_rename(&self, pane_id: &str, name: &str) -> anyhow::Result<()> {
        let pane_id = self.inside_pane(pane_id);
        self.run(&["agent", "rename", &pane_id, name]).map(|_| ())
    }

    fn pane_list(&self) -> anyhow::Result<Vec<HerdrPane>> {
        Ok(parse_pane_list(&self.agent_list_reply()?)
            .into_iter()
            .map(|pane| HerdrPane {
                pane_id: self.outside_pane(&pane.pane_id),
                ..pane
            })
            .collect())
    }

    fn pane_terminals(&self) -> anyhow::Result<HashMap<String, String>> {
        let reply = self.agent_list_reply()?;
        Ok(reply["result"]["agents"]
            .as_array()
            .map(|agents| {
                agents
                    .iter()
                    .filter_map(|agent| {
                        Some((
                            self.outside_pane(agent["pane_id"].as_str()?),
                            agent["terminal_id"].as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    fn shell_pid(&self, pane_id: &str) -> anyhow::Result<u32> {
        let mut kept = self
            .shell_pids_kept
            .lock()
            .map_err(|_| anyhow::anyhow!("herdr shell pid lock poisoned"))?;
        if let Some((at, pid)) = kept.get(pane_id)
            && at.elapsed() < SHELL_PID_KEEP
        {
            return Ok(*pid);
        }
        let inside_pane_id = self.inside_pane(pane_id);
        let value = self.run(&["pane", "process-info", "--pane", &inside_pane_id])?;
        let pid = value["result"]["process_info"]["shell_pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or_else(|| anyhow::anyhow!("herdr pane process-info: unexpected reply"))?;
        kept.retain(|_, (at, _)| at.elapsed() < SHELL_PID_KEEP);
        kept.insert(pane_id.to_string(), (Instant::now(), pid));
        Ok(pid)
    }
}

fn is_waiting_line(process: &Value) -> bool {
    process["name"] == "tb" && process["argv"][1] == "rest"
}

#[cfg(test)]
#[path = "herdr_cache_tests.rs"]
mod cache_tests;

#[cfg(test)]
#[path = "herdr_open_tests.rs"]
mod open_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn r1_herdr_error_on_stderr_becomes_a_short_message() {
        let stderr = r#"{"error":{"code":"not_git_worktree","message":"Herdr worktree actions require a path inside a Git work tree"},"id":"cli:worktree:create"}"#;
        assert_eq!(
            herdr_error("", stderr).unwrap(),
            "Herdr worktree actions require a path inside a Git work tree (not_git_worktree)"
        );
        assert_eq!(herdr_error(r#"{"result":{}}"#, "plain text"), None);
        assert!(
            herdr_error(
                r#"{"error":{"code":"agent_not_ready","message":"blocked"}}"#,
                ""
            )
            .unwrap()
            .contains("agent_not_ready")
        );
    }

    #[test]
    fn r1_worktree_reply_shape_from_the_spike_parses() {
        let reply = json!({"result": {
            "root_pane": {"pane_id": "w6C:p1", "workspace_id": "w6C"},
            "workspace": {"workspace_id": "w6C"},
            "worktree": {"branch": "tb/spike-1", "path": "/work/wt/spike-repo/tb-spike-1"}
        }});
        let worktree = parse_worktree(&reply).unwrap();
        assert_eq!(worktree.pane_id, "w6C:p1");
        assert_eq!(worktree.workspace_id, "w6C");
        assert_eq!(
            worktree.path,
            PathBuf::from("/work/wt/spike-repo/tb-spike-1")
        );
    }

    #[test]
    fn s3_words_he_did_not_send_yet_are_seen_on_the_screen() {
        let line = "\x1b[0m\x1b[38;2;136;136;136m──────────\x1b[0m";
        let named = "\x1b[0m\x1b[38;2;136;136;136m──────────────\x1b[0m login ──";
        let screen = |top: &str, typed: &str| {
            format!("  Verdict: DONE. ok\r\n\r\n{top}\r\n{typed}\r\n{line}\r\n  branch: main\r\n")
        };
        assert!(!has_unsent_words(&screen(line, "❯\u{a0}")));
        assert!(!has_unsent_words(&screen(named, "❯\u{a0}")));
        let hint = "❯\u{a0}\x1b[0m\x1b[2mTry \"fix the login\"\x1b[0m";
        assert!(!has_unsent_words(&screen(line, hint)));
        assert!(has_unsent_words(&screen(line, "❯\u{a0}and the form")));
        assert!(has_unsent_words(&screen(line, "❯\u{a0}one\r\n  two")));
        assert!(has_unsent_words(&screen(line, "❯\u{a0}\r\n  two")));
        assert!(has_unsent_words("❯ 1. Yes\r\n  2. No\r\n"));
        assert!(has_unsent_words(""));
    }

    #[test]
    fn d13_the_app_that_shows_herdr_is_found_and_the_board_itself_is_not() {
        let row = |pid, ppid, command: &str| ProcessRow {
            pid,
            ppid,
            rss_kb: 0,
            elapsed_secs: None,
            command: command.into(),
        };
        let board = [
            row(1, 0, "/sbin/launchd"),
            row(10, 1, "/work/bin/tb serve --port 7777"),
            row(11, 10, "herdr agent attach tb-4"),
            row(12, 1, "/work/bin/herdr server"),
            row(13, 1, "/Applications/Other.app/Contents/MacOS/Other"),
            row(14, 13, "/bin/zsh herdr"),
        ];
        assert_eq!(app_that_shows_herdr(&board), None);
        let terminal = [
            row(20, 1, "/Applications/Big Term.app/Contents/MacOS/Term -x"),
            row(21, 20, "login -pf someone"),
            row(22, 21, "-zsh"),
            row(23, 22, "herdr"),
        ];
        assert_eq!(
            app_that_shows_herdr(&[&board[..], &terminal[..]].concat()).as_deref(),
            Some("/Applications/Big Term.app")
        );
    }

    #[test]
    fn r7_agent_list_maps_pane_and_blocked_state() {
        let reply = json!({"result": {"agents": [
            {"agent": "claude", "agent_status": "blocked", "pane_id": "w1:p1"},
            {"agent": "claude", "agent_status": "working", "pane_id": "w2:p1", "name": "tb-2"}
        ]}});
        let agents = parse_agent_list(&reply);
        assert_eq!(
            agents[0],
            AgentInfo {
                name: "w1:p1".into(),
                pane_id: "w1:p1".into(),
                state: AgentState::Blocked
            }
        );
        assert_eq!(agents[1].name, "tb-2");
        assert_eq!(agents[1].state, AgentState::Working);
    }
}
