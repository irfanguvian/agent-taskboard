use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::App;
use crate::checks::{HookCall, command_text, edited_file, is_file_change};
use crate::core::{Fail, Outcome, Wait};
use crate::dispatch::{NewRun, RUN_AT_WORK_SQL};
use crate::projects::Places;
use crate::reads::{changed_paths, only_reads};
use crate::results::{TurnResult, conversation_folder};
use crate::settings::RunRules;
use crate::shell::without_dots;
use crate::sleep::FINISHED_RUN_SQL;
use crate::store::{self, STARTED_BY_BOARD_SQL, SessionRow};

pub(crate) const REPORTS: i64 = 1;
pub(crate) const APPROVED: i64 = 2;

const WORDS: &str = "/doctor prompt-audit";
const TITLE: &str = "Prompt Audit";
const GLOBAL_NAME: &str = "Global Rules";
const MOST_AT_A_TIME: i64 = 2;
const ROUND: &str = "audit_round";
const NEEDS_YES: &str = "needs_yes";
const NOTHING_TO_CHANGE: &str = "nothing_to_change";
const CHANGED: &str = "changed";
const FAILED: &str = "failed";
const BETWEEN_MESSAGES: &str = "\n\n---\n\n";
const MOST_LETTERS_OF_A_REPORT: usize = 60_000;
const RULE_FOLDERS: [&str; 5] = ["rules", "skills", "commands", "agents", "output-styles"];
const YES_WORDS: [&str; 4] = ["yes", "approve", "approved", "ya"];
const YES: &str = "Yes, make every change you listed, and only those. Leave a point that needs a decision from me as it is and name it again at the end. Do not commit or push. Then start your last message with \"Verdict: DONE.\" and say what you changed.";
const ONLY_REPORTS: &str = "The user has not approved this audit yet, so it only reports: nothing may change, and it asks nothing in a box. Read with Read, Grep, Glob or plain reading commands, and put each change and each question in your last message. The user approves on the taskboard, or with an answer that starts with yes.";
const ONLY_THIS_PLACE: &str = "The yes of the user covers only the files of this audited place. Leave every other file as it is and name it in your last message. Change a file of this place with Edit, or remove and move it with a plain command. Do not commit.";
pub(crate) const FIRST_RULE_OF_AN_AUDIT: &str =
    "This run is one part of the prompt audit of the taskboard.";
const RULES_OF_AN_AUDIT: &str = "The user reads only your last message, later, on the board. Change nothing, also no other file, until the user answers with a line that starts with yes. Until then every tool that changes something is refused. List each change in your last message instead: file, line, old text, new text and why. Ask no question while you work, and make no page and no document. Start your last message with exactly one of these two lines: \"Verdict: DONE. Nothing to change.\" or \"Verdict: BLOCKED. <number> changes wait for your yes.\"";
const SCOPE_OF_A_PROJECT: &str = "Audit only the files of this project. The files under ~/.claude have their own run: read them when you need them, but list no change for them.";
const SCOPE_OF_GLOBAL_RULES: &str = "Audit only the global files: ~/.claude/CLAUDE.md and the rules, skills, commands, agents and output styles right under ~/.claude. Every project has its own run, so do not search the other folders of this computer.";

struct AuditRow {
    is_in_line: bool,
    is_approved: bool,
    session_id: Option<i64>,
    model: Option<String>,
    result: Option<String>,
    checked_at: Option<i64>,
}

struct AuditPlace {
    project_id: i64,
    name: String,
    is_global: bool,
    rules: String,
}

pub(crate) fn rules_text(is_global: bool) -> String {
    let scope = if is_global {
        SCOPE_OF_GLOBAL_RULES
    } else {
        SCOPE_OF_A_PROJECT
    };
    format!("{FIRST_RULE_OF_AN_AUDIT} {RULES_OF_AN_AUDIT} {scope}")
}

pub(crate) fn is_yes(words: &str) -> bool {
    let first: String = words
        .trim_start()
        .chars()
        .take_while(|letter| letter.is_alphabetic())
        .collect();
    YES_WORDS.contains(&first.to_lowercase().as_str())
}

fn is_newest_message(report: Option<&str>, message: &str) -> bool {
    report
        .and_then(|report| report.strip_prefix(message))
        .is_some_and(|before| before.is_empty() || before.starts_with(BETWEEN_MESSAGES))
}

