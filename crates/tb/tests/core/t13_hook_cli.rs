use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use crate::common::test_app;

static WARM_UP: Once = Once::new();

fn warm_up() {
    WARM_UP.call_once(|| {
        let _ = Command::new(env!("CARGO_BIN_EXE_tb"))
            .arg("hook")
            .env_remove("HERDR_PANE_ID")
            .stdin(Stdio::null())
            .output();
    });
}

fn run_hook(url: &str, pane: Option<&str>, event: &str) -> (std::process::Output, Duration) {
    warm_up();
    let started = Instant::now();
    let mut command = Command::new(env!("CARGO_BIN_EXE_tb"));
    command
        .arg("hook")
        .env("TB_URL", url)
        .env_remove("HERDR_PANE_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(pane) = pane {
        command.env("HERDR_PANE_ID", pane);
    }
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(event.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (output, started.elapsed())
}

#[test]
fn r14_hook_with_server_down_exits_zero_silent_and_fast() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (output, took) = run_hook(
        &format!("http://127.0.0.1:{port}"),
        Some("p1"),
        r#"{"hook_event_name":"Stop"}"#,
    );
    assert!(output.status.success(), "status {:?}", output.status);
    assert!(output.stdout.is_empty());
    assert!(
        output.stderr.is_empty(),
        "stderr {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(took < Duration::from_secs(1), "took {took:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r14_hook_with_server_up_delivers_the_event_for_its_pane() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let listener = tb::server::bind(0).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = t.app.router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (output, _) = tokio::task::spawn_blocking(move || {
        run_hook(
            &url,
            Some("p1"),
            r#"{"hook_event_name":"SessionStart","session_id":"cli-777"}"#,
        )
    })
    .await
    .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(t.session(id).await["claude_session_id"], "cli-777");
}

#[test]
fn r14_hook_outside_a_herdr_pane_exits_zero_silent() {
    let (output, took) = run_hook("http://127.0.0.1:9", None, r#"{"hook_event_name":"Stop"}"#);
    assert!(output.status.success());
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert!(took < Duration::from_secs(1));
}
