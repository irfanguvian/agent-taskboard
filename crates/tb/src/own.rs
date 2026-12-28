use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::App;
use crate::answers::give_answer;
use crate::checks::HookCall;
use crate::control::tree_rss_kb;
use crate::core::{Fail, Outcome};
use crate::dispatch::UNKNOWN_QUESTION;
use crate::files;
use crate::herdr::{AgentState, HerdrPane};
use crate::results::{self, Question};
use crate::step::{self, Facts, NEW_OWN_ROUND_SQL, Turn};
use crate::system::ProcessRow;

const BOX_SETTLE_SECS: i64 = 5;
const MEASURE_EVERY_SECS: i64 = 15;
const RAM_STEP_MB: i64 = 20;

const OWN_COLUMNS: &str = "pane, question, waiting_at, result, is_busy, read_at, claude_id, is_started, has_changes, has_review, shows_page";

pub(crate) struct OwnSession {
    claude_id: String,
    is_started: bool,
    facts: Facts,
    question: Option<Question>,
    waiting_at: Option<i64>,
    result: Option<String>,
    is_busy: bool,
    is_read: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct OwnSize {
    ram_mb: i64,
    started_at: Option<i64>,
}

#[derive(Default)]
pub(crate) struct OwnSizes {
    measured_at: Option<i64>,
    by_pane: HashMap<String, OwnSize>,
}

impl OwnSession {
    fn from_row(row: &Row) -> rusqlite::Result<OwnSession> {
        let question: Option<String> = row.get(1)?;
        Ok(OwnSession {
            question: Question::read(question.as_deref()),
            waiting_at: row.get(2)?,
            result: row.get(3)?,
            is_busy: row.get(4)?,
            is_read: row.get::<_, Option<i64>>(5)?.is_some(),
            claude_id: row.get(6)?,
            is_started: row.get(7)?,
            facts: Facts {
                has_changes: row.get(8)?,
                has_review: row.get(9)?,
                shows_page: row.get(10)?,
            },
        })
    }

