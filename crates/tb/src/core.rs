use std::path::{Path, PathBuf};

use std::sync::atomic::Ordering;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::checks::{self, HookCall};
use crate::dispatch::is_resting;
use crate::herdr::{AgentInfo, AgentState, Herdr, PromptOutcome, StartOutcome};
use crate::results::Question;
use crate::settings;
use crate::step;
use crate::store::{self, SESSION_PHASES, SessionRow};

const START_SETTLE_SECS: i64 = 60;
const IDLE_FINAL_SQL: &str = "SELECT s.id, COALESCE(s.state, '') = 'working', s.pane_id FROM sessions s WHERE s.phase = 'final' AND s.first_mate = 0 AND s.stopped = 0 AND s.closed = 0 AND MAX(COALESCE(s.active_at, 0), COALESCE(s.started_at, 0), COALESCE((SELECT MAX(at) FROM events WHERE session_id = s.id), 0), COALESCE((SELECT MAX(touched_at) FROM pages WHERE session_id = s.id), 0)) <= ?1 AND NOT EXISTS (SELECT 1 FROM sessions w WHERE w.parent_id = s.id AND w.phase NOT IN ('final', 'done')) ORDER BY s.id";

#[derive(Clone, Copy, PartialEq)]
enum ClaudeInPane {
    Expected,
    WokeUp,
    Another,
}

pub(crate) struct QueueLoad {
    running: usize,
    starting: i64,
    pub(crate) needs_percent: i64,
}

fn accept_trust_dialog(herdr: &dyn Herdr, name: &str, pane: &str) -> anyhow::Result<()> {
    herdr.send_keys(pane, &["down".to_string(), "enter".to_string()])?;
    herdr.agent_wait_idle(name)
}

fn send_first_prompt(herdr: &dyn Herdr, name: &str, pane: &str, text: &str) -> anyhow::Result<()> {
    let mut outcome = herdr.agent_prompt_until_working(name, text)?;
    if outcome != PromptOutcome::Working && herdr.agent_read(name, 40)?.contains(TRUST_DIALOG_TEXT)
    {
        accept_trust_dialog(herdr, name, pane)?;
        outcome = herdr.agent_prompt_until_working(name, text)?;
    }
    match outcome {
        PromptOutcome::Working => return Ok(()),
        PromptOutcome::Blocked => anyhow::bail!(
            "the first prompt was not sent: the agent is waiting for input; open the session to answer it"
        ),
        PromptOutcome::Stalled => {}
    }
    for _ in 0..ENTER_TRIES {
        herdr.send_keys(pane, &["enter".to_string()])?;
        if herdr.agent_wait_working(name)? {
            return Ok(());
        }
    }
    anyhow::bail!("the first prompt was typed but did not start; open the session and press Enter")
}

fn is_outside_git(folder: &Path) -> bool {
    folder.is_dir() && !folder.ancestors().any(|step| step.join(".git").exists())
}
const START_TRIES: u32 = 10;
const LATE_EVENT_SECS: i64 = 10;
const PANE_IS_BUSY: &str = "agent_pane_busy";
const ENTER_TRIES: u32 = 2;
const GONE_AFTER_SECS: i64 = 60;
const BOX_SETTLE_SECS: i64 = 5;
const ANSWER_SETTLE_SECS: i64 = 4;

const TRUST_DIALOG_TEXT: &str = "trust this folder";
const PAGE_SAVE_TRIES: i64 = 3;
const REPORT_STEPS: &str = "Report each step with `tb phase <planning|working|reviewing|final> [--page <html>]`; wrap any wait on the user with `tb waiting --page <html> -- <wait command>`.";

#[derive(Debug)]
pub enum Fail {
    NotFound,
    Bad(String),
    Forbidden(String),
    Conflict(Value),
    Closed,
    Internal(anyhow::Error),
}

impl Fail {
    pub(crate) fn is_busy_pane(&self) -> bool {
        matches!(self, Fail::Internal(error) if error.to_string().contains(PANE_IS_BUSY))
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Fail::NotFound => "session not found".to_string(),
            Fail::Bad(text) | Fail::Forbidden(text) => text.clone(),
            Fail::Conflict(answer) => answer["error"].as_str().unwrap_or_default().to_string(),
            Fail::Closed => "session is closed".to_string(),
            Fail::Internal(error) => format!("{error:#}"),
        }
    }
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
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub orchestrator: bool,
    #[serde(default)]
    pub pane: Option<String>,
    #[serde(default)]
    pub by_hand: bool,
}

#[derive(Debug, Deserialize)]
pub struct NewPart {
    pub title: String,
    #[serde(default)]
    pub repo: Option<String>,
    pub scope: String,
    pub goal: String,
    pub done_check: String,
}

#[derive(Debug, Deserialize)]
pub struct NewJob {
    pub title: String,
    #[serde(default)]
    pub repo: Option<String>,
    pub parts: Vec<NewPart>,
    #[serde(default)]
    pub pane: Option<String>,
}

