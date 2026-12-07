use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::herdr::{AgentState, StartOutcome};
use crate::store::{self, SESSION_PHASES, SessionRow};

const START_TRIES: u32 = 10;
const PAGE_SAVE_TRIES: i64 = 3;

#[derive(Debug)]
pub enum Fail {
    NotFound,
    Bad(String),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for Fail {
    fn from(error: anyhow::Error) -> Self {
        Fail::Internal(error)
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(error: rusqlite::Error) -> Self {
        Fail::Internal(error.into())
    }
}

pub type Outcome<T> = Result<T, Fail>;

#[derive(Debug, Deserialize)]
pub struct NewSession {
    pub title: String,
    pub repo: String,
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Deserialize)]
pub struct NewPart {
    pub title: String,
    pub scope: String,
    pub goal: String,
    pub done_check: String,
}

#[derive(Debug, Deserialize)]
pub struct NewJob {
    pub title: String,
    pub repo: String,
    pub parts: Vec<NewPart>,
}

#[derive(Clone, Copy, PartialEq)]
enum Wait {
    Ask,
    Notify,
    Herdr,
    Page,
}

impl Wait {
    fn name(self) -> &'static str {
        match self {
            Wait::Ask => "ask",
            Wait::Notify => "notify",
            Wait::Herdr => "herdr",
            Wait::Page => "page",
        }
    }
}

