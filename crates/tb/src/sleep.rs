use std::io::Write;
use std::os::unix::process::CommandExt;

use rusqlite::{Connection, params};

use crate::App;
use crate::audit::REPORTS;
use crate::control::SCREEN_LINES_AT_CLOSE;
use crate::core::{Fail, Outcome};
use crate::dispatch::is_resting;
use crate::settings::{ChosenModel, RunRules, claude_args};
use crate::store::{self, STARTED_BY_BOARD_SQL, SessionRow, shell_quote};

pub(crate) const FINISHED_RUN_SQL: &str = "dispatch = 1 AND phase = 'working' AND stopped = 0 AND closed = 0 AND held = 0 AND state IN ('idle', 'gone') AND result IS NOT NULL AND waiting_source IS NULL AND error IS NULL AND background IS NULL AND busy_since IS NULL";
const QUIET_SINCE_SQL: &str = "MAX(COALESCE(active_at, 0), json_extract(result, '$.at'))";
const QUIET_SECS: i64 = 600;
const QUIET_SECS_WITHOUT_ROOM: i64 = 5;
const RESTING_LINE: &str = "This run is asleep. Press Enter to go on.";
const REST_USAGE: &str = "usage: tb rest <claude session> <model> <effort> [--by-itself | --project-audit | --global-audit]";

pub struct OpenTerminal {
    app: App,
    id: i64,
}

impl Drop for OpenTerminal {
    fn drop(&mut self) {
        if let Ok(mut open) = self.app.inner.open_terminals.lock()
            && let Some(place) = open.iter().position(|id| *id == self.id)
        {
            open.swap_remove(place);
        }
    }
}

fn sleep_condition() -> String {
    format!(
        "{FINISHED_RUN_SQL} AND {STARTED_BY_BOARD_SQL} AND state = 'idle' AND asleep_at IS NULL AND {QUIET_SINCE_SQL} <= ?1 + CASE WHEN audit = {REPORTS} THEN {QUIET_SECS} ELSE 0 END AND EXISTS (SELECT 1 FROM claude_ids WHERE session_id = sessions.id)"
    )
}

fn rest_command(claude_id: &str, chosen: &ChosenModel, rules: RunRules) -> anyhow::Result<String> {
    let program = std::env::current_exe()?;
    let mut words = vec![
        shell_quote(&program.display().to_string()),
        "rest".to_string(),
        shell_quote(claude_id),
        shell_quote(&chosen.model),
        shell_quote(&chosen.effort),
    ];
    words.extend(rules.flag().map(str::to_string));
    Ok(format!(" {}", words.join(" ")))
}

impl App {
    pub fn note_open_terminal(&self, id: i64) -> OpenTerminal {
        if let Ok(mut open) = self.inner.open_terminals.lock() {
            open.push(id);
        }
        OpenTerminal {
            app: self.clone(),
            id,
        }
    }

    pub(crate) async fn is_out_of_his_sight(&self, row: &SessionRow) -> bool {
        let is_open_on_board = self
            .inner
            .open_terminals
            .lock()
            .is_ok_and(|open| open.contains(&row.id));
        let (Some(name), Some(pane)) = (row.agent_name.clone(), row.pane_id.clone()) else {
            return !is_open_on_board;
        };
        if is_open_on_board {
            return false;
        }
        let is_resting = is_resting(row);
        let herdr = self.inner.deps.herdr.clone();
        tokio::task::spawn_blocking(move || {
            if is_resting {
                return !herdr.is_pane_focused(&pane);
            }
            herdr
                .agent_look(&name)
                .is_ok_and(|look| !look.focused && !look.has_unsent_words)
        })
        .await
        .unwrap_or(false)
    }