    fn turn(&self) -> Turn {
        let has_open_box = self.question.as_ref().is_some_and(Question::has_open_box);
        Turn {
            has_ended: self.result.is_some()
                || self.is_busy
                || (self.question.is_some() && !has_open_box),
            is_finished: self.result.is_some() && self.question.is_none(),
        }
    }
}

fn own_sessions(connection: &Connection) -> Outcome<HashMap<String, OwnSession>> {
    let mut statement = connection.prepare(&format!("SELECT {OWN_COLUMNS} FROM own_sessions"))?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, OwnSession::from_row(row)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn own_session_in(connection: &Connection, pane: &str) -> Outcome<Option<OwnSession>> {
    Ok(connection
        .query_row(
            &format!("SELECT {OWN_COLUMNS} FROM own_sessions WHERE pane = ?1"),
            params![pane],
            OwnSession::from_row,
        )
        .optional()?)
}

fn is_started_after(before: bool, call: &HookCall) -> bool {
    match call.name() {
        _ if step::starts_at_zero(call) => false,
        "SessionStart" if call.is_compact() => before,
        "SessionStart" | "UserPromptSubmit" | "PreToolUse" => true,
        _ => before,
    }
}

fn note_own_facts(
    connection: &Connection,
    call: &HookCall,
    before: Option<&OwnSession>,
) -> Outcome<bool> {
    let known = before.map(|own| own.facts).unwrap_or_default();
    let was_started = before.is_none_or(|own| own.is_started);
    let is_other_talk = call.event["source"] == "resume"
        && before.is_some_and(|own| own.claude_id != call.claude_id());
    let kept = if is_other_talk {
        Facts::default()
    } else {
        known
    };
    let turn = before.map(OwnSession::turn).unwrap_or_default();
    let facts = step::facts_after(kept, call, turn);
    let is_started = is_started_after(was_started, call);
    if facts == known && is_started == was_started {
        return Ok(false);
    }
    connection.execute(
        "INSERT INTO own_sessions (pane, claude_id, is_started, has_changes, has_review, shows_page) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(pane) DO UPDATE SET is_started = excluded.is_started, has_changes = excluded.has_changes, has_review = excluded.has_review, shows_page = excluded.shows_page",
        params![
            call.pane,
            call.claude_id(),
            is_started,
            facts.has_changes,
            facts.has_review,
            facts.shows_page
        ],
    )?;
    let asks = before.is_some_and(|own| own.question.is_some());
    Ok(step::is_new_step(known, facts, asks))
}

fn is_idle(state: AgentState) -> bool {
    matches!(state, AgentState::Idle | AgentState::Done)
}

fn step_of_pane(pane: &HerdrPane, own: Option<&OwnSession>, asks: bool) -> Option<&'static str> {
    let facts = own.map(|own| own.facts).unwrap_or_default();
    if pane.state == AgentState::Unknown && !own.is_some_and(|own| own.is_started) {
        return None;
    }
    if asks || !is_idle(pane.state) {
        return Some(step::step_of_work(facts, asks));
    }
    let Some(own) = own.filter(|own| !own.claude_id.is_empty()) else {
        return Some("final");
    };
    if !own.is_started {
        return None;
    }
    if own.result.is_some() || is_unread(pane, Some(own)) {
        return Some("final");
    }
    Some(step::step_of_work(facts, asks))
}

fn is_unread(pane: &HerdrPane, own: Option<&OwnSession>) -> bool {
    pane.state == AgentState::Done && own.is_none_or(|own| !own.is_read && !own.is_busy)
}

fn shown_question(pane: &HerdrPane, own: Option<&OwnSession>) -> Option<(String, Vec<String>)> {
    let stored = own.and_then(|own| own.question.as_ref());
    match stored {
        Some(question) if question.has_open_box() || is_unread(pane, own) => {
            Some((question.text.clone(), question.quick.clone()))
        }
        _ if pane.state == AgentState::Blocked => Some((UNKNOWN_QUESTION.to_string(), Vec::new())),
        _ => None,
    }
}

fn claude_under(rows: &[ProcessRow], root: u32) -> Option<&ProcessRow> {
    let mut children: HashMap<u32, Vec<&ProcessRow>> = HashMap::new();
    for row in rows {
        children.entry(row.ppid).or_default().push(row);
    }
    let mut pending = vec![root];
    for _ in 0..rows.len() {
        for child in children.remove(&pending.pop()?).unwrap_or_default() {
            let program = child.command.split_whitespace().next().unwrap_or("");
            if program.rsplit('/').next() == Some("claude") {
                return Some(child);
            }
            pending.push(child.pid);
        }
    }
    None
}

fn is_same_size(before: &HashMap<String, OwnSize>, now: &HashMap<String, OwnSize>) -> bool {
    before.len() == now.len()
        && now.iter().all(|(pane, size)| {
            before
                .get(pane)
                .is_some_and(|old| (old.ram_mb - size.ram_mb).abs() < RAM_STEP_MB)
        })
}

impl App {
    pub(crate) fn kept_panes(&self) -> Outcome<Vec<HerdrPane>> {
        Ok(self
            .inner
            .herdr_panes
            .lock()
            .map_err(|_| Fail::Internal(anyhow::anyhow!("pane list lock poisoned")))?
            .clone())
    }

    fn save_own_event(
        &self,
        connection: &Connection,
        call: &HookCall,
        question: Option<&Question>,
        result: Option<String>,
        is_busy: bool,
    ) -> Outcome<bool> {
        connection.execute(
            "INSERT INTO own_sessions (pane, claude_id, question, waiting_at, result, is_busy) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(pane) DO UPDATE SET claude_id = excluded.claude_id, question = excluded.question, waiting_at = excluded.waiting_at, result = excluded.result, is_busy = excluded.is_busy, read_at = NULL",
            params![
                call.pane,
                call.claude_id(),
                question.map(Question::json),
                question.map(|_| self.now()),
                result,
                is_busy
            ],
        )?;
        Ok(true)
    }

    pub(crate) fn note_own_event(&self, connection: &Connection, call: &HookCall) -> Outcome<bool> {
        if call.claude_id().is_empty() {
            return Ok(false);
        }
        let before = own_session_in(connection, call.pane)?;
        let transaction = connection.unchecked_transaction()?;
        let is_new_turn = self.note_own_turn(&transaction, call)?;
        let is_new_step = note_own_facts(&transaction, call, before.as_ref())?;
        transaction.commit()?;
        Ok(is_new_turn || is_new_step)
    }

