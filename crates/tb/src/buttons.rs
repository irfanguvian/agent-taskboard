use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::board::is_good_name;
use crate::core::{Fail, Outcome};
use crate::dispatch::{NewRun, RUN_AT_WORK_SQL};
use crate::repeat::{self, Marks, Plan};

const AUDIT: &str = "audit";
const ICONS: [&str; 8] = [
    "play", "case", "chart", "gym", "disk", "cal", "checks", "folder",
];

#[derive(Deserialize)]
pub struct ButtonBody {
    name: String,
    icon: Option<String>,
    project_id: Option<i64>,
    prompt: String,
    repeats: Option<bool>,
    every_hours: Option<i64>,
    from: Option<String>,
    until: Option<String>,
    days: Option<Vec<bool>>,
}

pub(crate) struct Button {
    pub(crate) id: i64,
    name: String,
    icon: String,
    kind: String,
    project_id: Option<i64>,
    prompt: String,
    last_run_at: Option<i64>,
    running_id: Option<i64>,
    repeats: bool,
    plan: Plan,
    plan_saved_at: Option<i64>,
}

impl Button {
    fn from_row(row: &Row) -> rusqlite::Result<Button> {
        Ok(Button {
            id: row.get(0)?,
            name: row.get(1)?,
            icon: row.get(2)?,
            kind: row.get(3)?,
            project_id: row.get(4)?,
            prompt: row.get(5)?,
            last_run_at: row.get(6)?,
            running_id: row.get(7)?,
            repeats: row.get(8)?,
            plan: Plan {
                every_hours: row.get(9)?,
                from: row.get(10)?,
                until: row.get(11)?,
                days: repeat::read_days(&row.get::<_, String>(12)?),
            },
            plan_saved_at: row.get(13)?,
        })
    }

    fn marks(&self) -> Marks {
        Marks {
            latest: self.last_run_at,
            saved_at: self.plan_saved_at,
        }
    }

    pub(crate) fn is_due(&self, now: i64, offset: i64) -> bool {
        self.repeats
            && self.running_id.is_none()
            && self.project_id.is_some()
            && self.plan.is_due(self.marks(), now, offset)
    }

    fn json(&self, now: i64, offset: i64) -> Value {
        let next = self
            .repeats
            .then(|| self.plan.next_run_at(self.marks(), now, offset))
            .flatten();
        json!({
            "id": self.id,
            "name": self.name,
            "icon": self.icon,
            "kind": self.kind,
            "project_id": self.project_id,
            "prompt": self.prompt,
            "repeats": self.repeats,
            "every_hours": self.plan.every_hours,
            "from": repeat::clock_text(self.plan.from),
            "until": repeat::clock_text(self.plan.until),
            "days": self.plan.days,
            "last_run_at": self.last_run_at,
            "next_run_at": next,
            "running_session_id": self.running_id,
        })
    }
}