#[derive(Clone, Copy)]
struct Lineage {
    parent_id: Option<i64>,
    orchestrator: bool,
    by_hand: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SessionList {
    All,
    Live,
    Done,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Wait {
    Ask,
    Notify,
    Herdr,
    Page,
    Permission,
    Reply,
}

impl Wait {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Wait::Ask => "ask",
            Wait::Notify => "notify",
            Wait::Herdr => "herdr",
            Wait::Page => "page",
            Wait::Permission => "permission",
            Wait::Reply => "reply",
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
        if what == "sessions" && self.inner.is_audit_open.load(Ordering::Relaxed) {
            let _ = self.inner.changed.send("audit".to_string());
        }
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

    pub(crate) fn group_for_repo(connection: &Connection, repo: &str) -> Outcome<i64> {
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
        let same_name: Option<i64> = connection
            .query_row(
                "SELECT id FROM groups WHERE name = ?1 COLLATE NOCASE",
                params![name],
                |row| row.get(0),
            )
            .optional()?;
        let id = match same_name {
            Some(id) => id,
            None => {
                connection.execute("INSERT INTO groups (name) VALUES (?1)", params![name])?;
                connection.last_insert_rowid()
            }
        };
        connection.execute(
            "INSERT INTO folders (group_id, path, pos)
             SELECT ?1, ?2, COALESCE(MAX(pos) + 1, 0) FROM folders WHERE group_id = ?1",
            params![id, repo],
        )?;
        Ok(id)
    }

    fn lineage(
        connection: &Connection,
        pane: Option<&str>,
        orchestrator: bool,
    ) -> Outcome<Lineage> {
        let caller = match pane {
            Some(pane) => store::session_by_pane(connection, pane)?,
            None => None,
        };
        Ok(match caller {
            Some(row) => Lineage {
                parent_id: Some(row.parent_id.unwrap_or(row.id)),
                orchestrator: false,
                by_hand: false,
            },
            None => Lineage {
                parent_id: None,
                orchestrator,
                by_hand: false,
            },
        })
    }

    pub(crate) fn expand_home(&self, text: &str) -> String {
        let trimmed = text.trim();
        let home = &self.inner.config.home_dir;
        let expanded = match trimmed.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None if trimmed == "~" => home.clone(),
            None => return trimmed.to_string(),
        };
        let mut cleaned = std::path::PathBuf::new();
        for part in expanded.components() {
            match part {
                std::path::Component::ParentDir => {
                    cleaned.pop();
                }
                std::path::Component::CurDir => {}
                other => cleaned.push(other),
            }
        }
        cleaned.display().to_string()
    }

    fn expand_repo(&self, repo: &str) -> String {
        normalize_repo(&self.expand_home(repo))
    }

    pub(crate) fn check_repo_folder(&self, repo: &str) -> Outcome<()> {
        if self.inner.config.check_repo_folders && !Path::new(repo).is_dir() {
            return Err(Fail::Bad(format!("folder does not exist: {repo}")));
        }
        Ok(())
    }

    pub(crate) fn next_session_id(&self, connection: &Connection) -> Outcome<i64> {
        let newest: i64 =
            connection.query_row("SELECT COALESCE(MAX(id), 0) FROM sessions", [], |row| {
                row.get(0)
            })?;
        let removed = self.inner.newest_removed_run.load(Ordering::Relaxed);
        Ok(newest.max(removed) + 1)
    }

    fn insert_session(
        &self,
        connection: &Connection,
        title: &str,
        repo: &str,
        prompt: &str,
        job: Option<(i64, &NewPart)>,
        lineage: Lineage,
    ) -> Outcome<i64> {
        let repo = normalize_repo(repo);
        if title.trim().is_empty() {
            return Err(Fail::Bad("title is empty".into()));
        }
        if !repo.starts_with('/') {
            return Err(Fail::Bad("repo must be an absolute path".into()));
        }
        let group_id = Self::group_for_repo(connection, &repo)?;
        let id = self.next_session_id(connection)?;
        connection.execute(
            "INSERT INTO sessions (title, repo, group_id, job_id, prompt, scope, goal, done_check, created_at, parent_id, orchestrator, id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                title.trim(),
                repo,
                group_id,
                job.map(|(id, _)| id),
                prompt,
                job.map(|(_, p)| p.scope.as_str()),
                job.map(|(_, p)| p.goal.as_str()),
                job.map(|(_, p)| p.done_check.as_str()),
                self.now(),
                lineage.parent_id,
                lineage.orchestrator,
                id
            ],
        )?;
        let made = if lineage.by_hand { store::BY_HAND } else { "" };
        store::add_event(connection, id, "created", made, self.now())?;
        Ok(id)
    }

