use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rusqlite::params;
use serde_json::{Value, json};

use crate::App;
use crate::activity;
use crate::core::{Fail, Outcome};
use crate::herdr::Herdr;
use crate::pause::Pause;
use crate::store::{self, QUEUED_SQL, RUNNING_SQL, SESSION_PHASES, SessionRow};
use crate::system::ProcessRow;

pub(crate) const SCREEN_LINES_AT_CLOSE: u32 = 200;
const RAM_NEWS_QUIET_SECS: i64 = 15;

#[derive(Default)]
pub(crate) struct RamNews {
    waiting: bool,
    told_at: Option<i64>,
}

pub(crate) struct Closing {
    last_screen: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum Direction {
    Top,
    Up,
    Down,
}

impl Direction {
    fn parse(text: &str) -> Outcome<Direction> {
        match text {
            "top" => Ok(Direction::Top),
            "up" => Ok(Direction::Up),
            "down" => Ok(Direction::Down),
            _ => Err(Fail::Bad("to must be top, up or down".into())),
        }
    }
}

pub(crate) fn tree_rss_kb(rows: &[ProcessRow], root: u32) -> u64 {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut rss: HashMap<u32, u64> = HashMap::new();
    for row in rows {
        children.entry(row.ppid).or_default().push(row.pid);
        rss.insert(row.pid, row.rss_kb);
    }
    let mut seen = HashSet::new();
    let mut pending = vec![root];
    let mut total = 0;
    while let Some(pid) = pending.pop() {
        if !seen.insert(pid) {
            continue;
        }
        total += rss.get(&pid).copied().unwrap_or(0);
        pending.extend(children.get(&pid).into_iter().flatten().copied());
    }
    total
}

impl App {
    pub(crate) async fn close_workspace(&self, row: &SessionRow) -> Outcome<Option<Closing>> {
        self.close_workspace_in(row, self.herdr_for(row.first_mate))
            .await
    }

    async fn close_workspace_in(
        &self,
        row: &SessionRow,
        herdr: Arc<dyn Herdr>,
    ) -> Outcome<Option<Closing>> {
        let Some(workspace) = row.workspace_id.clone() else {
            return Ok(None);
        };
        if row.closed {
            return Ok(None);
        }
        let name = row.agent_name.clone();
        let own_pane =
            if self.with_db(|connection| Ok(store::is_opened_by_hand(connection, row.id)?))? {
                row.pane_id.clone()
            } else {
                None
            };
        let closing = tokio::task::spawn_blocking(move || Closing {
            last_screen: name.and_then(|name| herdr.agent_read(&name, SCREEN_LINES_AT_CLOSE).ok()),
            error: match own_pane.filter(|_| herdr.shares_workspace(&workspace)) {
                Some(pane) => herdr.pane_close(&pane),
                None => herdr.workspace_close(&workspace),
            }
            .err()
            .map(|error| format!("closing the workspace failed: {error:#}")),
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))?;
        Ok(Some(closing))
    }

    pub(crate) fn closing_columns(
        row: &SessionRow,
        closing: Option<Closing>,
    ) -> (bool, Option<String>, Option<String>) {
        match closing {
            Some(closing) => (
                true,
                closing.last_screen.or_else(|| row.last_screen.clone()),
                closing.error.or_else(|| row.error.clone()),
            ),
            None => (row.closed, row.last_screen.clone(), row.error.clone()),
        }
    }

    async fn stop_one(&self, id: i64) -> Outcome<Value> {
        self.stop_one_in(id, None, None).await
    }

