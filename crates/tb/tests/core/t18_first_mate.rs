use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::common::{Call, test_app};

fn first_mates(list: &Value) -> usize {
    list.as_array()
        .unwrap()
        .iter()
        .filter(|s| s["first_mate"] == true && s["phase"] != "done")
        .count()
}

#[tokio::test]
async fn r5_first_mate_button_starts_one_orchestrator_in_its_own_folder() {
    let t = test_app();
    let (status, mate) = t.post("/api/firstmate", json!({})).await;
    assert_eq!(status, StatusCode::OK, "mate {mate}");
    assert_eq!(mate["first_mate"], true);
    assert_eq!(mate["title"], "First mate");
    let id = mate["id"].as_i64().unwrap();

    t.app.tick().await;

    let folder = t.dir.path().join("firstmate");
    assert!(folder.is_dir(), "first mate folder was not made");
    let calls = t.herdr.calls();
    assert_eq!(
        calls[0],
        Call::WorkspaceCreate {
            cwd: folder.clone(),
            label: "First mate".into()
        }
    );
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::WorktreeCreate { .. }))
    );
    match &calls[1] {
        Call::AgentStart { args, .. } => {
            assert!(args.contains(&"--dangerously-skip-permissions".to_string()))
        }
        other => panic!("second call {other:?}"),
    }
    let prompt = &t.herdr.prompts()[0].1;
    assert!(prompt.contains("firstmate skill"), "prompt {prompt}");

    let session = t.session(id).await;
    assert_eq!(session["phase"], "planning");
    assert_eq!(session["worktree"], folder.display().to_string());
    assert!(session["branch"].is_null());

    let (_, again) = t.post("/api/firstmate", json!({})).await;
    assert_eq!(again["id"], id);
    assert_eq!(first_mates(&t.get("/api/sessions").await.1), 1);

    t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
    let (_, next) = t.post("/api/firstmate", json!({})).await;
    assert_ne!(next["id"], id);
    assert_eq!(first_mates(&t.get("/api/sessions").await.1), 1);
}

#[tokio::test]
async fn r15_first_mate_goes_first_and_outside_the_max_but_still_waits_for_memory() {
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
    assert_eq!(t.herdr.starts().len(), 3);

    t.set_free(20);
    let mate = t.post("/api/firstmate", json!({})).await.1["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    assert_eq!(t.herdr.starts().len(), 3);
    assert_eq!(t.session(mate).await["queued"], true);

    t.set_free(40);
    t.app.tick().await;
    assert_eq!(t.herdr.starts().last().unwrap(), &format!("tb-{mate}"));
    assert_eq!(t.herdr.starts().len(), 4);
    assert_eq!(t.session(ids[3]).await["queued"], true);
    let status = t.status().await;
    assert_eq!(status["running"], 3);
    assert_eq!(status["queued"], 1);
}

#[tokio::test]
async fn r6_first_mate_reads_a_session_screen() {
    let t = test_app();
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();

    let (status, screen) = t.get(&format!("/api/sessions/{id}/screen?lines=40")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(screen["text"], format!("screen of tb-{id}"));
    let (_, _) = t.get(&format!("/api/sessions/{id}/screen")).await;
    let reads: Vec<u32> = t
        .herdr
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::AgentRead { lines, .. } => Some(lines),
            _ => None,
        })
        .collect();
    assert_eq!(reads, vec![40, 60]);

    assert_eq!(
        t.get("/api/sessions/999/screen").await.0,
        StatusCode::NOT_FOUND
    );
    t.set_free(10);
    let queued = t.new_session("Later", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        t.get(&format!("/api/sessions/{queued}/screen")).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r5_cli_mate_and_read() {
    let t = test_app();
    let url = t.serve().await;

    let mate = t.tb(&url, None, &["mate"]).await;
    assert_eq!(mate.code, 0, "stderr {}", mate.stderr);
    assert_eq!(mate.stdout.trim(), "first mate session 1");

    t.app.tick().await;
    let read = t.tb(&url, None, &["read", "1", "--lines", "5"]).await;
    assert_eq!(read.code, 0, "stderr {}", read.stderr);
    assert_eq!(read.stdout.trim(), "screen of tb-1");
}

#[tokio::test]
async fn r15_a_running_first_mate_does_not_take_a_session_slot() {
    let t = test_app();
    let mate = t.post("/api/firstmate", json!({})).await.1["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;
    assert_eq!(t.herdr.starts(), vec![format!("tb-{mate}")]);

    for n in 1..=3 {
        t.new_session(&format!("Task {n}"), "/work/repos/shop")
            .await;
    }
    t.app.tick().await;

    assert_eq!(t.herdr.starts().len(), 4);
    let status = t.status().await;
    assert_eq!(status["running"], 3);
    assert_eq!(status["queued"], 0);
}

#[tokio::test]
async fn r15_first_mate_starts_before_older_queued_sessions_when_a_slot_is_free() {
    let t = test_app();
    t.set_free(20);
    let older = t.new_session("Older task", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let mate = t.post("/api/firstmate", json!({})).await.1["id"]
        .as_i64()
        .unwrap();

    t.set_free(40);
    t.app.tick().await;

    assert_eq!(
        t.herdr.starts(),
        vec![format!("tb-{mate}"), format!("tb-{older}")]
    );
}
