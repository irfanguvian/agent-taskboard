use serde_json::json;

use crate::common::test_app_with;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_priority_stop_resume_eta_remind_update() {
    let t = test_app_with(|config| config.max_running = 2);
    let url = t.serve().await;
    t.started_session("One", "/work/repos/shop").await;
    t.started_session("Two", "/work/repos/api").await;
    t.new_session("Three", "/work/repos/shop").await;

    let top = t.tb(&url, None, &["priority", "3", "top"]).await;
    assert_eq!(top.code, 0, "stderr {}", top.stderr);
    assert_eq!(top.stdout.trim(), "session 3 priority 1");
    let group = t.session(2).await["group_id"].as_i64().unwrap().to_string();
    let group_top = t
        .tb(&url, None, &["priority", "--group", &group, "top"])
        .await;
    assert_eq!(group_top.stdout.trim(), format!("group {group} top"));

    let stop = t.tb(&url, None, &["stop", "1"]).await;
    assert_eq!(stop.stdout.trim(), "session 1 stopped");
    let resume = t.tb(&url, None, &["resume", "1"]).await;
    assert_eq!(resume.stdout.trim(), "session 1 resumed");

    let eta = t.tb(&url, Some("p2"), &["eta", "16:00"]).await;
    assert_eq!(eta.code, 0, "stderr {}", eta.stderr);
    assert_eq!(t.session(2).await["eta"]["guess"], false);
    let bad = t.tb(&url, Some("p2"), &["eta", "25:00"]).await;
    assert_eq!(bad.code, 2);

    let remind = t
        .tb(
            &url,
            Some("p2"),
            &["remind", "push harbor", "--due", "2026-12-09"],
        )
        .await;
    assert_eq!(
        remind.stdout.trim(),
        "reminder 1",
        "stderr {}",
        remind.stderr
    );
    let clear = t.tb(&url, None, &["remind", "clear", "1"]).await;
    assert_eq!(clear.stdout.trim(), "reminder 1 cleared");

    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let mate_pane = t.session(mate["id"].as_i64().unwrap()).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let update = t
        .tb(&url, Some(&mate_pane), &["update", "Part 2 is Final"])
        .await;
    assert_eq!(update.code, 0, "stderr {}", update.stderr);
    let not_mate = t.tb(&url, Some("p2"), &["update", "hi"]).await;
    assert_eq!(not_mate.code, 1);
    assert!(
        not_mate.stderr.contains("only the First mate"),
        "stderr {}",
        not_mate.stderr
    );

    let stop_all = t.tb(&url, None, &["stop", "--all"]).await;
    assert!(
        stop_all.stdout.trim().starts_with("stopped "),
        "{}",
        stop_all.stdout
    );

    let help = t.tb(&url, None, &["help"]).await;
    for verb in ["priority", "stop", "resume", "eta", "remind", "update"] {
        assert!(help.stdout.contains(verb), "help lacks {verb}");
    }
}
