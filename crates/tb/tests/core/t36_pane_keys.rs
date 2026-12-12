use tb::cli::pane_key;
use tb::herdr::{herdr_pane, session_pane};

#[test]
fn f6_a_pane_in_a_named_herdr_session_gets_the_session_in_its_key() {
    assert_eq!(
        pane_key(
            "w1:p1",
            Some("/Users/me/.config/herdr/sessions/taskboard/herdr.sock")
        ),
        "taskboard/w1:p1"
    );
    assert_eq!(
        pane_key("w1:p1", Some("/Users/me/.config/herdr/herdr.sock")),
        "w1:p1"
    );
    assert_eq!(pane_key("w1:p1", None), "w1:p1");
    assert_eq!(session_pane("taskboard", "w1:p1"), "taskboard/w1:p1");
    assert_eq!(herdr_pane("taskboard", "taskboard/w1:p1"), "w1:p1");
}
