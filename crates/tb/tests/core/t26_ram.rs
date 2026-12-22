use serde_json::json;

use crate::common::{TestApp, test_app, test_app_with};

const MB: u64 = 1024;

#[tokio::test]
async fn e7_ram_is_the_sum_of_the_pane_process_tree_and_the_peak_is_kept() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    t.herdr.shell_pids.lock().unwrap().insert("p1".into(), 100);
    t.processes.set(&[
        (100, 1, 1024),
        (101, 100, 512000),
        (102, 101, 10240),
        (200, 1, 99999),
    ]);
    t.app.poll().await;
    let session = t.session(1).await;
    assert_eq!(session["ram_mb"], 511);
    assert_eq!(session["ram_peak_mb"], 511);
    assert_eq!(t.status().await["sessions_ram_mb"], 511);

    t.processes.set(&[
        (100, 1, 1024),
        (101, 100, 256000),
        (102, 101, 10240),
        (200, 1, 99999),
    ]);
    t.app.poll().await;
    let session = t.session(1).await;
    assert_eq!(session["ram_mb"], 261);
    assert_eq!(session["ram_peak_mb"], 511);
}

#[tokio::test]
async fn e7_one_process_read_per_poll_and_a_missing_pane_does_not_stop_the_others() {
    let t = test_app();
    t.started_session("One", "/work/repos/shop").await;
    t.started_session("Two", "/work/repos/shop").await;
    t.herdr.shell_pids.lock().unwrap().insert("p2".into(), 300);
    t.processes.set(&[(300, 1, 2048)]);
    let reads = t.processes.read_count();
    t.app.poll().await;
    assert_eq!(t.processes.read_count(), reads + 1);
    assert!(t.session(1).await["ram_mb"].is_null());
    assert_eq!(t.session(2).await["ram_mb"], 2);
}

async fn finished_with_peaks(t: &TestApp, peaks: &[u64]) {
    let mut rows = Vec::new();
    for (index, peak) in peaks.iter().enumerate() {
        let id = index + 1;
        t.started_session(&format!("Run {id}"), "/work/repos/shop")
            .await;
        let pid = 1000 + id as u32;
        t.herdr
            .shell_pids
            .lock()
            .unwrap()
            .insert(format!("p{id}"), pid);
        rows.push((pid, 1, peak * MB));
    }
    t.processes.set(&rows);
    t.app.poll().await;
    for index in 0..peaks.len() {
        t.post(&format!("/api/sessions/{}/done", index + 1), json!({}))
            .await;
    }
}

async fn queued_estimate(t: &TestApp) -> (serde_json::Value, serde_json::Value) {
    t.set_free(20);
    let queued = t.new_session("Waiting", "/work/repos/shop").await;
    let session = t.session(queued["id"].as_i64().unwrap()).await;
    (
        session["ram_estimate_mb"].clone(),
        t.status().await["ram_estimate_mb"].clone(),
    )
}

#[tokio::test]
async fn e7_queued_estimate_is_the_start_size_not_the_peak_of_finished_runs() {
    let t = test_app_max(10);
    finished_with_peaks(&t, &[700, 900, 1100]).await;
    assert_eq!(queued_estimate(&t).await, (json!(500), json!(500)));
}

#[tokio::test]
async fn e7_estimate_is_the_same_with_fewer_than_three_runs() {
    let t = test_app_max(10);
    finished_with_peaks(&t, &[100, 200]).await;
    assert_eq!(queued_estimate(&t).await, (json!(500), json!(500)));
}

#[tokio::test]
async fn e7_heavy_finished_runs_do_not_make_the_second_session_wait() {
    let t = test_app_with(|config| {
        config.max_running = usize::MAX;
        config.min_free_percent = 12;
        config.total_ram_mb = 8192;
    });
    finished_with_peaks(&t, &[3988, 4026, 23072, 33445]).await;
    t.started_session("Busy", "/work/repos/shop").await;
    t.advance(61);
    t.set_free(18);
    let id = t.new_session("Second", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    assert_eq!(t.status().await["queue_needs_percent"], 19);
    assert_eq!(t.session(id).await["queued"], true);

    t.set_free(19);
    t.app.tick().await;
    assert_eq!(t.session(id).await["queued"], false);
}

fn test_app_max(max: usize) -> TestApp {
    test_app_with(|config| config.max_running = max)
}
