use crate::common::{TestApp, test_app_with};

fn ram_only_app() -> TestApp {
    test_app_with(|config| {
        config.max_running = usize::MAX;
        config.min_free_percent = 12;
        config.total_ram_mb = 8192;
    })
}

async fn queue_sessions(t: &TestApp, count: usize) -> Vec<i64> {
    let mut ids = Vec::new();
    for n in 1..=count {
        ids.push(
            t.new_session(&format!("Task {n}"), "/work/repos/shop")
                .await["id"]
                .as_i64()
                .unwrap(),
        );
    }
    ids
}

async fn started(t: &TestApp, ids: &[i64]) -> usize {
    let mut count = 0;
    for id in ids {
        if t.session(*id).await["queued"] == false {
            count += 1;
        }
    }
    count
}

#[tokio::test]
async fn q1_no_session_count_cap_when_ram_is_plenty() {
    let t = ram_only_app();
    t.set_free(90);
    let ids = queue_sessions(&t, 5).await;
    t.app.tick().await;
    assert_eq!(started(&t, &ids).await, 5);
}

#[tokio::test]
async fn q2_sessions_just_started_count_at_their_estimate_so_free_ram_stays_above_12_percent() {
    let t = ram_only_app();
    t.set_free(40);
    let ids = queue_sessions(&t, 4).await;
    t.app.tick().await;
    assert_eq!(
        started(&t, &ids).await,
        2,
        "40 - 11 - 11 = 18 ok, a third would leave 7"
    );

    t.app.tick().await;
    assert_eq!(started(&t, &ids).await, 2, "still settling");

    t.advance(61);
    t.app.tick().await;
    assert_eq!(
        started(&t, &ids).await,
        4,
        "settled sessions are in the measured free RAM"
    );
}

#[tokio::test]
async fn q3_below_12_percent_free_nothing_starts() {
    let t = ram_only_app();
    t.set_free(11);
    let ids = queue_sessions(&t, 1).await;
    t.app.tick().await;
    assert_eq!(started(&t, &ids).await, 0);
    t.set_free(24);
    t.app.tick().await;
    assert_eq!(started(&t, &ids).await, 1, "24 - 11 = 13 is above 12");
}

#[tokio::test]
async fn q4_status_shows_no_cap_and_the_ram_floor() {
    let t = ram_only_app();
    let status = t.status().await;
    assert_eq!(status["max_running"], serde_json::Value::Null);
    assert_eq!(status["min_free_percent"], 12);
}
