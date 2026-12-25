use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::App;
use crate::board::{is_hidden_or_breaking, remove_session_rows};
use crate::core::{Fail, Outcome};
use crate::herdr::{Herdr, StartOutcome};
use crate::history::one_line;
use crate::projects::with_big_first_letter;
use crate::results::Question;
use crate::store::{self, BEING_SENT, NOT_SENT, SessionRow, WAKING};
use crate::system::ProcessRow;

const LONGEST_TITLE: usize = 52;
const CUT_TITLE: usize = 50;
const MOST_APPS: usize = 3;
const SMALLEST_APP_MB: u64 = 100;
const RESTARTED_BEFORE: &str = "the board was restarted before your words were sent";
const RESTARTED_WHILE: &str =
    "The board was restarted while it sent your words. Look in the terminal if they arrived.";

const CLOSED_TOO_EARLY: &str =
    "Claude was closed before it finished. Your next message starts it again.";
pub(crate) const UNKNOWN_QUESTION: &str = "It waits for your answer. Open it to see the question.";

pub(crate) const RUN_TROUBLE_SQL: &str = "dispatch = 1 AND held = 0 AND stopped = 0 AND phase != 'done' AND (error IS NOT NULL OR (state = 'gone' AND result IS NULL))";
pub(crate) const RUN_AT_WORK_SQL: &str = "phase != 'done' AND stopped = 0 AND (held != 0 OR waiting_source IS NOT NULL OR state = 'working' OR (result IS NULL AND (background IS NOT NULL OR busy_since IS NOT NULL)) OR (phase = 'backlog' AND error IS NULL))";

pub(crate) struct NewRun<'a> {
    pub(crate) title: String,
    pub(crate) words: &'a str,
    pub(crate) project_id: i64,
    pub(crate) button_id: Option<i64>,
    pub(crate) by_itself: bool,
    pub(crate) folder: Option<&'a str>,
    pub(crate) audit: i64,
}

fn is_closed_too_early(row: &SessionRow) -> bool {
    row.state.as_deref() == Some("gone") && row.result.is_none()
}

pub(crate) fn run_state(row: &SessionRow, is_waiting: bool) -> Option<&'static str> {
    if !row.dispatch {
        return None;
    }
    let has_trouble = row.error.is_some();
    Some(match row.phase.as_str() {
        "done" => "idle",
        _ if row.held != 0 => "starting",
        _ if row.stopped => "paused",
        "backlog" if has_trouble => "not_started",
        "backlog" => "starting",
        _ if is_waiting || has_trouble || is_closed_too_early(row) => "needs_you",
        _ if row.state.as_deref() == Some("working") => "working",
        _ if row.result.is_some() => "ready",
        _ if row.background.is_some() || row.busy_since.is_some() => "working",
        _ => "idle",
    })
}

pub(crate) fn question(row: &SessionRow, is_waiting: bool) -> Option<Question> {
    let stored = || Question::read(row.question.as_deref()).filter(|_| is_waiting);
    match run_state(row, is_waiting) {
        None => stored(),
        Some("not_started") => row
            .error
            .as_ref()
            .map(|why| Question::plain(format!("It did not start: {why}"))),
        Some("needs_you") => match &row.error {
            Some(why) => Some(Question::plain(why.clone())),
            None if is_waiting => {
                stored().or_else(|| Some(Question::plain(UNKNOWN_QUESTION.into())))
            }
            None => Some(Question::go_on(CLOSED_TOO_EARLY.into())),
        },
        Some(_) => None,
    }
}

pub(crate) fn settle_runs_of_last_time(connection: &Connection, now: i64) -> anyhow::Result<()> {
    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "UPDATE sessions SET held = 0, error = ?1 WHERE held = ?2",
        params![RESTARTED_BEFORE, NOT_SENT],
    )?;
    transaction.execute(
        "UPDATE sessions SET held = 0, phase = 'working', started_at = ?1, error = ?2, asleep_at = NULL WHERE held IN (?3, ?4)",
        params![now, RESTARTED_WHILE, BEING_SENT, WAKING],
    )?;
    transaction.commit()?;
    Ok(())
}

