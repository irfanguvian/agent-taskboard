use tb::herdr::PromptOutcome;

use crate::common::{Call, test_app};

const TRUST_SCREEN: &str =
    "Quick safety check\n ❯ No, exit\n   Yes, I trust this folder\n Enter to confirm";

fn enter_key(pane: &str) -> Call {
    Call::SendKeys {
        pane: pane.into(),
        keys: vec!["enter".into()],
    }
}

fn trust_keys(pane: &str) -> Call {
    Call::SendKeys {
        pane: pane.into(),
        keys: vec!["down".into(), "enter".into()],
    }
}

#[tokio::test]
async fn r1_lost_enter_after_paste_is_pressed_again_and_the_session_starts() {
    let t = test_app();
    *t.herdr.prompt_outcomes.lock().unwrap() = vec![PromptOutcome::Stalled];
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let name = format!("tb-{id}");

    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(t.herdr.prompts().len(), 1, "calls: {calls:?}");
    let enter_at = calls.iter().position(|c| *c == enter_key("p1"));
    assert!(enter_at.is_some(), "calls: {calls:?}");
    assert_eq!(
        calls[enter_at.unwrap() + 1],
        Call::WaitWorking { name: name.clone() }
    );
    let session = t.session(id).await;
    assert_eq!(session["phase"], "planning");
    assert!(session["error"].is_null(), "session {session}");
}

#[tokio::test]
async fn r2_trust_dialog_drawn_late_is_accepted_and_the_prompt_sent_again() {
    let t = test_app();
    *t.herdr.prompt_outcomes.lock().unwrap() = vec![PromptOutcome::Blocked];
    *t.herdr.screen_text.lock().unwrap() = Some(TRUST_SCREEN.into());
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let name = format!("tb-{id}");

    t.app.tick().await;

    let calls = t.herdr.calls();
    let prompts = t.herdr.prompts();
    assert_eq!(prompts.len(), 2, "calls: {calls:?}");
    assert_eq!(prompts[0], prompts[1]);
    let trust_at = calls.iter().position(|c| *c == trust_keys("p1")).unwrap();
    assert_eq!(calls[trust_at + 1], Call::WaitIdle { name: name.clone() });
    assert!(
        matches!(&calls[trust_at + 2], Call::Prompt { .. }),
        "calls: {calls:?}"
    );
    assert!(!calls.contains(&enter_key("p1")), "calls: {calls:?}");
    assert_eq!(t.session(id).await["phase"], "planning");
}

#[tokio::test]
async fn r3_stalled_prompt_on_the_trust_dialog_accepts_trust_instead_of_pressing_enter() {
    let t = test_app();
    *t.herdr.prompt_outcomes.lock().unwrap() = vec![PromptOutcome::Stalled];
    *t.herdr.screen_text.lock().unwrap() = Some(TRUST_SCREEN.into());
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    let calls = t.herdr.calls();
    assert_eq!(t.herdr.prompts().len(), 2, "calls: {calls:?}");
    assert!(calls.contains(&trust_keys("p1")), "calls: {calls:?}");
    assert!(!calls.contains(&enter_key("p1")), "calls: {calls:?}");
    assert_eq!(t.session(id).await["phase"], "planning");
}

#[tokio::test]
async fn r4_prompt_that_never_starts_shows_an_error_instead_of_hanging_silently() {
    let t = test_app();
    *t.herdr.prompt_outcomes.lock().unwrap() = vec![PromptOutcome::Stalled];
    *t.herdr.wait_working_results.lock().unwrap() = vec![false, false];
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;

    assert_eq!(t.herdr.prompts().len(), 1);
    let session = t.session(id).await;
    let error = session["error"].as_str().unwrap_or("");
    assert!(error.contains("first prompt"), "session {session}");
}
