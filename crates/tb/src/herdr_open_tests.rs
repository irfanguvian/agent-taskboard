use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;

const FAKE_HERDR: &str = r#"#!/bin/sh
here="$(dirname "$0")"
[ "$1" = "--session" ] && shift 2
if [ -f "$here/up" ]; then
  case "$1 $2" in
    "status server") echo "status: running" ;;
    "agent list") echo '{"result":{"agents":[{"pane_id":"w1:p1","agent_status":"idle"}]}}' ;;
    *) echo '{"error":{"code":"not_found","message":"no such thing"}}'; exit 1 ;;
  esac
else
  case "$1 $2" in
    "status server") echo "status: not running"; [ -f "$here/starting" ] && touch "$here/up" ;;
    *) echo '{"error":{"code":"server_not_running","message":"no herdr server is running"}}'; exit 1 ;;
  esac
fi
exit 0
"#;

const OPENER_THAT_WORKS: &str = r#"#!/bin/sh
echo "$@" >> "$(dirname "$0")/opened.log"
touch "$(dirname "$0")/up"
"#;

const OPENER_THAT_FAILS: &str = r#"#!/bin/sh
echo "$@" >> "$(dirname "$0")/opened.log"
exit 1
"#;

fn script(path: &Path, text: &str) -> String {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

fn herdr_with_opener(dir: &Path, opener: &str) -> CliHerdr {
    CliHerdr {
        program: script(&dir.join("fake-herdr.sh"), FAKE_HERDR),
        opener: script(&dir.join("fake-open.sh"), opener),
        open_after: Duration::ZERO,
        ..CliHerdr::new()
    }
}

fn opened(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("opened.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn h1_a_stopped_herdr_is_opened_in_terminal_and_the_command_goes_through() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = herdr_with_opener(dir.path(), OPENER_THAT_WORKS);

    assert_eq!(herdr.agent_list().unwrap()[0].pane_id, "w1:p1");

    assert_eq!(
        opened(dir.path()),
        vec![format!("-g -a Terminal {}", herdr.program)]
    );
}

#[test]
fn h2_a_running_herdr_is_used_and_never_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = herdr_with_opener(dir.path(), OPENER_THAT_WORKS);
    std::fs::write(dir.path().join("up"), "").unwrap();

    herdr.agent_list().unwrap();
    assert!(herdr.workspace_close("w9").is_err());

    assert!(opened(dir.path()).is_empty());
}

#[test]
fn h3_a_herdr_that_comes_back_by_itself_is_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = CliHerdr {
        open_after: Duration::from_secs(5),
        ..herdr_with_opener(dir.path(), OPENER_THAT_WORKS)
    };
    std::fs::write(dir.path().join("starting"), "").unwrap();

    herdr.agent_list().unwrap();

    assert!(opened(dir.path()).is_empty());
}

#[test]
fn h4_a_failed_open_does_not_open_a_window_on_every_poll() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = herdr_with_opener(dir.path(), OPENER_THAT_FAILS);

    for _ in 0..3 {
        let error = herdr.agent_list().unwrap_err().to_string();
        assert!(error.contains("server_not_running"), "{error}");
    }

    assert_eq!(opened(dir.path()).len(), 1);
}

#[test]
fn h5_the_hidden_first_mate_herdr_never_opens_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = CliHerdr {
        session: Some("taskboard".into()),
        ..herdr_with_opener(dir.path(), OPENER_THAT_WORKS)
    };

    assert!(herdr.workspace_close("w1").is_err());

    assert!(opened(dir.path()).is_empty());
}
