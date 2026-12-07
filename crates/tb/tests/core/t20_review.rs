use std::net::IpAddr;

use axum::http::StatusCode;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::common::{Call, run_tb, test_app};

const LOCAL_HOST: (&str, &str) = ("host", "127.0.0.1:7788");

#[tokio::test]
async fn sec1_a_cross_site_post_is_refused_and_makes_no_session() {
    let t = test_app();
    let (status, _, _) = t
        .send(
            "POST",
            "/api/firstmate",
            &[LOCAL_HOST, ("origin", "http://evil.example")],
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, sessions) = t.get("/api/sessions").await;
    assert_eq!(sessions, json!([]));
}

#[tokio::test]
async fn sec1_a_foreign_host_and_a_null_origin_are_refused() {
    let t = test_app();
    let (status, _, _) = t
        .send("GET", "/api/status", &[("host", "evil.example:7788")], None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = t
        .send(
            "GET",
            "/api/status",
            &[LOCAL_HOST, ("origin", "null")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn sec1_the_board_itself_and_local_tools_are_allowed() {
    let t = test_app();
    for headers in [
        vec![LOCAL_HOST, ("origin", "http://127.0.0.1:7788")],
        vec![LOCAL_HOST],
        vec![("host", "localhost:7788")],
        vec![("host", "[::1]:7788")],
    ] {
        let (status, _, _) = t.send("GET", "/api/status", &headers, None).await;
        assert_eq!(status, StatusCode::OK, "headers {headers:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sec1_a_cross_site_terminal_websocket_is_refused() {
    let t = test_app();
    *t.herdr.attach.lock().unwrap() = vec!["cat".to_string()];
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let url = t.serve().await.replace("http://", "ws://");
    let mut request = format!("{url}/api/sessions/{id}/terminal")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", "http://evil.example".parse().unwrap());
    let result = tokio_tungstenite::connect_async(request).await;
    match result {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            assert_eq!(response.status(), StatusCode::FORBIDDEN)
        }
        other => panic!("expected a 403 refusal, got {:?}", other.map(|_| "upgrade")),
    }
}

#[test]
fn sec3_only_a_loopback_peer_is_allowed() {
    let host = Some("127.0.0.1:7788");
    let lan: IpAddr = "192.168.1.5".parse().unwrap();
    let local_v4: IpAddr = "127.0.0.1".parse().unwrap();
    let local_v6: IpAddr = "::1".parse().unwrap();
    assert!(!tb::api::is_local_request(Some(lan), host, None));
    assert!(tb::api::is_local_request(Some(local_v4), host, None));
    assert!(tb::api::is_local_request(Some(local_v6), host, None));
}

#[tokio::test]
async fn sec4_api_answers_are_never_cached_and_the_board_cannot_be_framed() {
    let t = test_app();
    for uri in ["/api/status", "/api/sessions"] {
        let (status, headers, _) = t.send("GET", uri, &[LOCAL_HOST], None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["cache-control"], "no-store", "{uri}");
    }
    let (_, headers, _) = t.send("GET", "/", &[LOCAL_HOST], None).await;
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("default-src 'self'"), "{policy}");
    assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
    assert_eq!(headers["referrer-policy"], "no-referrer");
}

#[tokio::test]
async fn sec2_a_page_path_with_dot_dot_or_that_does_not_exist_is_refused() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    std::fs::write(t.dir.path().join("secret.html"), "SECRET").unwrap();
    std::fs::create_dir_all(t.dir.path().join("sub")).unwrap();
    let dotted = format!("{}/sub/../secret.html", t.dir.path().display());
    let missing = format!("{}/missing.html", t.dir.path().display());
    for page in [dotted, missing] {
        let (status, _) = t
            .post(
                "/api/phase",
                json!({"pane": "p1", "phase": "planning", "page": page}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "page {page}");
    }
    assert_eq!(t.session(1).await["pages"], json!([]));
}

#[tokio::test]
async fn sec2_a_page_is_served_sandboxed() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "planning", "page": page.display().to_string()}),
    )
    .await;
    let page_id = t.session(1).await["pages"][0]["id"].as_i64().unwrap();
    let (status, headers, body) = t
        .send("GET", &format!("/api/pages/{page_id}"), &[LOCAL_HOST], None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"LIVE");
    assert_eq!(headers["content-security-policy"], "sandbox allow-scripts");
    assert_eq!(headers["x-content-type-options"], "nosniff");
}

