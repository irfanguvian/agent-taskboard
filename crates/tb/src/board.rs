use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::herdr::{AgentState, HerdrPane};
use crate::{files, stale, store};

const MOST_IDS_PER_DELETE: usize = 500;
const SESSION_TABLES: [&str; 4] = ["events", "claude_ids", "pages", "updates"];

fn state_name(state: AgentState) -> &'static str {
    match state {
        AgentState::Idle | AgentState::Done => "idle",
        AgentState::Working => "working",
        AgentState::Blocked => "blocked",
        AgentState::Unknown => "unknown",
    }
}

pub(crate) const MOST_TITLE_LETTERS: usize = 80;

pub(crate) fn is_good_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MOST_TITLE_LETTERS
        && !name.chars().any(is_hidden_or_breaking)
}

pub(crate) fn remove_session_rows(connection: &Connection, id: i64) -> Outcome<usize> {
    stale::forget_board_records(connection, id)?;
    for table in SESSION_TABLES {
        connection.execute(
            &format!("DELETE FROM {table} WHERE session_id = ?1"),
            params![id],
        )?;
    }
    let reminders_changed = connection.execute(
        "UPDATE reminders SET session_id = NULL WHERE session_id = ?1",
        params![id],
    )?;
    connection.execute(
        "UPDATE sessions SET parent_id = NULL WHERE parent_id = ?1",
        params![id],
    )?;
    connection.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
    Ok(reminders_changed)
}

