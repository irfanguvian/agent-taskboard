use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::App;
use crate::audit;
use crate::checks::{Check, HookCall};
use crate::core::{Outcome, Wait};
use crate::sleep::FINISHED_RUN_SQL;
use crate::store::{self, BEING_SENT, NOT_SENT, STARTED_BY_BOARD_SQL, SessionRow};

const VERDICT_WORDS: [&str; 4] = ["PASS", "FAIL", "BLOCKED", "DONE"];
const ERRORS_OF_ONE_RUN: [&str; 2] = ["invalid_request", "max_output_tokens"];
const VERDICT_LINE: &str = "verdict:";
const NEEDS_LINE: &str = "what i need from you";
const NOTHING: [&str; 3] = ["nothing", "none", "-"];
const LONGEST_TEXT: usize = 300;
const NO_MESSAGE: &str = "It finished without a message.";
const TAIL_BYTES: u64 = 256 * 1024;
const MISSED_END_AFTER_SECS: i64 = 20;
const MOST_OLDER_RESULTS: usize = 10;

#[derive(Debug, PartialEq)]
pub(crate) struct TurnResult {
    pub(crate) word: Option<String>,
    pub(crate) text: String,
    pub(crate) needs: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Answers {
    Words,
    Numbers,
    Yes,
}

impl Answers {
    fn name(self) -> &'static str {
        match self {
            Answers::Words => "words",
            Answers::Numbers => "numbers",
            Answers::Yes => "yes",
        }
    }
}

pub(crate) struct Question {
    pub(crate) text: String,
    pub(crate) quick: Vec<String>,
    pub(crate) answers: Answers,
}

impl Question {
    pub(crate) fn plain(text: String) -> Question {
        Question {
            text,
            quick: Vec::new(),
            answers: Answers::Words,
        }
    }

    pub(crate) fn go_on(text: String) -> Question {
        Question {
            text,
            quick: vec!["Continue".into()],
            answers: Answers::Words,
        }
    }

    pub(crate) fn permission(text: String) -> Question {
        Question {
            text,
            quick: vec!["Yes".into()],
            answers: Answers::Yes,
        }
    }

    pub(crate) fn json(&self) -> String {
        json!({"text": self.text, "quick": self.quick, "answers": self.answers.name()}).to_string()
    }

    pub(crate) fn read(stored: Option<&str>) -> Option<Question> {
        let stored: Value = serde_json::from_str(stored?).ok()?;
        Some(Question {
            text: stored["text"].as_str()?.to_string(),
            quick: stored["quick"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|answer| answer.as_str().map(str::to_string))
                .collect(),
            answers: match stored["answers"].as_str() {
                Some("numbers") => Answers::Numbers,
                Some("yes") => Answers::Yes,
                _ => Answers::Words,
            },
        })
    }

    pub(crate) fn key_for(&self, words: &str) -> Option<String> {
        let place = self.quick.iter().position(|answer| answer == words)?;
        (self.answers != Answers::Words).then(|| (place + 1).to_string())
    }

    pub(crate) fn has_open_box(&self) -> bool {
        self.answers != Answers::Words
    }
}

fn is_heading(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

fn plain(line: &str) -> String {
    let text: String = line
        .trim()
        .trim_start_matches(['#', '>'])
        .chars()
        .filter(|letter| !matches!(letter, '*' | '`'))
        .collect();
    text.replace("__", "").trim().to_string()
}

fn cut(text: &str) -> String {
    if text.chars().count() <= LONGEST_TEXT {
        return text.to_string();
    }
    let kept: String = text.chars().take(LONGEST_TEXT - 1).collect();
    format!("{}…", kept.trim_end())
}

fn after_label<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let start = line.get(..label.len())?;
    start
        .eq_ignore_ascii_case(label)
        .then(|| line[label.len()..].trim())
}

fn read_verdict(rest: &str) -> (Option<String>, String) {
    let word: String = rest
        .chars()
        .take_while(|letter| letter.is_ascii_alphabetic())
        .collect();
    let known = VERDICT_WORDS.iter().find(|known| **known == word);
    match known {
        Some(known) => {
            let text = rest[known.len()..]
                .trim_start_matches([' ', '.', ',', ':', ';', '!', '-', '–', '—'])
                .to_string();
            (Some(known.to_string()), text)
        }
        None => (None, rest.to_string()),
    }
}

