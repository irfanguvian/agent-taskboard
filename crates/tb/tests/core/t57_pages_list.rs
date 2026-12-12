use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app_with};

const LOCAL_HOST: (&str, &str) = ("host", "127.0.0.1:7788");
const PLAN_KEY: &str = "a7c07bc3b984529c";
const OTHER_KEY: &str = "0123456789abcdef";

fn pages_app() -> TestApp {
    test_app_with(|config| config.lavish_state = config.data_dir.join("lavish-state.json"))
}

fn page_file(t: &TestApp, name: &str, title: &str) -> PathBuf {
    let page = t.dir.path().join(name);
    std::fs::write(&page, format!("<html><title>{title}</title>LIVE</html>")).unwrap();
    page
}

fn lavish_knows(t: &TestApp, entries: &[(&str, &PathBuf, &str)]) {
    let sessions: serde_json::Map<String, Value> = entries
        .iter()
        .map(|(key, file, url)| {
            (
                key.to_string(),
                json!({"key": key, "file": file, "url": url, "status": "open", "chat": []}),
            )
        })
        .collect();
    std::fs::write(
        t.dir.path().join("lavish-state.json"),
        json!({"sessions": sessions}).to_string(),
    )
    .unwrap();
}

fn lavish_url(key: &str) -> String {
    format!("http://127.0.0.1:4387/session/{key}")
}

async fn waits_on(t: &TestApp, page: &PathBuf) -> i64 {
    let (status, body) = t
        .post(
            "/api/waiting",
            json!({"pane": "p1", "on": true, "page": page}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["pages"][0]["id"].as_i64().unwrap()
}

async fn listed(t: &TestApp) -> Vec<Value> {
    let (status, list) = t.get("/api/pages").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list.as_array().unwrap().clone()
}

fn exports(t: &TestApp) -> usize {
    let calls = t.lavish.0.lock().unwrap();
    assert!(
        calls.iter().all(|call| call.starts_with("export ")),
        "{calls:?}"
    );
    calls.len()
}

#[tokio::test]
async fn p2_a_board_page_is_listed_with_its_title_project_and_answer_link() {
    let t = pages_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let plan = page_file(&t, "plan.html", "Login &amp; plan");
    lavish_knows(&t, &[(PLAN_KEY, &plan, &lavish_url(PLAN_KEY))]);
    let id = waits_on(&t, &plan).await;

    let list = listed(&t).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(
        list[0],
        json!({
            "id": format!("p{id}"),
            "title": "Login & plan",
            "kind": "plan",
            "state": "live",
            "waiting": true,
            "at": 1_000_000,
            "group": "shop",
            "session_id": 1,
            "session_title": "Fix login",
            "url": format!("/api/pages/{id}"),
            "answer_url": lavish_url(PLAN_KEY),
        })
    );

    t.post(
        "/api/phase",
        json!({"pane": "p1", "phase": "final", "page": plan}),
    )
    .await;
    assert_eq!(listed(&t).await[0]["kind"], "verdict");
}

#[tokio::test]
async fn p1_every_lavish_page_keeps_a_copy_after_its_file_is_gone() {
    let t = pages_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let plan = page_file(&t, "plan.html", "Plan");
    let other = page_file(&t, "other.html", "Other");
    lavish_knows(
        &t,
        &[
            (PLAN_KEY, &plan, &lavish_url(PLAN_KEY)),
            (OTHER_KEY, &other, &lavish_url(OTHER_KEY)),
        ],
    );
    let id = waits_on(&t, &plan).await;
    t.app.copy_lavish_pages().await;
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t), 2);

    std::fs::File::open(&other)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t), 3);

    std::fs::remove_file(&plan).unwrap();
    std::fs::remove_file(&other).unwrap();
    let list = listed(&t).await;
    let found: Vec<(&Value, &Value, &Value)> = list
        .iter()
        .map(|page| (&page["id"], &page["group"], &page["url"]))
        .collect();
    let outside = format!("/api/lavish/{OTHER_KEY}");
    for (id, group, url) in [
        (format!("p{id}"), "shop", format!("/api/pages/{id}")),
        (format!("l{OTHER_KEY}"), "Other", outside.clone()),
    ] {
        assert!(
            found.contains(&(&json!(id), &json!(group), &json!(url))),
            "{id} not in {list:?}"
        );
        let (status, headers, body) = t.send("GET", &url, &[LOCAL_HOST], None).await;
        assert_eq!(status, StatusCode::OK, "{url}");
        assert_eq!(body, b"SAVED");
        assert_eq!(headers["content-security-policy"], "sandbox allow-scripts");
        assert_eq!(headers["x-frame-options"], "SAMEORIGIN");
    }
    assert_eq!(list.len(), 2);
    let (_, headers, _) = t.send("GET", "/api/status", &[LOCAL_HOST], None).await;
    assert_eq!(headers["x-frame-options"], "DENY");
}