pub(crate) fn is_hidden_or_breaking(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{00AD}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

impl App {
    pub(crate) async fn sync_herdr_panes(&self) {
        let herdr = self.inner.deps.herdr.clone();
        let Ok(Ok((panes, terminals))) = tokio::task::spawn_blocking(move || {
            Ok::<_, anyhow::Error>((herdr.pane_list()?, herdr.pane_terminals()?))
        })
        .await
        else {
            return;
        };
        self.name_ticket_workspaces().await;
        let owned = self.with_db(|connection| {
            let mut statement = connection
                .prepare("SELECT pane_id FROM sessions WHERE pane_id IS NOT NULL AND (closed = 0 OR error IS NOT NULL)")?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        });
        let Ok(owned) = owned else { return };
        let listed = json!(
            panes
                .iter()
                .map(|pane| json!([
                    pane.pane_id,
                    terminals.get(&pane.pane_id).cloned().unwrap_or_default()
                ]))
                .collect::<Vec<_>>()
        )
        .to_string();
        if let Err(error) = self.with_db(|connection| {
            connection.execute(
                "DELETE FROM pane_titles WHERE NOT EXISTS (SELECT 1 FROM json_each(?1) WHERE json_extract(value, '$[0]') = pane_titles.pane AND json_extract(value, '$[1]') = pane_titles.terminal)",
                params![listed],
            )?;
            Ok(())
        }) {
            eprintln!("tb: pane titles cleanup failed: {error:?}");
        }
        let yours: Vec<HerdrPane> = panes
            .into_iter()
            .filter(|pane| !owned.contains(&pane.pane_id))
            .collect();
        let is_tidied = self.with_db(|connection| self.tidy_own_sessions(connection, &yours));
        let is_new_list = {
            let Ok(mut kept) = self.inner.herdr_panes.lock() else {
                return;
            };
            let is_new_list = *kept != yours;
            if is_new_list {
                *kept = yours;
            }
            is_new_list
        };
        if is_new_list || matches!(is_tidied, Ok(true)) {
            self.changed("herdr");
        }
    }

    pub(crate) fn listed_pane(&self, pane: &str) -> Outcome<()> {
        if self
            .kept_panes()?
            .iter()
            .any(|listed| listed.pane_id == pane)
        {
            Ok(())
        } else {
            Err(Fail::NotFound)
        }
    }

    pub async fn set_title(&self, pane: &str, title: &str) -> Outcome<Value> {
        let title = title.trim();
        if !is_good_name(title) {
            return Err(Fail::Bad(format!(
                "title must be 1 to {MOST_TITLE_LETTERS} letters on one line"
            )));
        }
        let renamed = self.with_db(|connection| {
            let id: Option<i64> = connection
                .query_row(
                    "SELECT id FROM sessions WHERE pane_id = ?1 AND phase != 'done' AND (closed = 0 OR error IS NOT NULL) ORDER BY id DESC LIMIT 1",
                    params![pane],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(id) = id else {
                return Ok(None);
            };
            connection.execute(
                "UPDATE sessions SET title = ?1 WHERE id = ?2",
                params![title, id],
            )?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(Some(store::session_json(connection, &row)?))
        })?;
        if let Some(session) = renamed {
            self.changed("sessions");
            self.changed("reminders");
            return Ok(session);
        }
        if self.listed_pane(pane).is_err() {
            self.sync_herdr_panes().await;
            self.listed_pane(pane)?;
        }
        let herdr = self.inner.deps.herdr.clone();
        let terminals = tokio::task::spawn_blocking(move || herdr.pane_terminals())
            .await
            .map_err(|error| Fail::Internal(error.into()))??;
        let terminal = terminals.get(pane).cloned().unwrap_or_default();
        self.with_db(|connection| {
            connection.execute(
                "INSERT INTO pane_titles (pane, terminal, title) VALUES (?1, ?2, ?3) ON CONFLICT(pane) DO UPDATE SET terminal = excluded.terminal, title = excluded.title",
                params![pane, terminal, title],
            )?;
            Ok(())
        })?;
        self.changed("herdr");
        Ok(json!({"pane": pane, "title": title}))
    }

    fn pane_titles(&self) -> Outcome<std::collections::HashMap<String, String>> {
        self.with_db(|connection| {
            let mut statement = connection.prepare("SELECT pane, title FROM pane_titles")?;
            let titles = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok(titles)
        })
    }

    pub fn herdr_panes(&self) -> Outcome<Value> {
        let titles = self.pane_titles()?;
        let kept = self.kept_panes()?;
        let folders: Vec<&str> = kept.iter().map(|pane| pane.cwd.as_str()).collect();
        let projects = self.projects_of_folders(&folders)?;
        let mut listed: Vec<Value> = kept
            .iter()
            .zip(projects)
            .map(|(pane, project_id)| {
                let mut fields = json!({
                    "pane": pane.pane_id,
                    "cwd": pane.cwd,
                    "title": titles.get(&pane.pane_id).unwrap_or(&pane.title),
                    "state": state_name(pane.state),
                });
                if let Some(project_id) = project_id {
                    fields["project_id"] = json!(project_id);
                }
                fields
            })
            .collect();
        self.add_own_fields(&kept, &mut listed)?;
        Ok(json!(listed))
    }

    pub fn herdr_pane_attach_command(&self, pane: &str) -> Outcome<Vec<String>> {
        self.listed_pane(pane)?;
        Ok(self.inner.deps.herdr.attach_command(pane))
    }

    pub fn delete_history(&self, ids: &[i64]) -> Outcome<Value> {
        if ids.is_empty() {
            return Err(Fail::Bad("ids is empty".into()));
        }
        if ids.len() > MOST_IDS_PER_DELETE {
            return Err(Fail::Bad(format!("at most {MOST_IDS_PER_DELETE} ids")));
        }
        let mut unique: Vec<i64> = Vec::with_capacity(ids.len());
        for id in ids {
            if !unique.contains(id) {
                unique.push(*id);
            }
        }
        let scratch_root = self.inner.config.data_dir.join("orchestrators");
        let mut scratch_folders = Vec::new();
        let lavish = self.lavish_pages();
        let (saved_files, reminders_changed) = self.with_db(|connection| {
            for id in &unique {
                let row = store::session(connection, *id)?.ok_or(Fail::NotFound)?;
                if row.phase != "done" {
                    return Err(Fail::Bad(format!("session {id} is not done")));
                }
                if row.scratch {
                    scratch_folders.push(scratch_root.join(id.to_string()));
                }
            }
            let transaction = connection.unchecked_transaction()?;
            let (pages, saved_files) = {
                let mut statement = transaction.prepare(
                    "SELECT id, path, saved_path FROM pages WHERE session_id IN (SELECT value FROM json_each(?1))",
                )?;
                let mut rows = statement.query(params![json!(unique).to_string()])?;
                let mut pages: Vec<(i64, String)> = Vec::new();
                let mut saved_files = Vec::new();
                while let Some(row) = rows.next()? {
                    pages.push((row.get(0)?, row.get(1)?));
                    saved_files.extend(row.get::<_, Option<String>>(2)?.map(PathBuf::from));
                }
                (pages, saved_files)
            };
            let claude_ids = stale::claude_ids_of(&transaction, &unique)?;
            let mut reminders_changed = 0;
            for id in &unique {
                reminders_changed += remove_session_rows(&transaction, *id)?;
            }
            let outside =
                stale::forget_outside_records(&transaction, &pages, &claude_ids, &lavish)?;
            files::forget_files_of_closed_talks(&transaction)?;
            transaction.commit()?;
            self.forget_page_copies(&pages, &outside);
            Ok((saved_files, reminders_changed))
        })?;
        for folder in scratch_folders {
            let _ = std::fs::remove_dir_all(&folder);
        }
        let pages_folder = self.inner.config.data_dir.join("pages");
        for file in saved_files {
            if file.parent() == Some(pages_folder.as_path()) {
                let _ = std::fs::remove_file(&file);
            }
        }
        self.changed("sessions");
        if reminders_changed > 0 {
            self.changed("reminders");
        }
        Ok(json!({"deleted": unique}))
    }
}