fn buttons_where(connection: &Connection, clause: &str, id: i64) -> Outcome<Vec<Button>> {
    let mut statement = connection.prepare(&format!(
        "SELECT id, name, icon, kind, project_id, prompt, last_run_at, (SELECT MAX(sessions.id) FROM sessions WHERE button_id = buttons.id AND {RUN_AT_WORK_SQL}), repeats, every_hours, from_minute, until_minute, days, plan_saved_at FROM buttons WHERE {clause} ORDER BY id"
    ))?;
    let rows = statement.query_map(params![id], Button::from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn repeating_buttons(connection: &Connection) -> Outcome<Vec<Button>> {
    buttons_where(connection, "id > ?1 AND repeats = 1", 0)
}

fn new_plan(body: &ButtonBody, old: Option<&Button>) -> Outcome<(bool, Plan)> {
    let mut plan = old.map_or(
        Plan {
            every_hours: 3,
            from: 10 * 60,
            until: 22 * 60,
            days: repeat::read_days("1111100"),
        },
        |button| button.plan.clone(),
    );
    let bad = || Fail::Bad(repeat::WHY_NO_PLAN.into());
    if let Some(every_hours) = body.every_hours {
        plan.every_hours = every_hours;
    }
    if let Some(from) = &body.from {
        plan.from = repeat::minutes_of(from).ok_or_else(bad)?;
    }
    if let Some(until) = &body.until {
        plan.until = repeat::minutes_of(until).ok_or_else(bad)?;
    }
    if let Some(days) = &body.days {
        plan.days = <[bool; 7]>::try_from(days.as_slice()).map_err(|_| bad())?;
    }
    if !plan.can_run() {
        return Err(bad());
    }
    let repeats = body
        .repeats
        .unwrap_or_else(|| old.is_some_and(|button| button.repeats));
    Ok((repeats, plan))
}

fn button(connection: &Connection, id: i64) -> Outcome<Button> {
    buttons_where(connection, "id = ?1", id)?
        .pop()
        .ok_or(Fail::NotFound)
}

impl App {
    fn check_button(
        &self,
        connection: &Connection,
        body: &ButtonBody,
        has_project: bool,
    ) -> Outcome<()> {
        if !is_good_name(body.name.trim()) {
            return Err(Fail::Bad("the name must be 1 to 80 letters".into()));
        }
        if body.prompt.trim().is_empty() {
            return Err(Fail::Bad("the prompt is empty".into()));
        }
        if let Some(icon) = &body.icon
            && !ICONS.contains(&icon.as_str())
        {
            return Err(Fail::Bad(format!(
                "the icon must be one of {}",
                ICONS.join(", ")
            )));
        }
        match body.project_id {
            Some(id) if has_project => self.project_folder(connection, id).map(|_| ()),
            None if !has_project => Ok(()),
            _ => Err(Fail::Bad("unknown project".into())),
        }
    }

    fn button_json(&self, button: &Button) -> Value {
        button.json(self.now(), self.inner.deps.clock.local_offset())
    }

    pub fn buttons(&self) -> Outcome<Value> {
        self.with_db(|connection| {
            Ok(json!(
                buttons_where(connection, "id > ?1", 0)?
                    .iter()
                    .map(|button| self.button_json(button))
                    .collect::<Vec<_>>()
            ))
        })
    }

    pub fn create_button(&self, body: &ButtonBody) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            self.check_button(connection, body, true)?;
            let (repeats, plan) = new_plan(body, None)?;
            connection.execute(
                "INSERT INTO buttons (name, icon, project_id, prompt, repeats, every_hours, from_minute, until_minute, days, plan_saved_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    body.name.trim(),
                    body.icon.as_deref().unwrap_or(ICONS[0]),
                    body.project_id,
                    body.prompt.trim(),
                    repeats,
                    plan.every_hours,
                    plan.from,
                    plan.until,
                    repeat::days_text(&plan.days),
                    self.now()
                ],
            )?;
            Ok(self.button_json(&button(connection, connection.last_insert_rowid())?))
        })?;
        self.changed("buttons");
        Ok(value)
    }

    pub fn change_button(&self, id: i64, body: &ButtonBody) -> Outcome<Value> {
        let value = self.with_db(|connection| {
            let old = button(connection, id)?;
            self.check_button(connection, body, old.kind != AUDIT)?;
            let (repeats, plan) = new_plan(body, Some(&old))?;
            let is_new_plan = repeats != old.repeats || plan != old.plan;
            connection.execute(
                "UPDATE buttons SET name = ?1, icon = COALESCE(?2, icon), project_id = ?3, prompt = ?4, repeats = ?5, every_hours = ?6, from_minute = ?7, until_minute = ?8, days = ?9, plan_saved_at = COALESCE(?10, plan_saved_at) WHERE id = ?11",
                params![
                    body.name.trim(),
                    body.icon,
                    body.project_id,
                    body.prompt.trim(),
                    repeats,
                    plan.every_hours,
                    plan.from,
                    plan.until,
                    repeat::days_text(&plan.days),
                    is_new_plan.then(|| self.now()),
                    id
                ],
            )?;
            Ok(self.button_json(&button(connection, id)?))
        })?;
        self.changed("buttons");
        Ok(value)
    }

    pub fn delete_button(&self, id: i64) -> Outcome<()> {
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE sessions SET button_id = NULL WHERE button_id = ?1",
                params![id],
            )?;
            let deleted = transaction.execute("DELETE FROM buttons WHERE id = ?1", params![id])?;
            if deleted == 0 {
                return Err(Fail::NotFound);
            }
            transaction.commit()?;
            Ok(())
        })?;
        self.changed("buttons");
        self.changed("sessions");
        Ok(())
    }

    async fn end_failed_start_of(&self, button_id: i64) -> Outcome<()> {
        let failed: Option<i64> = self.with_db(|connection| {
            Ok(connection
                .query_row(
                    "SELECT id FROM sessions WHERE button_id = ?1 AND phase = 'backlog' AND stopped = 0 AND held = 0 AND started_at IS NULL AND error IS NOT NULL",
                    params![button_id],
                    |row| row.get(0),
                )
                .optional()?)
        })?;
        match failed {
            Some(id) => self.mark_done(id).await.map(|_| ()),
            None => Ok(()),
        }
    }

    pub async fn press_button(&self, id: i64, force: bool) -> Outcome<Value> {
        let is_running =
            self.with_db(|connection| Ok(button(connection, id)?.running_id.is_some()))?;
        if !is_running && !force {
            self.check_ram_aside().await?;
        }
        let (run_id, is_new) = self.start_button(id, false).await?;
        Ok(json!({"session": self.session(run_id)?, "already_running": !is_new}))
    }

    pub(crate) async fn start_button(&self, id: i64, by_itself: bool) -> Outcome<(i64, bool)> {
        self.end_failed_start_of(id).await?;
        let (run_id, is_new) = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let pressed = button(&transaction, id)?;
            if let Some(running_id) = pressed.running_id {
                return Ok((running_id, false));
            }
            let run = NewRun {
                title: pressed.name,
                words: &pressed.prompt,
                project_id: pressed
                    .project_id
                    .ok_or_else(|| Fail::Bad("this button has no project".into()))?,
                button_id: Some(id),
                by_itself,
                folder: None,
                audit: 0,
            };
            let run_id = self.insert_run(&transaction, &run)?;
            transaction.execute(
                "UPDATE buttons SET last_run_at = ?1 WHERE id = ?2",
                params![self.now(), id],
            )?;
            transaction.commit()?;
            Ok((run_id, true))
        })?;
        if is_new {
            self.launch(run_id, Duration::ZERO);
            self.changed("buttons");
        }
        Ok((run_id, is_new))
    }
}