fn has_failed(row: &SessionRow) -> bool {
    let has_ended = row.stopped || row.state.as_deref() == Some("gone");
    row.held == 0
        && (row.error.is_some()
            || has_ended
            || row.waiting_source.as_deref() == Some(Wait::Reply.name()))
}

fn shown_result<'a>(audit: Option<&'a AuditRow>, run: Option<&SessionRow>, model: &str) -> &'a str {
    let Some(audit) = audit else {
        return "not_checked";
    };
    if audit.is_in_line {
        return "in_line";
    }
    let open = run.filter(|row| row.phase != "done" && row.audit != 0);
    if let Some(row) = open {
        if row.audit == APPROVED {
            return "changing";
        }
        if row.result.is_none() {
            return if has_failed(row) { FAILED } else { "checking" };
        }
    }
    if audit.model.as_deref() != Some(model) {
        return "not_checked";
    }
    match audit.result.as_deref() {
        Some(NEEDS_YES) if open.is_none() => "checked",
        Some(result) => result,
        None => "not_checked",
    }
}

fn real_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .or_else(|_| std::fs::canonicalize(path.parent().unwrap_or(path)))
        .unwrap_or_else(|_| path.to_path_buf())
}

fn linked_rules(global: &Path) -> Vec<PathBuf> {
    let mut places = vec![global.join("CLAUDE.md")];
    for name in RULE_FOLDERS {
        let folder = global.join(name);
        let inside = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        places.extend(inside.map(|entry| entry.path()));
        places.push(folder);
    }
    places
        .iter()
        .filter_map(|place| std::fs::canonicalize(place).ok())
        .collect()
}

fn audit_row(connection: &Connection, project_id: i64) -> Outcome<Option<AuditRow>> {
    Ok(connection
        .query_row(
            "SELECT in_line IS NOT NULL, session_id, model, result, checked_at, is_approved FROM audits WHERE project_id = ?1",
            params![project_id],
            |row| {
                Ok(AuditRow {
                    is_in_line: row.get(0)?,
                    session_id: row.get(1)?,
                    model: row.get(2)?,
                    result: row.get(3)?,
                    checked_at: row.get(4)?,
                    is_approved: row.get(5)?,
                })
            },
        )
        .optional()?)
}

fn run_of(connection: &Connection, audit: Option<&AuditRow>) -> Outcome<Option<SessionRow>> {
    match audit.and_then(|audit| audit.session_id) {
        Some(id) => Ok(store::session(connection, id)?),
        None => Ok(None),
    }
}

fn audited_project(connection: &Connection, run_id: i64) -> Outcome<Option<i64>> {
    Ok(connection
        .query_row(
            "SELECT project_id FROM audits WHERE session_id = ?1",
            params![run_id],
            |row| row.get(0),
        )
        .optional()?)
}

impl App {
    fn global_folder(&self) -> PathBuf {
        self.inner.config.home_dir.join(".claude")
    }

    fn is_global_audit(&self, row: &SessionRow) -> bool {
        Path::new(&row.repo) == self.global_folder()
    }

    pub(crate) fn rules_of_run(&self, row: &SessionRow) -> RunRules {
        match row.audit {
            0 if row.by_itself => RunRules::ByItself,
            0 => RunRules::None,
            _ if self.is_global_audit(row) => RunRules::GlobalAudit,
            _ => RunRules::ProjectAudit,
        }
    }

    fn audit_places(&self) -> Outcome<Vec<AuditPlace>> {
        let home_id = self.with_db(|connection| self.home_project(connection))?;
        let projects = self.work_history()?.projects;
        let global = self.rules_line(home_id, &self.inner.config.home_dir)?;
        let mut places: Vec<AuditPlace> = global
            .map(|rules| AuditPlace {
                project_id: home_id,
                name: GLOBAL_NAME.to_string(),
                is_global: true,
                rules,
            })
            .into_iter()
            .collect();
        for project in projects.iter().filter(|project| project.id != home_id) {
            if let Some(rules) = self.rules_line(project.id, Path::new(&project.folder))? {
                places.push(AuditPlace {
                    project_id: project.id,
                    name: project.name.clone(),
                    is_global: false,
                    rules,
                });
            }
        }
        Ok(places)
    }

