use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path, PathBuf};

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::herdr::AgentState;
use crate::store::{self, SessionRow};

const NOTE_CHARS: usize = 200;
const MOST_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MOST_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
const WORK_FOLDER: &str = "scratchpad";
const PAGE_FOLDER: &str = "lavish";

pub(crate) struct Pause {
    pub(crate) at: i64,
    pub(crate) note: Option<String>,
}

fn short_note(note: Option<&str>) -> Option<String> {
    let words: Vec<&str> = note?.split_whitespace().collect();
    let text: String = words.join(" ").chars().take(NOTE_CHARS).collect();
    (!text.is_empty()).then_some(text)
}

fn work_folder_of(page: &Path) -> Option<PathBuf> {
    let mut folder = PathBuf::new();
    for part in page.parent()?.components() {
        folder.push(part);
        if part == Component::Normal(WORK_FOLDER.as_ref()) {
            return Some(folder);
        }
    }
    None
}

fn files_in(folder: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let details = entry.metadata().ok()?;
            details.is_file().then(|| (entry.path(), details.len()))
        })
        .collect()
}

fn make_private_folder(folder: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

fn copy_to(file: &Path, target: &Path) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        make_private_folder(parent)?;
    }
    fs::copy(file, target).map(|_| ())
}

fn copy_work_folder(folder: &Path, kept: &Path) -> usize {
    let mut total = 0;
    let mut lost = 0;
    let files = [files_in(&folder.join(PAGE_FOLDER)), files_in(folder)].concat();
    for (file, size) in files {
        let target = kept.join(file.strip_prefix("/").unwrap_or(&file));
        let is_too_big = size > MOST_FILE_BYTES || total + size > MOST_TOTAL_BYTES;
        if is_too_big || copy_to(&file, &target).is_err() {
            lost += 1;
        } else {
            total += size;
        }
    }
    lost
}

fn put_back(kept: &Path, folder: &Path) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    let mut is_complete = true;
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            is_complete &= put_back(kept, &path);
            continue;
        }
        let original = Path::new("/").join(path.strip_prefix(kept).unwrap_or(&path));
        if fs::symlink_metadata(&original).is_err() {
            is_complete &= copy_to(&path, &original).is_ok();
        }
    }
    is_complete
}

fn lost_files_text(lost: usize) -> Option<String> {
    match lost {
        0 => None,
        1 => Some("1 work file was not kept (too big or not readable)".to_string()),
        _ => Some(format!(
            "{lost} work files were not kept (too big or not readable)"
        )),
    }
}

impl App {
    pub fn session_id_of_pane(&self, pane: &str) -> Outcome<i64> {
        self.with_db(|connection| {
            Ok(store::session_by_pane(connection, pane)?
                .ok_or(Fail::NotFound)?
                .id)
        })
    }

    fn kept_work_folder(&self, id: i64) -> PathBuf {
        self.inner
            .config
            .data_dir
            .join("paused")
            .join(id.to_string())
    }

