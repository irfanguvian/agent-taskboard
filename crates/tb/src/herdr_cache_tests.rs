use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;

const FAKE_HERDR: &str = r#"#!/bin/sh
echo "$1 $2" >> "$(dirname "$0")/calls.log"
case "$1 $2" in
  "agent list")
    echo '{"result":{"agents":[{"pane_id":"w1:p1","agent_status":"working","cwd":"/work/mine","terminal_title_stripped":"My work"}]}}'
    ;;
  "pane process-info")
    case "$4" in
      w1:p1) echo '{"result":{"process_info":{"shell_pid":111}}}' ;;
      *) echo '{"result":{"process_info":{"shell_pid":222}}}' ;;
    esac
    ;;
esac
"#;

fn fake_herdr(dir: &Path) -> CliHerdr {
    let program = dir.join("fake-herdr.sh");
    std::fs::write(&program, FAKE_HERDR).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    CliHerdr {
        program: program.display().to_string(),
        ..CliHerdr::new()
    }
}

fn calls(dir: &Path, command: &str) -> usize {
    std::fs::read_to_string(dir.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == command)
        .count()
}

#[test]
fn g4_one_agent_list_process_serves_both_readers_of_a_poll() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());

    let agents = herdr.agent_list().unwrap();
    let panes = herdr.pane_list().unwrap();

    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].pane_id, "w1:p1");
    assert_eq!(agents[0].state, AgentState::Working);
    assert_eq!(
        panes,
        vec![HerdrPane {
            pane_id: "w1:p1".into(),
            cwd: "/work/mine".into(),
            title: "My work".into(),
            state: AgentState::Working,
        }]
    );
    assert_eq!(calls(dir.path(), "agent list"), 1);
}

#[test]
fn g4_the_shell_pid_of_a_pane_is_asked_once_and_kept_per_pane() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());

    assert_eq!(herdr.shell_pid("w1:p1").unwrap(), 111);
    assert_eq!(herdr.shell_pid("w1:p1").unwrap(), 111);
    assert_eq!(herdr.shell_pid("w2:p1").unwrap(), 222);
    assert_eq!(herdr.shell_pid("w2:p1").unwrap(), 222);

    assert_eq!(calls(dir.path(), "pane process-info"), 2);
}

const FAKE_HERDR_WITH_PROGRAMS: &str = r#"#!/bin/sh
case "$4" in
  w1:p1) echo '{"result":{"process_info":{"foreground_processes":[{"name":"tb","argv":["/work/bin/tb","rest","claude-1","opus","high"]}]}}}' ;;
  w2:p1) echo '{"result":{"process_info":{"foreground_processes":[{"name":"tb","argv":["tb","list"]}]}}}' ;;
  w3:p1) echo '{"result":{"process_info":{"foreground_processes":[{"name":"vim","argv":["vim","rest"]}]}}}' ;;
  *) echo '{"error":{"code":"pane_not_found","message":"no such pane"}}' ;;
esac
"#;

#[test]
fn s18_only_the_sleeping_line_of_the_board_is_a_waiting_line() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());
    std::fs::write(dir.path().join("fake-herdr.sh"), FAKE_HERDR_WITH_PROGRAMS).unwrap();

    assert!(herdr.has_waiting_line("w1:p1"));
    assert!(!herdr.has_waiting_line("w2:p1"));
    assert!(!herdr.has_waiting_line("w3:p1"));
    assert!(!herdr.has_waiting_line("w4:p1"));
}

const FAKE_HERDR_WITH_CREATE: &str = r#"#!/bin/sh
echo "$1 $2" >> "$(dirname "$0")/calls.log"
case "$1 $2" in
  "workspace create")
    echo '{"result":{"root_pane":{"pane_id":"w1:p1"},"workspace":{"workspace_id":"w1"}}}'
    ;;
  "pane process-info")
    echo '{"result":{"process_info":{"shell_pid":111}}}'
    ;;
esac
"#;

#[test]
fn g4_a_kept_agent_list_older_than_a_second_is_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());

    herdr.agent_list().unwrap();
    herdr.agent_list_kept.lock().unwrap().as_mut().unwrap().0 =
        Instant::now() - Duration::from_secs(2);
    herdr.pane_list().unwrap();

    assert_eq!(calls(dir.path(), "agent list"), 2);
}

#[test]
fn g4_a_kept_shell_pid_older_than_a_minute_is_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());

    herdr.shell_pid("w1:p1").unwrap();
    herdr
        .shell_pids_kept
        .lock()
        .unwrap()
        .get_mut("w1:p1")
        .unwrap()
        .0 = Instant::now() - Duration::from_secs(61);
    herdr.shell_pid("w1:p1").unwrap();

    assert_eq!(calls(dir.path(), "pane process-info"), 2);
}

#[test]
fn g4_closing_a_workspace_forgets_the_shell_pids_of_its_panes_only() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());

    herdr.shell_pid("w1:p1").unwrap();
    herdr.shell_pid("w2:p1").unwrap();
    herdr.workspace_close("w1").unwrap();
    herdr.shell_pid("w1:p1").unwrap();
    herdr.shell_pid("w2:p1").unwrap();

    assert_eq!(calls(dir.path(), "pane process-info"), 3);
}

#[test]
fn g4_a_new_pane_never_gets_the_kept_shell_pid_of_an_older_pane_with_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let herdr = fake_herdr(dir.path());
    std::fs::write(dir.path().join("fake-herdr.sh"), FAKE_HERDR_WITH_CREATE).unwrap();

    herdr.shell_pid("w1:p1").unwrap();
    let created = herdr.workspace_create(Path::new("/work"), "New").unwrap();
    assert_eq!(created.pane_id, "w1:p1");
    herdr.shell_pid("w1:p1").unwrap();

    assert_eq!(calls(dir.path(), "pane process-info"), 2);
}