    pub(crate) async fn put_a_run_to_sleep(&self, free: u8) {
        let due = self.with_db(|connection| {
            let quiet_secs = if self.has_no_room(connection, free)? {
                QUIET_SECS_WITHOUT_ROOM
            } else {
                QUIET_SECS
            };
            let quiet_since = self.now() - quiet_secs;
            let rows = store::sessions_where(
                connection,
                &format!("WHERE {} ORDER BY {QUIET_SINCE_SQL}, id", sleep_condition()),
                &[&quiet_since],
            )?;
            Ok((quiet_since, rows))
        });
        let Ok((quiet_since, rows)) = due else { return };
        for row in rows {
            if !self.is_out_of_his_sight(&row).await {
                continue;
            }
            match self.put_to_sleep(&row, quiet_since).await {
                Ok(false) => {}
                Ok(true) => return self.changed("sessions"),
                Err(fail) => return eprintln!("tb: run {} did not go to sleep: {fail:?}", row.id),
            }
        }
    }

    fn has_no_room(&self, connection: &Connection, free: u8) -> Outcome<bool> {
        if free < self.inner.config.min_free_percent {
            return Ok(true);
        }
        Ok(self.has_waiting_ticket(connection)?
            && i64::from(free) < self.queue_load(connection)?.needs_percent)
    }

    async fn put_to_sleep(&self, row: &SessionRow, quiet_since: i64) -> Outcome<bool> {
        let (Some(name), Some(pane)) = (row.agent_name.clone(), row.pane_id.clone()) else {
            return Ok(false);
        };
        let _guard = self.inner.rest_lock.lock().await;
        let claimed = self.with_db(|connection| {
            let Some(claude_id) = store::claude_ids(connection, row.id)?.pop() else {
                return Ok(None);
            };
            let command = rest_command(
                &claude_id,
                &self.chosen_model(connection)?,
                self.rules_of_run(row),
            )?;
            let changed_rows = connection.execute(
                &format!(
                    "UPDATE sessions SET asleep_at = ?2, ram_mb = NULL WHERE id = ?3 AND {}",
                    sleep_condition()
                ),
                params![quiet_since, self.now(), row.id],
            )?;
            Ok((changed_rows > 0).then_some(command))
        })?;
        let Some(command) = claimed else {
            return Ok(false);
        };
        let herdr = self.inner.deps.herdr.clone();
        let ended = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<String>> {
            let screen = herdr.agent_read(&name, SCREEN_LINES_AT_CLOSE).ok();
            herdr.agent_end(&pane)?;
            if let Err(error) = herdr.pane_run(&pane, &command) {
                eprintln!("tb: the waiting line of {name} did not start: {error:#}");
            }
            Ok(screen)
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))?;
        self.with_db(|connection| {
            match &ended {
                Ok(screen) => connection.execute(
                    "UPDATE sessions SET last_screen = COALESCE(?1, last_screen) WHERE id = ?2",
                    params![screen, row.id],
                )?,
                Err(_) => connection.execute(
                    "UPDATE sessions SET asleep_at = NULL WHERE id = ?1",
                    params![row.id],
                )?,
            };
            Ok(())
        })?;
        ended?;
        Ok(true)
    }
}

pub fn rest(args: &[String]) -> i32 {
    let [claude_id, model, effort, after @ ..] = args else {
        eprintln!("{REST_USAGE}");
        return 2;
    };
    println!("\n{RESTING_LINE}");
    let _ = std::io::stdout().flush();
    let mut words = String::new();
    if !std::io::stdin()
        .read_line(&mut words)
        .is_ok_and(|length| length > 0)
    {
        return 0;
    }
    let chosen = ChosenModel {
        model: model.clone(),
        effort: effort.clone(),
    };
    let mut claude = std::process::Command::new("claude");
    claude.args(claude_args(&chosen, RunRules::read(after), Some(claude_id)));
    let words = words.trim();
    if words.starts_with('-') {
        claude.arg("--");
    }
    if !words.is_empty() {
        claude.arg(words);
    }
    let error = claude.exec();
    eprintln!("tb: claude did not start: {error}");
    1
}