#[test]
fn wait1_the_wrapped_command_still_runs_when_the_server_is_down() {
    let run = run_tb(
        "http://127.0.0.1:9",
        Some("p1"),
        &[],
        &[
            "waiting",
            "--page",
            "/work/plan.html",
            "--",
            "sh",
            "-c",
            "echo ran; exit 3",
        ],
    );
    assert_eq!(run.code, 3, "stderr {}", run.stderr);
    assert!(run.stdout.contains("ran"), "stdout {}", run.stdout);
    assert!(!run.stderr.trim().is_empty());
}

#[cfg(unix)]
#[test]
fn hook1_install_keeps_the_settings_link_order_mode_and_other_hooks() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real-settings.json");
    let link = dir.path().join("settings.json");
    let original = r#"{"zeta":1,"alpha":{"b":1,"a":2},"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"/x/notatb hook"}]}]}}"#;
    std::fs::write(&target, original).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let link_text = link.display().to_string();
    let env = [("TB_CLAUDE_SETTINGS", link_text.as_str())];

    for _ in 0..2 {
        assert_eq!(
            run_tb("http://127.0.0.1:9", None, &env, &["hooks", "install"]).code,
            0
        );
    }
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(text.contains(" hook"), "{text}");
    assert!(
        text.find("zeta").unwrap() < text.find("alpha").unwrap(),
        "{text}"
    );
    assert!(
        text.find("\"b\"").unwrap() < text.find("\"a\"").unwrap(),
        "{text}"
    );
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let backup = dir.path().join("settings.json.tb-backup");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);

    assert_eq!(
        run_tb("http://127.0.0.1:9", None, &env, &["hooks", "uninstall"]).code,
        0
    );
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(&target).unwrap()).unwrap();
    let commands: Vec<String> = settings["hooks"]["PreToolUse"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["hooks"].as_array().cloned().unwrap_or_default())
        .filter_map(|hook| hook["command"].as_str().map(str::to_string))
        .collect();
    assert_eq!(commands, vec!["/x/notatb hook".to_string()]);
}

#[tokio::test]
async fn retry1_retry_after_claude_started_does_not_start_it_again() {
    let t = test_app();
    *t.herdr.fail_prompt_once.lock().unwrap() = Some("prompt not delivered".into());
    let id = t.new_session("Orders part", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    assert_eq!(t.session(id).await["queued"], true);

    let (status, _) = t
        .post(&format!("/api/sessions/{id}/retry"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    t.app.tick().await;

    let calls = t.herdr.calls();
    let starts = calls
        .iter()
        .filter(|c| matches!(c, Call::AgentStart { .. }))
        .count();
    let prompts = calls
        .iter()
        .filter(|c| matches!(c, Call::Prompt { .. }))
        .count();
    assert_eq!(starts, 1);
    assert_eq!(prompts, 2);
    assert_eq!(t.session(id).await["phase"], "planning");
}

#[tokio::test]
async fn page1_a_page_that_cannot_be_saved_is_tried_three_times_then_marked_failed() {
    let t = test_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let page = t.dir.path().join("plan.html");
    std::fs::write(&page, "LIVE").unwrap();
    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "planning", "page": page.display().to_string()}),
    )
    .await;
    t.lavish.1.store(true, std::sync::atomic::Ordering::SeqCst);
    t.advance(31 * 60);
    let exports = || {
        t.lavish
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.starts_with("export"))
            .count()
    };
    for _ in 0..3 {
        t.app.sweep_pages().await;
    }
    assert_eq!(exports(), 3);
    assert_eq!(t.session(1).await["pages"][0]["state"], "failed");
    t.app.sweep_pages().await;
    assert_eq!(exports(), 3);
}
