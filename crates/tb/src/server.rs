use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpListener;

use crate::App;

const FIRST_TIDY_WAIT: Duration = Duration::from_secs(5 * 60);
const TIDY_EVERY: Duration = Duration::from_secs(60 * 60);

pub async fn bind(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await
}

pub fn spawn_background(app: &App) {
    let queue = app.clone();
    tokio::spawn(async move {
        loop {
            queue.tick().await;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
                _ = queue.kicked() => {}
            }
        }
    });
    let poller = app.clone();
    tokio::spawn(async move {
        loop {
            poller.poll().await;
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
    let sweeper = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            sweeper.sweep_pages().await;
        }
    });
    let copier = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            copier.copy_lavish_pages().await;
        }
    });
    let tidier = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(FIRST_TIDY_WAIT).await;
        loop {
            tidier.tidy().await;
            tokio::time::sleep(TIDY_EVERY).await;
        }
    });
}

pub async fn serve(app: App, port: u16) -> anyhow::Result<()> {
    let listener = bind(port).await?;
    spawn_background(&app);
    axum::serve(
        listener,
        app.router()
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}
