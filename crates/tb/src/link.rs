use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::App;
use crate::core::Outcome;
use crate::store::{self, SESSION_PHASES, SessionRow};

const LINK_WAIT_SECS: i64 = 300;

#[derive(Clone)]
pub(crate) struct OpenedPane {
    claude_id: String,
    at: i64,
}

fn ticket_of_claude(connection: &Connection, claude_id: &str) -> Outcome<Option<SessionRow>> {
    let id: Option<i64> = connection
        .query_row(
            "SELECT session_id FROM claude_ids JOIN sessions ON sessions.id = session_id WHERE claude_id = ?1 AND first_mate = 0 ORDER BY claude_ids.id DESC LIMIT 1",
            params![claude_id],
            |row| row.get(0),
        )
        .optional()?;
    match id {
        Some(id) => Ok(store::session(connection, id)?),
        None => Ok(None),
    }
}

fn phase_after_link(row: &SessionRow) -> &str {
    match row.phase.as_str() {
        "done" => "final",
        "backlog" => row
            .stop_phase
            .as_deref()
            .filter(|phase| SESSION_PHASES.contains(phase))
            .unwrap_or("planning"),
        phase => phase,
    }
}

impl App {
    pub(crate) fn note_opened_pane(
        &self,
        connection: &Connection,
        pane: &str,
        event: &Value,
    ) -> Outcome<()> {
        if !matches!(
            event["hook_event_name"].as_str(),
            Some("SessionStart" | "UserPromptSubmit")
        ) {
            return Ok(());
        }
        let claude_id = event["session_id"].as_str().unwrap_or("");
        let is_known = ticket_of_claude(connection, claude_id)?.is_some();
        if let Ok(mut opened) = self.inner.opened_panes.lock() {
            if is_known {
                let claude_id = claude_id.to_string();
                let at = self.now();
                opened.insert(pane.to_string(), OpenedPane { claude_id, at });
            } else {
                opened.remove(pane);
            }
        }
        Ok(())
    }

    pub(crate) async fn link_opened_panes(&self) {
        let opened: Vec<(String, OpenedPane)> = match self.inner.opened_panes.lock() {
            Ok(opened) if !opened.is_empty() => opened.clone().into_iter().collect(),
            _ => return,
        };
        let Ok(_guard) = self.inner.tick_lock.try_lock() else {
            return;
        };
        let herdr = self.inner.deps.herdr.clone();
        let Ok(Ok(agents)) = tokio::task::spawn_blocking(move || herdr.agent_list()).await else {
            return;
        };
        let live: HashSet<String> = agents.into_iter().map(|agent| agent.pane_id).collect();
        for (pane, seen) in opened {
            if !live.contains(&pane) && self.now() - seen.at <= LINK_WAIT_SECS {
                continue;
            }
            if live.contains(&pane)
                && let Err(error) = self.link_pane(&pane, &seen.claude_id, &live).await
            {
                eprintln!("tb: linking pane {pane} to its ticket failed: {error:?}");
            }
            if let Ok(mut opened) = self.inner.opened_panes.lock()
                && opened
                    .get(&pane)
                    .is_some_and(|now| now.claude_id == seen.claude_id)
            {
                opened.remove(&pane);
            }
        }
    }

