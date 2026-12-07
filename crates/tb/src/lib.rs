pub mod api;
pub mod cli;
pub mod core;
pub mod herdr;
pub mod server;
pub mod store;
pub mod system;
pub mod terminal;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use rusqlite::Connection;
use tokio::sync::Notify;

pub struct Config {
    pub db_path: PathBuf,
    pub data_dir: PathBuf,
    pub max_running: usize,
    pub min_free_percent: u8,
    pub page_idle_secs: i64,
    pub start_retry_wait: std::time::Duration,
}

impl Config {
    pub fn new(data_dir: &Path) -> Config {
        Config {
            db_path: data_dir.join("tb.db"),
            data_dir: data_dir.to_path_buf(),
            max_running: 3,
            min_free_percent: 25,
            page_idle_secs: 30 * 60,
            start_retry_wait: std::time::Duration::from_secs(1),
        }
    }
}

pub struct Deps {
    pub herdr: Arc<dyn herdr::Herdr>,
    pub memory: Arc<dyn system::MemoryProbe>,
    pub lavish: Arc<dyn system::Lavish>,
    pub notifier: Arc<dyn system::Notifier>,
    pub clock: Arc<dyn system::Clock>,
}

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) deps: Deps,
    pub(crate) db: Mutex<Connection>,
    pub(crate) tick_lock: tokio::sync::Mutex<()>,
    pub(crate) kick: Notify,
    pub(crate) changed: tokio::sync::broadcast::Sender<String>,
}

#[derive(Clone)]
pub struct App {
    pub(crate) inner: Arc<Inner>,
}

impl App {
    pub fn new(config: Config, deps: Deps) -> anyhow::Result<App> {
        std::fs::create_dir_all(&config.data_dir)?;
        let connection = store::open(&config.db_path)?;
        let (changed, _) = tokio::sync::broadcast::channel(64);
        Ok(App {
            inner: Arc::new(Inner {
                config,
                deps,
                db: Mutex::new(connection),
                tick_lock: tokio::sync::Mutex::new(()),
                kick: Notify::new(),
                changed,
            }),
        })
    }

    pub fn router(&self) -> Router {
        api::router(self.clone())
    }

    pub async fn tick(&self) {
        self.run_queue().await;
    }

    pub async fn poll(&self) {
        self.poll_herdr().await;
    }

    pub async fn sweep_pages(&self) {
        self.sweep_idle_pages().await;
    }
}
