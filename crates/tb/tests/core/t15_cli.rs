use serde_json::json;

use crate::common::test_app;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r3_cli_phase_and_new_and_list_and_status() {
    let t = test_app();
    let url = t.serve().await;

    let made = t
        .tb(
            &url,
            None,
            &[
                "new",
                "Fix login",
                "--repo",
                "/work/repos/shop",
                "--prompt",
                "Make login work",
            ],
        )
        .await;
    assert_eq!(made.code, 0, "stderr {}", made.stderr);
    assert_eq!(made.stdout.trim(), "session 1 queued");

    let listed = t.tb(&url, None, &["list"]).await;
    assert_eq!(listed.code, 0);
    assert!(
        listed
            .stdout
            .lines()
            .any(|l| l == "1\tbacklog\tqueued\tFix login"),
        "list:\n{}",
        listed.stdout
    );

    let status = t.tb(&url, None, &["status"]).await;
    assert_eq!(
        status.stdout.trim(),
        "running 0/3 queued 1 waiting 0 ram 40%"
    );

    t.app.tick().await;
    let phase = t.tb(&url, Some("p1"), &["phase", "working"]).await;
    assert_eq!(phase.code, 0, "stderr {}", phase.stderr);
    assert_eq!(t.session(1).await["phase"], "working");
    let listed = t.tb(&url, None, &["list"]).await;
    assert!(
        listed
            .stdout
            .lines()
            .any(|l| l == "1\tworking\tworking\tFix login"),
        "list:\n{}",
        listed.stdout
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r3_cli_phase_outside_a_session_fails_with_a_clear_reason() {
    let t = test_app();
    let url = t.serve().await;

    let no_pane = t.tb(&url, None, &["phase", "working"]).await;
    assert_eq!(no_pane.code, 2);
    assert!(
        no_pane.stderr.contains("HERDR_PANE_ID"),
        "stderr {}",
        no_pane.stderr
    );

    let unknown = t.tb(&url, Some("p-none"), &["phase", "working"]).await;
    assert_eq!(unknown.code, 1);
    assert!(
        unknown.stderr.contains("not a taskboard session"),
        "stderr {}",
        unknown.stderr
    );

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let down = t
        .tb(&format!("http://127.0.0.1:{port}"), None, &["status"])
        .await;
    assert_eq!(down.code, 1);
    assert!(
        down.stderr.contains("tb serve is not running"),
        "stderr {}",
        down.stderr
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r7_cli_waiting_wraps_a_command_and_passes_its_exit_code() {
    let t = test_app();
    let url = t.serve().await;
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    let page_text = page.display().to_string();

    let worker = {
        let url = url.clone();
        let page_text = page_text.clone();
        tokio::task::spawn_blocking(move || {
            crate::common::run_tb(
                &url,
                Some("p1"),
                &[],
                &[
                    "waiting",
                    "--page",
                    &page_text,
                    "--",
                    "sh",
                    "-c",
                    "sleep 1; exit 3",
                ],
            )
        })
    };
    let mut seen_waiting = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        if t.session(1).await["waiting"] == true {
            seen_waiting = true;
            break;
        }
    }
    let done = worker.await.unwrap();
    assert!(
        seen_waiting,
        "session never showed waiting while the command ran"
    );
    assert_eq!(done.code, 3);
    let session = t.session(1).await;
    assert_eq!(session["waiting"], false);
    assert_eq!(session["pages"][0]["path"], page_text);

    let plain = t.tb(&url, Some("p1"), &["waiting"]).await;
    assert_eq!(plain.code, 0);
    assert_eq!(t.session(1).await["waiting"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r6_cli_job_send_done_and_groups() {
    let t = test_app();
    let url = t.serve().await;
    let file = t.dir.path().join("job.json");
    std::fs::write(
        &file,
        json!({"title": "Checkout v2", "repo": "/work/repos/shop", "parts": [
            {"title": "API", "scope": "crates/api only", "goal": "price endpoint", "done_check": "cargo test -p api"},
            {"title": "UI", "scope": "ui/ only", "goal": "price label", "done_check": "npm test"}
        ]})
        .to_string(),
    )
    .unwrap();

    let job = t
        .tb(&url, None, &["job", "--file", &file.display().to_string()])
        .await;
    assert_eq!(job.code, 0, "stderr {}", job.stderr);
    assert_eq!(job.stdout.trim(), "job 1 sessions 1,2");

    t.app.tick().await;
    let sent = t.tb(&url, None, &["send", "1", "please", "rebase"]).await;
    assert_eq!(sent.code, 0, "stderr {}", sent.stderr);
    assert_eq!(
        t.herdr.prompts().last().unwrap(),
        &("tb-1".to_string(), "please rebase".to_string())
    );

    let done = t.tb(&url, None, &["done", "2"]).await;
    assert_eq!(done.code, 0);
    assert_eq!(t.session(2).await["phase"], "done");

    let groups = t.tb(&url, None, &["group", "list"]).await;
    assert!(
        groups
            .stdout
            .lines()
            .any(|l| l == "1\tshop\t/work/repos/shop"),
        "groups:\n{}",
        groups.stdout
    );
    let renamed = t
        .tb(&url, None, &["group", "rename", "1", "Shop", "stack"])
        .await;
    assert_eq!(renamed.code, 0);
    assert_eq!(t.get("/api/groups").await.1[0]["name"], "Shop stack");

    let missing = t.tb(&url, None, &["done", "99"]).await;
    assert_eq!(missing.code, 1);
    assert!(
        missing.stderr.contains("not found"),
        "stderr {}",
        missing.stderr
    );
}