    async fn link_pane(&self, pane: &str, claude_id: &str, live: &HashSet<String>) -> Outcome<()> {
        let Some((workspace, _)) = pane.split_once(':') else {
            return Ok(());
        };
        let row = self.with_db(|connection| {
            if store::session_by_pane(connection, pane)?.is_some() {
                return Ok(None);
            }
            ticket_of_claude(connection, claude_id)
        })?;
        let Some(row) = row else { return Ok(()) };
        let has_live_claude = row.phase != "done"
            && !row.closed
            && row.pane_id.as_ref().is_some_and(|own| live.contains(own));
        if has_live_claude {
            return Ok(());
        }
        let name = format!("tb-{}", row.id);
        {
            let herdr = self.inner.deps.herdr.clone();
            let pane = pane.to_string();
            let name = name.clone();
            tokio::task::spawn_blocking(move || herdr.agent_rename(&pane, &name))
                .await
                .map_err(|error| crate::core::Fail::Internal(error.into()))??;
        }
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE sessions SET phase = ?1, pane_id = ?2, workspace_id = ?3, agent_name = ?4, closed = 0, stopped = 0, paused_at = NULL, pause_note = NULL, ended_at = NULL, error = NULL, pending_message = NULL, eta_at = NULL, waiting_source = NULL, state = NULL WHERE id = ?5",
                params![phase_after_link(&row), pane, workspace, name, row.id],
            )?;
            transaction.execute(
                "DELETE FROM claude_ids WHERE session_id = ?1 AND claude_id = ?2",
                params![row.id, claude_id],
            )?;
            transaction.execute(
                "INSERT INTO claude_ids (session_id, claude_id, at) VALUES (?1, ?2, ?3)",
                params![row.id, claude_id, self.now()],
            )?;
            store::add_event(&transaction, row.id, "linked", &name, self.now())?;
            if let Some(paused_at) = row.paused_at {
                let workers = store::sessions_where(
                    &transaction,
                    "WHERE parent_id = ?1 AND paused_at = ?2 AND stopped = 1 AND phase != 'done' ORDER BY id",
                    &[&row.id, &paused_at],
                )?;
                for worker in workers {
                    transaction.execute(
                        "UPDATE sessions SET stopped = 0, error = NULL, paused_at = NULL, pause_note = NULL WHERE id = ?1",
                        params![worker.id],
                    )?;
                    store::add_event(&transaction, worker.id, "resumed", "", self.now())?;
                }
            }
            transaction.commit()?;
            Ok(())
        })?;
        self.forget_focus(row.id);
        if self.put_back_work_files(row.id).await {
            self.forget_work_files(row.id);
        }
        self.changed("sessions");
        if let Some(message) = row.pending_message.clone() {
            let herdr = self.inner.deps.herdr.clone();
            tokio::task::spawn_blocking(move || herdr.agent_prompt(&name, &message))
                .await
                .map_err(|error| crate::core::Fail::Internal(error.into()))??;
        }
        Ok(())
    }

    pub(crate) async fn name_ticket_workspaces(&self) {
        let rows = self.with_db(|connection| {
            store::sessions_where(
                connection,
                "WHERE phase != 'done' AND closed = 0 AND first_mate = 0 AND workspace_id IS NOT NULL AND pane_id IS NOT NULL",
                &[],
            )?
            .into_iter()
            .map(|row| Ok((store::is_opened_by_hand(connection, row.id)?, row)))
            .collect::<Outcome<Vec<_>>>()
        });
        let Ok(rows) = rows else { return };
        let mut to_name = Vec::new();
        {
            let Ok(mut named) = self.inner.named_workspaces.lock() else {
                return;
            };
            named.retain(|id, _| rows.iter().any(|(_, row)| row.id == *id));
            for (by_hand, row) in rows {
                let (Some(workspace), Some(pane)) = (row.workspace_id, row.pane_id) else {
                    continue;
                };
                let label = format!("#{} {}", row.id, row.title);
                let name = (workspace.clone(), label.clone());
                if named.get(&row.id) != Some(&name) {
                    named.insert(row.id, name);
                    to_name.push((row.id, by_hand, workspace, pane, label));
                }
            }
        }
        if to_name.is_empty() {
            return;
        }
        let herdr = self.inner.deps.herdr.clone();
        let failed = tokio::task::spawn_blocking(move || {
            let mut failed = Vec::new();
            for (id, by_hand, workspace, pane, label) in to_name {
                let is_shared = by_hand && herdr.shares_workspace(&workspace);
                let renamed = if is_shared {
                    herdr.pane_rename(&pane, &label)
                } else {
                    herdr.workspace_rename(&workspace, &label)
                };
                if let Err(error) = renamed {
                    eprintln!("tb: naming herdr workspace {workspace} failed: {error:#}");
                    if !error.to_string().contains("_not_found)") {
                        failed.push(id);
                    }
                }
            }
            failed
        })
        .await
        .unwrap_or_default();
        if let Ok(mut named) = self.inner.named_workspaces.lock() {
            named.retain(|id, _| !failed.contains(id));
        }
    }
}