fn read_needs(lines: &[String]) -> Option<String> {
    let (place, first) = lines.iter().enumerate().find_map(|(place, line)| {
        after_label(line, NEEDS_LINE).map(|rest| (place, rest.trim_start_matches(':').trim()))
    })?;
    let is_listed =
        |line: &&String| line.starts_with(|letter: char| letter.is_ascii_digit() || letter == '-');
    let following = &lines[place + 1..];
    let mut parts: Vec<&str> = vec![first];
    match following.first() {
        Some(next) if first.is_empty() && !is_listed(&next) => parts.push(next),
        _ => parts.extend(following.iter().take_while(is_listed).map(String::as_str)),
    }
    let needs = parts.join(" ").trim().to_string();
    let is_nothing = NOTHING
        .iter()
        .any(|nothing| needs.trim_end_matches('.').eq_ignore_ascii_case(nothing));
    (!needs.is_empty() && !is_nothing).then(|| cut(&needs))
}

pub(crate) fn read_result(message: &str) -> TurnResult {
    let lines: Vec<(bool, String)> = message
        .lines()
        .map(|line| (is_heading(line), plain(line)))
        .filter(|(_, line)| !line.is_empty())
        .collect();
    let texts: Vec<String> = lines.iter().map(|(_, line)| line.clone()).collect();
    let verdict = texts
        .iter()
        .enumerate()
        .find_map(|(place, line)| Some((place, after_label(line, VERDICT_LINE)?)));
    let (word, text) = match verdict {
        Some((place, rest)) => {
            let (word, text) = read_verdict(rest);
            let text = if text.is_empty() {
                texts.get(place + 1).cloned().unwrap_or_default()
            } else {
                text
            };
            (word, text)
        }
        None => {
            let first = lines
                .iter()
                .find(|(is_heading, _)| !is_heading)
                .or(lines.first());
            let text = first.map_or(NO_MESSAGE.to_string(), |(_, line)| line.clone());
            (None, text)
        }
    };
    TurnResult {
        word,
        text: cut(&text),
        needs: read_needs(&texts),
    }
}

pub(crate) fn verdict_line(text: &str) -> Option<String> {
    let mut lines = text.lines().map(plain).filter(|line| !line.is_empty());
    let rest = lines.find_map(|line| Some(after_label(&line, VERDICT_LINE)?.to_string()))?;
    let shown = if rest.is_empty() { lines.next()? } else { rest };
    Some(cut(&shown))
}

pub(crate) fn question_at_end(message: &str, result: &TurnResult) -> Option<Question> {
    if result.word.as_deref() == Some("BLOCKED") {
        let need = result.needs.as_ref().unwrap_or(&result.text);
        return Some(Question::plain(need.clone()));
    }
    let last = message
        .lines()
        .rev()
        .map(plain)
        .find(|line| !line.is_empty())?;
    last.ends_with('?').then(|| Question {
        text: cut(&last),
        quick: vec!["Yes".into()],
        answers: Answers::Words,
    })
}

pub(crate) fn question_of_box(input: &Value) -> Question {
    let asked: Vec<&Value> = input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let texts: Vec<&str> = asked
        .iter()
        .filter_map(|question| question["question"].as_str())
        .collect();
    let quick: Vec<String> = match asked.as_slice() {
        [only] if only["multiSelect"] != true => only["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option["label"].as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    Question {
        text: if texts.is_empty() {
            "It asks a question. Open it to answer.".into()
        } else {
            cut(&texts.join(" "))
        },
        quick,
        answers: Answers::Numbers,
    }
}

pub(crate) fn result_json(result: &TurnResult, at: i64) -> String {
    json!({"word": result.word, "text": result.text, "needs": result.needs, "at": at}).to_string()
}

pub(crate) fn stored_result(stored: Option<&str>) -> Value {
    stored
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null)
}

pub(crate) fn has_items(event: &Value, name: &str) -> bool {
    event[name]
        .as_array()
        .is_some_and(|items| !items.is_empty())
}

