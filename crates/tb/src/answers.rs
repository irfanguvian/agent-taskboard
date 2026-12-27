use std::time::Duration;

use rusqlite::{Connection, params};
use serde_json::json;

use crate::App;
use crate::core::{Fail, Outcome};
use crate::dispatch::{is_resting, question};
use crate::herdr::{Herdr, StartOutcome};
use crate::results::Question;
use crate::step::NEW_RUN_ROUND_SQL;
use crate::store::{self, SessionRow, WAKING};

const PROMPT_TRIES: u32 = 10;
const PROMPT_RETRY_WAIT: Duration = Duration::from_millis(300);
const LOOKS_FOR_A_SIGN: u32 = 8;

pub(crate) fn give_answer(
    herdr: &dyn Herdr,
    name: &str,
    pane: &str,
    question: Option<&Question>,
    words: &str,
) -> anyhow::Result<()> {
    if let Some(key) = question.and_then(|question| question.key_for(words)) {
        return herdr.send_keys(pane, &[key]);
    }
    let close_box = || herdr.send_keys(pane, &["esc".to_string()]);
    let mut is_box_closed = question.is_some_and(Question::has_open_box);
    if is_box_closed {
        close_box()?;
    }
    let mut tries = 0;
    loop {
        tries += 1;
        match herdr.agent_prompt(name, words) {
            Err(error) if tries < PROMPT_TRIES && error.to_string().contains("(agent_blocked)") => {
                if !is_box_closed {
                    close_box()?;
                    is_box_closed = true;
                }
                std::thread::sleep(PROMPT_RETRY_WAIT);
            }
            outcome => return outcome,
        }
    }
}

fn is_picked(row: &SessionRow, words: &str) -> bool {
    let is_waiting = row.waiting_source.is_some();
    question(row, is_waiting).is_some_and(|asked| asked.quick.iter().any(|quick| quick == words))
}

impl App {
    pub async fn answer(&self, id: i64, words: &str) -> Outcome<()> {
        let app = self.clone();
        let words = words.to_string();
        tokio::spawn(async move { app.answer_to_the_end(id, &words).await })
            .await
            .map_err(|error| Fail::Internal(error.into()))?
    }