pub(crate) fn run_title(words: &str) -> String {
    let line: String = one_line(words.lines().next().unwrap_or_default())
        .chars()
        .filter(|letter| !is_hidden_or_breaking(*letter))
        .collect();
    let title = with_big_first_letter(&line);
    if title.chars().count() <= LONGEST_TITLE {
        return title;
    }
    let cut: String = title.chars().take(CUT_TITLE).collect();
    format!("{}…", cut.trim_end())
}

fn app_name<'a>(command: &'a str, app_folders: &[String]) -> Option<&'a str> {
    let inside = app_folders
        .iter()
        .find_map(|folder| command.strip_prefix(folder.as_str()))?;
    let (path, _) = inside.split_once(".app/")?;
    path.rsplit('/').next()
}

fn biggest_apps(rows: &[ProcessRow], home: &Path) -> Vec<Value> {
    let app_folders = [
        "/Applications/".to_string(),
        format!("{}/", home.join("Applications").display()),
    ];
    let mut sizes: HashMap<&str, u64> = HashMap::new();
    for row in rows {
        if let Some(name) = app_name(&row.command, &app_folders) {
            *sizes.entry(name).or_default() += row.rss_kb;
        }
    }
    let mut apps: Vec<(u64, &str)> = sizes
        .into_iter()
        .map(|(name, size_kb)| (size_kb / 1024, name))
        .filter(|(size_mb, _)| *size_mb >= SMALLEST_APP_MB)
        .collect();
    apps.sort_by(|left, right| right.cmp(left));
    apps.truncate(MOST_APPS);
    apps.into_iter()
        .map(|(size_mb, name)| json!({"name": name, "mb": size_mb}))
        .collect()
}

fn is_mine(changed_rows: usize) -> bool {
    changed_rows > 0
}

fn run_row(connection: &Connection, id: i64) -> Outcome<SessionRow> {
    store::session(connection, id)?
        .filter(|row| row.dispatch)
        .ok_or(Fail::NotFound)
}

fn is_unsent(row: &SessionRow) -> bool {
    row.phase == "backlog" && row.started_at.is_none() && row.held != BEING_SENT
}

pub(crate) fn is_resting(row: &SessionRow) -> bool {
    row.asleep_at.is_some() || (row.dispatch && row.state.as_deref() == Some("gone"))
}

impl App {
    pub(crate) fn low_ram_apps(&self) -> Vec<Value> {
        let rows = self.inner.deps.processes.rows().unwrap_or_default();
        biggest_apps(&rows, &self.inner.config.home_dir)
    }

    pub(crate) fn check_ram(&self) -> Outcome<()> {
        let free = self.inner.deps.memory.free_percent();
        if free >= self.inner.config.min_free_percent {
            return Ok(());
        }
        let asleep: i64 = self.with_db(|connection| {
            Ok(connection.query_row(
                "SELECT COUNT(*) FROM sessions WHERE asleep_at IS NOT NULL AND phase != 'done'",
                [],
                |row| row.get(0),
            )?)
        })?;
        Err(Fail::Conflict(json!({
            "error": format!("RAM is low: {free}% free."),
            "low_ram": {"free": free, "apps": self.low_ram_apps(), "asleep": asleep},
        })))
    }

    pub(crate) fn insert_run(&self, connection: &Connection, run: &NewRun) -> Outcome<i64> {
        let folder = match run.folder {
            Some(folder) => folder.to_string(),
            None => self.project_folder(connection, run.project_id)?,
        };
        self.check_repo_folder(&folder)?;
        let group_id = Self::group_for_repo(connection, &folder)?;
        let id = self.next_session_id(connection)?;
        connection.execute(
            "INSERT INTO sessions (id, title, repo, worktree, group_id, prompt, created_at, dispatch, held, button_id, by_itself, audit) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?9, ?10)",
            params![
                id,
                run.title,
                folder,
                group_id,
                run.words,
                self.now(),
                NOT_SENT,
                run.button_id,
                run.by_itself,
                run.audit
            ],
        )?;
        store::add_event(connection, id, "created", "", self.now())?;
        Ok(id)
    }

