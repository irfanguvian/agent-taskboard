use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::audit;
use crate::core::{Fail, Outcome};

const MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
];
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const LONGEST_MODEL: usize = 80;
const RULES_OF_A_RUN_BY_ITSELF: &str = "The taskboard started this run by itself, so the user may be away. Ask before you push, merge, deploy or publish anything. If a step waits for a click or a login (for example the Allow box of Chrome), wait 100 seconds at most. Then go on without it and say in your result what you left out.";

#[derive(Deserialize)]
pub struct ChosenModel {
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RunRules {
    None,
    ByItself,
    ProjectAudit,
    GlobalAudit,
}

impl RunRules {
    const FLAGS: [(RunRules, &'static str); 3] = [
        (RunRules::ByItself, "--by-itself"),
        (RunRules::ProjectAudit, "--project-audit"),
        (RunRules::GlobalAudit, "--global-audit"),
    ];

    pub(crate) fn flag(self) -> Option<&'static str> {
        Self::FLAGS
            .iter()
            .find(|(rules, _)| *rules == self)
            .map(|(_, flag)| *flag)
    }

    pub(crate) fn read(words: &[String]) -> RunRules {
        Self::FLAGS
            .iter()
            .find(|(_, flag)| words.iter().any(|word| word == flag))
            .map_or(RunRules::None, |(rules, _)| *rules)
    }

    fn text(self) -> Option<String> {
        match self {
            RunRules::None => None,
            RunRules::ByItself => Some(RULES_OF_A_RUN_BY_ITSELF.to_string()),
            RunRules::ProjectAudit => Some(audit::rules_text(false)),
            RunRules::GlobalAudit => Some(audit::rules_text(true)),
        }
    }
}

pub(crate) fn name_of_model(id: &str) -> &str {
    MODELS
        .iter()
        .find(|(known, _)| *known == id)
        .map_or(id, |(_, name)| *name)
}

pub(crate) fn claude_args(
    chosen: &ChosenModel,
    rules: RunRules,
    resume_id: Option<&str>,
) -> Vec<String> {
    let text = rules.text();
    let mut args = vec![
        "--dangerously-skip-permissions",
        "--model",
        &chosen.model,
        "--effort",
        &chosen.effort,
    ];
    if let Some(text) = &text {
        args.extend(["--append-system-prompt", text]);
    }
    if let Some(claude_id) = resume_id {
        args.extend(["--resume", claude_id]);
    }
    args.into_iter().map(str::to_string).collect()
}

pub(crate) fn setting(connection: &Connection, name: &str) -> Outcome<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT value FROM settings WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?)
}

fn is_model(text: &str) -> bool {
    text.len() <= LONGEST_MODEL
        && text.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && text
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || "-._:/[]".contains(letter))
}

impl App {
    pub(crate) fn chosen_model(&self, connection: &Connection) -> Outcome<ChosenModel> {
        let config = &self.inner.config;
        Ok(ChosenModel {
            model: setting(connection, "model")?.unwrap_or_else(|| config.model.clone()),
            effort: setting(connection, "effort")?.unwrap_or_else(|| config.effort.clone()),
        })
    }

    pub fn settings(&self) -> Outcome<Value> {
        let chosen = self.with_db(|connection| self.chosen_model(connection))?;
        let mut models: Vec<Value> = MODELS
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name}))
            .collect();
        if !MODELS.iter().any(|(id, _)| *id == chosen.model) {
            models.push(json!({"id": chosen.model, "name": chosen.model}));
        }
        Ok(json!({
            "model": chosen.model,
            "effort": chosen.effort,
            "models": models,
            "efforts": EFFORTS,
        }))
    }

    pub fn choose_model(&self, chosen: &ChosenModel) -> Outcome<Value> {
        let model = chosen.model.trim();
        if !is_model(model) {
            return Err(Fail::Bad("that is no model name".into()));
        }
        if !EFFORTS.contains(&chosen.effort.as_str()) {
            return Err(Fail::Bad(format!(
                "the effort must be one of {}",
                EFFORTS.join(", ")
            )));
        }
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            for (name, value) in [("model", model), ("effort", chosen.effort.as_str())] {
                transaction.execute(
                    "INSERT INTO settings (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value",
                    params![name, value],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;
        self.changed("settings");
        self.settings()
    }
}