    fn note_own_turn(&self, connection: &Connection, call: &HookCall) -> Outcome<bool> {
        let event = call.event;
        let is_question_tool = call.tool() == "AskUserQuestion";
        match call.name() {
            "PreToolUse" if is_question_tool => {
                let asked = results::question_of_box(&event["tool_input"]);
                self.save_own_event(connection, call, Some(&asked), None, false)
            }
            "PostToolUse" if is_question_tool => {
                self.save_own_event(connection, call, None, None, false)
            }
            "SessionStart" if call.is_compact() => Ok(false),
            "UserPromptSubmit" | "SessionStart" => {
                self.save_own_event(connection, call, None, None, false)
            }
            "PreToolUse" if !call.is_from_helper() => Ok(connection.execute(
                "UPDATE own_sessions SET question = NULL, waiting_at = NULL, result = NULL, is_busy = 0 WHERE pane = ?1 AND (result IS NOT NULL OR is_busy)",
                params![call.pane],
            )? > 0),
            "Stop" => {
                let message = results::message_of(event);
                let result = results::read_result(message);
                let asked = results::question_at_end(message, &result);
                let is_early_note = results::has_items(event, "background_tasks")
                    && result.word.is_none()
                    && asked.is_none();
                let result = (!is_early_note).then(|| results::result_json(&result, self.now()));
                self.save_own_event(connection, call, asked.as_ref(), result, is_early_note)
            }
            "StopFailure" => {
                let asked = results::error_question(event);
                self.save_own_event(connection, call, Some(&asked), None, false)
            }
            _ => Ok(false),
        }
    }

    pub(crate) fn tidy_own_sessions(
        &self,
        connection: &Connection,
        panes: &[HerdrPane],
    ) -> Outcome<bool> {
        let named = |wanted: &dyn Fn(AgentState) -> bool| {
            let names: Vec<&str> = panes
                .iter()
                .filter(|pane| wanted(pane.state))
                .map(|pane| pane.pane_id.as_str())
                .collect();
            json!(names).to_string()
        };
        let is_busy = |state| matches!(state, AgentState::Working | AgentState::Blocked);
        let mut changed_rows = connection.execute(
            "DELETE FROM own_sessions WHERE pane NOT IN (SELECT value FROM json_each(?1))",
            params![named(&|_| true)],
        )?;
        files::forget_files_of_closed_talks(connection)?;
        changed_rows += connection.execute(
            "UPDATE own_sessions SET read_at = NULL WHERE read_at IS NOT NULL AND pane IN (SELECT value FROM json_each(?1))",
            params![named(&is_busy)],
        )?;
        changed_rows += connection.execute(
            "UPDATE own_sessions SET question = NULL, waiting_at = NULL WHERE waiting_at <= ?2 AND json_extract(question, '$.answers') = 'numbers' AND pane IN (SELECT value FROM json_each(?1))",
            params![named(&is_idle), self.now() - BOX_SETTLE_SECS],
        )?;
        Ok(changed_rows > 0)
    }

    pub(crate) fn own_sessions_that_need_him(&self, connection: &Connection) -> Outcome<usize> {
        let own = own_sessions(connection)?;
        Ok(self
            .kept_panes()?
            .iter()
            .filter(|pane| shown_question(pane, own.get(&pane.pane_id)).is_some())
            .count())
    }