pub(crate) fn message_of(event: &Value) -> &str {
    event["last_assistant_message"].as_str().unwrap_or_default()
}

pub(crate) fn error_question(event: &Value) -> Question {
    let why = Some(message_of(event))
        .filter(|text| !text.trim().is_empty())
        .or(event["error"].as_str())
        .unwrap_or("it did not say why");
    Question::go_on(cut(&format!("Claude stopped: {}", plain(why))))
}

pub(crate) fn older_results(
    connection: &Connection,
    ids: &str,
) -> anyhow::Result<HashMap<i64, Vec<Value>>> {
    let mut statement = connection.prepare(
        "SELECT folded_into, id, result FROM sessions WHERE folded_into IN (SELECT value FROM json_each(?1)) AND result IS NOT NULL ORDER BY id DESC",
    )?;
    let rows = statement.query_map(params![ids], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut older: HashMap<i64, Vec<Value>> = HashMap::new();
    for row in rows {
        let (newest, id, result) = row?;
        let result = stored_result(Some(&result));
        let results = older.entry(newest).or_default();
        if results.len() < MOST_OLDER_RESULTS {
            results.push(
                json!({"id": id, "at": result["at"], "word": result["word"], "text": result["text"]}),
            );
        }
    }
    Ok(older)
}

pub(crate) fn conversation_folder(claude_folder: &Path, folder: &str) -> PathBuf {
    let name: String = folder
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                '-'
            }
        })
        .collect();
    claude_folder.join("projects").join(name)
}

fn conversation_file(history_file: &Path, folder: &str, claude_id: &str) -> Option<PathBuf> {
    let folder = conversation_folder(history_file.parent()?, folder);
    Some(folder.join(format!("{claude_id}.jsonl")))
}

pub(crate) fn moment_of(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hours, minutes, seconds) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year.div_euclid(4) - year.div_euclid(100)
        + year.div_euclid(400)
        + (153 * month + 2) / 5
        + day
        - 1
        - 719_468;
    Some(days * 86_400 + hours * 3600 + minutes * 60 + seconds)
}

fn last_words_of(file: &Path, after: Option<i64>) -> Option<String> {
    let mut open = std::fs::File::open(file).ok()?;
    let size = open.metadata().ok()?.len();
    open.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    open.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let last = text
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|entry| {
            matches!(entry["type"].as_str(), Some("assistant" | "user"))
                && entry["isSidechain"] != true
        })?;
    if last["type"] != "assistant" {
        return None;
    }
    if let Some(after) = after
        && moment_of(last["timestamp"].as_str()?)? <= after
    {
        return None;
    }
    let words: Vec<&str> = last["message"]["content"]
        .as_array()?
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str())
        .collect();
    (!words.is_empty()).then(|| words.join("\n"))
}

impl App {
    fn end_turn(
        &self,
        connection: &Connection,
        row: &SessionRow,
        message: &str,
        is_busy: bool,
    ) -> Outcome<()> {
        let result = read_result(message);
        let asked = question_at_end(message, &result);
        let is_early_note = is_busy && result.word.is_none() && asked.is_none();
        connection.execute(
            "UPDATE sessions SET state = 'idle', result = ?1, busy_since = ?2, asleep_at = NULL WHERE id = ?3",
            params![
                (!is_early_note).then(|| result_json(&result, self.now())),
                is_busy.then(|| self.now()),
                row.id
            ],
        )?;
        if row.audit != 0 && !is_early_note {
            self.note_audit_result(connection, row, &result, asked.is_some(), message)?;
        }
        match asked.filter(|_| row.audit != audit::REPORTS) {
            Some(question) => {
                self.set_waiting_for(connection, row, Some(Wait::Reply), Some(&question))
            }
            None if row.waiting_source.as_deref() == Some(Wait::Page.name()) => Ok(()),
            None => self.set_waiting(connection, row, None),
        }
    }