    pub fn create_session(&self, new: NewSession) -> Outcome<Value> {
        let repo = self.expand_repo(new.repo.as_deref().unwrap_or(""));
        let scratch = repo.is_empty();
        if !scratch {
            self.check_repo_folder(&repo)?;
        }
        let scratch_root = self.inner.config.data_dir.join("orchestrators");
        let group_repo = if scratch {
            scratch_root.display().to_string()
        } else {
            repo
        };
        let value = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let lineage = Lineage {
                by_hand: new.by_hand,
                ..Self::lineage(&transaction, new.pane.as_deref(), new.orchestrator)?
            };
            if scratch && !lineage.orchestrator {
                return Err(Fail::Bad("repo is empty".into()));
            }
            let id = self.insert_session(
                &transaction,
                &new.title,
                &group_repo,
                &new.prompt,
                None,
                lineage,
            )?;
            if scratch {
                let folder = scratch_root.join(id.to_string());
                if folder.exists() {
                    std::fs::remove_dir_all(&folder)
                        .map_err(|error| Fail::Internal(error.into()))?;
                }
                std::fs::create_dir_all(&folder).map_err(|error| Fail::Internal(error.into()))?;
                let folder_text = folder.display().to_string();
                transaction.execute(
                    "UPDATE sessions SET repo = ?1, worktree = ?1, scratch = 1 WHERE id = ?2",
                    params![folder_text, id],
                )?;
            }
            transaction.commit()?;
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
        let job_repo = new
            .repo
            .as_deref()
            .map(|repo| self.expand_repo(repo))
            .filter(|repo| !repo.is_empty());
        let part_repos = new
            .parts
            .iter()
            .map(|part| {
                part.repo
                    .as_deref()
                    .map(|repo| self.expand_repo(repo))
                    .filter(|repo| !repo.is_empty())
                    .or_else(|| job_repo.clone())
                    .ok_or_else(|| Fail::Bad(format!("part \"{}\" has no repo", part.title)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for repo in job_repo.iter().chain(&part_repos) {
            self.check_repo_folder(repo)?;
        }
        let value = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let lineage = Self::lineage(&transaction, new.pane.as_deref(), false)?;
            transaction.execute(
                "INSERT INTO jobs (title, repo, created_at) VALUES (?1, ?2, ?3)",
                params![
                    new.title.trim(),
                    job_repo.clone().unwrap_or_default(),
                    self.now()
                ],
            )?;
            let job_id = transaction.last_insert_rowid();
            let mut ids = Vec::new();
            for (part, repo) in new.parts.iter().zip(&part_repos) {
                ids.push(self.insert_session(
                    &transaction,
                    &part.title,
                    repo,
                    &part.goal,
                    Some((job_id, part)),
                    lineage,
                )?);
            }
            transaction.commit()?;
            let mut value = Self::job_json(connection, job_id, &store::run_stats(connection)?)?
                .ok_or(Fail::NotFound)?;
            value["sessions"] = json!(ids);
            Ok(value)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    fn job_json(
        connection: &Connection,
        id: i64,
        stats: &store::RunStats,
    ) -> Outcome<Option<Value>> {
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
        let sessions = store::sessions_json(connection, &rows, stats)?;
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
        self.first_mate_with(None)
    }

    pub(crate) fn live_first_mate(connection: &Connection) -> Outcome<Option<SessionRow>> {
        Ok(store::sessions_where(
            connection,
            "WHERE first_mate = 1 AND phase != 'done' ORDER BY id DESC LIMIT 1",
            &[],
        )?
        .into_iter()
        .next())
    }

    pub(crate) fn first_mate_with(&self, pending: Option<&str>) -> Outcome<Value> {
        let folder = self.inner.config.data_dir.join("firstmate");
        std::fs::create_dir_all(&folder).map_err(|error| Fail::Internal(error.into()))?;
        let folder_text = folder.display().to_string();
        let (value, changed) = self.with_db(|connection| {
            if let Some(row) = Self::live_first_mate(connection)? {
                if let Some(text) = pending {
                    connection.execute(
                        "UPDATE sessions SET pending_message = CASE WHEN pending_message IS NULL THEN ?1 ELSE pending_message || char(10) || ?1 END WHERE id = ?2",
                        params![text, row.id],
                    )?;
                }
                let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
                return Ok((store::session_json(connection, &row)?, pending.is_some()));
            }
            let group_id = Self::group_for_repo(connection, &folder_text)?;
            connection.execute(
                "INSERT INTO sessions (title, repo, group_id, first_mate, pending_message, created_at) VALUES ('First mate', ?1, ?2, 1, ?3, ?4)",
                params![folder_text, group_id, pending, self.now()],
            )?;
            let id = connection.last_insert_rowid();
            store::add_event(connection, id, "created", "first mate", self.now())?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok((store::session_json(connection, &row)?, true))
        })?;
        if changed {
            self.changed("sessions");
            self.kick();
        }
        Ok(value)
    }

    pub async fn screen(&self, id: i64, lines: u32) -> Outcome<Value> {
        let row =
            self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
        if row.closed {
            return Ok(json!({"text": row.last_screen.unwrap_or_default()}));
        }
        if row.asleep_at.is_some() {
            return Ok(json!({"text": row.last_screen.unwrap_or_default()}));
        }
        let herdr = self.herdr_for(row.first_mate);
        let name = row.agent_name.ok_or(Fail::NotFound)?;
        let lines = lines.clamp(1, 2000);
        let text = tokio::task::spawn_blocking(move || herdr.agent_read(&name, lines))
            .await
            .map_err(|error| Fail::Internal(error.into()))??;
        Ok(json!({"text": text}))
    }

    pub fn job(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            Self::job_json(connection, id, &store::run_stats(connection)?)?.ok_or(Fail::NotFound)
        })
    }

    pub fn jobs(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let mut statement = connection.prepare("SELECT id FROM jobs ORDER BY id DESC")?;
            let ids = statement
                .query_map([], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let stats = store::run_stats(connection)?;
            let mut out = Vec::new();
            for id in ids {
                if let Some(job) = Self::job_json(connection, id, &stats)? {
                    out.push(job);
                }
            }
            Ok(json!(out))
        })
    }

    pub fn live_jobs(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT jobs.id, jobs.title, jobs.repo, jobs.created_at, sessions.id, sessions.phase
                 FROM jobs JOIN sessions ON sessions.job_id = jobs.id
                 WHERE jobs.id IN (SELECT job_id FROM sessions WHERE phase != 'done')
                 ORDER BY jobs.id DESC, sessions.id",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let out = rows
                .chunk_by(|left, right| left.0 == right.0)
                .map(|parts| {
                    let (id, title, repo, created_at, _, _) = &parts[0];
                    json!({
                        "id": id,
                        "title": title,
                        "repo": repo,
                        "created_at": created_at,
                        "parts_total": parts.len(),
                        "parts_final": parts
                            .iter()
                            .filter(|part| part.5 == "final" || part.5 == "done")
                            .count(),
                        "sessions": parts.iter().map(|part| part.4).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!(out))
        })
    }

    pub fn session(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })
    }

    pub fn sessions(&self, group: Option<i64>, list: SessionList) -> Outcome<Value> {
        self.with_db(|connection| {
            let (phase_clause, order) = match list {
                SessionList::All => ("1 = 1", "id"),
                SessionList::Live => ("phase != 'done'", "id"),
                SessionList::Done => ("phase = 'done'", "ended_at DESC, id DESC"),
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
            let stats = store::run_stats(connection)?;
            Ok(json!(store::sessions_json(connection, &rows, &stats)?))
        })
    }

    pub fn status(&self) -> Outcome<Value> {
        let free = self.inner.deps.memory.free_percent();
        let ram_apps = if free < self.inner.config.min_free_percent {
            self.low_ram_apps()
        } else {
            Vec::new()
        };
        self.with_db(|connection| {
            let own_needs = self.own_sessions_that_need_him(connection)? as i64;
            let count = |clause: &str| -> rusqlite::Result<i64> {
                connection.query_row(
                    &format!("SELECT COUNT(*) FROM sessions WHERE {clause}"),
                    [],
                    |row| row.get(0),
                )
            };
            let sessions_ram_mb: i64 = connection.query_row(
                &format!(
                    "SELECT COALESCE(SUM(ram_mb), 0) FROM sessions WHERE {}",
                    store::RUNNING_SQL
                ),
                [],
                |row| row.get(0),
            )?;
            Ok(json!({
                "running": count(&format!("{} AND first_mate = 0 AND asleep_at IS NULL", store::RUNNING_SQL))?,
                "queued": count(store::QUEUED_SQL)?,
                "waiting": count(crate::activity::WAITING_SHOWN_SQL)?,
                "needs_you": own_needs + count(&format!(
                    "({}) OR ({})",
                    crate::activity::WAITING_SHOWN_SQL,
                    crate::dispatch::RUN_TROUBLE_SQL
                ))?,
                "room_for_runs": self.room_for_runs(free),
                "ram_apps": ram_apps,
                "ram_free_percent": free,
                "max_running": (self.inner.config.max_running != usize::MAX).then_some(self.inner.config.max_running),
                "min_free_percent": self.inner.config.min_free_percent,
                "queue_needs_percent": self.queue_load(connection)?.needs_percent,
                "sessions_ram_mb": sessions_ram_mb,
                "ram_estimate_mb": store::START_RAM_MB,
            }))
        })
    }

    fn pane_session(connection: &Connection, pane: &str) -> Outcome<SessionRow> {
        store::session_by_pane(connection, pane)?.ok_or(Fail::NotFound)
    }

    fn touch_page(
        &self,
        connection: &Connection,
        session_id: i64,
        page: &str,
        verdict: bool,
    ) -> Outcome<()> {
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
            "INSERT INTO pages (session_id, path, state, touched_at, verdict) VALUES (?1, ?2, 'live', ?3, ?4)
             ON CONFLICT(session_id, path) DO UPDATE SET state = 'live', touched_at = excluded.touched_at, verdict = MAX(verdict, excluded.verdict)",
            params![session_id, page, self.now(), verdict],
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
            let quiet_parent = store::parent_of_busy_worker(connection, row.id)?;
            if !row.dispatch {
                connection.execute(
                    "UPDATE sessions SET phase = ?1, reopened = 0 WHERE id = ?2",
                    params![phase, row.id],
                )?;
            }
            self.tell_if_quiet_ended(connection, quiet_parent)?;
            if let Some(page) = page {
                self.touch_page(connection, row.id, page, phase == "final")?;
            }
            store::add_event(connection, row.id, "phase", phase, self.now())?;
            let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        Ok(value)
    }

    pub async fn mark_done(&self, id: i64) -> Outcome<Value> {
        let _guard = self.inner.tick_lock.lock().await;
        self.mark_done_locked(id).await
    }

    async fn mark_done_locked(&self, id: i64) -> Outcome<Value> {
        let row =
            self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
        let closing = self.close_workspace(&row).await?;
        let (closed, last_screen, error) = Self::closing_columns(&row, closing);
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let quiet_parent = store::parent_of_busy_worker(&transaction, row.id)?;
            transaction.execute(
                "UPDATE sessions SET phase = 'done', ended_at = ?1, waiting_source = NULL, stopped = 0, held = 0, paused_at = NULL, pause_note = NULL, reopened = 0, ram_mb = NULL, background = NULL, question = NULL, busy_since = NULL, asleep_at = NULL, closed = ?2, last_screen = ?3, error = ?4 WHERE id = ?5",
                params![self.now(), closed, last_screen, error, row.id],
            )?;
            store::add_event(&transaction, row.id, "phase", "done", self.now())?;
            transaction.commit()?;
            self.tell_if_quiet_ended(connection, quiet_parent)
        })?;
        self.forget_focus(id);
        self.put_back_work_files(id).await;
        self.save_live_pages_of_session(id).await;
        self.forget_work_files(id);
        let value = self.session(id)?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    pub(crate) fn set_waiting(
        &self,
        connection: &Connection,
        row: &SessionRow,
        wait: Option<Wait>,
    ) -> Outcome<()> {
        self.set_waiting_for(connection, row, wait, None)
    }

    pub(crate) fn set_waiting_for(
        &self,
        connection: &Connection,
        row: &SessionRow,
        wait: Option<Wait>,
        question: Option<&Question>,
    ) -> Outcome<()> {
        let was_shown = store::waiting_is_shown(connection, row.id)?;
        connection.execute(
            "UPDATE sessions SET waiting_source = ?1, question = ?2 WHERE id = ?3",
            params![wait.map(Wait::name), question.map(Question::json), row.id],
        )?;
        let newly_shown = !was_shown && store::waiting_is_shown(connection, row.id)?;
        match wait {
            Some(waiting) if newly_shown => {
                store::add_event(connection, row.id, "waiting", waiting.name(), self.now())?;
            }
            None if was_shown => {
                store::add_event(connection, row.id, "answered", "", self.now())?;
            }
            _ => {}
        }
        if newly_shown {
            self.tell_waiting(&row.title);
        }
        Ok(())
    }

    pub(crate) fn tell_if_quiet_ended(
        &self,
        connection: &Connection,
        id: Option<i64>,
    ) -> Outcome<()> {
        let Some(id) = id else { return Ok(()) };
        let title: Option<String> = connection
            .query_row(
                &format!(
                    "SELECT title FROM sessions WHERE id = ?1 AND waiting_source = 'notify' AND {}",
                    crate::activity::WAITING_SHOWN_SQL
                ),
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(title) = title {
            store::add_event(connection, id, "waiting", Wait::Notify.name(), self.now())?;
            self.tell_waiting(&title);
        }
        Ok(())
    }

    pub(crate) fn tell_waiting(&self, title: &str) {
        self.inner
            .deps
            .notifier
            .notify("Taskboard", &format!("{title} is waiting on you"));
    }

    pub fn waiting(&self, pane: &str, on: bool, page: Option<&str>) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = Self::pane_session(connection, pane)?;
            if let Some(page) = page {
                self.touch_page(connection, row.id, page, false)?;
            }
            self.set_waiting(connection, &row, if on { Some(Wait::Page) } else { None })?;
            let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        Ok(value)
    }

    fn free_ram_for(&self, event: &Value) -> Option<u8> {
        let tool = event["tool_name"].as_str().unwrap_or("");
        let is_heavy = event["hook_event_name"] == "PreToolUse"
            && checks::needs_much_ram(tool, &event["tool_input"]);
        is_heavy.then(|| self.inner.deps.memory.free_percent())
    }

    fn save_claude_id(
        &self,
        connection: &Connection,
        row: &SessionRow,
        claude_id: &str,
    ) -> Outcome<bool> {
        let newest = store::claude_ids(connection, row.id)?.pop();
        if claude_id.is_empty() || newest.as_deref() == Some(claude_id) {
            return Ok(false);
        }
        let transaction = connection.unchecked_transaction()?;
        store::note_newest_claude(&transaction, row.id, claude_id, self.now())?;
        transaction.commit()?;
        Ok(true)
    }

    fn is_late_event(&self, row: &SessionRow, call: &HookCall) -> bool {
        let shows_work = matches!(
            call.name(),
            "SessionStart" | "UserPromptSubmit" | "PreToolUse"
        );
        !shows_work
            && row
                .asleep_at
                .is_some_and(|asleep_at| self.now() - asleep_at < LATE_EVENT_SECS)
    }

    fn note_claude_in_resting_run(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<ClaudeInPane> {
        let known = store::claude_ids(connection, row.id)?;
        if known.iter().any(|known| known == call.claude_id()) {
            connection.execute(
                "UPDATE sessions SET asleep_at = NULL, state = 'idle', active_at = ?1 WHERE id = ?2",
                params![self.now(), row.id],
            )?;
            if row.held == 0 {
                store::add_event(connection, row.id, "restarted", "", self.now())?;
            }
            return Ok(ClaudeInPane::WokeUp);
        }
        let starts_here = matches!(call.name(), "SessionStart" | "UserPromptSubmit")
            && !matches!(call.event["source"].as_str(), Some("clear" | "compact"));
        let can_be_the_run = row.held != 0 || known.is_empty() || call.claude_id().is_empty();
        if !starts_here || can_be_the_run {
            return Ok(ClaudeInPane::Expected);
        }
        connection.execute(
            "UPDATE sessions SET pane_id = NULL, workspace_id = NULL, agent_name = NULL WHERE id = ?1",
            params![row.id],
        )?;
        Ok(ClaudeInPane::Another)
    }

    fn ticket_event(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<bool> {
        let (name, tool) = (call.name(), call.tool());
        let current = row.waiting_source.as_deref();
        let wait = match name {
            "PreToolUse" if tool == "AskUserQuestion" => Some(Wait::Ask),
            "PreToolUse" | "PostToolUse" => {
                let clears = match current {
                    Some("notify") => true,
                    Some("ask") => name == "PostToolUse" && tool == "AskUserQuestion",
                    _ => false,
                };
                if !clears {
                    return Ok(false);
                }
                None
            }
            "Notification" if current.is_none() => Some(Wait::Notify),
            "UserPromptSubmit" if current.is_some() => None,
            _ => return Ok(false),
        };
        self.set_waiting(connection, row, wait)?;
        Ok(true)
    }

    pub fn hook(&self, pane: &str, event: &Value, root: Option<&str>) -> Outcome<Value> {
        let call = HookCall {
            pane,
            event,
            root,
            free: self.free_ram_for(event),
        };
        let mut reply = json!({"ok": true});
        let mut activity_saved = false;
        let mut own_changed = false;
        let handled = self.with_db(|connection| {
            self.note_file_change(connection, &call)?;
            let mut found = store::session_by_pane(connection, pane)?;
            let mut seen = ClaudeInPane::Expected;
            if let Some(row) = found.as_ref().filter(|row| row.dispatch && is_resting(row)) {
                if self.is_late_event(row, &call) {
                    return Ok(false);
                }
                seen = self.note_claude_in_resting_run(connection, row, &call)?;
                found = store::session_by_pane(connection, pane)?;
            }
            let Some(row) = found else {
                self.note_opened_pane(connection, pane, event)?;
                own_changed = self.note_own_event(connection, &call)?;
                return Ok(seen != ClaudeInPane::Expected);
            };
            if call.name() == "SessionStart" {
                let is_new = self.save_claude_id(connection, &row, call.claude_id())?;
                let is_new_step = row.dispatch && step::note_run_facts(connection, &row, &call)?;
                return Ok(is_new || is_new_step || seen != ClaudeInPane::Expected);
            }
            if call.name() == "PreToolUse" && !call.tool().is_empty() {
                let text = crate::activity::tool_activity(call.tool(), &event["tool_input"]);
                connection.execute(
                    "UPDATE sessions SET activity = ?1, activity_at = ?2 WHERE id = ?3",
                    params![text, self.now(), row.id],
                )?;
                activity_saved = true;
            }
            if row.dispatch {
                let transaction = connection.unchecked_transaction()?;
                let is_handled = self.run_event(&transaction, &row, &call, &mut reply)?;
                let is_new_step =
                    reply["refuse"].is_null() && step::note_run_facts(&transaction, &row, &call)?;
                transaction.commit()?;
                Ok(is_handled || is_new_step || seen != ClaudeInPane::Expected)
            } else {
                self.ticket_event(connection, &row, &call)
            }
        })?;
        if activity_saved {
            self.note_news_pending();
        }
        if handled {
            self.changed("sessions");
        }
        if own_changed {
            self.changed("herdr");
        }
        Ok(reply)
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
            let taken: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM groups WHERE name = ?1 COLLATE NOCASE AND id != ?2)",
                params![name, id],
                |row| row.get(0),
            )?;
            if taken {
                return Err(Fail::Bad(format!("a group named {name} already exists")));
            }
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

    pub(crate) fn herdr_for(&self, first_mate: bool) -> std::sync::Arc<dyn Herdr> {
        if first_mate {
            self.inner.mate_herdr.clone()
        } else {
            self.inner.deps.herdr.clone()
        }
    }

    pub(crate) fn mate_has_own_herdr(&self) -> bool {
        !std::ptr::addr_eq(
            std::sync::Arc::as_ptr(&self.inner.deps.herdr),
            std::sync::Arc::as_ptr(&self.inner.mate_herdr),
        )
    }

    pub fn agent_name(&self, id: i64) -> Outcome<String> {
        self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if row.closed {
                return Err(Fail::Closed);
            }
            row.agent_name.ok_or(Fail::NotFound)
        })
    }

