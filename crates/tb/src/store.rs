use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::step::{self, Facts};
use crate::{activity, audit, dispatch, results};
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
  ended_at INTEGER,
  stopped INTEGER NOT NULL DEFAULT 0,
  closed INTEGER NOT NULL DEFAULT 0,
  priority INTEGER NOT NULL DEFAULT 0,
  last_screen TEXT,
  ram_mb INTEGER,
  ram_peak_mb INTEGER,
  eta_at INTEGER,
  stop_phase TEXT,
  pending_message TEXT,
  orchestrator INTEGER NOT NULL DEFAULT 0,
  parent_id INTEGER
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
CREATE TABLE IF NOT EXISTS reminders (
  id INTEGER PRIMARY KEY,
  text TEXT NOT NULL,
  due TEXT,
  session_id INTEGER REFERENCES sessions(id),
  created_at INTEGER NOT NULL,
  cleared_at INTEGER
);
CREATE TABLE IF NOT EXISTS updates (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id),
  text TEXT NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS updates_by_session ON updates(session_id);
CREATE TABLE IF NOT EXISTS pane_titles (
  pane TEXT PRIMARY KEY,
  terminal TEXT NOT NULL,
  title TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS projects (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  folder TEXT NOT NULL,
  line TEXT NOT NULL DEFAULT '',
  match_words TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS project_folders (
  path TEXT PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id),
  takes_inside INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS buttons (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  icon TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'run',
  project_id INTEGER REFERENCES projects(id),
  prompt TEXT NOT NULL,
  last_run_at INTEGER
);
CREATE TABLE IF NOT EXISTS settings (
  name TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS own_sessions (
  pane TEXT PRIMARY KEY,
  claude_id TEXT NOT NULL,
  question TEXT,
  waiting_at INTEGER,
  result TEXT,
  is_busy INTEGER NOT NULL DEFAULT 0,
  read_at INTEGER
);
CREATE TABLE IF NOT EXISTS audits (
  project_id INTEGER PRIMARY KEY REFERENCES projects(id),
  in_line INTEGER,
  is_approved INTEGER NOT NULL DEFAULT 0,
  session_id INTEGER,
  run_model TEXT,
  model TEXT,
  result TEXT,
  checked_at INTEGER
);
CREATE TABLE IF NOT EXISTS file_edits (
  root TEXT NOT NULL,
  claude_id TEXT NOT NULL,
  at INTEGER NOT NULL,
  PRIMARY KEY (root, claude_id)
);
CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  claude_id TEXT NOT NULL,
  path TEXT NOT NULL,
  UNIQUE(claude_id, path)
);
CREATE TABLE IF NOT EXISTS page_records (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '',
  group_name TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL DEFAULT '',
  at INTEGER NOT NULL DEFAULT 0,
  answered_at INTEGER,
  file_time INTEGER,
  opened_at INTEGER,
  kept INTEGER NOT NULL DEFAULT 0,
  deleted_at INTEGER,
  result TEXT,
  answers TEXT NOT NULL DEFAULT '[]',
  text TEXT NOT NULL DEFAULT '',
  scripts TEXT NOT NULL DEFAULT ''
);
";

const ADDED_SESSION_COLUMNS: [(&str, &str); 34] = [
    ("paused_at", "INTEGER"),
    ("pause_note", "TEXT"),
    ("reopened", "INTEGER NOT NULL DEFAULT 0"),
    ("stopped", "INTEGER NOT NULL DEFAULT 0"),
    ("closed", "INTEGER NOT NULL DEFAULT 0"),
    ("priority", "INTEGER NOT NULL DEFAULT 0"),
    ("last_screen", "TEXT"),
    ("ram_mb", "INTEGER"),
    ("ram_peak_mb", "INTEGER"),
    ("eta_at", "INTEGER"),
    ("stop_phase", "TEXT"),
    ("pending_message", "TEXT"),
    ("orchestrator", "INTEGER NOT NULL DEFAULT 0"),
    ("parent_id", "INTEGER"),
    ("scratch", "INTEGER NOT NULL DEFAULT 0"),
    ("active_at", "INTEGER"),
    ("activity", "TEXT"),
    ("activity_at", "INTEGER"),
    ("background", "TEXT"),
    ("dispatch", "INTEGER NOT NULL DEFAULT 0"),
    ("held", "INTEGER NOT NULL DEFAULT 0"),
    ("button_id", "INTEGER"),
    ("by_itself", "INTEGER NOT NULL DEFAULT 0"),
    ("question", "TEXT"),
    ("result", "TEXT"),
    ("code", "INTEGER NOT NULL DEFAULT 0"),
    ("busy_since", "INTEGER"),
    ("asleep_at", "INTEGER"),
    ("folded_into", "INTEGER"),
    ("audit", "INTEGER NOT NULL DEFAULT 0"),
    ("report", "TEXT"),
    ("has_changes", "INTEGER NOT NULL DEFAULT 0"),
    ("has_review", "INTEGER NOT NULL DEFAULT 0"),
    ("shows_page", "INTEGER NOT NULL DEFAULT 0"),
];

const FOLD_OLD_WORKERS_SQL: &str = "UPDATE sessions SET parent_id = (SELECT MAX(id) FROM sessions WHERE first_mate = 1) WHERE job_id IS NOT NULL AND first_mate = 0 AND parent_id IS NULL";

const MERGE_SAME_NAME_GROUPS_SQL: &str = "
CREATE TEMP TABLE group_keepers AS
  SELECT own.id AS id, MIN(other.id) AS keep
  FROM groups AS own JOIN groups AS other ON other.name = own.name COLLATE NOCASE
  GROUP BY own.id HAVING MIN(other.id) < own.id;
UPDATE folders SET group_id = (SELECT keep FROM group_keepers WHERE group_keepers.id = folders.group_id)
  WHERE group_id IN (SELECT id FROM group_keepers);
UPDATE sessions SET group_id = (SELECT keep FROM group_keepers WHERE group_keepers.id = sessions.group_id)
  WHERE group_id IN (SELECT id FROM group_keepers);
DELETE FROM groups WHERE id IN (SELECT id FROM group_keepers);
DROP TABLE group_keepers;
CREATE UNIQUE INDEX IF NOT EXISTS groups_by_name ON groups(name COLLATE NOCASE);
";

const ADDED_OTHER_COLUMNS: [(&str, &str, &str); 13] = [
    ("pages", "tries", "INTEGER NOT NULL DEFAULT 0"),
    ("pages", "verdict", "INTEGER NOT NULL DEFAULT 0"),
    ("updates", "author", "TEXT NOT NULL DEFAULT 'mate'"),
    ("buttons", "repeats", "INTEGER NOT NULL DEFAULT 0"),
    ("buttons", "every_hours", "INTEGER NOT NULL DEFAULT 3"),
    ("buttons", "from_minute", "INTEGER NOT NULL DEFAULT 600"),
    ("buttons", "until_minute", "INTEGER NOT NULL DEFAULT 1320"),
    ("buttons", "days", "TEXT NOT NULL DEFAULT '1111100'"),
    ("buttons", "plan_saved_at", "INTEGER"),
    ("own_sessions", "has_changes", "INTEGER NOT NULL DEFAULT 0"),
    ("own_sessions", "has_review", "INTEGER NOT NULL DEFAULT 0"),
    ("own_sessions", "shows_page", "INTEGER NOT NULL DEFAULT 0"),
    ("own_sessions", "is_started", "INTEGER NOT NULL DEFAULT 1"),
];

pub(crate) const STARTED_BY_BOARD_SQL: &str = "(SELECT kind FROM events WHERE session_id = sessions.id AND kind IN ('agent_started', 'linked') ORDER BY id DESC LIMIT 1) IS NOT 'linked'";
pub const RUNNING_SQL: &str = "started_at IS NOT NULL AND phase NOT IN ('backlog', 'done')";
pub const QUEUED_SQL: &str = "phase = 'backlog' AND stopped = 0 AND held = 0";
pub(crate) const NOT_SENT: i64 = 1;
pub(crate) const BEING_SENT: i64 = 2;
pub(crate) const WAKING: i64 = 3;
pub const BY_HAND: &str = "by hand";
pub const RESUMED_BY_HAND_SQL: &str = "COALESCE((SELECT detail FROM events WHERE session_id = sessions.id AND kind IN ('resumed', 'reopened') ORDER BY id DESC LIMIT 1), '') = 'by hand'";
pub const MADE_BY_HAND_SQL: &str = "(started_at IS NULL AND EXISTS (SELECT 1 FROM events WHERE session_id = sessions.id AND kind = 'created' AND detail = 'by hand'))";
const RUN_SAMPLE: i64 = 20;
pub const START_RAM_MB: i64 = 500;

pub const UP_NEXT_AUTHOR: &str = "next";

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
    for (table, name, definition) in ADDED_OTHER_COLUMNS {
        let present: i64 = connection.query_row(
            &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = ?1"),
            params![name],
            |row| row.get(0),
        )?;
        if present == 0 {
            connection.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {name} {definition}"
            ))?;
        }
    }
    for (name, definition) in ADDED_SESSION_COLUMNS {
        let present: i64 = connection.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        if present == 0 {
            connection.execute_batch(&format!(
                "ALTER TABLE sessions ADD COLUMN {name} {definition}"
            ))?;
            if name == "parent_id" {
                connection.execute_batch(FOLD_OLD_WORKERS_SQL)?;
            }
        }
    }
    let transaction = connection.unchecked_transaction()?;
    transaction.execute_batch(MERGE_SAME_NAME_GROUPS_SQL)?;
    transaction.commit()?;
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
    pub stopped: bool,
    pub closed: bool,
    pub priority: i64,
    pub last_screen: Option<String>,
    pub ram_mb: Option<i64>,
    pub ram_peak_mb: Option<i64>,
    pub eta_at: Option<i64>,
    pub stop_phase: Option<String>,
    pub pending_message: Option<String>,
    pub orchestrator: bool,
    pub parent_id: Option<i64>,
    pub scratch: bool,
    pub activity: Option<String>,
    pub activity_at: Option<i64>,
    pub background: Option<String>,
    pub paused_at: Option<i64>,
    pub pause_note: Option<String>,
    pub reopened: bool,
    pub dispatch: bool,
    pub held: i64,
    pub button_id: Option<i64>,
    pub by_itself: bool,
    pub question: Option<String>,
    pub result: Option<String>,
    pub code: bool,
    pub busy_since: Option<i64>,
    pub asleep_at: Option<i64>,
    pub active_at: Option<i64>,
    pub audit: i64,
    pub facts: Facts,
}