    async fn claim_for_answer(&self, id: i64, words: &str) -> Outcome<(SessionRow, bool)> {
        let _guard = self.inner.rest_lock.lock().await;
        self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if row.held == WAKING {
                return Err(Fail::Bad("it is waking up, try again in a moment".into()));
            }
            if row.dispatch && row.phase == "backlog" && row.started_at.is_none() {
                return Err(Fail::Conflict(
                    json!({"error": "it has not started yet, so it cannot read a message"}),
                ));
            }
            let is_resting = is_resting(&row) && row.running() && !row.closed;
            if row.dispatch && is_resting {
                connection.execute(
                    "UPDATE sessions SET active_at = ?1, held = ?2, by_itself = by_itself AND (?3 OR audit != 0) WHERE id = ?4",
                    params![self.now(), WAKING, is_picked(&row, words), id],
                )?;
            } else if row.dispatch {
                connection.execute(
                    "UPDATE sessions SET active_at = ?1, state = CASE WHEN state = 'idle' THEN 'working' ELSE state END WHERE id = ?2",
                    params![self.now(), id],
                )?;
            }
            Ok((row, is_resting))
        })
    }

    async fn answer_to_the_end(&self, id: i64, words: &str) -> Outcome<()> {
        let (row, is_resting) = self.claim_for_answer(id, words).await?;
        if is_resting {
            return self.wake_or_give_up(&row, words).await;
        }
        let name = self.agent_name(id)?;
        let herdr = self.herdr_for(row.first_mate);
        let pane = row.pane_id.clone().unwrap_or_else(|| name.clone());
        let question = Question::read(row.question.as_deref());
        let is_picked = is_picked(&row, words);
        let typed = words.to_string();
        tokio::task::spawn_blocking(move || {
            give_answer(herdr.as_ref(), &name, &pane, question.as_ref(), &typed)
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
        self.with_db(|connection| self.note_answered(connection, &row, is_picked))?;
        self.changed("sessions");
        Ok(())
    }

    fn note_answered(
        &self,
        connection: &Connection,
        row: &SessionRow,
        is_picked: bool,
    ) -> Outcome<()> {
        if row.dispatch && row.phase == "working" {
            connection.execute(
                &format!("UPDATE sessions SET state = 'working', active_at = ?1, result = NULL, {NEW_RUN_ROUND_SQL}, busy_since = NULL, code = 0, by_itself = by_itself AND (?3 OR audit != 0) WHERE id = ?2"),
                params![self.now(), row.id, is_picked],
            )?;
            return self.set_waiting(connection, row, None);
        }
        if row.question.is_some() {
            self.set_waiting(connection, row, None)?;
        }
        Ok(())
    }

    async fn wake_or_give_up(&self, row: &SessionRow, words: &str) -> Outcome<()> {
        self.changed("sessions");
        let outcome = self.wake(row, words).await;
        if outcome.is_err() {
            self.with_db(|connection| {
                connection.execute(
                    &format!("UPDATE sessions SET held = 0, asleep_at = NULL, state = 'gone', result = NULL, {NEW_RUN_ROUND_SQL} WHERE id = ?1 AND held = ?2"),
                    params![row.id, WAKING],
                )?;
                Ok(())
            })?;
        }
        self.changed("sessions");
        outcome
    }

    async fn wake(&self, row: &SessionRow, words: &str) -> Outcome<()> {
        let Some(pane) = row.pane_id.clone() else {
            return self.come_back_in_a_new_window(row, words);
        };
        let herdr = self.inner.deps.herdr.clone();
        let (has_pane, has_claude) = {
            let pane = pane.clone();
            let herdr = herdr.clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<(bool, bool)> {
                if !herdr.has_pane(&pane) {
                    return Ok((false, false));
                }
                let agents = herdr.agent_list()?;
                if agents.iter().any(|agent| agent.pane_id == pane) {
                    return Ok((true, true));
                }
                if herdr.has_waiting_line(&pane) {
                    herdr.send_keys(&pane, &["ctrl+c".to_string()])?;
                }
                Ok((true, false))
            })
            .await
            .map_err(|error| Fail::Internal(error.into()))??
        };
        if !has_pane || (has_claude && !self.is_awake_again(row.id, &pane).await?) {
            return self.come_back_in_a_new_window(row, words);
        }
        let mut needs_trust = false;
        if has_claude {
            let (pane, name) = (pane.clone(), format!("tb-{}", row.id));
            tokio::task::spawn_blocking(move || {
                herdr.agent_rename(&pane, &name)?;
                herdr.agent_wait_idle(&name)
            })
            .await
            .map_err(|error| Fail::Internal(error.into()))??;
        } else {
            let claude_id =
                self.with_db(|connection| Ok(store::claude_ids(connection, row.id)?.pop()))?;
            let outcome = self
                .start_claude(row.id, false, &pane, claude_id.as_deref())
                .await;
            if outcome.as_ref().is_err_and(Fail::is_busy_pane) {
                return self.come_back_in_a_new_window(row, words);
            }
            needs_trust = outcome? == StartOutcome::NeedsTrust;
        }
        self.type_first_prompt(row.id, false, &pane, needs_trust, Some(words.to_string()))
            .await?;
        self.with_db(|connection| {
            connection.execute(
                &format!("UPDATE sessions SET held = 0, asleep_at = NULL, state = 'working', active_at = ?1, result = NULL, {NEW_RUN_ROUND_SQL}, busy_since = NULL, code = 0, error = NULL WHERE id = ?2 AND held = ?3"),
                params![self.now(), row.id, WAKING],
            )?;
            store::add_event(connection, row.id, "restarted", "", self.now())?;
            self.set_waiting(connection, row, None)
        })
    }

    async fn is_awake_again(&self, id: i64, pane: &str) -> Outcome<bool> {
        for _ in 0..LOOKS_FOR_A_SIGN {
            let row =
                self.with_db(|connection| store::session(connection, id)?.ok_or(Fail::NotFound))?;
            if row.pane_id.as_deref() != Some(pane) {
                return Ok(false);
            }
            if !is_resting(&row) {
                return Ok(true);
            }
            tokio::time::sleep(self.inner.config.start_retry_wait).await;
        }
        Ok(false)
    }

    fn come_back_in_a_new_window(&self, row: &SessionRow, words: &str) -> Outcome<()> {
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let changed_rows = transaction.execute(
                &format!("UPDATE sessions SET phase = 'backlog', held = 0, closed = 1, asleep_at = NULL, state = NULL, result = NULL, {NEW_RUN_ROUND_SQL}, busy_since = NULL, code = 0, error = NULL, pending_message = ?1 WHERE id = ?2 AND held = ?3"),
                params![words, row.id, WAKING],
            )?;
            if changed_rows == 0 {
                return Ok(());
            }
            store::add_event(&transaction, row.id, "reopened", store::BY_HAND, self.now())?;
            transaction.commit()?;
            Ok(())
        })?;
        self.kick();
        Ok(())
    }
}