    async fn keep_work_files(&self, id: i64) -> Outcome<()> {
        let mut folders = self.with_db(|connection| {
            let mut statement =
                connection.prepare("SELECT path FROM pages WHERE session_id = ?1")?;
            let pages = statement
                .query_map(params![id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(pages
                .iter()
                .filter_map(|page| work_folder_of(Path::new(page)))
                .collect::<Vec<_>>())
        })?;
        folders.sort();
        folders.dedup();
        let kept = self.kept_work_folder(id);
        let lost = tokio::task::spawn_blocking(move || {
            folders
                .iter()
                .map(|folder| copy_work_folder(folder, &kept))
                .sum()
        })
        .await
        .map_err(|error| Fail::Internal(error.into()))?;
        let Some(text) = lost_files_text(lost) else {
            return Ok(());
        };
        self.with_db(|connection| {
            connection.execute(
                "UPDATE sessions SET error = COALESCE(error || '; ', '') || ?1 WHERE id = ?2",
                params![text, id],
            )?;
            Ok(())
        })
    }

    pub(crate) async fn put_back_work_files(&self, id: i64) -> bool {
        let kept = self.kept_work_folder(id);
        if !kept.is_dir() {
            return true;
        }
        tokio::task::spawn_blocking(move || put_back(&kept, &kept))
            .await
            .unwrap_or(false)
    }

    pub(crate) fn forget_work_files(&self, id: i64) {
        let _ = fs::remove_dir_all(self.kept_work_folder(id));
    }

    async fn pause_one(&self, id: i64, at: i64, note: Option<String>) -> Outcome<Value> {
        let value = self.stop_one_in(id, None, Some(Pause { at, note })).await?;
        self.keep_work_files(id).await?;
        Ok(value)
    }

    pub async fn pause_session(&self, id: i64, note: Option<&str>) -> Outcome<Value> {
        let _guard = self.inner.tick_lock.lock().await;
        let at = self.now();
        let value = self.pause_one(id, at, short_note(note)).await?;
        let workers = self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT id FROM sessions WHERE parent_id = ?1 AND phase != 'done' AND stopped = 0 ORDER BY id",
            )?;
            Ok(statement
                .query_map(params![id], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        for worker in workers {
            let is_still_paused = self.with_db(|connection| {
                Ok(store::session(connection, id)?.is_some_and(|row| row.paused_at == Some(at)))
            })?;
            if !is_still_paused {
                break;
            }
            match self.pause_one(worker, at, None).await {
                Ok(_) | Err(Fail::Bad(_)) => {}
                Err(other) => {
                    self.changed("sessions");
                    return Err(other);
                }
            }
        }
        self.changed("sessions");
        Ok(value)
    }

    pub fn resume_session(&self, id: i64) -> Outcome<Value> {
        self.resume_session_with(id, None, false)
    }

    pub fn resume_session_with(
        &self,
        id: i64,
        message: Option<&str>,
        focus: bool,
    ) -> Outcome<Value> {
        let message = message.map(str::trim).filter(|text| !text.is_empty());
        let value = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if !row.stopped {
                return Err(Fail::Bad("session is not stopped".into()));
            }
            let transaction = connection.unchecked_transaction()?;
            let mut ids = vec![id];
            if let Some(paused_at) = row.paused_at {
                let mut statement = transaction.prepare(
                    "SELECT id FROM sessions WHERE parent_id = ?1 AND paused_at = ?2 AND stopped = 1 AND phase != 'done' ORDER BY id",
                )?;
                for worker in
                    statement.query_map(params![id, paused_at], |row| row.get::<_, i64>(0))?
                {
                    ids.push(worker?);
                }
            }
            for one in ids {
                transaction.execute(
                    "UPDATE sessions SET stopped = 0, error = NULL, paused_at = NULL, pause_note = NULL WHERE id = ?1",
                    params![one],
                )?;
                let detail = if one == id { store::BY_HAND } else { "" };
                store::add_event(&transaction, one, "resumed", detail, self.now())?;
            }
            if message.is_some() {
                transaction.execute(
                    "UPDATE sessions SET pending_message = ?1 WHERE id = ?2",
                    params![message, id],
                )?;
            }
            transaction.commit()?;
            let was_paused = row.paused_at.is_some();
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            let mut value = store::session_json(connection, &row)?;
            value["was_paused"] = json!(was_paused);
            Ok(value)
        })?;
        if focus
            && value["was_paused"] == true
            && let Ok(mut asked) = self.inner.focus_after_start.lock()
        {
            asked.insert(id);
        }
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    pub fn reopen_session(&self, id: i64) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            if row.phase != "done" {
                return Err(Fail::Bad("session is not done".into()));
            }
            if row.first_mate {
                return Err(Fail::Bad(
                    "the First mate is not reopened; start a new one".into(),
                ));
            }
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE sessions SET phase = 'backlog', stopped = 0, stop_phase = 'final', ended_at = NULL, error = NULL, pending_message = NULL, eta_at = NULL, state = NULL, question = NULL, folded_into = NULL WHERE id = ?1",
                params![id],
            )?;
            store::add_event(&transaction, id, "reopened", store::BY_HAND, self.now())?;
            transaction.commit()?;
            let row = store::session(connection, id)?.ok_or(Fail::NotFound)?;
            Ok(store::session_json(connection, &row)?)
        })?;
        self.changed("sessions");
        self.kick();
        Ok(value)
    }

    pub(crate) fn forget_focus(&self, id: i64) -> bool {
        self.inner
            .focus_after_start
            .lock()
            .is_ok_and(|mut asked| asked.remove(&id))
    }

    pub(crate) async fn focus_if_asked(&self, id: i64) {
        if !self.forget_focus(id) {
            return;
        }
        let herdr = self.inner.deps.herdr.clone();
        let _ = tokio::task::spawn_blocking(move || herdr.agent_focus(&format!("tb-{id}"))).await;
    }

    pub(crate) fn start_second_run(
        &self,
        connection: &Connection,
        row: &SessionRow,
        state: AgentState,
    ) -> Outcome<bool> {
        let works_again = row.phase == "final"
            && !row.first_mate
            && state == AgentState::Working
            && row.state.as_deref() != Some("working");
        if !works_again {
            return Ok(false);
        }
        connection.execute(
            "UPDATE sessions SET phase = 'working', reopened = 1 WHERE id = ?1",
            params![row.id],
        )?;
        store::add_event(connection, row.id, "phase", "working", self.now())?;
        Ok(true)
    }

    pub(crate) fn end_second_run(
        &self,
        connection: &Connection,
        row: &SessionRow,
        state: Option<AgentState>,
    ) -> Outcome<bool> {
        let waits_on_user = matches!(
            row.waiting_source.as_deref(),
            Some("page" | "ask" | "herdr")
        );
        let has_ended = match state {
            None => true,
            Some(AgentState::Idle | AgentState::Done) => row.background.is_none() && !waits_on_user,
            Some(_) => false,
        };
        if !row.reopened || row.phase != "working" || !has_ended {
            return Ok(false);
        }
        let quiet_parent = store::parent_of_busy_worker(connection, row.id)?;
        connection.execute(
            "UPDATE sessions SET phase = 'final', reopened = 0, state = CASE WHEN state = 'working' THEN 'unknown' ELSE state END WHERE id = ?1",
            params![row.id],
        )?;
        store::add_event(connection, row.id, "phase", "final", self.now())?;
        self.tell_if_quiet_ended(connection, quiet_parent)?;
        Ok(true)
    }
}