    pub(crate) async fn start_claude(
        &self,
        id: i64,
        first_mate: bool,
        pane: &str,
        resume_id: Option<&str>,
    ) -> Outcome<StartOutcome> {
        let args = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let chosen = self.chosen_model(connection)?;
            Ok(settings::claude_args(
                &chosen,
                self.rules_of_run(&row),
                resume_id,
            ))
        })?;
        let herdr = self.herdr_for(first_mate);
        let name = format!("tb-{id}");
        let pane = pane.to_string();
        let retry_wait = self.inner.config.start_retry_wait;
        let outcome = {
            let name = name.clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<StartOutcome> {
                let mut tries = 0;
                loop {
                    tries += 1;
                    match herdr.agent_start(&name, &pane, &args) {
                        Err(error)
                            if tries < START_TRIES && error.to_string().contains(PANE_IS_BUSY) =>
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
        Ok(outcome)
    }

    pub(crate) async fn type_first_prompt(
        &self,
        id: i64,
        first_mate: bool,
        pane: &str,
        needs_trust: bool,
        text: Option<String>,
    ) -> Outcome<()> {
        let herdr = self.herdr_for(first_mate);
        let name = format!("tb-{id}");
        let pane = pane.to_string();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            if needs_trust {
                accept_trust_dialog(herdr.as_ref(), &name, &pane)?;
            }
            match text {
                Some(text) => send_first_prompt(herdr.as_ref(), &name, &pane, &text),
                None => Ok(()),
            }
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
        Ok(())
    }

    fn first_prompt(connection: &Connection, row: &SessionRow) -> Outcome<String> {
        if row.dispatch {
            return Ok(row.prompt.clone());
        }
        if row.first_mate {
            let mut text = format!(
                "Use the firstmate skill in read only mode. You are the ONE First mate of this taskboard (session {}), for all repos, and you answer questions about sessions. Read the board with tb list, tb status and tb read <id>. Answer every board message with `tb update` and keep it short: `tb update \"text\"`; you may leave the user a reminder with `tb remind \"text\" [--due YYYY-MM-DD|tomorrow]`. You never file, stop, resume or reorder work: do not run tb job, tb new, tb priority, tb stop or tb resume.",
                row.id
            );
            if let Some(message) = &row.pending_message {
                text.push('\n');
                text.push_str(message);
            }
            return Ok(text);
        }
        if row.orchestrator {
            let mut parts = vec![
                "Use the firstmate skill in orchestrator mode.".to_string(),
                format!(
                    "You are the orchestrator of session {} \"{}\" in {}.",
                    row.id, row.title, row.repo
                ),
            ];
            if !row.prompt.trim().is_empty() {
                parts.push(row.prompt.trim().to_string());
            }
            if !row.scratch && is_outside_git(Path::new(&row.repo)) {
                parts.push("This folder is not a git repo: pick the repo inside it that fits the task (ask the user if unsure) and work there; file workers with that repo.".to_string());
            }
            if row.scratch {
                parts.push("No repo was given: find the right repo (ask the user if unsure), then file workers with a repo per part, or a one-part job to work in that repo.".to_string());
            }
            parts.push("Work in parallel by default: each part that waits for nothing and does not touch the files of another part gets its own subagent inside this session, at most 4 at once on the whole machine; you connect the parts and check them. Do a small task alone. Use `tb job --file job.json` only for a part that needs another repo or its own session; your workers show inside your card.".to_string());
            parts.push(
                "`tb stop --all` and `tb resume --all` act only on your workers.".to_string(),
            );
            parts.push("Post short notes with `tb update \"text\"`.".to_string());
            parts.push("Show the tickets that wait with `tb next \"Ticket | why it waits\"`, one quoted part per ticket; each call replaces the list and `tb next --clear` empties it.".to_string());
            parts.push(REPORT_STEPS.to_string());
            return Ok(parts.join("\n"));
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
        parts.push(REPORT_STEPS.to_string());
        parts.push(
            "After planning, run `tb eta HH:MM` with the time you expect to finish (24-hour, local time); run it again when it slips."
                .to_string(),
        );
        parts.push(
            "Add reminders for the user with `tb remind \"text\" [--due YYYY-MM-DD|tomorrow]`."
                .to_string(),
        );
        Ok(parts.join("\n"))
    }

    async fn start_session(&self, id: i64) -> Outcome<()> {
        let (row, prompt, resume_id) = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let prompt = Self::first_prompt(connection, &row)?;
            let resume_id = if row.started_at.is_some() {
                store::claude_ids(connection, id)?.pop()
            } else {
                None
            };
            Ok((row, prompt, resume_id))
        })?;
        let are_files_back = self.put_back_work_files(id).await;
        let herdr = self.herdr_for(row.first_mate);
        let branch = format!("tb/{}-{}", row.id, slug(&row.title));
        let name = format!("tb-{}", row.id);
        let repo = PathBuf::from(&row.repo);
        let title = row.title.clone();
        let first_mate = row.first_mate;
        let made_before = match (&row.pane_id, &row.worktree, &row.workspace_id) {
            (Some(pane_id), Some(path), Some(workspace_id)) if !row.closed => Some((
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
            let kept_path = row.worktree.clone().map(PathBuf::from);
            let kept_branch = row.branch.clone();
            tokio::task::spawn_blocking(move || {
                if let Some(path) = kept_path {
                    herdr
                        .workspace_create(&path, &title)
                        .map(|workspace| (kept_branch, workspace))
                } else if first_mate {
                    std::fs::create_dir_all(&repo)?;
                    herdr
                        .workspace_create(&repo, &title)
                        .map(|workspace| (None, workspace))
                } else if is_outside_git(&repo) {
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
                "UPDATE sessions SET branch = ?1, worktree = ?2, workspace_id = ?3, pane_id = ?4, agent_name = ?5, closed = 0 WHERE id = ?6",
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
        let started_before = self.with_db(|connection| {
            let count: i64 = connection.query_row(
                "SELECT COUNT(*) FROM events WHERE session_id = ?1 AND kind = 'agent_started'
                 AND id > COALESCE((SELECT MAX(id) FROM events WHERE session_id = ?1 AND kind IN ('stopped', 'paused', 'reopened')), 0)",
                params![id],
                |row| row.get(0),
            )?;
            Ok(count > 0)
        })?;
        let mut needs_trust = false;
        if !started_before {
            let outcome = self
                .start_claude(id, row.first_mate, &pane, resume_id.as_deref())
                .await?;
            needs_trust = outcome == StartOutcome::NeedsTrust;
        }
        let words_are_out = row.dispatch && row.started_at.is_some();
        let first_text = if resume_id.is_some() || words_are_out {
            row.pending_message.clone()
        } else {
            Some(match &row.pending_message {
                Some(message) if !row.first_mate => format!("{prompt}\n{message}"),
                _ => prompt,
            })
        };
        self.type_first_prompt(id, row.first_mate, &pane, needs_trust, first_text)
            .await?;
        self.with_db(|connection| {
            if row.started_at.is_some() {
                let quiet_parent = store::parent_of_busy_worker(connection, id)?;
                let phase = match row.stop_phase.as_deref() {
                    _ if row.dispatch => "working",
                    remembered => remembered.unwrap_or("planning"),
                };
                let reopened =
                    phase == "final" && row.pending_message.is_some() && !row.first_mate;
                connection.execute(
                    "UPDATE sessions SET phase = ?1, reopened = ?3, error = NULL, state = 'working', pending_message = NULL WHERE id = ?2",
                    params![if reopened { "working" } else { phase }, id, reopened],
                )?;
                store::add_event(connection, id, "restarted", &name, self.now())?;
                self.tell_if_quiet_ended(connection, quiet_parent)?;
            } else {
                connection.execute(
                    "UPDATE sessions SET phase = CASE WHEN dispatch THEN 'working' ELSE 'planning' END, started_at = ?1, error = NULL, state = 'working', pending_message = NULL WHERE id = ?2",
                    params![self.now(), id],
                )?;
                store::add_event(connection, id, "started", &name, self.now())?;
            }
            Ok(())
        })?;
        if are_files_back {
            self.forget_work_files(id);
        }
        self.focus_if_asked(id).await;
        Ok(())
    }

    pub(crate) fn has_waiting_ticket(&self, connection: &Connection) -> Outcome<bool> {
        Ok(connection.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM sessions WHERE {} AND error IS NULL)",
                store::QUEUED_SQL
            ),
            [],
            |row| row.get(0),
        )?)
    }

    pub(crate) fn has_room_for_waiting_ticket(&self, free: u8) -> Outcome<bool> {
        self.with_db(|connection| Ok(self.next_in_queue(connection, free)?.is_some()))
    }

    fn next_in_queue(&self, connection: &Connection, free: u8) -> Outcome<Option<i64>> {
        if free < self.inner.config.min_free_percent {
            return Ok(None);
        }
        let load = self.queue_load(connection)?;
        let who = if load.running >= self.inner.config.max_running {
            "AND first_mate = 1".to_string()
        } else if i64::from(free) >= load.needs_percent {
            String::new()
        } else if load.starting > 0 {
            "AND first_mate = 1".to_string()
        } else {
            format!(
                "AND (first_mate = 1 OR {} OR {})",
                store::RESUMED_BY_HAND_SQL,
                store::MADE_BY_HAND_SQL
            )
        };
        Ok(connection
            .query_row(
                &format!(
                    "SELECT id FROM sessions WHERE {} AND error IS NULL {who} ORDER BY first_mate DESC, priority DESC, id LIMIT 1",
                    store::QUEUED_SQL
                ),
                [],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(crate) fn queue_load(&self, connection: &Connection) -> Outcome<QueueLoad> {
        let running: i64 = connection.query_row(
            &format!(
                "SELECT COUNT(*) FROM sessions WHERE held != 0 OR ({} AND first_mate = 0 AND state IS NOT 'gone' AND asleep_at IS NULL)",
                store::RUNNING_SQL
            ),
            [],
            |row| row.get(0),
        )?;
        let starting: i64 = connection.query_row(
            &format!(
                "SELECT COUNT(*) FROM sessions WHERE held != 0 OR ({} AND first_mate = 0 AND EXISTS (SELECT 1 FROM events e WHERE e.session_id = sessions.id AND e.kind IN ('started', 'restarted') AND e.at > ?1))",
                store::RUNNING_SQL
            ),
            params![self.now() - START_SETTLE_SECS],
            |row| row.get(0),
        )?;
        let floor = i64::from(self.inner.config.min_free_percent);
        let needs_percent = if self.inner.config.total_ram_mb > 0 && running > 0 {
            let cost =
                (store::START_RAM_MB as u64 * 100).div_ceil(self.inner.config.total_ram_mb) as i64;
            floor + cost * (starting + 1)
        } else {
            floor
        };
        Ok(QueueLoad {
            running: running as usize,
            starting,
            needs_percent,
        })
    }

    fn room_for_runs(&self, free: u8) -> u64 {
        let spare_percent = u64::from(free.saturating_sub(self.inner.config.min_free_percent));
        self.inner.config.total_ram_mb * spare_percent / 100 / store::START_RAM_MB as u64
    }

    pub(crate) async fn run_queue(&self) {
        let _guard = self.inner.tick_lock.lock().await;
        loop {
            let free = self.inner.deps.memory.free_percent();
            let next = self.with_db(|connection| self.next_in_queue(connection, free));
            let Ok(Some(id)) = next else { break };
            if let Err(fail) = self.start_session(id).await {
                let text = fail.text();
                let _ = self.with_db(|connection| {
                    let quiet_parent = store::parent_of_busy_worker(connection, id)?;
                    connection.execute(
                        "UPDATE sessions SET error = ?1 WHERE id = ?2",
                        params![text, id],
                    )?;
                    store::add_event(connection, id, "error", &text, self.now())?;
                    self.tell_if_quiet_ended(connection, quiet_parent)
                });
            }
            self.changed("sessions");
        }
    }

    pub fn retry(&self, id: i64) -> Outcome<Value> {
        let (value, is_launch) = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if !row.queued() {
                return Err(Fail::Bad("only a queued session can be retried".into()));
            }
            let is_launch = row.dispatch && row.started_at.is_none() && row.error.is_some();
            connection.execute(
                "UPDATE sessions SET error = NULL, held = ?2 WHERE id = ?1",
                params![id, if is_launch { store::NOT_SENT } else { 0 }],
            )?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok((store::session_json(connection, &row)?, is_launch))
        })?;
        if is_launch {
            self.launch(id, std::time::Duration::ZERO);
        } else {
            self.kick();
        }
        Ok(value)
    }

    fn first_mate_running(&self) -> bool {
        let running = self.with_db(|connection| {
            Ok(connection.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM sessions WHERE {} AND closed = 0 AND first_mate = 1)",
                    store::RUNNING_SQL
                ),
                [],
                |row| row.get::<_, bool>(0),
            )?)
        });
        matches!(running, Ok(true))
    }

    fn mark_gone_worker(&self, connection: &Connection, row: &SessionRow) -> Outcome<bool> {
        let last_start: Option<i64> = connection.query_row(
            "SELECT MAX(at) FROM events WHERE session_id = ?1 AND kind IN ('started', 'restarted', 'linked')",
            params![row.id],
            |row| row.get(0),
        )?;
        let had_time_to_show = last_start
            .max(row.started_at)
            .is_some_and(|started_at| self.now() - started_at > GONE_AFTER_SECS);
        if row.first_mate || row.state.as_deref() == Some("gone") || !had_time_to_show {
            return Ok(false);
        }
        let quiet_parent = store::parent_of_busy_worker(connection, row.id)?;
        connection.execute(
            "UPDATE sessions SET state = 'gone' WHERE id = ?1",
            params![row.id],
        )?;
        self.tell_if_quiet_ended(connection, quiet_parent)?;
        if row.dispatch {
            let has_reply_open = row.waiting_source.as_deref() == Some(Wait::Reply.name());
            if row.waiting_source.is_some() && !has_reply_open {
                self.set_waiting(connection, row, None)?;
            }
            if row.result.is_none() && !has_reply_open {
                self.tell_waiting(&row.title);
            }
        }
        Ok(true)
    }

    fn is_box_closed(
        &self,
        connection: &Connection,
        row: &SessionRow,
        blocked: bool,
    ) -> Outcome<bool> {
        let has_box = matches!(
            row.waiting_source.as_deref(),
            Some("ask" | "permission" | "notify")
        );
        if !row.dispatch || blocked || !has_box {
            return Ok(false);
        }
        let asked_at: Option<i64> = connection.query_row(
            "SELECT MAX(at) FROM events WHERE session_id = ?1 AND kind = 'waiting'",
            params![row.id],
            |found| found.get(0),
        )?;
        Ok(asked_at.is_none_or(|at| self.now() - at >= BOX_SETTLE_SECS))
    }

    pub(crate) async fn poll_herdr(&self) {
        let herdr = self.inner.deps.herdr.clone();
        let Ok(Ok(task_agents)) = tokio::task::spawn_blocking(move || herdr.agent_list()).await
        else {
            return;
        };
        let mate_agents: Vec<AgentInfo> = if !self.mate_has_own_herdr() {
            task_agents.clone()
        } else if !self.first_mate_running() {
            Vec::new()
        } else {
            let mate_herdr = self.inner.mate_herdr.clone();
            match tokio::task::spawn_blocking(move || mate_herdr.agent_list()).await {
                Ok(Ok(agents)) => agents,
                _ => Vec::new(),
            }
        };
        let mut without_name = Vec::new();
        let any_change = self.with_db(|connection| {
            let mut any_change = false;
            let rows = store::sessions_where(
                connection,
                &format!("WHERE {} AND closed = 0 AND held = 0", store::RUNNING_SQL),
                &[],
            )?;
            for row in rows {
                let Some(pane) = &row.pane_id else { continue };
                let agents = if row.first_mate {
                    &mate_agents
                } else {
                    &task_agents
                };
                let agent = agents.iter().find(|candidate| &candidate.pane_id == pane);
                if row.asleep_at.is_some() {
                    continue;
                }
                let Some(agent) = agent else {
                    any_change |= self.mark_gone_worker(connection, &row)?;
                    any_change |= self.end_second_run(connection, &row, None)?;
                    continue;
                };
                let name = format!("tb-{}", row.id);
                if row.dispatch && agent.name != name {
                    without_name.push((pane.clone(), name));
                }
                let state = match agent.state {
                    AgentState::Idle => "idle",
                    AgentState::Working => "working",
                    AgentState::Blocked => "blocked",
                    AgentState::Done => "idle",
                    AgentState::Unknown => "unknown",
                };
                let is_before_first_step = row.dispatch
                    && state == "idle"
                    && row.state.as_deref() == Some("working")
                    && row
                        .active_at
                        .is_some_and(|at| self.now() - at < ANSWER_SETTLE_SECS);
                if row.state.as_deref() != Some(state) && !is_before_first_step {
                    connection.execute(
                        "UPDATE sessions SET state = ?1, active_at = ?3, error = CASE WHEN dispatch AND ?1 = 'working' THEN NULL ELSE error END WHERE id = ?2",
                        params![state, row.id, self.now()],
                    )?;
                    any_change = true;
                }
                any_change |= self.start_second_run(connection, &row, agent.state)?;
                any_change |= self.end_second_run(connection, &row, Some(agent.state))?;
                let blocked = agent.state == AgentState::Blocked;
                match (blocked, row.waiting_source.as_deref()) {
                    (true, None | Some("notify"))
                        if row.waiting_source.is_none()
                            || !store::waiting_is_shown(connection, row.id)? =>
                    {
                        self.set_waiting(connection, &row, Some(Wait::Herdr))?;
                        any_change = true;
                    }
                    (false, Some("herdr")) => {
                        self.set_waiting(connection, &row, None)?;
                        any_change = true;
                    }
                    _ if self.is_box_closed(connection, &row, blocked)? => {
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
        if without_name.is_empty() {
            return;
        }
        let herdr = self.inner.deps.herdr.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for (pane, name) in without_name {
                if let Err(error) = herdr.agent_rename(&pane, &name) {
                    eprintln!("tb: naming the window of {name} failed: {error:#}");
                }
            }
        })
        .await;
    }

    fn idle_final_sessions(&self, cutoff: i64) -> Outcome<Vec<(i64, bool, Option<String>)>> {
        self.with_db(|connection| {
            let mut statement = connection.prepare(IDLE_FINAL_SQL)?;
            let rows = statement
                .query_map(params![cutoff], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    pub(crate) async fn sweep_idle_final(&self) {
        let cutoff = self.now() - self.inner.config.final_idle_secs;
        let Ok(idle) = self.idle_final_sessions(cutoff) else {
            return;
        };
        if idle.is_empty() {
            return;
        }
        let herdr = self.inner.deps.herdr.clone();
        let Ok(Ok(agents)) = tokio::task::spawn_blocking(move || herdr.agent_list()).await else {
            return;
        };
        for (id, _, _) in idle {
            let _guard = self.inner.tick_lock.lock().await;
            let cutoff = self.now() - self.inner.config.final_idle_secs;
            let Ok(still_idle) = self.idle_final_sessions(cutoff) else {
                continue;
            };
            let Some((_, working, pane)) =
                still_idle.into_iter().find(|(other, _, _)| *other == id)
            else {
                continue;
            };
            let agent_alive = pane
                .as_deref()
                .is_some_and(|pane| agents.iter().any(|agent| agent.pane_id == pane));
            if working && agent_alive {
                continue;
            }
            if let Err(fail) = self.mark_done_locked(id).await {
                eprintln!("tb: auto done of session {id} failed: {fail:?}");
            }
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
            self.save_page(id, path).await;
        }
    }

    async fn save_live_pages_of_session(&self, session_id: i64) {
        let live = self.with_db(|connection| {
            let mut statement = connection
                .prepare("SELECT id, path FROM pages WHERE state = 'live' AND session_id = ?1")?;
            let rows = statement
                .query_map(params![session_id], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        });
        let Ok(live) = live else { return };
        for (id, path) in live {
            self.save_page(id, path).await;
        }
    }

    async fn save_page(&self, id: i64, path: String) {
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
            let updated = self.with_db(|connection| {
                Ok(connection.execute(
                    "UPDATE pages SET state = 'saved', saved_path = ?1 WHERE id = ?2",
                    params![dest.display().to_string(), id],
                )?)
            });
            if matches!(updated, Ok(0)) {
                let _ = std::fs::remove_file(&dest);
            }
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