    fn go_on(&self, connection: &Connection, row: &SessionRow) -> Outcome<bool> {
        let is_reply = row.waiting_source.as_deref() == Some(Wait::Reply.name());
        if row.result.is_none() && row.busy_since.is_none() && !is_reply {
            return Ok(false);
        }
        connection.execute(
            "UPDATE sessions SET state = 'working', result = NULL, busy_since = NULL, code = 0 WHERE id = ?1",
            params![row.id],
        )?;
        if is_reply {
            self.set_waiting(connection, row, None)?;
        }
        Ok(true)
    }

    fn new_words(&self, connection: &Connection, row: &SessionRow, words: &str) -> Outcome<()> {
        self.note_audit_words(connection, row, words)?;
        let has_arrived = row.held != NOT_SENT && (row.held != 0 || row.error.is_some());
        if has_arrived {
            connection.execute(
                "UPDATE sessions SET held = 0, phase = 'working', started_at = COALESCE(started_at, ?1), error = NULL, asleep_at = NULL WHERE id = ?2",
                params![self.now(), row.id],
            )?;
        }
        if row.held == BEING_SENT {
            let name = row.agent_name.as_deref().unwrap_or_default();
            store::add_event(connection, row.id, "started", name, self.now())?;
        }
        connection.execute(
            "UPDATE sessions SET state = 'working', result = NULL, busy_since = NULL, code = 0, pending_message = NULL WHERE id = ?1",
            params![row.id],
        )?;
        self.set_waiting(connection, row, None)
    }