    async fn run_and_others(&self, id: i64, project_id: i64) -> Outcome<Value> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let session = app.session(id)?;
            let words = session["prompt"].as_str().unwrap_or_default().to_string();
            let others = app.other_projects(&words, project_id)?;
            Ok(json!({"session": session, "others": others}))
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))?
    }

    pub async fn go(&self, text: &str, project_id: i64, force: bool) -> Outcome<Value> {
        let words = text.trim();
        if words.is_empty() {
            return Err(Fail::Bad("text is empty".into()));
        }
        if !force {
            self.check_ram_aside().await?;
        }
        let id = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let run = NewRun {
                title: run_title(words),
                words,
                project_id,
                button_id: None,
                by_itself: false,
                folder: None,
                audit: 0,
            };
            let id = self.insert_run(&transaction, &run)?;
            transaction.commit()?;
            Ok(id)
        })?;
        self.launch(id, self.inner.config.launch_window);
        self.run_and_others(id, project_id).await
    }

    pub(crate) async fn check_ram_aside(&self) -> Outcome<()> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || app.check_ram())
            .await
            .map_err(|error| Fail::Internal(error.into()))?
    }

    pub(crate) fn launch(&self, id: i64, window: Duration) {
        self.changed("sessions");
        let app = self.clone();
        tokio::spawn(async move {
            if let Err(fail) = app.launch_run(id, window).await {
                app.note_failed_launch(id, &fail.text());
            }
            app.changed("sessions");
        });
    }

    fn note_failed_launch(&self, id: i64, why: &str) {
        let saved = self.with_db(|connection| {
            let changed_rows = connection.execute(
                "UPDATE sessions SET held = 0, error = ?1 WHERE id = ?2 AND held != 0",
                params![why, id],
            )?;
            if is_mine(changed_rows) {
                store::add_event(connection, id, "error", why, self.now())?;
            }
            Ok(())
        });
        if let Err(fail) = saved {
            eprintln!("tb: run {id} did not start and could not be marked: {fail:?}");
        }
    }

    async fn launch_run(&self, id: i64, window: Duration) -> Outcome<()> {
        let window_ends = Instant::now() + window;
        let row = self.with_db(|connection| run_row(connection, id))?;
        self.close_workspace(&row).await?;
        let herdr = self.inner.deps.herdr.clone();
        let name = format!("tb-{id}");
        let made = {
            let herdr = herdr.clone();
            let folder = PathBuf::from(&row.repo);
            let title = row.title.clone();
            tokio::task::spawn_blocking(move || herdr.workspace_create(&folder, &title))
                .await
                .map_err(|error| Fail::Internal(error.into()))??
        };
        let still_wanted = self.with_db(|connection| {
            Ok(is_mine(connection.execute(
                "UPDATE sessions SET workspace_id = ?1, pane_id = ?2, agent_name = ?3, closed = 0 WHERE id = ?4 AND held = ?5",
                params![made.workspace_id, made.pane_id, name, id, NOT_SENT],
            )?))
        })?;
        if !still_wanted {
            tokio::task::spawn_blocking(move || herdr.workspace_close(&made.workspace_id))
                .await
                .map_err(|error| Fail::Internal(error.into()))??;
            return Ok(());
        }
        self.changed("sessions");
        let needs_trust =
            self.start_claude(id, false, &made.pane_id, None).await? == StartOutcome::NeedsTrust;
        tokio::time::sleep_until(window_ends).await;
        let is_claimed = self.with_db(|connection| {
            Ok(is_mine(connection.execute(
                "UPDATE sessions SET held = ?1 WHERE id = ?2 AND held = ?3",
                params![BEING_SENT, id, NOT_SENT],
            )?))
        })?;
        if !is_claimed {
            return Ok(());
        }
        self.type_first_prompt(id, false, &made.pane_id, needs_trust, Some(row.prompt))
            .await?;
        self.with_db(|connection| {
            let changed_rows = connection.execute(
                "UPDATE sessions SET held = 0, phase = 'working', started_at = ?1, error = NULL, state = 'working' WHERE id = ?2 AND held = ?3",
                params![self.now(), id, BEING_SENT],
            )?;
            if is_mine(changed_rows) {
                store::add_event(connection, id, "started", &name, self.now())?;
            }
            Ok(())
        })
    }

    fn remove_unsent_run(&self, connection: &Connection, id: i64) -> Outcome<()> {
        remove_session_rows(connection, id)?;
        self.inner
            .newest_removed_run
            .fetch_max(id, Ordering::Relaxed);
        Ok(())
    }

    pub async fn take_back(&self, id: i64, keep: bool) -> Outcome<Value> {
        let row = self.with_db(|connection| {
            let row = run_row(connection, id)?;
            if !is_unsent(&row) {
                return Err(Fail::Conflict(
                    json!({"error": "the words are already sent"}),
                ));
            }
            let transaction = connection.unchecked_transaction()?;
            if keep {
                transaction.execute(
                    "UPDATE sessions SET held = 0, phase = 'done', ended_at = ?1, stopped = 0, error = NULL, closed = 1 WHERE id = ?2",
                    params![self.now(), id],
                )?;
                store::add_event(&transaction, id, "phase", "done", self.now())?;
            } else {
                self.remove_unsent_run(&transaction, id)?;
            }
            transaction.commit()?;
            Ok(row)
        })?;
        self.changed("sessions");
        self.close_workspace(&row).await?;
        Ok(json!({"text": row.prompt, "kept": keep}))
    }

    pub async fn move_run(&self, id: i64, project_id: i64) -> Outcome<Value> {
        let (old, new_id) = self.with_db(|connection| {
            let old = run_row(connection, id)?;
            if old.audit != 0 {
                return Err(Fail::Conflict(
                    json!({"error": "an audit stays in its place"}),
                ));
            }
            if old.held == BEING_SENT {
                return Err(Fail::Conflict(
                    json!({"error": "the words are being sent, try again in a moment"}),
                ));
            }
            let transaction = connection.unchecked_transaction()?;
            let run = NewRun {
                title: old.title.clone(),
                words: &old.prompt,
                project_id,
                button_id: old.button_id,
                by_itself: old.by_itself,
                folder: None,
                audit: 0,
            };
            let new_id = self.insert_run(&transaction, &run)?;
            if is_unsent(&old) {
                self.remove_unsent_run(&transaction, id)?;
            }
            transaction.commit()?;
            Ok((old, new_id))
        })?;
        self.launch(new_id, self.inner.config.launch_window);
        if is_unsent(&old) {
            self.close_workspace(&old).await?;
        } else if old.phase != "done" {
            self.mark_done(id).await?;
        }
        self.run_and_others(new_id, project_id).await
    }

    pub async fn focus_run(&self, id: i64) -> Outcome<()> {
        let row =
            self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
        match row.workspace_id.clone() {
            Some(workspace) if is_resting(&row) && !row.closed => {
                self.show_in_herdr(move |herdr| herdr.workspace_focus(&workspace))
                    .await
            }
            _ => {
                let name = self.agent_name(id)?;
                self.show_in_herdr(move |herdr| herdr.agent_focus(&name))
                    .await
            }
        }
    }

    pub async fn focus_pane(&self, pane: &str) -> Outcome<()> {
        self.listed_pane(pane)?;
        let pane = pane.to_string();
        self.show_in_herdr(move |herdr| herdr.agent_focus(&pane))
            .await
    }

    pub fn session_attach_command(&self, id: i64) -> Outcome<Vec<String>> {
        let row =
            self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
        match &row.pane_id {
            Some(pane) if is_resting(&row) && !row.closed => {
                Ok(self.inner.deps.herdr.attach_pane_command(pane)?)
            }
            _ => {
                let name = self.agent_name(id)?;
                Ok(self.herdr_for(row.first_mate).attach_command(&name))
            }
        }
    }

    async fn show_in_herdr(
        &self,
        focus: impl FnOnce(&dyn Herdr) -> anyhow::Result<()> + Send + 'static,
    ) -> Outcome<()> {
        let herdr = self.inner.deps.herdr.clone();
        tokio::task::spawn_blocking(move || {
            focus(herdr.as_ref())?;
            herdr.show()
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
        Ok(())
    }
}
