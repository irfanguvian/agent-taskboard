use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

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
    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>>;
    fn attach_command(&self, name: &str) -> Vec<String>;
}

pub struct CliHerdr {
    program: String,
}

impl CliHerdr {
    pub fn new() -> CliHerdr {
        CliHerdr {
            program: std::env::var("TB_HERDR").unwrap_or_else(|_| "herdr".to_string()),
        }
    }

    fn run(&self, args: &[&str]) -> anyhow::Result<Value> {
        let output = Command::new(&self.program).args(args).output()?;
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
            anyhow::bail!("herdr {} failed: {}", args.join(" "), stderr.trim());
        }
        Ok(parsed.unwrap_or(Value::Null))
    }
}

impl Default for CliHerdr {
    fn default() -> Self {
        CliHerdr::new()
    }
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
            (Some(pane_id), Some(workspace_id)) => Ok(Worktree {
                workspace_id: workspace_id.to_string(),
                pane_id: pane_id.to_string(),
                path: cwd.to_path_buf(),
            }),
            _ => anyhow::bail!("herdr workspace create: unexpected reply"),
        }
    }

    fn agent_read(&self, name: &str, lines: u32) -> anyhow::Result<String> {
        let output = Command::new(&self.program)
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
        parse_worktree(&value)
    }

    fn agent_start(
        &self,
        name: &str,
        pane_id: &str,
        claude_args: &[String],
    ) -> anyhow::Result<StartOutcome> {
        let mut args = vec![
            "agent",
            "start",
            name,
            "--kind",
            "claude",
            "--pane",
            pane_id,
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
        let mut args = vec!["pane", "send-keys", pane_id];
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
        self.run(&["agent", "prompt", name, text]).map(|_| ())
    }

    fn agent_list(&self) -> anyhow::Result<Vec<AgentInfo>> {
        Ok(parse_agent_list(&self.run(&["agent", "list"])?))
    }

    fn attach_command(&self, name: &str) -> Vec<String> {
        vec![
            self.program.clone(),
            "agent".into(),
            "attach".into(),
            name.into(),
        ]
    }
}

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