pub fn normalize_repo(repo: &str) -> String {
    let trimmed = repo.trim();
    if trimmed.len() > 1 {
        trimmed.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for character in title.to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

impl App {
    pub(crate) fn now(&self) -> i64 {
        self.inner.deps.clock.now()
    }

    pub(crate) fn with_db<T>(&self, work: impl FnOnce(&Connection) -> Outcome<T>) -> Outcome<T> {
        let connection = self
            .inner
            .db
            .lock()
            .map_err(|_| Fail::Internal(anyhow::anyhow!("db lock poisoned")))?;
        work(&connection)
    }

    pub(crate) fn changed(&self, what: &str) {
        let _ = self.inner.changed.send(what.to_string());
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<String> {
        self.inner.changed.subscribe()
    }

    pub fn kick(&self) {
        self.inner.kick.notify_one();
    }

    pub async fn kicked(&self) {
        self.inner.kick.notified().await;
    }

    fn group_for_repo(connection: &Connection, repo: &str) -> Outcome<i64> {
        let existing: Option<i64> = connection
            .query_row(
                "SELECT group_id FROM folders WHERE path = ?1",
                params![repo],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let name = Path::new(repo)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| repo.to_string());
        connection.execute("INSERT INTO groups (name) VALUES (?1)", params![name])?;
        let id = connection.last_insert_rowid();
        connection.execute(
            "INSERT INTO folders (group_id, path, pos) VALUES (?1, ?2, 0)",
            params![id, repo],
        )?;
        Ok(id)
    }

    fn insert_session(
        &self,
        connection: &Connection,
        title: &str,
        repo: &str,
        prompt: &str,
        job: Option<(i64, &NewPart)>,
    ) -> Outcome<i64> {
        let repo = normalize_repo(repo);
        if title.trim().is_empty() {
            return Err(Fail::Bad("title is empty".into()));
        }
        if !repo.starts_with('/') {
            return Err(Fail::Bad("repo must be an absolute path".into()));
        }
        let group_id = Self::group_for_repo(connection, &repo)?;
        connection.execute(
            "INSERT INTO sessions (title, repo, group_id, job_id, prompt, scope, goal, done_check, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                title.trim(),
                repo,
                group_id,
                job.map(|(id, _)| id),
                prompt,
                job.map(|(_, p)| p.scope.as_str()),
                job.map(|(_, p)| p.goal.as_str()),
                job.map(|(_, p)| p.done_check.as_str()),
                self.now()
            ],
        )?;
        let id = connection.last_insert_rowid();
        store::add_event(connection, id, "created", "", self.now())?;
        Ok(id)
    }

    pub fn create_session(&self, new: NewSession) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let id = self.insert_session(connection, &new.title, &new.repo, &new.prompt, None)?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    pub fn create_job(&self, new: NewJob) -> Outcome<Value> {
        if new.parts.is_empty() {
            return Err(Fail::Bad("a job needs at least one part".into()));
        }
        if new
            .parts
            .iter()
            .any(|part| part.title.trim().is_empty() || part.scope.trim().is_empty())
        {
            return Err(Fail::Bad("every part needs a title and a scope".into()));
        }
        let value = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "INSERT INTO jobs (title, repo, created_at) VALUES (?1, ?2, ?3)",
                params![new.title.trim(), normalize_repo(&new.repo), self.now()],
            )?;
            let job_id = transaction.last_insert_rowid();
            let mut ids = Vec::new();
            for part in &new.parts {
                ids.push(self.insert_session(
                    &transaction,
                    &part.title,
                    &new.repo,
                    &part.goal,
                    Some((job_id, part)),
                )?);
            }
            transaction.commit()?;
            let mut value = Self::job_json(connection, job_id)?.ok_or(Fail::NotFound)?;
            value["sessions"] = json!(ids);
            Ok(value)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    fn job_json(connection: &Connection, id: i64) -> Outcome<Option<Value>> {
        let job: Option<(String, String, i64)> = connection
            .query_row(
                "SELECT title, repo, created_at FROM jobs WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((title, repo, created_at)) = job else {
            return Ok(None);
        };
        let rows = store::sessions_where(connection, "WHERE job_id = ?1 ORDER BY id", &[&id])?;
        let finished = rows
            .iter()
            .filter(|row| row.phase == "final" || row.phase == "done")
            .count();
        let sessions = rows
            .iter()
            .map(|row| store::session_json(connection, row))
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Some(json!({
            "id": id,
            "title": title,
            "repo": repo,
            "created_at": created_at,
            "parts_total": rows.len(),
            "parts_final": finished,
            "sessions": sessions,
        })))
    }

    pub fn first_mate(&self) -> Outcome<Value> {
        let folder = self.inner.config.data_dir.join("firstmate");
        std::fs::create_dir_all(&folder).map_err(|error| Fail::Internal(error.into()))?;
        let folder_text = folder.display().to_string();
        let (value, created) = self.with_db(|connection| {
            if let Some(row) = store::sessions_where(
                connection,
                "WHERE first_mate = 1 AND phase != 'done' ORDER BY id DESC LIMIT 1",
                &[],
            )?
            .into_iter()
            .next()
            {
                return Ok((store::session_json(connection, &row)?, false));
            }
            let group_id = Self::group_for_repo(connection, &folder_text)?;
            connection.execute(
                "INSERT INTO sessions (title, repo, group_id, first_mate, created_at) VALUES ('First mate', ?1, ?2, 1, ?3)",
                params![folder_text, group_id, self.now()],
            )?;
            let id = connection.last_insert_rowid();
            store::add_event(connection, id, "created", "first mate", self.now())?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok((store::session_json(connection, &row)?, true))
        })?;
        if created {
            self.changed("sessions");
            self.kick();
        }
        Ok(value)
    }

    pub async fn screen(&self, id: i64, lines: u32) -> Outcome<Value> {
        let name = self.agent_name(id)?;
        let herdr = self.inner.deps.herdr.clone();
        let lines = lines.clamp(1, 2000);
        let text = tokio::task::spawn_blocking(move || herdr.agent_read(&name, lines))
            .await
            .map_err(|error| Fail::Internal(error.into()))??;
        Ok(json!({"text": text}))
    }

    pub fn job(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| Self::job_json(connection, id)?.ok_or(Fail::NotFound))
    }

    pub fn jobs(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let mut statement = connection.prepare("SELECT id FROM jobs ORDER BY id DESC")?;
            let ids = statement
                .query_map([], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::new();
            for id in ids {
                if let Some(job) = Self::job_json(connection, id)? {
                    out.push(job);
                }
            }
            Ok(json!(out))
        })
    }

    pub fn session(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })
    }

    pub fn sessions(&self, group: Option<i64>, done_only: bool) -> Outcome<Value> {
        self.with_db(|connection| {
            let phase_clause = if done_only { "phase = 'done'" } else { "1 = 1" };
            let order = if done_only {
                "ended_at DESC, id DESC"
            } else {
                "id"
            };
            let rows = match group {
                Some(group_id) => store::sessions_where(
                    connection,
                    &format!("WHERE group_id = ?1 AND {phase_clause} ORDER BY {order}"),
                    &[&group_id],
                )?,
                None => store::sessions_where(
                    connection,
                    &format!("WHERE {phase_clause} ORDER BY {order}"),
                    &[],
                )?,
            };
            let list = rows
                .iter()
                .map(|row| store::session_json(connection, row))
                .collect::<anyhow::Result<Vec<_>>>()?;
            Ok(json!(list))
        })
    }

    pub fn status(&self) -> Outcome<Value> {
        let free = self.inner.deps.memory.free_percent();
        self.with_db(|connection| {
            let count = |clause: &str| -> rusqlite::Result<i64> {
                connection.query_row(
                    &format!("SELECT COUNT(*) FROM sessions WHERE {clause}"),
                    [],
                    |row| row.get(0),
                )
            };
            Ok(json!({
                "running": count("started_at IS NOT NULL AND phase != 'done' AND first_mate = 0")?,
                "queued": count("started_at IS NULL AND phase = 'backlog'")?,
                "waiting": count("waiting_source IS NOT NULL AND phase != 'done'")?,
                "ram_free_percent": free,
                "max_running": self.inner.config.max_running,
                "min_free_percent": self.inner.config.min_free_percent,
            }))
        })
    }

    fn pane_session(connection: &Connection, pane: &str) -> Outcome<SessionRow> {
        store::session_by_pane(connection, pane)?.ok_or(Fail::NotFound)
    }

    fn touch_page(&self, connection: &Connection, session_id: i64, page: &str) -> Outcome<()> {
        let page = page.trim();
        if !page.starts_with('/') || !page.ends_with(".html") {
            return Err(Fail::Bad(
                "page must be an absolute path to an .html file".into(),
            ));
        }
        let path = Path::new(page);
        if path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        {
            return Err(Fail::Bad("page path must not contain ..".into()));
        }
        if !path.is_file() {
            return Err(Fail::Bad(format!("page {page} does not exist")));
        }
        connection.execute(
            "INSERT INTO pages (session_id, path, state, touched_at) VALUES (?1, ?2, 'live', ?3)
             ON CONFLICT(session_id, path) DO UPDATE SET state = 'live', touched_at = excluded.touched_at",
            params![session_id, page, self.now()],
        )?;
        Ok(())
    }

    pub fn set_phase(&self, pane: &str, phase: &str, page: Option<&str>) -> Outcome<Value> {
        if !SESSION_PHASES.contains(&phase) {
            return Err(Fail::Bad(format!(
                "phase must be one of {}",
                SESSION_PHASES.join(", ")
            )));
        }
        let value = self.with_db(|connection| {
            let row = Self::pane_session(connection, pane)?;
            connection.execute(
                "UPDATE sessions SET phase = ?1 WHERE id = ?2",
                params![phase, row.id],
            )?;
            if let Some(page) = page {
                self.touch_page(connection, row.id, page)?;
            }
            store::add_event(connection, row.id, "phase", phase, self.now())?;
            let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        Ok(value)
    }

    pub fn mark_done(&self, id: i64) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            connection.execute(
                "UPDATE sessions SET phase = 'done', ended_at = ?1, waiting_source = NULL WHERE id = ?2",
                params![self.now(), row.id],
            )?;
            store::add_event(connection, row.id, "phase", "done", self.now())?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    fn set_waiting(
        &self,
        connection: &Connection,
        row: &SessionRow,
        wait: Option<Wait>,
    ) -> Outcome<()> {
        let was = row.waiting_source.is_some();
        connection.execute(
            "UPDATE sessions SET waiting_source = ?1 WHERE id = ?2",
            params![wait.map(Wait::name), row.id],
        )?;
        match (was, wait) {
            (false, Some(waiting)) => {
                store::add_event(connection, row.id, "waiting", waiting.name(), self.now())?;
                self.inner
                    .deps
                    .notifier
                    .notify("Taskboard", &format!("{} is waiting on you", row.title));
            }
            (true, None) => store::add_event(connection, row.id, "answered", "", self.now())?,
            _ => {}
        }
        Ok(())
    }

    pub fn waiting(&self, pane: &str, on: bool, page: Option<&str>) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = Self::pane_session(connection, pane)?;
            if let Some(page) = page {
                self.touch_page(connection, row.id, page)?;
            }
            self.set_waiting(connection, &row, if on { Some(Wait::Page) } else { None })?;
            let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        Ok(value)
    }

    pub fn hook(&self, pane: &str, event: &Value) -> Outcome<()> {
        let name = event["hook_event_name"].as_str().unwrap_or("");
        let tool = event["tool_name"].as_str().unwrap_or("");
        let handled = self.with_db(|connection| {
            let Some(row) = store::session_by_pane(connection, pane)? else { return Ok(false) };
            let current = row.waiting_source.as_deref();
            match name {
                "SessionStart" => {
                    if let Some(claude_id) = event["session_id"].as_str().filter(|text| !text.is_empty()) {
                        connection.execute(
                            "INSERT OR IGNORE INTO claude_ids (session_id, claude_id, at) VALUES (?1, ?2, ?3)",
                            params![row.id, claude_id, self.now()],
                        )?;
                    }
                }
                "PreToolUse" if tool == "AskUserQuestion" => self.set_waiting(connection, &row, Some(Wait::Ask))?,
                "PreToolUse" | "PostToolUse" => {
                    let clears = match current {
                        Some("notify") => true,
                        Some("ask") => name == "PostToolUse" && tool == "AskUserQuestion",
                        _ => false,
                    };
                    if clears {
                        self.set_waiting(connection, &row, None)?;
                    }
                }
                "Notification" if current.is_none() => {
                    self.set_waiting(connection, &row, Some(Wait::Notify))?
                }
                "UserPromptSubmit" if current.is_some() => self.set_waiting(connection, &row, None)?,
                _ => {}
            }
            Ok(true)
        })?;
        if handled {
            self.changed("sessions");
        }
        Ok(())
    }

    pub fn groups(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let mut statement =
                connection.prepare("SELECT id FROM groups ORDER BY name COLLATE NOCASE, id")?;
            let ids = statement
                .query_map([], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::new();
            for id in ids {
                if let Some(group) = store::group_json(connection, id)? {
                    out.push(group);
                }
            }
            Ok(json!(out))
        })
    }

    pub fn rename_group(&self, id: i64, name: &str) -> Outcome<Value> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Fail::Bad("name is empty".into()));
        }
        let value = self.with_db(|connection| {
            if connection.execute(
                "UPDATE groups SET name = ?1 WHERE id = ?2",
                params![name, id],
            )? == 0
            {
                return Err(Fail::NotFound);
            }
            store::group_json(connection, id)?.ok_or(Fail::NotFound)
        })?;
        self.changed("groups");
        Ok(value)
    }

    pub fn merge_groups(&self, into: i64, from: i64) -> Outcome<Value> {
        if into == from {
            return Err(Fail::Bad("cannot merge a group into itself".into()));
        }
        let value = self.with_db(|connection| {
            let exists = |id: i64| -> rusqlite::Result<bool> {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM groups WHERE id = ?1",
                        params![id],
                        |row| row.get::<_, i64>(0),
                    )
                    .map(|count| count > 0)
            };
            if !exists(into)? || !exists(from)? {
                return Err(Fail::NotFound);
            }
            let transaction = connection.unchecked_transaction()?;
            let top: i64 = transaction.query_row(
                "SELECT COALESCE(MAX(pos), 0) FROM folders WHERE group_id = ?1",
                params![into],
                |row| row.get(0),
            )?;
            transaction.execute(
                "UPDATE folders SET group_id = ?1, pos = pos + ?2 + 1 WHERE group_id = ?3",
                params![into, top, from],
            )?;
            transaction.execute(
                "UPDATE sessions SET group_id = ?1 WHERE group_id = ?2",
                params![into, from],
            )?;
            transaction.execute("DELETE FROM groups WHERE id = ?1", params![from])?;
            transaction.commit()?;
            store::group_json(connection, into)?.ok_or(Fail::NotFound)
        })?;
        self.changed("groups");
        Ok(value)
    }

    pub fn page_file(&self, id: i64) -> Outcome<PathBuf> {
        self.with_db(|connection| {
            let found: Option<(String, String, Option<String>)> = connection
                .query_row(
                    "SELECT path, state, saved_path FROM pages WHERE id = ?1",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            match found {
                Some((_, state, Some(saved))) if state == "saved" => Ok(PathBuf::from(saved)),
                Some((path, _, _)) => Ok(PathBuf::from(path)),
                None => Err(Fail::NotFound),
            }
        })
    }

    pub fn agent_name(&self, id: i64) -> Outcome<String> {
        self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            row.agent_name.ok_or(Fail::NotFound)
        })
    }

    pub fn attach_command(&self, name: &str) -> Vec<String> {
        self.inner.deps.herdr.attach_command(name)
    }

    pub fn send_message(&self, id: i64, text: &str) -> Outcome<()> {
        let name = self.agent_name(id)?;
        self.inner.deps.herdr.agent_prompt(&name, text)?;
        Ok(())
    }

    fn first_prompt(connection: &Connection, row: &SessionRow) -> Outcome<String> {
        if row.first_mate {
            return Ok(format!(
                "Use the firstmate skill. You are the First mate of this taskboard (session {}). Start with a short summary of all sessions (tb list, tb status, tb read <id>), then wait for a job.",
                row.id
            ));
        }
        let mut parts = Vec::new();
        if !row.prompt.trim().is_empty() {
            parts.push(row.prompt.trim().to_string());
        }
        parts.push(format!("Taskboard session {} \"{}\".", row.id, row.title));
        if let Some(job_id) = row.job_id {
            let title: String = connection.query_row(
                "SELECT title FROM jobs WHERE id = ?1",
                params![job_id],
                |row| row.get(0),
            )?;
            parts.push(format!(
                "This is one part of job {job_id} \"{title}\"; stay inside your scope."
            ));
        }
        if let Some(scope) = &row.scope {
            parts.push(format!("Scope: {scope}"));
        }
        if let Some(done_check) = &row.done_check {
            parts.push(format!("Done check: {done_check}"));
        }
        parts.push(
            "Report each step with `tb phase <planning|working|reviewing|final> [--page <html>]`; wrap any wait on the user with `tb waiting --page <html> -- <wait command>`."
                .to_string(),
        );
        Ok(parts.join("\n"))
    }

    async fn start_session(&self, id: i64) -> Outcome<()> {
        let (row, prompt) = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let prompt = Self::first_prompt(connection, &row)?;
            Ok((row, prompt))
        })?;
        let herdr = self.inner.deps.herdr.clone();
        let branch = format!("tb/{}-{}", row.id, slug(&row.title));
        let name = format!("tb-{}", row.id);
        let repo = PathBuf::from(&row.repo);
        let title = row.title.clone();
        let first_mate = row.first_mate;
        let made_before = match (&row.pane_id, &row.worktree, &row.workspace_id) {
            (Some(pane_id), Some(path), Some(workspace_id)) => Some((
                row.branch.clone(),
                crate::herdr::Worktree {
                    workspace_id: workspace_id.clone(),
                    pane_id: pane_id.clone(),
                    path: PathBuf::from(path),
                },
            )),
            _ => None,
        };
        let (branch_used, worktree) = if let Some(made) = made_before {
            made
        } else {
            let herdr = herdr.clone();
            let branch = branch.clone();
            tokio::task::spawn_blocking(move || {
                if first_mate {
                    std::fs::create_dir_all(&repo)?;
                    herdr
                        .workspace_create(&repo, &title)
                        .map(|workspace| (None, workspace))
                } else {
                    herdr
                        .worktree_create(&repo, &branch, &title)
                        .map(|worktree| (Some(branch), worktree))
                }
            })
            .await
            .map_err(|error| Fail::Internal(error.into()))??
        };
        self.with_db(|connection| {
            connection.execute(
                "UPDATE sessions SET branch = ?1, worktree = ?2, workspace_id = ?3, pane_id = ?4, agent_name = ?5 WHERE id = ?6",
                params![
                    branch_used,
                    worktree.path.display().to_string(),
                    worktree.workspace_id,
                    worktree.pane_id,
                    name,
                    id
                ],
            )?;
            Ok(())
        })?;
        let pane = worktree.pane_id.clone();
        let retry_wait = self.inner.config.start_retry_wait;
        let started_before = self.with_db(|connection| {
            let count: i64 = connection.query_row(
                "SELECT COUNT(*) FROM events WHERE session_id = ?1 AND kind = 'agent_started'",
                params![id],
                |row| row.get(0),
            )?;
            Ok(count > 0)
        })?;
        let mut needs_trust = false;
        if !started_before {
            let outcome = {
                let herdr = herdr.clone();
                let name = name.clone();
                let pane = pane.clone();
                tokio::task::spawn_blocking(move || -> anyhow::Result<StartOutcome> {
                    let args = vec!["--dangerously-skip-permissions".to_string()];
                    let mut tries = 0;
                    loop {
                        tries += 1;
                        match herdr.agent_start(&name, &pane, &args) {
                            Err(error)
                                if tries < START_TRIES
                                    && error.to_string().contains("agent_pane_busy") =>
                            {
                                std::thread::sleep(retry_wait);
                            }
                            other => return other,
                        }
                    }
                })
                .await
                .map_err(|error| Fail::Internal(error.into()))??
            };
            self.with_db(|connection| {
                store::add_event(connection, id, "agent_started", &name, self.now())?;
                Ok(())
            })?;
            needs_trust = outcome == StartOutcome::NeedsTrust;
        }
        let prompted = {
            let name = name.clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                if needs_trust {
                    herdr.send_keys(&pane, &["down".to_string(), "enter".to_string()])?;
                    herdr.agent_wait_idle(&name)?;
                }
                herdr.agent_prompt(&name, &prompt)
            })
            .await
            .map_err(|error| Fail::Internal(error.into()))?
        };
        prompted?;
        self.with_db(|connection| {
            connection.execute(
                "UPDATE sessions SET phase = 'planning', started_at = ?1, error = NULL, state = 'working' WHERE id = ?2",
                params![self.now(), id],
            )?;
            store::add_event(connection, id, "started", &name, self.now())?;
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) async fn run_queue(&self) {
        let _guard = self.inner.tick_lock.lock().await;
        loop {
            if self.inner.deps.memory.free_percent() < self.inner.config.min_free_percent {
                break;
            }
            let next = self.with_db(|connection| {
                let running: i64 = connection.query_row(
                    "SELECT COUNT(*) FROM sessions WHERE started_at IS NOT NULL AND phase != 'done' AND first_mate = 0",
                    [],
                    |row| row.get(0),
                )?;
                let only_first_mate = if running as usize >= self.inner.config.max_running {
                    "AND first_mate = 1"
                } else {
                    ""
                };
                Ok(connection
                    .query_row(
                        &format!(
                            "SELECT id FROM sessions WHERE started_at IS NULL AND phase = 'backlog' AND error IS NULL {only_first_mate} ORDER BY first_mate DESC, created_at, id LIMIT 1"
                        ),
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()?)
            });
            let Ok(Some(id)) = next else { break };
            if let Err(fail) = self.start_session(id).await {
                let text = match fail {
                    Fail::Internal(e) => format!("{e:#}"),
                    Fail::Bad(text) => text,
                    Fail::NotFound => "session not found".to_string(),
                };
                let _ = self.with_db(|connection| {
                    connection.execute(
                        "UPDATE sessions SET error = ?1 WHERE id = ?2",
                        params![text, id],
                    )?;
                    store::add_event(connection, id, "error", &text, self.now())?;
                    Ok(())
                });
            }
            self.changed("sessions");
        }
    }

    pub fn retry(&self, id: i64) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if !row.queued() {
                return Err(Fail::Bad("only a queued session can be retried".into()));
            }
            connection.execute(
                "UPDATE sessions SET error = NULL WHERE id = ?1",
                params![id],
            )?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.kick();
        Ok(value)
    }

    pub(crate) async fn poll_herdr(&self) {
        let herdr = self.inner.deps.herdr.clone();
        let Ok(Ok(agents)) = tokio::task::spawn_blocking(move || herdr.agent_list()).await else {
            return;
        };
        let any_change = self.with_db(|connection| {
            let mut any_change = false;
            let rows = store::sessions_where(
                connection,
                "WHERE started_at IS NOT NULL AND phase != 'done'",
                &[],
            )?;
            for row in rows {
                let Some(pane) = &row.pane_id else { continue };
                let Some(agent) = agents.iter().find(|candidate| &candidate.pane_id == pane) else {
                    continue;
                };
                let state = match agent.state {
                    AgentState::Idle => "idle",
                    AgentState::Working => "working",
                    AgentState::Blocked => "blocked",
                    AgentState::Done => "idle",
                    AgentState::Unknown => "unknown",
                };
                if row.state.as_deref() != Some(state) {
                    connection.execute(
                        "UPDATE sessions SET state = ?1 WHERE id = ?2",
                        params![state, row.id],
                    )?;
                    any_change = true;
                }
                let blocked = agent.state == AgentState::Blocked;
                match (blocked, row.waiting_source.as_deref()) {
                    (true, None) => {
                        self.set_waiting(connection, &row, Some(Wait::Herdr))?;
                        any_change = true;
                    }
                    (false, Some("herdr")) => {
                        self.set_waiting(connection, &row, None)?;
                        any_change = true;
                    }
                    _ => {}
                }
            }
            Ok(any_change)
        });
        if matches!(any_change, Ok(true)) {
            self.changed("sessions");
        }
    }

    pub(crate) async fn sweep_idle_pages(&self) {
        let cutoff = self.now() - self.inner.config.page_idle_secs;
        let idle = self.with_db(|connection| {
            let mut statement = connection
                .prepare("SELECT id, path FROM pages WHERE state = 'live' AND touched_at <= ?1")?;
            let rows = statement
                .query_map(params![cutoff], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        });
        let Ok(idle) = idle else { return };
        for (id, path) in idle {
            let dest = self
                .inner
                .config
                .data_dir
                .join("pages")
                .join(format!("{id}.html"));
            let lavish = self.inner.deps.lavish.clone();
            let page = PathBuf::from(&path);
            let saved_to = dest.clone();
            let result = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                lavish.export(&page, &saved_to)?;
                lavish.end(&page)
            })
            .await;
            if matches!(result, Ok(Ok(()))) {
                let _ = self.with_db(|connection| {
                    connection.execute(
                        "UPDATE pages SET state = 'saved', saved_path = ?1 WHERE id = ?2",
                        params![dest.display().to_string(), id],
                    )?;
                    Ok(())
                });
                self.changed("sessions");
            } else {
                let _ = self.with_db(|connection| {
                    connection.execute(
                        "UPDATE pages SET tries = tries + 1,
                         state = CASE WHEN tries + 1 >= ?1 THEN 'failed' ELSE state END
                         WHERE id = ?2",
                        params![PAGE_SAVE_TRIES, id],
                    )?;
                    Ok(())
                });
                self.changed("sessions");
            }
        }
    }
}
