use std::time::Duration;

use tb::herdr::AgentState;

use crate::runs::runs_app_with;

#[tokio::test]
async fn l1_a_new_ram_number_is_told_once() {
    let t = runs_app_with(|_| {});
    let mut changes = t.app.subscribe();
    let mut ram_news = || {
        let mut count = 0;
        while let Ok(topic) = changes.try_recv() {
            count += usize::from(topic == "ram");
        }
        count
    };
    t.app.poll().await;
    ram_news();
    t.app.poll().await;
    assert_eq!(ram_news(), 0);
    t.set_free(39);
    t.app.poll().await;
    t.app.poll().await;
    assert_eq!(ram_news(), 1);
}

#[tokio::test]
async fn l2_a_waiting_ticket_starts_at_the_next_look_when_ram_is_back() {
    let t = runs_app_with(|config| config.total_ram_mb = 8192);
    let first = t.started_session("first job", "/work/repos/shop").await;
    let pane = first["pane_id"].as_str().unwrap();
    t.herdr.set_agent("tb-1", pane, AgentState::Working);
    t.new_session("big job", "/work/repos/api").await;
    t.advance(120);
    t.set_free(18);
    t.app.kicked().await;
    let is_kicked = || async {
        tokio::time::timeout(Duration::from_millis(50), t.app.kicked())
            .await
            .is_ok()
    };
    t.app.poll().await;
    assert!(!is_kicked().await);
    t.set_free(19);
    t.app.poll().await;
    assert!(is_kicked().await);
}
