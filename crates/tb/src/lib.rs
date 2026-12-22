#![recursion_limit = "256"]

pub mod activity;
pub mod api;
mod board;
pub mod cli;
mod control;
pub mod core;
mod folders;
mod groups;
pub mod herdr;
mod link;
mod notes;
mod pages;
mod pause;
pub mod server;
mod skills;
pub mod store;
pub mod system;
pub mod terminal;
mod timeline;

use std::collections::{HashMap, HashSet};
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
    pub model: String,
    pub effort: String,
    pub user_skills_dir: PathBuf,
    pub check_repo_folders: bool,
    pub home_dir: PathBuf,
    pub total_ram_mb: u64,
    pub final_idle_secs: i64,
    pub lavish_state: PathBuf,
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
            model: "claude-opus-5-6".to_string(),
            effort: "high".to_string(),
            user_skills_dir: Path::new(&std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
                .join(".claude")
                .join("skills"),
            check_repo_folders: false,
            home_dir: PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string())),
            total_ram_mb: 0,
            final_idle_secs: 5 * 3600,
            lavish_state: PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
                .join(".lavish-axi")
                .join("state.json"),
        }
    }
}

pub struct Deps {
    pub herdr: Arc<dyn herdr::Herdr>,
    pub memory: Arc<dyn system::MemoryProbe>,
    pub lavish: Arc<dyn system::Lavish>,
    pub notifier: Arc<dyn system::Notifier>,
    pub clock: Arc<dyn system::Clock>,
    pub processes: Arc<dyn system::ProcessTable>,
}

pub(crate) struct Inner {
    pub(crate) config: Config,
    pub(crate) deps: Deps,
    pub(crate) mate_herdr: Arc<dyn herdr::Herdr>,
    pub(crate) herdr_panes: Mutex<Vec<herdr::HerdrPane>>,
    pub(crate) ram_news: Mutex<control::RamNews>,
    pub(crate) lavish_memory: Mutex<pages::LavishMemory>,
    pub(crate) db: Mutex<Connection>,
    pub(crate) tick_lock: tokio::sync::Mutex<()>,
    pub(crate) kick: Notify,
    pub(crate) focus_after_start: Mutex<HashSet<i64>>,
    pub(crate) opened_panes: Mutex<HashMap<String, link::OpenedPane>>,
    pub(crate) named_workspaces: Mutex<HashMap<i64, (String, String)>>,
    pub(crate) changed: tokio::sync::broadcast::Sender<String>,
}

#[derive(Clone)]
pub struct App {
    pub(crate) inner: Arc<Inner>,
}

impl App {
    pub fn new(config: Config, deps: Deps) -> anyhow::Result<App> {
        let mate_herdr = deps.herdr.clone();
        App::with_mate_herdr(config, deps, mate_herdr)
    }

    pub fn with_mate_herdr(
        config: Config,
        deps: Deps,
        mate_herdr: Arc<dyn herdr::Herdr>,
    ) -> anyhow::Result<App> {
        std::fs::create_dir_all(&config.data_dir)?;
        let connection = store::open(&config.db_path)?;
        let (changed, _) = tokio::sync::broadcast::channel(64);
        Ok(App {
            inner: Arc::new(Inner {
                config,
                deps,
                mate_herdr,
                herdr_panes: Mutex::new(Vec::new()),
                ram_news: Mutex::new(control::RamNews::default()),
                lavish_memory: Mutex::new(pages::LavishMemory::default()),
                db: Mutex::new(connection),
                tick_lock: tokio::sync::Mutex::new(()),
                kick: Notify::new(),
                focus_after_start: Mutex::new(HashSet::new()),
                opened_panes: Mutex::new(HashMap::new()),
                named_workspaces: Mutex::new(HashMap::new()),
                changed,
            }),
        })
    }

    pub fn router(&self) -> Router {
        api::router(self.clone())
    }

    pub async fn tick(&self) {
        self.link_opened_panes().await;
        self.run_queue().await;
    }

    pub async fn poll(&self) {
        self.link_opened_panes().await;
        self.poll_herdr().await;
        self.sync_herdr_panes().await;
        self.measure_ram().await;
    }

    pub async fn sweep_pages(&self) {
        self.sweep_idle_pages().await;
        self.sweep_idle_final().await;
    }
}