    pub fn audit(&self) -> Outcome<Value> {
        let places = self.audit_places()?;
        self.with_db(|connection| {
            let chosen = self.chosen_model(connection)?;
            let mut has_old_model = false;
            let mut shown = Vec::with_capacity(places.len());
            for place in &places {
                let audit = audit_row(connection, place.project_id)?;
                let run = run_of(connection, audit.as_ref())?;
                let result = shown_result(audit.as_ref(), run.as_ref(), &chosen.model);
                has_old_model |= audit
                    .as_ref()
                    .and_then(|audit| audit.model.as_ref())
                    .is_some_and(|model| *model != chosen.model);
                shown.push(json!({
                    "project_id": place.project_id,
                    "name": place.name,
                    "is_global": place.is_global,
                    "rules": place.rules,
                    "checked_at": audit.as_ref().and_then(|audit| audit.checked_at),
                    "result": result,
                    "session_id": run.map(|run| run.id),
                }));
            }
            Ok(json!({
                "model": crate::settings::name_of_model(&chosen.model),
                "is_new_model": has_old_model,
                "places": shown,
            }))
        })
    }

    pub fn start_audit(&self, only: Option<i64>) -> Outcome<Value> {
        let mut places = self.audit_places()?;
        if let Some(only) = only {
            places.retain(|place| place.project_id == only);
            if places.is_empty() {
                return Err(Fail::NotFound);
            }
        }
        let added = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let chosen = self.chosen_model(&transaction)?;
            let mut added = 0;
            for place in &places {
                let audit = audit_row(&transaction, place.project_id)?;
                let run = run_of(&transaction, audit.as_ref())?;
                let now = shown_result(audit.as_ref(), run.as_ref(), &chosen.model);
                if matches!(now, "in_line" | "checking" | "changing") {
                    continue;
                }
                transaction.execute(
                    "INSERT INTO audits (project_id, in_line) VALUES (?1, (SELECT COALESCE(MAX(in_line), 0) + 1 FROM audits)) ON CONFLICT(project_id) DO UPDATE SET in_line = excluded.in_line",
                    params![place.project_id],
                )?;
                added += 1;
            }
            if added > 0 {
                transaction.execute(
                    "INSERT OR REPLACE INTO settings (name, value) VALUES (?1, '1')",
                    params![ROUND],
                )?;
                transaction.execute(
                    "UPDATE buttons SET last_run_at = ?1 WHERE kind = 'audit'",
                    params![self.now()],
                )?;
            }
            transaction.commit()?;
            Ok(added)
        })?;
        self.inner.is_audit_open.store(true, Ordering::Relaxed);
        self.changed("audit");
        self.changed("buttons");
        Ok(json!({"in_line": added}))
    }

    pub async fn approve_audit(&self, project_id: i64) -> Outcome<()> {
        self.with_db(|connection| {
            self.project_folder(connection, project_id)
                .map_err(|_| Fail::NotFound)?;
            let audit = audit_row(connection, project_id)?;
            if audit.as_ref().is_some_and(|audit| audit.is_approved) {
                return Ok(());
            }
            let run = run_of(connection, audit.as_ref())?;
            let model = self.chosen_model(connection)?.model;
            if shown_result(audit.as_ref(), run.as_ref(), &model) != NEEDS_YES {
                return Err(Fail::Conflict(
                    json!({"error": "there is no report to approve"}),
                ));
            }
            connection.execute(
                "UPDATE audits SET is_approved = 1, in_line = (SELECT COALESCE(MAX(in_line), 0) + 1 FROM audits) WHERE project_id = ?1",
                params![project_id],
            )?;
            Ok(())
        })?;
        self.changed("audit");
        let free = self.inner.deps.memory.free_percent();
        match self.claim_approved(free, Some(project_id))? {
            Some(id) => self.send_yes(id).await,
            None => Ok(()),
        }
    }

    fn has_room_for_audit(&self, connection: &Connection, free: u8) -> Outcome<bool> {
        let at_work: i64 = connection.query_row(
            &format!("SELECT COUNT(*) FROM sessions WHERE audit != 0 AND waiting_source IS NULL AND ({RUN_AT_WORK_SQL} OR (audit = ?1 AND {FINISHED_RUN_SQL}))"),
            params![APPROVED],
            |row| row.get(0),
        )?;
        Ok(at_work < MOST_AT_A_TIME
            && i64::from(free) >= self.queue_load(connection)?.needs_percent)
    }

    fn claim_approved(&self, free: u8, only: Option<i64>) -> Outcome<Option<i64>> {
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE audits SET in_line = NULL, is_approved = 0 WHERE is_approved = 1 AND NOT EXISTS (SELECT 1 FROM sessions WHERE id = session_id AND audit = ?1 AND phase = 'working')",
                params![REPORTS],
            )?;
            let mut next: Option<(i64, i64)> = transaction
                .query_row(
                    "SELECT project_id, sessions.id FROM audits JOIN sessions ON sessions.id = session_id WHERE is_approved = 1 AND sessions.result IS NOT NULL AND project_id = COALESCE(?1, project_id) ORDER BY in_line LIMIT 1",
                    params![only],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if !self.has_room_for_audit(&transaction, free)? {
                next = None;
            }
            if let Some((project_id, run_id)) = next {
                transaction.execute(
                    "UPDATE audits SET in_line = NULL, is_approved = 0 WHERE project_id = ?1",
                    params![project_id],
                )?;
                self.note_audit_yes(&transaction, run_id)?;
            }
            transaction.commit()?;
            Ok(next.map(|(_, run_id)| run_id))
        })
    }

    async fn send_yes(&self, id: i64) -> Outcome<()> {
        self.changed("sessions");
        let outcome = self.answer(id, YES).await;
        if outcome.is_err() {
            self.with_db(|connection| {
                connection.execute(
                    "UPDATE sessions SET audit = ?1 WHERE id = ?2 AND audit = ?3",
                    params![REPORTS, id, APPROVED],
                )?;
                Ok(())
            })?;
            self.changed("sessions");
        }
        outcome
    }

    fn note_audit_yes(&self, connection: &Connection, run_id: i64) -> Outcome<()> {
        connection.execute(
            "UPDATE sessions SET audit = ?1 WHERE id = ?2 AND audit = ?3 AND report IS NOT NULL",
            params![APPROVED, run_id, REPORTS],
        )?;
        Ok(())
    }

    pub(crate) fn note_audit_words(
        &self,
        connection: &Connection,
        row: &SessionRow,
        words: &str,
    ) -> Outcome<()> {
        if row.audit == REPORTS && is_yes(words) {
            self.note_audit_yes(connection, row.id)?;
        }
        Ok(())
    }

    pub(crate) fn note_audit_result(
        &self,
        connection: &Connection,
        row: &SessionRow,
        result: &TurnResult,
        has_question: bool,
        message: &str,
    ) -> Outcome<()> {
        let known: Option<String> = connection.query_row(
            "SELECT report FROM sessions WHERE id = ?1",
            params![row.id],
            |row| row.get(0),
        )?;
        let message: String = message.chars().take(MOST_LETTERS_OF_A_REPORT).collect();
        if is_newest_message(known.as_deref(), &message) {
            return Ok(());
        }
        let is_clean = known.is_none()
            && result.needs.is_none()
            && !has_question
            && result.text.to_lowercase().contains("nothing to change");
        let outcome = match row.audit {
            APPROVED => CHANGED,
            _ if is_clean => NOTHING_TO_CHANGE,
            _ => NEEDS_YES,
        };
        connection.execute(
            "UPDATE audits SET result = ?1, checked_at = ?2, model = run_model WHERE session_id = ?3",
            params![outcome, self.now(), row.id],
        )?;
        connection.execute(
            "UPDATE sessions SET report = substr(?1 || COALESCE(?2 || report, ''), 1, ?3), audit = CASE audit WHEN ?4 THEN 0 ELSE audit END WHERE id = ?5",
            params![
                message,
                BETWEEN_MESSAGES,
                MOST_LETTERS_OF_A_REPORT as i64,
                APPROVED,
                row.id
            ],
        )?;
        Ok(())
    }

    pub fn report(&self, id: i64) -> Outcome<Value> {
        self.with_db(|connection| {
            let text: Option<Option<String>> = connection
                .query_row(
                    "SELECT report FROM sessions WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(json!({"text": text.ok_or(Fail::NotFound)?}))
        })
    }

    pub(crate) fn empty_audit_line(&self, connection: &Connection) -> Outcome<()> {
        connection.execute(
            "UPDATE audits SET in_line = NULL, is_approved = 0 WHERE in_line IS NOT NULL",
            [],
        )?;
        connection.execute("DELETE FROM settings WHERE name = ?1", params![ROUND])?;
        Ok(())
    }

    fn is_change_elsewhere(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<bool> {
        let (tool, input) = (call.tool(), &call.event["tool_input"]);
        if only_reads(tool, input) {
            return Ok(false);
        }
        let cwd = Path::new(call.event["cwd"].as_str().unwrap_or(&row.repo));
        let changed = if is_file_change(tool) {
            edited_file(input).map(|file| vec![without_dots(&cwd.join(file))])
        } else {
            command_text(tool, input)
                .and_then(|line| changed_paths(line, cwd, &self.inner.config.home_dir))
        };
        let Some(changed) = changed else {
            return Ok(true);
        };
        let global = self.global_folder();
        let is_global = self.is_global_audit(row);
        let places = Places::load(connection, &self.inner.config)?;
        let project = audited_project(connection, row.id)?;
        let memory = conversation_folder(&global, &row.repo).join("memory");
        let mut real_folders = vec![real_path(Path::new(&row.repo))];
        real_folders.extend(if is_global {
            linked_rules(&global)
        } else {
            vec![real_path(&memory)]
        });
        let is_of_this_place = |path: &Path| match is_global {
            true => path.starts_with(&global),
            false => {
                path.starts_with(&memory)
                    || (project.is_some() && places.project_of(path) == project)
            }
        };
        Ok(!changed.iter().all(|path| {
            let real = real_path(path);
            let is_here = real_folders.iter().any(|folder| real.starts_with(folder));
            is_of_this_place(path) && (is_here || is_of_this_place(&real))
        }))
    }

    pub(crate) fn why_audit_refuses(
        &self,
        connection: &Connection,
        row: &SessionRow,
        call: &HookCall,
    ) -> Outcome<Option<&'static str>> {
        let (tool, input) = (call.tool(), &call.event["tool_input"]);
        Ok(match row.audit {
            REPORTS if !only_reads(tool, input) => Some(ONLY_REPORTS),
            APPROVED if self.is_change_elsewhere(connection, row, call)? => Some(ONLY_THIS_PLACE),
            _ => None,
        })
    }

    fn start_next_audit(&self, free: u8) -> Outcome<Option<(i64, Option<i64>)>> {
        self.with_db(|connection| {
            let next: Option<(i64, String, String)> = connection
                .query_row(
                    "SELECT projects.id, projects.name, projects.folder FROM audits JOIN projects ON projects.id = project_id WHERE in_line IS NOT NULL AND is_approved = 0 ORDER BY in_line LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((project_id, name, folder)) = next else {
                return Ok(None);
            };
            if !self.has_room_for_audit(connection, free)? {
                return Ok(None);
            }
            let is_global = Path::new(&folder) == self.inner.config.home_dir;
            let place = if is_global { GLOBAL_NAME } else { &name };
            let global = self.global_folder().display().to_string();
            let transaction = connection.unchecked_transaction()?;
            let old = audit_row(&transaction, project_id)?;
            let old = run_of(&transaction, old.as_ref())?
                .filter(|run| run.phase != "done")
                .map(|run| run.id);
            let run = NewRun {
                title: format!("{TITLE}: {place}"),
                words: WORDS,
                project_id,
                button_id: None,
                by_itself: true,
                folder: is_global.then_some(global.as_str()),
                audit: REPORTS,
            };
            let model = self.chosen_model(&transaction)?.model;
            let id = match self.insert_run(&transaction, &run) {
                Ok(id) => id,
                Err(_) => {
                    transaction.execute(
                        "UPDATE audits SET in_line = NULL, session_id = NULL, result = ?1, model = ?2 WHERE project_id = ?3",
                        params![FAILED, model, project_id],
                    )?;
                    transaction.commit()?;
                    return Ok(None);
                }
            };
            transaction.execute(
                "UPDATE audits SET in_line = NULL, session_id = ?1, run_model = ?2 WHERE project_id = ?3",
                params![id, model, project_id],
            )?;
            transaction.commit()?;
            Ok(Some((id, old)))
        })
    }

    async fn clear_clean_audits(&self) {
        let clean = self.with_db(|connection| {
            Ok(store::sessions_where(
                connection,
                "WHERE audit = ?1 AND phase = 'working' AND closed = 0 AND result IS NOT NULL AND id IN (SELECT session_id FROM audits WHERE result = ?2)",
                &[&REPORTS, &NOTHING_TO_CHANGE],
            )?)
        });
        for row in clean.unwrap_or_default() {
            if !self.is_out_of_his_sight(&row).await {
                continue;
            }
            if let Err(fail) = self.mark_done(row.id).await {
                eprintln!("tb: audit {} did not move to History: {fail:?}", row.id);
            }
        }
    }

    fn end_audit_round(&self) -> Outcome<()> {
        let waiting = self.with_db(|connection| {
            let is_going_on: bool = connection.query_row(
                &format!("SELECT EXISTS (SELECT 1 FROM audits WHERE in_line IS NOT NULL) OR EXISTS (SELECT 1 FROM sessions WHERE audit = ?1 AND waiting_source IS NULL AND {RUN_AT_WORK_SQL})"),
                params![REPORTS],
                |row| row.get(0),
            )?;
            let is_open: bool = connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM sessions WHERE audit != 0 AND phase != 'done')",
                [],
                |row| row.get(0),
            )?;
            if is_going_on {
                return Ok(0);
            }
            if !is_open {
                self.inner.is_audit_open.store(false, Ordering::Relaxed);
            }
            let has_round = connection.execute("DELETE FROM settings WHERE name = ?1", params![ROUND])? > 0;
            if !has_round {
                return Ok(0);
            }
            Ok(connection.query_row(
                "SELECT COUNT(*) FROM audits JOIN sessions ON sessions.id = audits.session_id WHERE audits.result = ?1 AND sessions.audit = ?2 AND sessions.phase != 'done'",
                params![NEEDS_YES, REPORTS],
                |row| row.get::<_, i64>(0),
            )?)
        })?;
        if waiting > 0 {
            let places = if waiting == 1 {
                "place needs"
            } else {
                "places need"
            };
            self.inner.deps.notifier.notify(
                "Taskboard",
                &format!("{TITLE}: {waiting} {places} your yes"),
            );
        }
        Ok(())
    }

    async fn is_left_alone(&self, id: i64) -> bool {
        let row = self.with_db(|connection| {
            Ok(store::sessions_where(
                connection,
                &format!("WHERE id = ?1 AND held = 0 AND state IS NOT 'working' AND (result IS NOT NULL OR (busy_since IS NULL AND background IS NULL)) AND {STARTED_BY_BOARD_SQL}"),
                &[&id],
            )?
            .pop())
        });
        match row {
            Ok(Some(row)) => self.is_out_of_his_sight(&row).await,
            _ => false,
        }
    }

    async fn go_on_with_checks(&self, free: u8) {
        match self.start_next_audit(free) {
            Ok(Some((id, old))) => {
                self.launch(id, Duration::ZERO);
                if let Some(old) = old
                    && self.is_left_alone(old).await
                    && let Err(fail) = self.mark_done(old).await
                {
                    eprintln!("tb: audit {old} did not move to History: {fail:?}");
                }
            }
            Ok(None) => {}
            Err(fail) => eprintln!("tb: the audit did not go on: {fail:?}"),
        }
    }

    pub(crate) async fn go_on_with_audit(&self, free: u8) {
        if !self.inner.is_audit_open.load(Ordering::Relaxed) {
            return;
        }
        self.clear_clean_audits().await;
        match self.claim_approved(free, None) {
            Ok(Some(id)) => {
                let app = self.clone();
                tokio::spawn(async move {
                    if let Err(fail) = app.send_yes(id).await {
                        eprintln!("tb: the yes did not reach audit {id}: {fail:?}");
                    }
                });
            }
            Ok(None) => self.go_on_with_checks(free).await,
            Err(fail) => eprintln!("tb: the audit did not go on: {fail:?}"),
        }
        if let Err(fail) = self.end_audit_round() {
            eprintln!("tb: the end of the audit was not told: {fail:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_yes;

    #[test]
    fn a7_only_a_line_that_starts_with_yes_is_a_yes() {
        for words in [
            "yes",
            "Yes, but only 1 and 3",
            " YES!",
            "Approved.",
            "ya lanjut",
        ] {
            assert!(is_yes(words), "{words}");
        }
        for words in [
            "",
            "why number 2?",
            "yesterday it was fine",
            "no",
            "is that a yes",
            "/doctor prompt-audit",
        ] {
            assert!(!is_yes(words), "{words}");
        }
    }
}
