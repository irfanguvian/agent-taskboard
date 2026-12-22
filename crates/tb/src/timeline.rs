use rusqlite::params;
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::store;

const MOST_ENTRIES: usize = 30;
const TIMELINE_SQL: &str = "SELECT events.at, events.kind, events.detail, sessions.id, sessions.title
    FROM events JOIN sessions ON sessions.id = events.session_id
    WHERE (sessions.id = ?1 AND events.kind IN ('started', 'restarted', 'phase', 'waiting', 'answered', 'stopped', 'paused', 'resumed', 'reopened', 'linked', 'done', 'error'))
       OR (sessions.parent_id = ?1 AND (events.kind IN ('created', 'waiting', 'error') OR (events.kind = 'phase' AND events.detail = 'final')))
    ORDER BY events.at DESC, events.id DESC";

#[derive(PartialEq)]
struct Told {
    kind: String,
    detail: String,
    session_id: i64,
}

impl App {
    pub fn timeline(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let mut statement = connection.prepare(TIMELINE_SQL)?;
            let mut rows = statement.query(params![id])?;
            let mut entries = Vec::new();
            let mut last_told = None;
            while let Some(row) = rows.next()? {
                let at: i64 = row.get(0)?;
                let told = Told {
                    kind: row.get(1)?,
                    detail: row.get(2)?,
                    session_id: row.get(3)?,
                };
                if last_told.as_ref() == Some(&told) {
                    continue;
                }
                if entries.len() == MOST_ENTRIES {
                    break;
                }
                let session = if told.session_id == id {
                    Value::Null
                } else {
                    json!({"id": told.session_id, "title": row.get::<_, String>(4)?})
                };
                entries.push(json!({
                    "at": at,
                    "kind": told.kind,
                    "detail": told.detail,
                    "session": session,
                }));
                last_told = Some(told);
            }
            Ok(json!(entries))
        })
    }
}
