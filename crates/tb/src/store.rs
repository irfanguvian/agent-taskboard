use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS groups (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS folders (
  id INTEGER PRIMARY KEY,
  group_id INTEGER NOT NULL REFERENCES groups(id),
  path TEXT NOT NULL UNIQUE,
  pos INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS jobs (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  repo TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  repo TEXT NOT NULL,
  group_id INTEGER NOT NULL REFERENCES groups(id),
  job_id INTEGER REFERENCES jobs(id),
  prompt TEXT NOT NULL DEFAULT '',
  scope TEXT,
  goal TEXT,
  done_check TEXT,
  phase TEXT NOT NULL DEFAULT 'backlog',
  state TEXT,
  waiting_source TEXT,
  error TEXT,
  branch TEXT,
  worktree TEXT,
  workspace_id TEXT,
  pane_id TEXT,
  agent_name TEXT,
  first_mate INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  ended_at INTEGER
);
CREATE INDEX IF NOT EXISTS sessions_by_pane ON sessions(pane_id);
CREATE TABLE IF NOT EXISTS claude_ids (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  claude_id TEXT NOT NULL,
  at INTEGER NOT NULL,
  UNIQUE(session_id, claude_id)
);
CREATE TABLE IF NOT EXISTS pages (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  path TEXT NOT NULL,
  state TEXT NOT NULL,
  touched_at INTEGER NOT NULL,
  saved_path TEXT,
  UNIQUE(session_id, path)
);
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  kind TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  at INTEGER NOT NULL
);
";

pub const PHASES: [&str; 6] = [
    "backlog",
    "planning",
    "working",
    "reviewing",
    "final",
    "done",
];
pub const SESSION_PHASES: [&str; 4] = ["planning", "working", "reviewing", "final"];

pub fn open(path: &Path) -> anyhow::Result<Connection> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    connection.execute_batch(SCHEMA)?;
    let has_first_mate: i64 = connection.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'first_mate'",
        [],
        |row| row.get(0),
    )?;
    if has_first_mate == 0 {
        connection.execute_batch(
            "ALTER TABLE sessions ADD COLUMN first_mate INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    let has_tries: i64 = connection.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('pages') WHERE name = 'tries'",
        [],
        |row| row.get(0),
    )?;
    if has_tries == 0 {
        connection
            .execute_batch("ALTER TABLE pages ADD COLUMN tries INTEGER NOT NULL DEFAULT 0")?;
    }
    Ok(connection)
}

pub struct SessionRow {
    pub id: i64,
    pub title: String,
    pub repo: String,
    pub group_id: i64,
    pub job_id: Option<i64>,
    pub prompt: String,
    pub scope: Option<String>,
    pub goal: Option<String>,
    pub done_check: Option<String>,
    pub phase: String,
    pub state: Option<String>,
    pub waiting_source: Option<String>,
    pub error: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub workspace_id: Option<String>,
    pub pane_id: Option<String>,
    pub agent_name: Option<String>,
    pub first_mate: bool,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

pub const SESSION_COLUMNS: &str = "id, title, repo, group_id, job_id, prompt, scope, goal, done_check, phase, state, waiting_source, error, branch, worktree, workspace_id, pane_id, agent_name, created_at, started_at, ended_at, first_mate";

impl SessionRow {
    pub fn from_row(row: &Row) -> rusqlite::Result<SessionRow> {
        Ok(SessionRow {
            id: row.get(0)?,
            title: row.get(1)?,
            repo: row.get(2)?,
            group_id: row.get(3)?,
            job_id: row.get(4)?,
            prompt: row.get(5)?,
            scope: row.get(6)?,
            goal: row.get(7)?,
            done_check: row.get(8)?,
            phase: row.get(9)?,
            state: row.get(10)?,
            waiting_source: row.get(11)?,
            error: row.get(12)?,
            branch: row.get(13)?,
            worktree: row.get(14)?,
            workspace_id: row.get(15)?,
            pane_id: row.get(16)?,
            agent_name: row.get(17)?,
            created_at: row.get(18)?,
            started_at: row.get(19)?,
            ended_at: row.get(20)?,
            first_mate: row.get::<_, i64>(21)? != 0,
        })
    }

    pub fn queued(&self) -> bool {
        self.started_at.is_none() && self.phase == "backlog"
    }

    pub fn running(&self) -> bool {
        self.started_at.is_some() && self.phase != "done"
    }
}

pub fn session(connection: &Connection, id: i64) -> anyhow::Result<Option<SessionRow>> {
    Ok(connection
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1"),
            params![id],
            SessionRow::from_row,
        )
        .optional()?)
}

