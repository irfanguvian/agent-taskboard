use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};

const NO_GROUP_NAME: &str = "No group";

fn tickets_text(count: i64) -> String {
    match count {
        1 => "1 open ticket; finish it first".to_string(),
        _ => format!("{count} open tickets; finish them first"),
    }
}

fn no_group_id(connection: &Connection) -> Outcome<i64> {
    let known = connection
        .query_row(
            "SELECT id FROM groups WHERE name = ?1 COLLATE NOCASE",
            params![NO_GROUP_NAME],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = known {
        return Ok(id);
    }
    connection.execute(
        "INSERT INTO groups (name) VALUES (?1)",
        params![NO_GROUP_NAME],
    )?;
    Ok(connection.last_insert_rowid())
}

impl App {
    pub fn delete_group(&self, id: i64) -> Outcome<Value> {
        let moved = self.with_db(|connection| {
            let name: String = connection
                .query_row(
                    "SELECT name FROM groups WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or(Fail::NotFound)?;
            let (open, finished): (i64, i64) = connection.query_row(
                "SELECT COUNT(*) FILTER (WHERE phase != 'done'), COUNT(*) FILTER (WHERE phase = 'done') FROM sessions WHERE group_id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if open > 0 {
                return Err(Fail::Bad(format!("{name} has {}", tickets_text(open))));
            }
            let transaction = connection.unchecked_transaction()?;
            if finished > 0 {
                let target = no_group_id(&transaction)?;
                if target == id {
                    return Err(Fail::Bad(format!(
                        "{name} keeps {finished} finished tickets; delete them in History first"
                    )));
                }
                transaction.execute(
                    "UPDATE sessions SET group_id = ?1 WHERE group_id = ?2",
                    params![target, id],
                )?;
            }
            transaction.execute("DELETE FROM folders WHERE group_id = ?1", params![id])?;
            transaction.execute("DELETE FROM groups WHERE id = ?1", params![id])?;
            transaction.commit()?;
            Ok(finished)
        })?;
        self.changed("groups");
        Ok(json!({"deleted": id, "moved": moved}))
    }
}
