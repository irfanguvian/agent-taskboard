use std::io::{Read, Write};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::Deserialize;

enum Input {
    Bytes(Vec<u8>),
    Resize(u16, u16),
}

#[derive(Deserialize)]
struct Control {
    #[serde(rename = "type")]
    kind: String,
    cols: Option<u16>,
    rows: Option<u16>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(2, 500),
        cols: cols.clamp(2, 1000),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn parse_resize(text: &str) -> Option<(u16, u16)> {
    let control: Control = serde_json::from_str(text).ok()?;
    if control.kind != "resize" {
        return None;
    }
    Some((control.cols?, control.rows?))
}

pub async fn bridge(socket: WebSocket, argv: Vec<String>) {
    let Some((program, args)) = argv.split_first() else {
        return;
    };
    let pty = match native_pty_system().openpty(size(120, 40)) {
        Ok(pty) => pty,
        Err(_) => return,
    };
    let mut command = CommandBuilder::new(program);
    command.args(args);
    if let Ok(cwd) = std::env::current_dir() {
        command.cwd(cwd);
    }
    let mut child = match pty.slave.spawn_command(command) {
        Ok(child) => child,
        Err(_) => return,
    };
    drop(pty.slave);
    let master = pty.master;
    let (Ok(mut reader), Ok(mut writer)) = (master.try_clone_reader(), master.take_writer()) else {
        let _ = child.kill();
        return;
    };

    let (output_sender, mut output_receiver) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        let mut has_viewer = true;
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(length) if has_viewer => {
                    has_viewer = output_sender
                        .blocking_send(buffer[..length].to_vec())
                        .is_ok();
                }
                Ok(_) => {}
            }
        }
    });

    let (input_sender, input_receiver) = std::sync::mpsc::channel::<Input>();
    std::thread::spawn(move || {
        while let Ok(input) = input_receiver.recv() {
            match input {
                Input::Bytes(bytes) => {
                    if writer
                        .write_all(&bytes)
                        .and_then(|_| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
                Input::Resize(cols, rows) => {
                    let _ = master.resize(size(cols, rows));
                }
            }
        }
    });

    let (mut sink, mut stream) = socket.split();
    let pump = tokio::spawn(async move {
        while let Some(bytes) = output_receiver.recv().await {
            if sink.send(Message::Binary(bytes.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    while let Some(Ok(message)) = stream.next().await {
        let input = match message {
            Message::Binary(bytes) => Input::Bytes(bytes.to_vec()),
            Message::Text(text) => match parse_resize(text.as_str()) {
                Some((cols, rows)) => Input::Resize(cols, rows),
                None => Input::Bytes(text.as_str().as_bytes().to_vec()),
            },
            Message::Close(_) => break,
            _ => continue,
        };
        if input_sender.send(input).is_err() {
            break;
        }
    }
    pump.abort();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = child.kill();
        let _ = child.wait();
    })
    .await;
    drop(input_sender);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use axum::extract::ws::WebSocketUpgrade;
    use axum::routing::get;
    use futures_util::StreamExt;

    use super::bridge;

    const WRITES_UNTIL_IT_LEAVES: &str = "trap 'exit 0' HUP; while :; do echo line; done";

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_closed_terminal_is_cleaned_up_while_its_program_still_writes() {
        let (ended_sender, mut ended) = tokio::sync::mpsc::unbounded_channel();
        let open = move |upgrade: WebSocketUpgrade| async move {
            upgrade.on_upgrade(move |socket| async move {
                let argv = ["sh", "-c", WRITES_UNTIL_IT_LEAVES].map(String::from);
                bridge(socket, argv.to_vec()).await;
                let _ = ended_sender.send(());
            })
        };
        let listener = crate::server::bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = Router::new().route("/", get(open));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/"))
            .await
            .unwrap();
        assert!(socket.next().await.unwrap().unwrap().into_data().len() > 1);
        drop(socket);

        let end = tokio::time::timeout(Duration::from_secs(5), ended.recv()).await;
        assert_eq!(end, Ok(Some(())), "the terminal stays open after the close");
    }
}
