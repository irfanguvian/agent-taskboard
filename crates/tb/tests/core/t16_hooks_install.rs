use serde_json::{Value, json};

use crate::common::run_tb;

const EVENTS: [&str; 5] = [
    "SessionStart",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "UserPromptSubmit",
];

fn tb_commands(settings: &Value, event: &str) -> Vec<String> {
    settings["hooks"][event]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["hooks"].as_array().cloned().unwrap_or_default())
        .filter_map(|hook| hook["command"].as_str().map(str::to_string))
        .filter(|command| command.ends_with("tb hook"))
        .collect()
}

#[test]
fn r7_hooks_install_is_idempotent_and_uninstall_keeps_other_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(
        &path,
        json!({"model": "x", "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "other.sh"}]}]}}).to_string(),
    )
    .unwrap();
    let path_text = path.display().to_string();
    let env = [("TB_CLAUDE_SETTINGS", path_text.as_str())];
    let read =
        || -> Value { serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap() };

    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "install"]).code,
        0
    );
    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "install"]).code,
        0
    );
    let settings = read();
    assert_eq!(settings["model"], "x");
    for event in EVENTS {
        assert_eq!(
            tb_commands(&settings, event).len(),
            1,
            "event {event}: {settings}"
        );
    }
    assert_eq!(
        settings["hooks"]["Stop"][0]["hooks"][0]["command"],
        "other.sh"
    );

    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "uninstall"]).code,
        0
    );
    let settings = read();
    for event in EVENTS {
        assert!(
            tb_commands(&settings, event).is_empty(),
            "event {event}: {settings}"
        );
    }
    assert_eq!(settings["model"], "x");
    assert_eq!(
        settings["hooks"]["Stop"][0]["hooks"][0]["command"],
        "other.sh"
    );
}

#[test]
fn r7_hooks_install_refuses_a_settings_file_that_is_not_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{ not json").unwrap();
    let path_text = path.display().to_string();
    let run = run_tb(
        "http://127.0.0.1:9",
        None,
        &[("TB_CLAUDE_SETTINGS", path_text.as_str())],
        &["hooks", "install"],
    );
    assert_eq!(run.code, 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
}