pub const SESSION_COLUMNS: &str = "id, title, repo, group_id, job_id, prompt, scope, goal, done_check, phase, state, waiting_source, error, branch, worktree, workspace_id, pane_id, agent_name, created_at, started_at, ended_at, first_mate, stopped, closed, priority, last_screen, ram_mb, ram_peak_mb, eta_at, stop_phase, pending_message, orchestrator, parent_id, scratch, activity, activity_at, background, paused_at, pause_note, reopened, dispatch, held, button_id, by_itself, question, result, code, busy_since, asleep_at, active_at, audit, has_changes, has_review, shows_page";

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
            stopped: row.get::<_, i64>(22)? != 0,
            closed: row.get::<_, i64>(23)? != 0,
            priority: row.get(24)?,
            last_screen: row.get(25)?,
            ram_mb: row.get(26)?,
            ram_peak_mb: row.get(27)?,
            eta_at: row.get(28)?,
            stop_phase: row.get(29)?,
            pending_message: row.get(30)?,
            orchestrator: row.get::<_, i64>(31)? != 0,
            parent_id: row.get(32)?,
            scratch: row.get::<_, i64>(33)? != 0,
            activity: row.get(34)?,
            activity_at: row.get(35)?,
            background: row.get(36)?,
            paused_at: row.get(37)?,
            pause_note: row.get(38)?,
            reopened: row.get::<_, i64>(39)? != 0,
            dispatch: row.get::<_, i64>(40)? != 0,
            held: row.get(41)?,
            button_id: row.get(42)?,
            by_itself: row.get::<_, i64>(43)? != 0,
            question: row.get(44)?,
            result: row.get(45)?,
            code: row.get::<_, i64>(46)? != 0,
            busy_since: row.get(47)?,
            asleep_at: row.get(48)?,
            active_at: row.get(49)?,
            audit: row.get(50)?,
            facts: Facts {
                has_changes: row.get(51)?,
                has_review: row.get(52)?,
                shows_page: row.get(53)?,
            },
        })
    }

    pub fn queued(&self) -> bool {
        self.phase == "backlog" && !self.stopped && self.held == 0
    }

    pub fn running(&self) -> bool {
        self.started_at.is_some() && self.phase != "done" && self.phase != "backlog"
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
        "WHERE pane_id = ?1 AND phase != 'done' AND closed = 0 ORDER BY id DESC LIMIT 1",
        &[&pane],
    )?
    .into_iter()
    .next())
}