    pub(crate) fn run_event(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
        reply: &mut Value,
    ) -> Outcome<bool> {
        let (event, tool) = (call.event, call.tool());
        let waits = row.waiting_source.as_deref();
        if call.name() == "PreToolUse"
            && let Some(why) = self.why_audit_refuses(connection, row, call)?
        {
            reply["refuse"] = json!(why);
            return Ok(false);
        }
        match call.name() {
            "PreToolUse" if tool == "AskUserQuestion" => {
                let asked = question_of_box(&event["tool_input"]);
                self.set_waiting_for(connection, row, Some(Wait::Ask), Some(&asked))?;
            }
            "PreToolUse" => {
                let goes_on = !call.is_from_helper() && self.go_on(connection, row)?;
                let was_told = waits == Some(Wait::Notify.name());
                if was_told {
                    self.set_waiting(connection, row, None)?;
                }
                return match self.check_tool(connection, row, call)? {
                    Check::Go => Ok(goes_on || was_told),
                    Check::Wait => {
                        reply["wait_ms"] =
                            json!(self.inner.config.ram_wait_step.as_millis() as u64);
                        Ok(goes_on || was_told)
                    }
                    Check::Ask(why) => {
                        reply["ask"] = json!(why);
                        let asked = Question::permission(why);
                        self.set_waiting_for(
                            connection,
                            row,
                            Some(Wait::Permission),
                            Some(&asked),
                        )?;
                        Ok(true)
                    }
                };
            }
            "PostToolUse" => {
                let is_answered = waits == Some(Wait::Ask.name()) && tool == "AskUserQuestion";
                if !is_answered && waits != Some(Wait::Notify.name()) {
                    return Ok(false);
                }
                self.set_waiting(connection, row, None)?;
            }
            "Notification" if waits.is_none() && event["notification_type"] != "idle_prompt" => {
                self.set_waiting(connection, row, Some(Wait::Notify))?;
            }
            "UserPromptSubmit" => {
                let words = event["prompt"].as_str().unwrap_or_default();
                self.new_words(connection, row, words)?;
            }
            "Stop" => {
                let is_busy =
                    has_items(event, "background_tasks") || has_items(event, "session_crons");
                self.end_turn(connection, row, message_of(event), is_busy)?;
                reply["look"] = json!("code");
            }
            "StopFailure" => {
                connection.execute(
                    "UPDATE sessions SET state = 'idle', result = NULL, busy_since = NULL WHERE id = ?1",
                    params![row.id],
                )?;
                let is_about_this_run = event["error"]
                    .as_str()
                    .is_some_and(|error| ERRORS_OF_ONE_RUN.contains(&error));
                if row.audit != 0 && !is_about_this_run {
                    self.empty_audit_line(connection)?;
                }
                let asked = error_question(event);
                self.set_waiting_for(connection, row, Some(Wait::Reply), Some(&asked))?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn note_code(&self, pane: &str, has_changes: bool) -> Outcome<()> {
        let is_new = self.with_db(|connection| {
            Ok(connection.execute(
                "UPDATE sessions SET code = ?1 WHERE pane_id = ?2 AND dispatch = 1 AND phase = 'working' AND closed = 0 AND code != ?1",
                params![has_changes, pane],
            )? > 0)
        })?;
        if is_new {
            self.changed("sessions");
        }
        Ok(())
    }

    pub(crate) async fn catch_up_missed_ends(&self) {
        let missed = self.with_db(|connection| {
            let rows = store::sessions_where(
                connection,
                "WHERE dispatch = 1 AND phase = 'working' AND closed = 0 AND held = 0 AND state = 'idle' AND result IS NULL AND waiting_source IS NULL AND error IS NULL AND background IS NULL AND COALESCE(active_at, started_at, 0) <= ?1",
                &[&(self.now() - MISSED_END_AFTER_SECS)],
            )?;
            rows.into_iter()
                .map(|row| Ok((store::claude_ids(connection, row.id)?.pop(), row)))
                .collect::<Outcome<Vec<_>>>()
        });
        for (claude_id, row) in missed.unwrap_or_default() {
            let Some(claude_id) = claude_id else { continue };
            let look = (claude_id.clone(), row.active_at);
            let is_known = self
                .inner
                .looked_up_ends
                .lock()
                .is_ok_and(|mut known| known.insert(row.id, look.clone()) == Some(look));
            if is_known {
                continue;
            }
            let folder = row.worktree.as_deref().unwrap_or(&row.repo);
            let file = conversation_file(&self.inner.config.history_file, folder, &claude_id);
            let busy_since = row.busy_since;
            let words =
                tokio::task::spawn_blocking(move || last_words_of(&file?, busy_since)).await;
            let Ok(Some(words)) = words else { continue };
            let saved = self.with_db(|connection| {
                let is_unchanged = store::session(connection, row.id)?.is_some_and(|now| {
                    now.state.as_deref() == Some("idle")
                        && now.result.is_none()
                        && now.waiting_source.is_none()
                });
                if is_unchanged {
                    self.end_turn(connection, &row, &words, false)?;
                }
                Ok(is_unchanged)
            });
            if matches!(saved, Ok(true)) {
                self.changed("sessions");
                self.changed("buttons");
            }
        }
    }

    fn older_finished_runs(&self) -> Outcome<Vec<(i64, SessionRow)>> {
        self.with_db(|connection| {
            let finished = store::sessions_where(
                connection,
                &format!("WHERE button_id IS NOT NULL AND {FINISHED_RUN_SQL} AND {STARTED_BY_BOARD_SQL} ORDER BY id DESC"),
                &[],
            )?;
            let mut newest_of: HashMap<Option<i64>, i64> = HashMap::new();
            Ok(finished
                .into_iter()
                .filter_map(|row| {
                    let newest = *newest_of.entry(row.button_id).or_insert(row.id);
                    (newest != row.id).then_some((newest, row))
                })
                .collect())
        })
    }

    pub(crate) async fn fold_older_runs(&self) {
        for (newest, row) in self.older_finished_runs().unwrap_or_default() {
            if !self.is_out_of_his_sight(&row).await {
                continue;
            }
            if let Err(fail) = self.mark_done(row.id).await {
                eprintln!("tb: run {} did not move to History: {fail:?}", row.id);
                continue;
            }
            let folded = self.with_db(|connection| {
                connection.execute(
                    "UPDATE sessions SET folded_into = ?1 WHERE id = ?2 OR folded_into = ?2",
                    params![newest, row.id],
                )?;
                Ok(())
            });
            if folded.is_ok() {
                self.changed("sessions");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::moment_of;

    #[test]
    fn n10_the_time_of_a_line_in_the_conversation_is_read() {
        assert_eq!(moment_of("2026-12-21T00:00:00.123Z"), Some(1_797_811_200));
        assert_eq!(moment_of("2024-02-29T23:59:59Z"), Some(1_709_251_199));
        assert_eq!(moment_of("soon"), None);
    }
}