#[tokio::test]
async fn p3_only_known_copies_are_served() {
    let t = pages_app();
    assert_eq!(listed(&t).await, Vec::<Value>::new());
    let page = page_file(&t, "good.html", "Good");
    let secret = t.dir.path().join("secret.txt");
    std::fs::write(&secret, "no").unwrap();
    lavish_knows(
        &t,
        &[
            ("../../../evil0000", &page, &lavish_url(OTHER_KEY)),
            (OTHER_KEY, &secret, &lavish_url(OTHER_KEY)),
        ],
    );
    t.app.copy_lavish_pages().await;
    assert_eq!(exports(&t), 0);
    assert_eq!(listed(&t).await, Vec::<Value>::new());
    for key in [
        OTHER_KEY,
        "..%2F..%2Ftb.db",
        "0123456789ABCDEF",
        "0123456789abcde",
    ] {
        let (status, _) = t.raw("GET", &format!("/api/lavish/{key}"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{key}");
    }
    std::fs::write(t.dir.path().join("lavish-state.json"), "not json").unwrap();
    t.app.copy_lavish_pages().await;
    assert_eq!(listed(&t).await, Vec::<Value>::new());
}

#[tokio::test]
async fn p4_open_goes_to_lavish_only_on_this_computer() {
    let t = pages_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let plan = page_file(&t, "plan.html", "Plan");
    let id = waits_on(&t, &plan).await;
    let own = format!("/api/pages/{id}");
    for (url, expected) in [
        (lavish_url(PLAN_KEY), lavish_url(PLAN_KEY)),
        ("http://evil.example/session/x".to_string(), own.clone()),
        (
            "http://127.0.0.1:4387@evil.example/session/x".to_string(),
            own.clone(),
        ),
        ("javascript:alert(1)".to_string(), own.clone()),
    ] {
        lavish_knows(&t, &[(PLAN_KEY, &plan, &url)]);
        let (status, headers, _) = t
            .send("GET", &format!("{own}/open"), &[LOCAL_HOST], None)
            .await;
        assert!(status.is_redirection(), "{url}: {status}");
        assert_eq!(headers["location"], expected.as_str(), "{url}");
    }
    assert_eq!(
        t.raw("GET", "/api/pages/99/open", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn p5_pages_of_a_deleted_session_do_not_come_back() {
    let t = pages_app();
    t.started_session("Fix login", "/work/repos/shop").await;
    let plan = page_file(&t, "plan.html", "Plan");
    lavish_knows(&t, &[(PLAN_KEY, &plan, &lavish_url(PLAN_KEY))]);
    waits_on(&t, &plan).await;
    t.app.copy_lavish_pages().await;
    t.post("/api/sessions/1/done", json!({})).await;
    let (status, body) = t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    t.app.copy_lavish_pages().await;
    assert_eq!(listed(&t).await, Vec::<Value>::new());
}