    pub(crate) async fn stop_one_in(
        &self,
        id: i64,
        herdr: Option<Arc<dyn Herdr>>,
        pause: Option<Pause>,
    ) -> Outcome<Value> {
        let row =
            self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
        if row.phase == "done" {
            return Err(Fail::Bad("session is done".into()));
        }
        if row.stopped {
            let how = if row.paused_at.is_some() {
                "paused"
            } else {
                "stopped"
            };
            return Err(Fail::Bad(format!("session is already {how}")));
        }
        self.forget_focus(id);
        let closing = match herdr {
            Some(herdr) => self.close_workspace_in(&row, herdr).await?,
            None => self.close_workspace(&row).await?,
        };
        let (closed, last_screen, error) = Self::closing_columns(&row, closing);
        let remembered = if row.reopened {
            Some("final")
        } else {
            SESSION_PHASES
                .contains(&row.phase.as_str())
                .then_some(row.phase.as_str())
        };
        let (kind, detail, paused_at) = match &pause {
            Some(pause) => (
                "paused",
                pause.note.as_deref().unwrap_or(""),
                Some(pause.at),
            ),
            None => ("stopped", "", None),
        };
        let note = pause.as_ref().and_then(|pause| pause.note.clone());
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let quiet_parent = store::parent_of_busy_worker(&transaction, id)?;
            transaction.execute(
                "UPDATE sessions SET phase = 'backlog', stopped = 1, stop_phase = COALESCE(?1, stop_phase), waiting_source = NULL, ram_mb = NULL, background = NULL, eta_at = NULL, closed = ?2, last_screen = ?3, error = ?4, paused_at = ?6, pause_note = ?7, reopened = 0, held = 0, question = NULL, busy_since = NULL, asleep_at = NULL WHERE id = ?5",
                params![remembered, closed, last_screen, error, id, paused_at, note],
            )?;
            store::add_event(&transaction, id, kind, detail, self.now())?;
            transaction.commit()?;
            self.tell_if_quiet_ended(connection, quiet_parent)?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })
    }

    pub async fn retire_legacy_first_mates(&self) {
        if !self.mate_has_own_herdr() {
            return;
        }
        let _guard = self.inner.tick_lock.lock().await;
        let ids = self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT id FROM sessions WHERE first_mate = 1 AND phase != 'done' AND stopped = 0 AND closed = 0 AND pane_id IS NOT NULL AND instr(pane_id, '/') = 0",
            )?;
            Ok(statement
                .query_map([], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        });
        let Ok(ids) = ids else { return };
        for id in ids {
            let _ = self
                .stop_one_in(id, Some(self.inner.deps.herdr.clone()), None)
                .await;
        }
        self.changed("sessions");
    }

    pub async fn stop_session(&self, id: i64) -> Outcome<Value> {
        let _guard = self.inner.tick_lock.lock().await;
        let value = self.stop_one(id).await?;
        self.changed("sessions");
        Ok(value)
    }

    fn orchestrator_for_pane(
        connection: &rusqlite::Connection,
        pane: Option<&str>,
    ) -> Outcome<Option<i64>> {
        let Some(pane) = pane else { return Ok(None) };
        match store::session_by_pane(connection, pane)? {
            Some(row) if row.orchestrator => Ok(Some(row.id)),
            Some(row) if row.parent_id.is_some() => Err(Fail::Forbidden(
                "a worker cannot stop or resume all; ask its orchestrator".into(),
            )),
            _ => Ok(None),
        }
    }

    fn known_session(&self, id: i64) -> Outcome<()> {
        self.with_db(|connection| {
            store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(())
        })
    }

    pub async fn stop_all(&self, pane: Option<&str>) -> Outcome<Value> {
        let parent = self.with_db(|connection| Self::orchestrator_for_pane(connection, pane))?;
        self.stop_children_of(parent).await
    }

    pub async fn stop_workers(&self, id: i64) -> Outcome<Value> {
        self.known_session(id)?;
        self.stop_children_of(Some(id)).await
    }

    async fn stop_children_of(&self, parent: Option<i64>) -> Outcome<Value> {
        let _guard = self.inner.tick_lock.lock().await;
        let ids = self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT id FROM sessions WHERE phase != 'done' AND stopped = 0 AND ((?1 IS NULL AND first_mate = 0) OR parent_id = ?1) ORDER BY id",
            )?;
            Ok(statement
                .query_map(params![parent], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let mut stopped = Vec::new();
        for id in ids {
            match self.stop_one(id).await {
                Ok(_) => stopped.push(id),
                Err(Fail::Bad(_)) => {}
                Err(other) => {
                    self.changed("sessions");
                    return Err(other);
                }
            }
        }
        self.changed("sessions");
        Ok(json!({"stopped": stopped}))
    }

    pub fn resume_all(&self, pane: Option<&str>) -> Outcome<Value> {
        let parent = self.with_db(|connection| Self::orchestrator_for_pane(connection, pane))?;
        self.resume_children_of(parent)
    }

    pub fn resume_workers(&self, id: i64) -> Outcome<Value> {
        self.known_session(id)?;
        self.resume_children_of(Some(id))
    }

    fn resume_children_of(&self, parent: Option<i64>) -> Outcome<Value> {
        let ids = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let mut ids = {
                let mut statement = transaction.prepare(
                    "UPDATE sessions SET stopped = 0, error = NULL WHERE stopped = 1 AND paused_at IS NULL AND phase != 'done' AND ((?1 IS NULL AND first_mate = 0) OR parent_id = ?1) RETURNING id",
                )?;
                statement
                    .query_map(params![parent], |row| row.get::<_, i64>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            ids.sort_unstable();
            for id in &ids {
                store::add_event(&transaction, *id, "resumed", "", self.now())?;
            }
            transaction.commit()?;
            Ok(ids)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(json!({"resumed": ids}))
    }

    fn change_priority(
        connection: &rusqlite::Connection,
        direction: Direction,
        filter: &str,
        filter_value: i64,
    ) -> Outcome<()> {
        let transaction = connection.unchecked_transaction()?;
        let (assignment, amount) = match direction {
            Direction::Top => {
                let top: i64 = transaction.query_row(
                    "SELECT COALESCE(MAX(priority), 0) + 1 FROM sessions WHERE phase != 'done'",
                    [],
                    |row| row.get(0),
                )?;
                ("priority = ?1", top)
            }
            Direction::Up => ("priority = priority + ?1", 1),
            Direction::Down => ("priority = priority + ?1", -1),
        };
        transaction.execute(
            &format!("UPDATE sessions SET {assignment} WHERE {filter}"),
            params![amount, filter_value],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn set_priority(&self, id: i64, to: &str) -> Outcome<Value> {
        let direction = Direction::parse(to)?;
        let value = self.with_db(|connection| {
            store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Self::change_priority(connection, direction, "id = ?2", id)?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    pub fn set_group_priority(&self, group_id: i64, to: &str) -> Outcome<Value> {
        let direction = Direction::parse(to)?;
        self.with_db(|connection| {
            store::group_json(connection, group_id)?.ok_or(Fail::NotFound)?;
            Self::change_priority(
                connection,
                direction,
                &format!("group_id = ?2 AND {QUEUED_SQL}"),
                group_id,
            )
        })?;
        self.changed("sessions");
        self.kick();
        Ok(json!({"group": group_id, "to": to}))
    }

    pub fn set_eta(&self, pane: &str, at: i64) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = store::session_by_pane(connection, pane)?.ok_or(Fail::NotFound)?;
            if at <= self.now() {
                return Err(Fail::Bad("at must be in the future".into()));
            }
            connection.execute(
                "UPDATE sessions SET eta_at = ?1 WHERE id = ?2",
                params![at, row.id],
            )?;
            let row = store::session(connection, row.id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        Ok(value)
    }

    pub(crate) async fn measure_ram(&self) {
        let targets = self.with_db(|connection| {
            Ok(store::sessions_where(
                connection,
                &format!("WHERE {RUNNING_SQL} AND closed = 0 AND asleep_at IS NULL AND pane_id IS NOT NULL"),
                &[],
            )?
            .into_iter()
            .filter_map(|row| {
                row.pane_id
                    .map(|pane| (row.id, pane, row.ram_mb, row.first_mate, row.background))
            })
            .collect::<Vec<_>>())
        });
        let Ok(targets) = targets else { return };
        if targets.is_empty() {
            return;
        }
        let task_herdr = self.herdr_for(false);
        let mate_herdr = self.herdr_for(true);
        let processes = self.inner.deps.processes.clone();
        let measured = tokio::task::spawn_blocking(move || {
            let rows = processes.rows().ok()?;
            Some(
                targets
                    .into_iter()
                    .map(|(id, pane, before, first_mate, background)| {
                        let herdr = if first_mate { &mate_herdr } else { &task_herdr };
                        let shell_pid = herdr.shell_pid(&pane).ok();
                        let megabytes =
                            shell_pid.map(|pid| (tree_rss_kb(&rows, pid) / 1024) as i64);
                        let shells = shell_pid
                            .map(|pid| activity::background_shells(&rows, pid))
                            .unwrap_or_default();
                        (id, megabytes, before, background, shells)
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .await;
        let Ok(Some(measured)) = measured else { return };
        let now = self.now();
        let mut shells_changed = false;
        let saved = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let mut any_change = false;
            for (id, megabytes, before, background, shells) in measured {
                let merged = activity::merge_background(background.as_deref(), &shells, now);
                if merged != background {
                    transaction.execute(
                        &format!("UPDATE sessions SET background = ?1 WHERE id = ?2 AND stopped = 0 AND closed = 0 AND asleep_at IS NULL AND {}", store::RUNNING_SQL),
                        params![merged, id],
                    )?;
                    shells_changed = true;
                    if merged.is_none() {
                        self.tell_if_quiet_ended(&transaction, Some(id))?;
                    }
                }
                transaction.execute(
                    &format!("UPDATE sessions SET ram_mb = ?1, ram_peak_mb = CASE WHEN ?1 IS NULL THEN ram_peak_mb ELSE MAX(COALESCE(ram_peak_mb, 0), ?1) END WHERE id = ?2 AND stopped = 0 AND closed = 0 AND asleep_at IS NULL AND {}", store::RUNNING_SQL),
                    params![megabytes, id],
                )?;
                any_change |= megabytes != before;
            }
            transaction.commit()?;
            Ok(any_change)
        });
        let Ok(any_change) = saved else { return };
        if shells_changed || self.ram_news_due(any_change) {
            self.changed("sessions");
        }
    }

    pub(crate) fn note_news_pending(&self) {
        if let Ok(mut news) = self.inner.ram_news.lock() {
            news.waiting = true;
        }
    }

    fn ram_news_due(&self, any_change: bool) -> bool {
        let now = self.now();
        let Ok(mut news) = self.inner.ram_news.lock() else {
            return false;
        };
        news.waiting |= any_change;
        let quiet_over = news
            .told_at
            .is_none_or(|told_at| now - told_at >= RAM_NEWS_QUIET_SECS);
        if !news.waiting || !quiet_over {
            return false;
        }
        news.waiting = false;
        news.told_at = Some(now);
        true
    }
}
