use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::board::is_hidden_or_breaking;
use crate::core::{Fail, Outcome};
use crate::store::{self, SessionRow, UP_NEXT_AUTHOR};

const UPDATES_SHOWN: i64 = 20;
const MOST_UP_NEXT: usize = 10;
const MOST_UP_NEXT_LETTERS: usize = 120;

#[derive(Debug, Deserialize)]
pub struct NextItem {
    pub title: String,
    #[serde(default)]
    pub why: String,
}

fn is_one_short_line(text: &str) -> bool {
    text.chars().count() <= MOST_UP_NEXT_LETTERS && !text.chars().any(is_hidden_or_breaking)
}

fn posting_session(connection: &Connection, pane: &str, what: &str) -> Outcome<SessionRow> {
    let row = store::session_by_pane(connection, pane)?.ok_or(Fail::NotFound)?;
    if !row.first_mate && !row.orchestrator {
        return Err(Fail::Forbidden(format!(
            "only the First mate or an orchestrator can {what}"
        )));
    }
    Ok(row)
}

fn is_real_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    if !shaped {
        return false;
    }
    let year: u32 = text[0..4].parse().unwrap_or(0);
    let month: u32 = text[5..7].parse().unwrap_or(0);
    let day: u32 = text[8..10].parse().unwrap_or(0);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days_in_month).contains(&day)
}

const REMINDER_SELECT: &str = "SELECT r.id, r.text, r.due, r.session_id, s.title, r.created_at FROM reminders r LEFT JOIN sessions s ON s.id = r.session_id";

fn reminder_from_row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "text": row.get::<_, String>(1)?,
        "due": row.get::<_, Option<String>>(2)?,
        "session_id": row.get::<_, Option<i64>>(3)?,
        "session_title": row.get::<_, Option<String>>(4)?,
        "created_at": row.get::<_, i64>(5)?,
    }))
}

fn reminder_json(connection: &Connection, id: i64) -> Outcome<Option<Value>> {
    Ok(connection
        .query_row(
            &format!("{REMINDER_SELECT} WHERE r.id = ?1"),
            params![id],
            reminder_from_row,
        )
        .optional()?)
}

fn update_from_row(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "text": row.get::<_, String>(0)?,
        "at": row.get::<_, i64>(1)?,
        "author": row.get::<_, String>(2)?,
    }))
}

