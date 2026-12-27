use std::path::{Component, Path};

use rusqlite::{Connection, params};

use crate::checks::{HookCall, command_text, commands_in, edited_file, is_file_change};
use crate::core::{Outcome, Wait};
use crate::dispatch;
use crate::shell::program_name;
use crate::store::SessionRow;

const NOTES_FOLDERS: [&str; 3] = [".omc", ".learning", ".lavish"];
const PAGE_PROGRAM: &str = "lavish-axi";
const WAIT_FOR_ANSWERS: &str = "poll";
pub(crate) const NEW_RUN_ROUND_SQL: &str =
    "has_changes = has_changes AND (result IS NULL OR waiting_source IS NOT NULL)";
pub(crate) const NEW_OWN_ROUND_SQL: &str =
    "has_changes = has_changes AND (result IS NULL OR question IS NOT NULL)";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub has_changes: bool,
    pub has_review: bool,
    pub shows_page: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Turn {
    pub(crate) has_ended: bool,
    pub(crate) is_finished: bool,
}

pub(crate) fn step_of_work(facts: Facts, asks: bool) -> &'static str {
    if facts.has_review || (facts.shows_page && facts.has_changes) {
        "reviewing"
    } else if !facts.has_changes && (asks || facts.shows_page) {
        "planning"
    } else {
        "working"
    }
}

pub(crate) fn is_new_step(before: Facts, after: Facts, asks: bool) -> bool {
    step_of_work(before, asks) != step_of_work(after, asks)
}

pub(crate) fn step_of_run(row: &SessionRow, is_waiting: bool) -> Option<&'static str> {
    let state = dispatch::run_state(row, is_waiting)?;
    if row.phase == "done" {
        return None;
    }
    Some(match state {
        "paused" | "not_started" => "backlog",
        "ready" => "final",
        _ => {
            let waits_on_page = row.waiting_source.as_deref() == Some(Wait::Page.name());
            let facts = Facts {
                shows_page: row.facts.shows_page || waits_on_page,
                ..row.facts
            };
            step_of_work(facts, is_waiting)
        }
    })
}

pub(crate) fn starts_at_zero(call: &HookCall) -> bool {
    call.name() == "SessionStart"
        && matches!(call.event["source"].as_str(), Some("startup" | "clear"))
}

fn changes_project(call: &HookCall) -> bool {
    let Some(root) = call.root.filter(|_| is_file_change(call.tool())) else {
        return false;
    };
    edited_file(&call.event["tool_input"]).is_some_and(|file| {
        let file = Path::new(file);
        let inside = file.strip_prefix(root).unwrap_or(file);
        !inside.components().any(|part| {
            matches!(part, Component::Normal(name) if NOTES_FOLDERS.iter().any(|notes| name == *notes))
        })
    })
}

fn starts_review(call: &HookCall) -> bool {
    matches!(call.tool(), "Agent" | "Task")
        && call.event["tool_input"]["subagent_type"]
            .as_str()
            .is_some_and(|kind| kind.to_lowercase().contains("review"))
}

fn page_commands(call: &HookCall) -> Vec<String> {
    command_text(call.tool(), &call.event["tool_input"])
        .filter(|text| text.contains(PAGE_PROGRAM))
        .map(commands_in)
        .unwrap_or_default()
        .into_iter()
        .filter(|words| program_name(&words[0]) == PAGE_PROGRAM)
        .filter_map(|words| words.into_iter().nth(1))
        .collect()
}

fn shows_page(call: &HookCall) -> bool {
    page_commands(call)
        .iter()
        .any(|word| word == WAIT_FOR_ANSWERS || word.ends_with(".html"))
}

fn has_waited_for_answers(call: &HookCall) -> bool {
    call.event["tool_input"]["run_in_background"] != true
        && page_commands(call)
            .iter()
            .any(|word| word == WAIT_FOR_ANSWERS)
}

pub(crate) fn facts_after(before: Facts, call: &HookCall, turn: Turn) -> Facts {
    match call.name() {
        _ if starts_at_zero(call) => Facts::default(),
        "UserPromptSubmit" => Facts {
            has_changes: before.has_changes && !turn.is_finished,
            ..Facts::default()
        },
        "PreToolUse" => {
            let is_change = changes_project(call);
            let goes_on = turn.has_ended && !call.is_from_helper();
            Facts {
                has_changes: before.has_changes || is_change,
                has_review: before.has_review || starts_review(call),
                shows_page: shows_page(call) || (before.shows_page && !goes_on && !is_change),
            }
        }
        "PostToolUse" if has_waited_for_answers(call) => Facts {
            shows_page: false,
            ..before
        },
        _ => before,
    }
}

pub(crate) fn note_run_facts(
    connection: &Connection,
    row: &SessionRow,
    call: &HookCall,
) -> Outcome<bool> {
    let waits = row.waiting_source.as_deref();
    let turn = Turn {
        has_ended: row.result.is_some()
            || row.busy_since.is_some()
            || waits == Some(Wait::Reply.name()),
        is_finished: row.result.is_some() && waits.is_none(),
    };
    let facts = facts_after(row.facts, call, turn);
    if facts == row.facts {
        return Ok(false);
    }
    connection.execute(
        "UPDATE sessions SET has_changes = ?1, has_review = ?2, shows_page = ?3 WHERE id = ?4",
        params![
            facts.has_changes,
            facts.has_review,
            facts.shows_page,
            row.id
        ],
    )?;
    Ok(is_new_step(row.facts, facts, waits.is_some()))
}
