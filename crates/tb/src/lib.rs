#![recursion_limit = "256"]

pub mod activity;
mod answers;
pub mod api;
mod audit;
mod board;
mod buttons;
mod checks;
pub mod cli;
mod control;
pub mod core;
mod dispatch;
mod files;
mod find;
mod folders;
mod groups;
pub mod guess;
pub mod herdr;
mod history;
mod hook;
mod link;
mod notes;
mod own;
mod pages;
mod pause;
mod projects;
mod reads;
mod repeat;
mod results;
mod rules;
pub mod server;
mod settings;
mod shell;
mod skills;
mod sleep;
mod stale;
mod step;
pub mod store;
pub mod system;
pub mod terminal;
mod timeline;
mod words;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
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
    pub history_file: PathBuf,
    pub guess_command: Vec<String>,
    pub guess_wait: std::time::Duration,
    pub launch_window: std::time::Duration,
    pub ram_wait_step: std::time::Duration,
    pub stale_secs: i64,
    pub first_tidy_secs: i64,
    pub wake: Arc<dyn system::WakeProbe>,
    pub opener: PathBuf,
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
            history_file: data_dir.join("history.jsonl"),
            guess_command: Vec::new(),
            guess_wait: std::time::Duration::from_secs(8),
            launch_window: std::time::Duration::from_secs(4),
            ram_wait_step: std::time::Duration::from_secs(5),
            stale_secs: 7 * 86_400,
            first_tidy_secs: 86_400,
            wake: Arc::new(system::AlwaysAwake),
            opener: PathBuf::from("/usr/bin/open"),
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
    pub(crate) newest_removed_run: AtomicI64,
    pub(crate) history_stamp: Mutex<Option<projects::FileStamp>>,
    pub(crate) awake_watch: Mutex<repeat::AwakeWatch>,
    pub(crate) looked_up_ends: Mutex<HashMap<i64, (String, Option<i64>)>>,
    pub(crate) tool_waits: Mutex<HashMap<String, i64>>,
    pub(crate) own_sizes: Mutex<own::OwnSizes>,
    pub(crate) open_terminals: Mutex<Vec<i64>>,
    pub(crate) rest_lock: tokio::sync::Mutex<()>,
    pub(crate) free_told: AtomicI64,
    pub(crate) rules_seen: Mutex<HashMap<i64, (i64, Option<String>)>>,
    pub(crate) is_audit_open: AtomicBool,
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
        dispatch::settle_runs_of_last_time(&connection, deps.clock.now())?;
        stale::set_first_cleanup(&connection, deps.clock.now() + config.first_tidy_secs)?;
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
                newest_removed_run: AtomicI64::new(0),
                history_stamp: Mutex::new(None),
                awake_watch: Mutex::new(repeat::AwakeWatch::default()),
                looked_up_ends: Mutex::new(HashMap::new()),
                tool_waits: Mutex::new(HashMap::new()),
                own_sizes: Mutex::new(own::OwnSizes::default()),
                open_terminals: Mutex::new(Vec::new()),
                rest_lock: tokio::sync::Mutex::new(()),
                free_told: AtomicI64::new(-1),
                rules_seen: Mutex::new(HashMap::new()),
                is_audit_open: AtomicBool::new(true),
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
        self.measure_own_sessions().await;
        self.catch_up_missed_ends().await;
        self.fold_older_runs().await;
        let free = self.look_at_ram().await;
        self.start_due_button(free).await;
        self.go_on_with_audit(free).await;
        self.put_a_run_to_sleep(free).await;
        self.tell_new_prompts();
    }

    async fn look_at_ram(&self) -> u8 {
        let memory = self.inner.deps.memory.clone();
        let free = tokio::task::spawn_blocking(move || memory.free_percent())
            .await
            .unwrap_or(0);
        let told = self
            .inner
            .free_told
            .swap(i64::from(free), Ordering::Relaxed);
        if told != i64::from(free) {
            self.changed("ram");
        }
        if matches!(self.has_room_for_waiting_ticket(free), Ok(true)) {
            self.kick();
        }
        free
    }

    pub async fn sweep_pages(&self) {
        self.sweep_idle_pages().await;
        self.sweep_idle_final().await;
    }
}