impl App {
    pub fn add_reminder(
        &self,
        text: &str,
        due: Option<&str>,
        pane: Option<&str>,
    ) -> Outcome<Value> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Fail::Bad("text is empty".into()));
        }
        if let Some(due) = due
            && !is_real_date(due)
        {
            return Err(Fail::Bad("due must be a real date like 2026-12-09".into()));
        }
        let value = self.with_db(|connection| {
            let session_id = match pane {
                Some(pane) => Some(
                    store::session_by_pane(connection, pane)?
                        .ok_or(Fail::NotFound)?
                        .id,
                ),
                None => None,
            };
            connection.execute(
                "INSERT INTO reminders (text, due, session_id, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![text, due, session_id, self.now()],
            )?;
            reminder_json(connection, connection.last_insert_rowid())?.ok_or(Fail::NotFound)
        })?;
        self.changed("reminders");
        Ok(value)
    }

    pub fn reminders(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let mut statement = connection.prepare(&format!(
                "{REMINDER_SELECT} WHERE r.cleared_at IS NULL ORDER BY r.due IS NULL, r.due, r.id"
            ))?;
            let rows = statement
                .query_map([], reminder_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!(rows))
        })
    }

    pub fn clear_reminder(&self, id: i64) -> Outcome<()> {
        self.with_db(|connection| {
            let cleared = connection.execute(
                "UPDATE reminders SET cleared_at = ?1 WHERE id = ?2 AND cleared_at IS NULL",
                params![self.now(), id],
            )?;
            if cleared == 0 {
                return Err(Fail::NotFound);
            }
            Ok(())
        })?;
        self.changed("reminders");
        Ok(())
    }

    pub fn add_update(&self, pane: &str, text: &str) -> Outcome<()> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Fail::Bad("text is empty".into()));
        }
        self.with_db(|connection| {
            let row = posting_session(connection, pane, "post updates")?;
            connection.execute(
                "INSERT INTO updates (session_id, text, at) VALUES (?1, ?2, ?3)",
                params![row.id, text, self.now()],
            )?;
            Ok(())
        })?;
        self.changed("updates");
        Ok(())
    }

    pub fn set_up_next(&self, pane: &str, items: &[NextItem]) -> Outcome<()> {
        if items.len() > MOST_UP_NEXT {
            return Err(Fail::Bad(format!("at most {MOST_UP_NEXT} items")));
        }
        let cleaned = items
            .iter()
            .map(|item| (item.title.trim(), item.why.trim()))
            .collect::<Vec<_>>();
        if cleaned.iter().any(|(title, why)| {
            title.is_empty() || !is_one_short_line(title) || !is_one_short_line(why)
        }) {
            return Err(Fail::Bad(format!(
                "title must be 1 to {MOST_UP_NEXT_LETTERS} letters and why at most {MOST_UP_NEXT_LETTERS}, each on one line"
            )));
        }
        let list = json!(
            cleaned
                .iter()
                .map(|(title, why)| json!({"title": title, "why": why}))
                .collect::<Vec<_>>()
        );
        self.with_db(|connection| {
            let row = posting_session(connection, pane, "set what is up next")?;
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "DELETE FROM updates WHERE session_id = ?1 AND author = ?2",
                params![row.id, UP_NEXT_AUTHOR],
            )?;
            if !cleaned.is_empty() {
                transaction.execute(
                    "INSERT INTO updates (session_id, text, at, author) VALUES (?1, ?2, ?3, ?4)",
                    params![row.id, list.to_string(), self.now(), UP_NEXT_AUTHOR],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;
        self.changed("sessions");
        Ok(())
    }

    pub fn first_mate_view(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            let session = match Self::live_first_mate(connection)? {
                Some(row) => store::session_json(connection, &row)?,
                None => Value::Null,
            };
            let mut statement = connection
                .prepare("SELECT text, at, author FROM updates WHERE session_id IN (SELECT id FROM sessions WHERE first_mate = 1) AND author != ?2 ORDER BY id DESC LIMIT ?1")?;
            let updates = statement
                .query_map(params![UPDATES_SHOWN, UP_NEXT_AUTHOR], update_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"session": session, "updates": updates}))
        })
    }

    pub fn session_updates(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let mut statement = connection.prepare(
                "SELECT text, at, author FROM updates WHERE session_id = ?1 AND author != ?3 ORDER BY id DESC LIMIT ?2",
            )?;
            let updates = statement
                .query_map(params![id, UPDATES_SHOWN, UP_NEXT_AUTHOR], update_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!(updates))
        })
    }

    pub async fn message_first_mate(&self, text: &str) -> Outcome<Value> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(Fail::Bad("text is empty".into()));
        }
        let live = self.with_db(Self::live_first_mate)?;
        if let Some(row) = live.as_ref()
            && row.running()
            && !row.closed
            && let Some(name) = row.agent_name.clone()
        {
            let herdr = self.herdr_for(true);
            let typed = text.clone();
            tokio::task::spawn_blocking(move || herdr.agent_prompt(&name, &typed))
                .await
                .map_err(|error| Fail::Internal(error.into()))??;
            self.save_board_message(row.id, &text)?;
            return self.session(row.id);
        }
        let stopped_mate = live.filter(|row| row.stopped).map(|row| row.id);
        let value = self.first_mate_with(Some(&text))?;
        if let Some(id) = value["id"].as_i64() {
            self.save_board_message(id, &text)?;
        }
        match stopped_mate {
            Some(id) => self.resume_session(id),
            None => Ok(value),
        }
    }

    fn save_board_message(&self, session_id: i64, text: &str) -> Outcome<()> {
        self.with_db(|connection| {
            connection.execute(
                "INSERT INTO updates (session_id, text, at, author) VALUES (?1, ?2, ?3, 'you')",
                params![session_id, text, self.now()],
            )?;
            Ok(())
        })?;
        self.changed("updates");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::is_real_date;

    #[test]
    fn due_dates_must_be_real_calendar_days() {
        assert!(is_real_date("2026-12-09"));
        assert!(is_real_date("2028-02-29"));
        assert!(is_real_date("2000-02-29"));
        assert!(!is_real_date("2027-02-29"));
        assert!(!is_real_date("2100-02-29"));
        assert!(!is_real_date("2026-04-31"));
        assert!(!is_real_date("2026-13-01"));
        assert!(!is_real_date("2026-00-10"));
        assert!(!is_real_date("2026-12-00"));
        assert!(!is_real_date("tomorrow"));
        assert!(!is_real_date("2026-1-09"));
        assert!(!is_real_date("2026-12-+9"));
    }
}