pub fn sessions_where(
    connection: &Connection,
    clause: &str,
    args: &[&dyn rusqlite::ToSql],
) -> anyhow::Result<Vec<SessionRow>> {
    let mut statement =
        connection.prepare(&format!("SELECT {SESSION_COLUMNS} FROM sessions {clause}"))?;
    let rows = statement.query_map(args, SessionRow::from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn session_by_pane(connection: &Connection, pane: &str) -> anyhow::Result<Option<SessionRow>> {
    Ok(sessions_where(
        connection,
        "WHERE pane_id = ?1 AND phase != 'done' ORDER BY id DESC LIMIT 1",
        &[&pane],
    )?
    .into_iter()
    .next())
}

pub fn claude_ids(connection: &Connection, session_id: i64) -> anyhow::Result<Vec<String>> {
    let mut statement =
        connection.prepare("SELECT claude_id FROM claude_ids WHERE session_id = ?1 ORDER BY id")?;
    let rows = statement.query_map(params![session_id], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn pages_json(connection: &Connection, session_id: i64) -> anyhow::Result<Vec<Value>> {
    let mut statement = connection.prepare(
        "SELECT id, path, state, touched_at FROM pages WHERE session_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map(params![session_id], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "path": row.get::<_, String>(1)?,
            "state": row.get::<_, String>(2)?,
            "touched_at": row.get::<_, i64>(3)?,
        }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "/._-+:@~".contains(character))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

pub fn session_json(connection: &Connection, row: &SessionRow) -> anyhow::Result<Value> {
    let ids = claude_ids(connection, row.id)?;
    let current = ids.last().cloned();
    let focus = row
        .agent_name
        .as_ref()
        .map(|name| format!("herdr agent focus {name}"));
    let resume = match (&row.worktree, &current) {
        (Some(worktree), Some(claude_id)) => Some(format!(
            "cd {} && claude --dangerously-skip-permissions --resume {}",
            shell_quote(worktree),
            shell_quote(claude_id)
        )),
        _ => None,
    };
    Ok(json!({
        "id": row.id,
        "title": row.title,
        "repo": row.repo,
        "group_id": row.group_id,
        "job_id": row.job_id,
        "prompt": row.prompt,
        "scope": row.scope,
        "goal": row.goal,
        "done_check": row.done_check,
        "phase": row.phase,
        "queued": row.queued(),
        "state": row.state,
        "waiting": row.waiting_source.is_some(),
        "waiting_source": row.waiting_source,
        "error": row.error,
        "branch": row.branch,
        "worktree": row.worktree,
        "workspace_id": row.workspace_id,
        "pane_id": row.pane_id,
        "agent_name": row.agent_name,
        "first_mate": row.first_mate,
        "claude_session_id": current,
        "claude_session_ids": ids,
        "pages": pages_json(connection, row.id)?,
        "copy": {"focus": focus, "resume": resume},
        "created_at": row.created_at,
        "started_at": row.started_at,
        "ended_at": row.ended_at,
    }))
}

pub fn add_event(
    connection: &Connection,
    session_id: i64,
    kind: &str,
    detail: &str,
    at: i64,
) -> anyhow::Result<()> {
    connection.execute(
        "INSERT INTO events (session_id, kind, detail, at) VALUES (?1, ?2, ?3, ?4)",
        params![session_id, kind, detail, at],
    )?;
    Ok(())
}

pub fn group_json(connection: &Connection, id: i64) -> anyhow::Result<Option<Value>> {
    let name: Option<String> = connection
        .query_row(
            "SELECT name FROM groups WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(name) = name else { return Ok(None) };
    let mut statement =
        connection.prepare("SELECT path FROM folders WHERE group_id = ?1 ORDER BY pos, id")?;
    let folders = statement
        .query_map(params![id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let count = |clause: &str| -> rusqlite::Result<i64> {
        connection.query_row(
            &format!("SELECT COUNT(*) FROM sessions WHERE group_id = ?1 AND {clause}"),
            params![id],
            |row| row.get(0),
        )
    };
    Ok(Some(json!({
        "id": id,
        "name": name,
        "folders": folders,
        "running": count("started_at IS NOT NULL AND phase != 'done'")?,
        "queued": count("started_at IS NULL AND phase = 'backlog'")?,
        "waiting": count("waiting_source IS NOT NULL AND phase != 'done'")?,
    })))
}