pub fn is_opened_by_hand(connection: &Connection, id: i64) -> anyhow::Result<bool> {
    Ok(connection.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ?1 AND NOT ({STARTED_BY_BOARD_SQL}))"
        ),
        params![id],
        |row| row.get(0),
    )?)
}

fn is_queued_and(connection: &Connection, row: &SessionRow, rule: &str) -> anyhow::Result<bool> {
    if !row.queued() {
        return Ok(false);
    }
    Ok(connection.query_row(
        &format!("SELECT {rule} FROM sessions WHERE id = ?1"),
        params![row.id],
        |row| row.get(0),
    )?)
}

pub fn waiting_is_shown(connection: &Connection, id: i64) -> anyhow::Result<bool> {
    Ok(connection.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ?1 AND {})",
            activity::WAITING_SHOWN_SQL
        ),
        params![id],
        |row| row.get(0),
    )?)
}

pub fn parent_of_busy_worker(connection: &Connection, id: i64) -> anyhow::Result<Option<i64>> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT parent_id FROM sessions WHERE id = ?1 AND parent_id IS NOT NULL AND {}",
                activity::BUSY_WORKER_SQL
            ),
            params![id],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn claude_ids(connection: &Connection, session_id: i64) -> anyhow::Result<Vec<String>> {
    let mut statement =
        connection.prepare("SELECT claude_id FROM claude_ids WHERE session_id = ?1 ORDER BY id")?;
    let rows = statement.query_map(params![session_id], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn note_newest_claude(
    connection: &Connection,
    session_id: i64,
    claude_id: &str,
    now: i64,
) -> anyhow::Result<()> {
    connection.execute(
        "DELETE FROM claude_ids WHERE session_id = ?1 AND claude_id = ?2",
        params![session_id, claude_id],
    )?;
    connection.execute(
        "INSERT INTO claude_ids (session_id, claude_id, at) VALUES (?1, ?2, ?3)",
        params![session_id, claude_id, now],
    )?;
    Ok(())
}

pub fn pages_json(connection: &Connection, session_id: i64) -> anyhow::Result<Vec<Value>> {
    let mut statement = connection.prepare(
        "SELECT id, path, state, touched_at, verdict FROM pages WHERE session_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map(params![session_id], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "path": row.get::<_, String>(1)?,
            "state": row.get::<_, String>(2)?,
            "touched_at": row.get::<_, i64>(3)?,
            "verdict": row.get::<_, i64>(4)? != 0,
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

pub struct RunStats {
    pub median_run_secs: Option<i64>,
}

fn median(mut values: Vec<i64>) -> Option<i64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        length if length % 2 == 1 => Some(values[middle]),
        _ => Some((values[middle - 1] + values[middle]).div_euclid(2)),
    }
}

fn last_finished_values(connection: &Connection, column: &str) -> anyhow::Result<Vec<i64>> {
    let mut statement = connection.prepare(&format!(
        "SELECT {column} FROM sessions WHERE phase = 'done' AND first_mate = 0 AND dispatch = 0 AND started_at IS NOT NULL AND ended_at IS NOT NULL AND {column} IS NOT NULL ORDER BY ended_at DESC, id DESC LIMIT ?1"
    ))?;
    let rows = statement.query_map(params![RUN_SAMPLE], |row| row.get::<_, i64>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn run_stats(connection: &Connection) -> anyhow::Result<RunStats> {
    Ok(RunStats {
        median_run_secs: median(last_finished_values(connection, "(ended_at - started_at)")?),
    })
}

pub fn session_json(connection: &Connection, row: &SessionRow) -> anyhow::Result<Value> {
    session_json_with(connection, row, &run_stats(connection)?)
}

fn eta_json(row: &SessionRow, stats: &RunStats) -> Value {
    if row.phase == "done" || row.first_mate || row.dispatch {
        return Value::Null;
    }
    if let Some(at) = row.eta_at {
        return json!({"at": at, "guess": false});
    }
    match (row.running(), row.started_at, stats.median_run_secs) {
        (true, Some(started), Some(run)) => json!({"at": started + run, "guess": true}),
        _ => Value::Null,
    }
}

pub fn session_json_with(
    connection: &Connection,
    row: &SessionRow,
    stats: &RunStats,
) -> anyhow::Result<Value> {
    Ok(sessions_json(connection, std::slice::from_ref(row), stats)?
        .pop()
        .unwrap_or(Value::Null))
}

struct Family {
    parents: HashMap<i64, Value>,
    workers: HashMap<i64, Vec<Value>>,
    waiting_since: HashMap<i64, Option<i64>>,
    up_next: HashMap<i64, Value>,
    projects: HashMap<i64, i64>,
    older: HashMap<i64, Vec<Value>>,
}

fn family_of(connection: &Connection, rows: &[SessionRow]) -> anyhow::Result<Family> {
    let ids = json!(rows.iter().map(|row| row.id).collect::<Vec<_>>()).to_string();
    let parent_ids = json!(
        rows.iter()
            .filter_map(|row| row.parent_id)
            .collect::<Vec<_>>()
    )
    .to_string();
    let mut statement = connection
        .prepare("SELECT id, title FROM sessions WHERE id IN (SELECT value FROM json_each(?1))")?;
    let parents = statement
        .query_map(params![parent_ids], |row| {
            let id: i64 = row.get(0)?;
            Ok((id, json!({"id": id, "title": row.get::<_, String>(1)?})))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    let waiting_shown = activity::WAITING_SHOWN_SQL;
    let mut statement = connection.prepare(&format!(
        "SELECT parent_id, id, title, phase, state, stopped, ({waiting_shown}), group_id, background, paused_at IS NOT NULL FROM sessions WHERE parent_id IN (SELECT value FROM json_each(?1)) ORDER BY id",
    ))?;
    let mut workers: HashMap<i64, Vec<Value>> = HashMap::new();
    for worker in statement.query_map(params![ids], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            json!({
                "id": row.get::<_, i64>(1)?,
                "title": row.get::<_, String>(2)?,
                "phase": row.get::<_, String>(3)?,
                "state": activity::state_shown(row.get::<_, Option<String>>(4)?.as_deref(), row.get::<_, Option<String>>(8)?.as_deref()),
                "stopped": row.get::<_, i64>(5)? != 0,
                "paused": row.get::<_, bool>(9)?,
                "waiting": row.get::<_, bool>(6)?,
                "group_id": row.get::<_, Option<i64>>(7)?,
            }),
        ))
    })? {
        let (parent_id, value) = worker?;
        workers.entry(parent_id).or_default().push(value);
    }
    let mut statement = connection.prepare(&format!(
        "SELECT id, (SELECT MAX(at) FROM events WHERE session_id = sessions.id AND kind = 'waiting') FROM sessions WHERE id IN (SELECT value FROM json_each(?1)) AND {waiting_shown}",
    ))?;
    let waiting_since = statement
        .query_map(params![ids], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<HashMap<_, _>, _>>()?;
    let mut statement = connection.prepare(
        "SELECT session_id, text FROM updates WHERE author = ?2 AND session_id IN (SELECT value FROM json_each(?1))",
    )?;
    let up_next = statement
        .query_map(params![ids, UP_NEXT_AUTHOR], |row| {
            let items = serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default();
            Ok((row.get(0)?, items))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    let mut statement = connection.prepare(
        "SELECT sessions.id, (SELECT project_id FROM project_folders WHERE path = repo OR (takes_inside AND substr(repo, 1, length(path) + 1) = path || '/') ORDER BY length(path) DESC LIMIT 1) FROM sessions WHERE sessions.id IN (SELECT value FROM json_each(?1))",
    )?;
    let projects = statement
        .query_map(params![ids], |row| {
            Ok((row.get(0)?, row.get::<_, Option<i64>>(1)?))
        })?
        .filter_map(|found| match found {
            Ok((id, project)) => Some(Ok((id, project?))),
            Err(error) => Some(Err(error)),
        })
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(Family {
        parents,
        workers,
        waiting_since,
        up_next,
        projects,
        older: results::older_results(connection, &ids)?,
    })
}

pub fn sessions_json(
    connection: &Connection,
    rows: &[SessionRow],
    stats: &RunStats,
) -> anyhow::Result<Vec<Value>> {
    let family = family_of(connection, rows)?;
    rows.iter()
        .map(|row| session_json_in(connection, row, stats, &family))
        .collect()
}

fn session_json_in(
    connection: &Connection,
    row: &SessionRow,
    stats: &RunStats,
    family: &Family,
) -> anyhow::Result<Value> {
    let ids = claude_ids(connection, row.id)?;
    let current = ids.last().cloned();
    let is_waiting = family.waiting_since.contains_key(&row.id);
    let question = dispatch::question(row, is_waiting);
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
        "resumed_by_hand": is_queued_and(connection, row, RESUMED_BY_HAND_SQL)?,
        "made_by_hand": is_queued_and(connection, row, MADE_BY_HAND_SQL)?,
        "state": activity::state_shown(row.state.as_deref(), row.background.as_deref()),
        "waiting": is_waiting,
        "waiting_since": family.waiting_since.get(&row.id),
        "waiting_source": row.waiting_source,
        "background": activity::shown_background(row.background.as_deref(), row.state.as_deref()),
        "activity": row.activity.as_ref().map(|text| json!({"text": text, "at": row.activity_at})),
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
        "stopped": row.stopped,
        "paused": row.paused_at.is_some(),
        "paused_at": row.paused_at,
        "pause_note": row.pause_note,
        "paused_phase": row.paused_at.and(row.stop_phase.as_deref()),
        "closed": row.closed,
        "priority": row.priority,
        "last_screen": row.last_screen,
        "ram_mb": row.ram_mb,
        "ram_peak_mb": row.ram_peak_mb,
        "ram_estimate_mb": if row.queued() && row.started_at.is_none() {
            json!(START_RAM_MB)
        } else {
            Value::Null
        },
        "eta": eta_json(row, stats),
        "orchestrator": row.orchestrator,
        "parent": row
            .parent_id
            .and_then(|id| family.parents.get(&id).cloned())
            .unwrap_or(Value::Null),
        "workers": family.workers.get(&row.id).cloned().unwrap_or_default(),
        "up_next": family.up_next.get(&row.id).cloned().unwrap_or_else(|| json!([])),
        "dispatch": row.dispatch,
        "project_id": family.projects.get(&row.id),
        "button_id": row.button_id,
        "by_itself": row.by_itself,
        "audit": match row.audit {
            audit::REPORTS => json!("report"),
            audit::APPROVED => json!("approved"),
            _ => Value::Null,
        },
        "held": row.held == NOT_SENT || row.held == BEING_SENT,
        "run_state": dispatch::run_state(row, is_waiting),
        "step": step::step_of_run(row, is_waiting),
        "quick": question.as_ref().map(|asked| asked.quick.clone()).unwrap_or_default(),
        "question": question.map(|asked| asked.text),
        "verdict": results::stored_result(row.result.as_deref()),
        "code": row.code,
        "asleep": row.asleep_at.is_some(),
        "older": family.older.get(&row.id).cloned().unwrap_or_default(),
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
        "running": count(RUNNING_SQL)?,
        "queued": count(QUEUED_SQL)?,
        "waiting": count(activity::WAITING_SHOWN_SQL)?,
        "task_sessions": count("first_mate = 0")?,
        "open_tickets": count("phase != 'done'")?,
        "finished_tickets": count("phase = 'done'")?,
        "mate_sessions": count("first_mate = 1")?,
    })))
}
