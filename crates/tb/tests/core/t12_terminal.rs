use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use crate::common::test_app;

async fn read_until(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    needle: &str,
) -> bool {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, socket.next()).await {
            Ok(Some(Ok(Message::Binary(bytes)))) => seen.extend_from_slice(&bytes),
            Ok(Some(Ok(Message::Text(text)))) => seen.extend_from_slice(text.as_bytes()),
            Ok(Some(Ok(_))) => {}
            _ => break,
        }
        if String::from_utf8_lossy(&seen).contains(needle) {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn r4_terminal_websocket_bridges_typed_bytes_and_accepts_resize() {
    let t = test_app();
    *t.herdr.attach.lock().unwrap() = vec!["cat".to_string()];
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

    socket
        .send(Message::Binary(b"hello\r".to_vec().into()))
        .await
        .unwrap();
    assert!(read_until(&mut socket, "hello").await, "no echo of hello");

    socket
        .send(Message::Text(
            r#"{"type":"resize","cols":100,"rows":30}"#.into(),
        ))
        .await
        .unwrap();
    socket
        .send(Message::Binary(b"again\r".to_vec().into()))
        .await
        .unwrap();
    assert!(
        read_until(&mut socket, "again").await,
        "no echo after resize"
    );
}

#[tokio::test]
async fn r4_terminal_of_unknown_session_is_refused() {
    let t = test_app();
    let listener = tb::server::bind(0).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = t.app.router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    assert!(
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/sessions/999/terminal"))
            .await
            .is_err()
    );
}
