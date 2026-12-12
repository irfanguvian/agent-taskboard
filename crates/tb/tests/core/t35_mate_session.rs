use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::{Call, test_app, test_app_split};

#[tokio::test]
async fn f5_the_first_mate_runs_only_in_its_own_herdr() {
    let (t, mate_herdr) = test_app_split();
    let (_, mate) = t.post("/api/firstmate", json!({})).await;
    t.app.tick().await;
    let mate_calls = mate_herdr.calls();
    assert!(
        matches!(mate_calls[0], Call::WorkspaceCreate { .. }),
        "{mate_calls:?}"
    );
    assert!(
        mate_calls
            .iter()
            .any(|c| matches!(c, Call::AgentStart { .. }))
    );
    assert!(mate_calls.iter().any(|c| matches!(c, Call::Prompt { .. })));
    assert!(t.herdr.calls().is_empty(), "{:?}", t.herdr.calls());

    let mate_count = mate_herdr.calls().len();
    t.started_session("Fix login", "/work/repos/shop").await;
    assert!(matches!(t.herdr.calls()[0], Call::WorktreeCreate { .. }));
    assert_eq!(mate_herdr.calls().len(), mate_count);

    let (status, _) = t
        .post(
            "/api/firstmate/message",
            json!({"text": "put harbor first"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let name = format!("tb-{}", mate["id"]);
    assert_eq!(
        mate_herdr.prompts().last().unwrap(),
        &(name.clone(), "put harbor first".to_string())
    );

    mate_herdr.set_agent(&name, "p1", AgentState::Blocked);
    t.herdr.set_agent("tb-2", "p1", AgentState::Working);
    t.app.poll().await;
    let mate_now = t.session(mate["id"].as_i64().unwrap()).await;
    assert_eq!(mate_now["waiting"], true);
    let task_now = t.session(2).await;
    assert_eq!(task_now["state"], "working");
    assert_eq!(task_now["waiting"], false);

    let before = t.herdr.calls().len();
    t.post(&format!("/api/sessions/{}/done", mate["id"]), json!({}))
        .await;
    let tail: Vec<Call> = mate_herdr.calls().into_iter().rev().take(2).rev().collect();
    assert_eq!(
        tail,
        vec![
            Call::AgentRead { name, lines: 200 },
            Call::WorkspaceClose {
                workspace: "w1".into()
            }
        ]
    );
    assert_eq!(t.herdr.calls().len(), before);
}

#[tokio::test]
async fn f7_board_messages_and_mate_notes_carry_their_author() {
    let t = test_app();
    let (status, _) = t
        .post("/api/firstmate/message", json!({"text": "split the job"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let updates = t.get("/api/firstmate").await.1["updates"].clone();
    assert_eq!(updates[0]["text"], "split the job");
    assert_eq!(updates[0]["author"], "you");

    t.app.tick().await;
    let prompt = t.herdr.prompts()[0].1.clone();
    assert!(
        prompt.contains("Answer every board message with `tb update`"),
        "{prompt}"
    );
    let (status, _) = t
        .post("/api/updates", json!({"pane": "p1", "text": "done"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let updates = t.get("/api/firstmate").await.1["updates"].clone();
    assert_eq!(updates[0]["text"], "done");
    assert_eq!(updates[0]["author"], "mate");
}
