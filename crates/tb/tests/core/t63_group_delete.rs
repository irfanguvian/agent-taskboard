use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{TestApp, test_app};

async fn done_session(t: &TestApp, title: &str, repo: &str) -> Value {
    let session = t.started_session(title, repo).await;
    t.post(&format!("/api/sessions/{}/done", session["id"]), json!({}))
        .await;
    session
}

async fn delete(t: &TestApp, group: &Value) -> (StatusCode, Value) {
    t.call("DELETE", &format!("/api/groups/{group}"), None)
        .await
}

async fn group_names(t: &TestApp) -> Vec<String> {
    let (_, groups) = t.get("/api/groups").await;
    groups
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn g1_finished_tickets_stay_in_history_without_their_group() {
    let t = test_app();
    let one = done_session(&t, "One", "/work/repos/shop").await;
    done_session(&t, "Two", "/work/repos/shop").await;
    let three = done_session(&t, "Three", "/work/repos/api").await;

    let (status, body) = delete(&t, &one["group_id"]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"deleted": one["group_id"], "moved": 2}));
    assert_eq!(group_names(&t).await, ["api", "No group"]);
    let (status, _) = delete(&t, &three["group_id"]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(group_names(&t).await, ["No group"]);

    let (_, groups) = t.get("/api/groups").await;
    let (_, history) = t
        .get(&format!("/api/sessions?group={}", groups[0]["id"]))
        .await;
    assert_eq!(history.as_array().unwrap().len(), 3);
    let (status, _) = delete(&t, &groups[0]["id"]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(group_names(&t).await, ["No group"]);

    t.new_session("Four", "/work/repos/shop").await;
    assert_eq!(group_names(&t).await, ["No group", "shop"]);
}

#[tokio::test]
async fn g1_a_group_with_an_open_ticket_is_not_deleted() {
    for end in ["running", "queued", "pause", "stop"] {
        let t = test_app();
        if end == "queued" {
            t.set_free(5);
        }
        let session = t.started_session("Fix login", "/work/repos/shop").await;
        if end == "pause" || end == "stop" {
            t.post(&format!("/api/sessions/1/{end}"), json!({})).await;
        }
        let (status, body) = delete(&t, &session["group_id"]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{end}");
        assert!(
            body["error"].as_str().unwrap().contains("1 open ticket"),
            "{body}"
        );
        assert_eq!(group_names(&t).await, ["shop"], "{end}");
        assert_eq!(t.session(1).await["group_id"], session["group_id"]);
    }
}

#[tokio::test]
async fn g1_an_empty_group_leaves_nothing_behind() {
    let t = test_app();
    let one = done_session(&t, "One", "/work/repos/shop").await;
    t.post("/api/history/delete", json!({"ids": [1]})).await;
    let (status, body) = delete(&t, &one["group_id"]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["moved"], 0);
    assert!(group_names(&t).await.is_empty());
    let (status, _) = delete(&t, &json!(99)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn g1_an_empty_no_group_can_be_deleted() {
    let t = test_app();
    let one = done_session(&t, "One", "/work/repos/shop").await;
    delete(&t, &one["group_id"]).await;
    t.post("/api/history/delete", json!({"ids": [1]})).await;
    let (_, groups) = t.get("/api/groups").await;
    let (status, _) = delete(&t, &groups[0]["id"]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(group_names(&t).await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn g1_the_terminal_deletes_a_group() {
    let t = test_app();
    let one = done_session(&t, "One", "/work/repos/shop").await;
    done_session(&t, "Two", "/work/repos/shop").await;
    let url = t.serve().await;
    let id = one["group_id"].to_string();
    let run = t.tb(&url, None, &["group", "delete", &id]).await;
    assert_eq!(
        run.stdout.trim(),
        format!("group {id} deleted, 2 finished tickets kept in No group"),
        "stderr {}",
        run.stderr
    );
    let again = t.tb(&url, None, &["group", "delete", &id]).await;
    assert_eq!(again.code, 1);
}