    pub(crate) fn add_own_fields(&self, panes: &[HerdrPane], listed: &mut [Value]) -> Outcome<()> {
        let own = self.with_db(own_sessions)?;
        let sizes = self
            .inner
            .own_sizes
            .lock()
            .map(|sizes| sizes.by_pane.clone())
            .unwrap_or_default();
        for (pane, fields) in panes.iter().zip(listed) {
            let own = own.get(&pane.pane_id);
            let unread = is_unread(pane, own);
            let asked = shown_question(pane, own);
            if own.is_some() || pane.state != AgentState::Working {
                fields["step"] = json!(step_of_pane(pane, own, asked.is_some()));
            }
            if own.is_some() || unread || asked.is_some() {
                let waiting_since = own
                    .and_then(|own| own.waiting_at)
                    .filter(|_| asked.is_some());
                let (question, quick) = asked.unzip();
                fields["question"] = json!(question);
                fields["quick"] = json!(quick.unwrap_or_default());
                fields["waiting_since"] = json!(waiting_since);
                fields["verdict"] =
                    results::stored_result(own.and_then(|own| own.result.as_deref()));
                fields["unread"] = json!(unread);
            }
            if let Some(size) = sizes.get(&pane.pane_id) {
                fields["ram_mb"] = json!(size.ram_mb);
                fields["started_at"] = json!(size.started_at);
            }
        }
        Ok(())
    }

    pub async fn send_to_herdr_pane(&self, pane: &str, text: &str) -> Outcome<()> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(Fail::Bad("text is empty".into()));
        }
        self.listed_pane(pane)?;
        let question: Option<String> = self.with_db(|connection| {
            Ok(connection
                .query_row(
                    "SELECT question FROM own_sessions WHERE pane = ?1",
                    params![pane],
                    |row| row.get(0),
                )
                .optional()?
                .flatten())
        })?;
        let herdr = self.inner.deps.herdr.clone();
        let target = pane.to_string();
        tokio::task::spawn_blocking(move || {
            let question = Question::read(question.as_deref());
            give_answer(herdr.as_ref(), &target, &target, question.as_ref(), &text)
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
        self.with_db(|connection| {
            connection.execute(
                &format!("UPDATE own_sessions SET question = NULL, waiting_at = NULL, result = NULL, is_busy = 0, {NEW_OWN_ROUND_SQL} WHERE pane = ?1"),
                params![pane],
            )?;
            Ok(())
        })?;
        if let Ok(mut kept) = self.inner.herdr_panes.lock()
            && let Some(sent) = kept.iter_mut().find(|kept| kept.pane_id == pane)
        {
            sent.state = AgentState::Working;
        }
        self.changed("herdr");
        Ok(())
    }

    pub fn mark_own_read(&self, pane: &str) -> Outcome<()> {
        self.listed_pane(pane)?;
        self.with_db(|connection| {
            connection.execute(
                "INSERT INTO own_sessions (pane, claude_id, read_at) VALUES (?1, '', ?2) ON CONFLICT(pane) DO UPDATE SET read_at = excluded.read_at",
                params![pane, self.now()],
            )?;
            Ok(())
        })?;
        self.changed("herdr");
        Ok(())
    }

    pub(crate) async fn measure_own_sessions(&self) {
        let now = self.now();
        let panes = self.kept_panes().unwrap_or_default();
        let is_due = self.inner.own_sizes.lock().is_ok_and(|sizes| {
            sizes
                .measured_at
                .is_none_or(|at| now - at >= MEASURE_EVERY_SECS)
        });
        if panes.is_empty() || !is_due {
            return;
        }
        let herdr = self.inner.deps.herdr.clone();
        let processes = self.inner.deps.processes.clone();
        let measured = tokio::task::spawn_blocking(move || {
            let rows = processes.rows().ok()?;
            let sizes = panes.into_iter().filter_map(|pane| {
                let shell = herdr.shell_pid(&pane.pane_id).ok()?;
                let size = OwnSize {
                    ram_mb: (tree_rss_kb(&rows, shell) / 1024) as i64,
                    started_at: claude_under(&rows, shell)
                        .and_then(|claude| claude.elapsed_secs)
                        .map(|elapsed| now - elapsed),
                };
                Some((pane.pane_id, size))
            });
            Some(sizes.collect::<HashMap<_, _>>())
        })
        .await;
        let Ok(Some(by_pane)) = measured else { return };
        let is_news = self.inner.own_sizes.lock().is_ok_and(|mut sizes| {
            let is_news = !is_same_size(&sizes.by_pane, &by_pane);
            *sizes = OwnSizes {
                measured_at: Some(now),
                by_pane,
            };
            is_news
        });
        if is_news {
            self.changed("herdr");
        }
    }
}
