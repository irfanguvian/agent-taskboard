use std::time::Duration;

use futures_util::SinkExt;
use tokio_tungstenite::tungstenite::Message;

use crate::common::test_app;

async fn until<F: Fn() -> bool>(done: F) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_terminal_types_nothing_into_the_pane() {
    let t = test_app();
    let typed = t.dir.path().join("typed");
    let ready = t.dir.path().join("ready");
    let script = format!(
        "trap '' HUP; stty raw -echo; touch '{}'; exec cat > '{}'",
        ready.display(),
        typed.display()
    );
    *t.herdr.attach.lock().unwrap() = vec!["sh".to_string(), "-c".to_string(), script];
    let id = t.started_session("Fix login", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    let listener = tb::server::bind(0).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = t.app.router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/sessions/{id}/terminal"))
            .await
            .unwrap();
    assert!(until(|| ready.exists()).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    socket
        .send(Message::Binary(b"hi".to_vec().into()))
        .await
        .unwrap();
    let read = || std::fs::read(&typed).unwrap_or_default();
    assert!(until(|| read().starts_with(b"hi")).await);

    socket.close(None).await.unwrap();
    drop(socket);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(read(), b"hi");
}
