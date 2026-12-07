use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r15_low_memory_keeps_sessions_queued_until_free_reaches_threshold() {
    let t = test_app();
    t.set_free(20);
    let id = t.new_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    t.app.tick().await;
    assert!(t.herdr.calls().is_empty());
    assert_eq!(t.session(id).await["queued"], true);
    let status = t.status().await;
    assert_eq!(status["queued"], 1);
    assert_eq!(status["ram_free_percent"], 20);

    t.set_free(25);
    t.app.tick().await;
    assert_eq!(t.herdr.starts(), vec![format!("tb-{id}")]);
    assert_eq!(t.session(id).await["queued"], false);
}

#[tokio::test]
async fn r15_at_most_three_run_and_the_oldest_start_first() {
    let t = test_app();
    let mut ids = Vec::new();
    for n in 1..=4 {
        ids.push(
            t.new_session(&format!("Task {n}"), "/work/repos/shop")
                .await["id"]
                .as_i64()
                .unwrap(),
        );
    }

    t.app.tick().await;

    assert_eq!(
        t.herdr.starts(),
        vec![
            format!("tb-{}", ids[0]),
            format!("tb-{}", ids[1]),
            format!("tb-{}", ids[2])
        ]
    );
    assert_eq!(t.session(ids[3]).await["queued"], true);
    let status = t.status().await;
    assert_eq!(status["running"], 3);
    assert_eq!(status["queued"], 1);
    assert_eq!(status["max_running"], 3);

    t.post(&format!("/api/sessions/{}/done", ids[0]), json!({}))
        .await;
    t.app.tick().await;
    assert_eq!(t.herdr.starts().last().unwrap(), &format!("tb-{}", ids[3]));
    assert_eq!(t.status().await["running"], 3);
}
