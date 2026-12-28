use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::pages::{
    BoardPage, KnownFolder, LavishPage, board_pages, file_name_title, group_of_path, is_lavish_key,
    known_folders, path_without_private, regular_file_time, seconds_of,
};
use crate::results::verdict_line;
use crate::settings::setting;
use crate::words::{PageWords, read_page_words};

const FIRST_CLEANUP: &str = "tidy_from";
const WORD_COLUMNS: &str = "title, result, text, scripts, answers";
const HEAVY_FILES: [&str; 17] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "avif", "mp4", "mov",
    "webm", "m4v", "mkv", "log", "har",
];
const FINISHED_LEADS_SQL: &str = "SELECT id FROM sessions WHERE scratch = 1 AND phase = 'done' AND ended_at <= ?1 AND NOT EXISTS (SELECT 1 FROM pages WHERE session_id = sessions.id AND state != 'saved')";
const TEXT_PAGE_STYLE: &str = ":root{color-scheme:light dark}body{max-width:70ch;margin:24px auto;padding:0 16px;font:13px/1.5 system-ui,sans-serif;color:#151515;background:#fff;overflow-wrap:anywhere}h1{font-size:18px}h2,summary{margin-top:24px;font-size:13px;font-weight:bold}p,pre{white-space:pre-wrap}@media (prefers-color-scheme:dark){body{color:#ededec;background:#131313}}";
const TEXT_PAGE_NOTE: &str =
    "Text only. The page and its pictures were deleted after 7 days without use.";

#[derive(Clone, PartialEq)]
pub(crate) enum PageId {
    Board(i64),
    Outside(String),
}

pub(crate) struct PageRecord {
    path: String,
    pub(crate) title: String,
    group: String,
    kind: String,
    at: i64,
    result: Option<String>,
    has_text: bool,
    answered_at: Option<i64>,
    file_time: Option<i64>,
    opened_at: Option<i64>,
    is_kept: bool,
}

struct ShelfPage {
    id: PageId,
    file: String,
    group: Option<String>,
    kind: &'static str,
    touched_at: Option<i64>,
    answered_at: Option<i64>,
    is_in_use: bool,
}

pub(crate) struct Shelf {
    pages: BTreeMap<String, ShelfPage>,
    records: BTreeMap<String, PageRecord>,
    folders: Vec<KnownFolder>,
    open_ids: Vec<String>,
    open_folders: BTreeSet<String>,
    tidy_from: i64,
    stale_secs: i64,
}

#[derive(PartialEq)]
struct KeptWords {
    title: String,
    result: Option<String>,
    text: String,
    scripts: String,
    answers: Vec<String>,
}

#[derive(Deserialize)]
struct AnswerState {
    #[serde(default)]
    sessions: HashMap<String, AnswerEntry>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AnswerEntry {
    file: String,
    chat: Option<Vec<AnswerLine>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AnswerLine {
    role: Value,
    text: Value,
}

type AnswersByPath = HashMap<String, Vec<String>>;
pub(crate) type FileTime = std::io::Result<Option<SystemTime>>;

impl PageId {
    pub(crate) fn parse(name: &str) -> Option<PageId> {
        if let Some(key) = name.strip_prefix('l') {
            return is_lavish_key(key).then(|| PageId::Outside(key.to_string()));
        }
        let id = PageId::Board(name.strip_prefix('p')?.parse().ok()?);
        (id.name() == name).then_some(id)
    }

    pub(crate) fn name(&self) -> String {
        match self {
            PageId::Board(id) => format!("p{id}"),
            PageId::Outside(key) => format!("l{key}"),
        }
    }

    pub(crate) fn url(&self) -> String {
        match self {
            PageId::Board(id) => format!("/api/pages/{id}"),
            PageId::Outside(key) => format!("/api/lavish/{key}"),
        }
    }
}

impl Shelf {
    fn goes_at(&self, page: &ShelfPage, time: SystemTime) -> Option<i64> {
        let record = self.records.get(&page.id.name());
        let stays =
            record.is_some_and(|record| record.is_kept || (record.is_of(time) && !record.has_text));
        if page.is_in_use || stays || self.has_open_agent(page.path()) {
            return None;
        }
        let clock = [
            Some(seconds_of(time)),
            page.touched_at,
            page.answered_at,
            record.and_then(|record| record.answered_at),
            record.and_then(|record| record.opened_at),
        ]
        .into_iter()
        .flatten()
        .max()?;
        Some(clock.saturating_add(self.stale_secs).max(self.tidy_from))
    }

    fn has_newest_words(&self, page: &ShelfPage, time: SystemTime) -> bool {
        self.records.get(&page.id.name()).is_some_and(|record| {
            record.is_of(time)
                && (page.answered_at.is_none() || page.answered_at == record.answered_at)
        })
    }

    pub(crate) fn words_left(&self, id: &PageId, copy_time: &FileTime) -> Option<&PageRecord> {
        self.records
            .get(&id.name())
            .filter(|record| record.has_text && matches!(copy_time, Ok(None)))
    }

    pub(crate) fn title_of(&self, id: &PageId, copy_time: &FileTime) -> Option<&str> {
        let record = self.records.get(&id.name())?;
        matches!(copy_time, Ok(Some(time)) if record.has_text && record.is_of(*time))
            .then_some(record.title.as_str())
    }

    fn has_open_agent(&self, path: &str) -> bool {
        self.open_ids.iter().any(|id| path.contains(id))
            || (self.open_folders.iter()).any(|folder| is_inside(path, folder))
    }

    fn group(&self, page: &ShelfPage) -> String {
        let known = page.group.clone();
        known.unwrap_or_else(|| group_of_path(&page.file, &self.folders))
    }

    pub(crate) fn group_of(&self, id: &PageId) -> Option<String> {
        Some(self.group(self.pages.get(&id.name())?))
    }

    pub(crate) fn add_age(&self, id: &PageId, copy_time: &FileTime, listed: &mut Value) {
        let name = id.name();
        if let Some(record) = self.records.get(&name) {
            if record.is_kept {
                listed["kept"] = json!(true);
            }
            if let Some(result) = &record.result {
                listed["result"] = json!(result);
            }
        }
        if let (Some(page), Ok(Some(time))) = (self.pages.get(&name), copy_time)
            && let Some(at) = self.goes_at(page, *time)
        {
            listed["goes_at"] = json!(at);
        }
    }
}

impl ShelfPage {
    fn path(&self) -> &str {
        path_without_private(&self.file)
    }
}

impl PageRecord {
    fn is_of(&self, time: SystemTime) -> bool {
        self.file_time == Some(exact_time(time))
    }
}

impl KeptWords {
    fn from_row(row: &Row) -> rusqlite::Result<KeptWords> {
        let answers: String = row.get(4)?;
        Ok(KeptWords {
            title: row.get(0)?,
            result: row.get(1)?,
            text: row.get(2)?,
            scripts: row.get(3)?,
            answers: serde_json::from_str(&answers).unwrap_or_default(),
        })
    }
}

fn exact_time(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as i64)
}

fn page_records(connection: &Connection) -> Outcome<BTreeMap<String, PageRecord>> {
    let mut statement = connection.prepare(
        "SELECT id, path, title, group_name, kind, at, result, octet_length(text) > 0, answered_at, file_time, opened_at, kept FROM page_records",
    )?;
    let rows = statement.query_map([], |row| {
        let record = PageRecord {
            path: row.get(1)?,
            title: row.get(2)?,
            group: row.get(3)?,
            kind: row.get(4)?,
            at: row.get(5)?,
            result: row.get(6)?,
            has_text: row.get(7)?,
            answered_at: row.get(8)?,
            file_time: row.get(9)?,
            opened_at: row.get(10)?,
            is_kept: row.get(11)?,
        };
        Ok((row.get(0)?, record))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn open_claude_ids(connection: &Connection) -> Outcome<Vec<String>> {
    let mut statement = connection.prepare(
        "SELECT claude_id FROM own_sessions WHERE claude_id != ''
         UNION SELECT claude_id FROM claude_ids JOIN sessions ON sessions.id = session_id WHERE phase != 'done' AND claude_id != ''",
    )?;
    let ids = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

fn first_cleanup(connection: &Connection) -> Outcome<i64> {
    Ok(setting(connection, FIRST_CLEANUP)?
        .and_then(|moment| moment.parse().ok())
        .unwrap_or(i64::MAX))
}

pub(crate) fn set_first_cleanup(connection: &Connection, moment: i64) -> anyhow::Result<()> {
    connection.execute(
        "INSERT INTO settings (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO NOTHING",
        params![FIRST_CLEANUP, moment.to_string()],
    )?;
    Ok(())
}

pub(crate) fn forget_board_records(connection: &Connection, session_id: i64) -> Outcome<()> {
    connection.execute(
        "DELETE FROM page_records WHERE id IN (SELECT 'p' || id FROM pages WHERE session_id = ?1)",
        params![session_id],
    )?;
    Ok(())
}

pub(crate) fn claude_ids_of(connection: &Connection, sessions: &[i64]) -> Outcome<Vec<String>> {
    let mut statement = connection.prepare(
        "SELECT claude_id FROM claude_ids WHERE claude_id != '' AND session_id IN (SELECT value FROM json_each(?1))",
    )?;
    let ids = statement
        .query_map(params![json!(sessions).to_string()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

pub(crate) fn talks_of(
    connection: &Connection,
    session: Option<i64>,
    pane: Option<&str>,
) -> Outcome<Vec<String>> {
    let mut statement = connection.prepare(
        "SELECT claude_id FROM claude_ids WHERE claude_id != '' AND session_id = ?1
         UNION SELECT claude_id FROM own_sessions WHERE claude_id != '' AND pane = ?2",
    )?;
    let ids = statement
        .query_map(params![session, pane], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

pub(crate) fn forget_outside_records(
    connection: &Connection,
    pages: &[(i64, String)],
    claude_ids: &[String],
    lavish: &[LavishPage],
) -> Outcome<BTreeSet<String>> {
    let paths: HashSet<&str> = pages
        .iter()
        .map(|(_, path)| path_without_private(path))
        .collect();
    let is_theirs =
        |path: &str| paths.contains(path) || claude_ids.iter().any(|id| path.contains(id));
    let mut keys: BTreeSet<String> = lavish
        .iter()
        .filter(|page| is_theirs(path_without_private(&page.file)))
        .map(|page| page.key.clone())
        .collect();
    for (name, record) in page_records(connection)? {
        if let Some(PageId::Outside(key)) = PageId::parse(&name)
            && is_theirs(&record.path)
        {
            keys.insert(key);
        }
    }
    connection.execute(
        "DELETE FROM page_records WHERE id IN (SELECT 'l' || value FROM json_each(?1))",
        params![json!(keys).to_string()],
    )?;
    Ok(keys)
}

fn all_answers(before: Vec<String>, newest: &[String]) -> Vec<String> {
    let mut left = newest.to_vec();
    let mut all = before;
    all.retain(|answer| {
        let place = left.iter().position(|known| known == answer);
        place.map(|place| left.swap_remove(place)).is_none()
    });
    all.extend_from_slice(newest);
    all
}

fn saved_words(connection: &Connection, id: &PageId) -> Outcome<Option<KeptWords>> {
    Ok(connection
        .query_row(
            &format!("SELECT {WORD_COLUMNS} FROM page_records WHERE id = ?1"),
            params![id.name()],
            KeptWords::from_row,
        )
        .optional()?)
}

fn read_answers(state: &Path) -> std::io::Result<AnswersByPath> {
    let state: AnswerState = serde_json::from_slice(&fs::read(state)?)
        .map_err(|_| std::io::Error::other("his answers cannot be read"))?;
    let mut answers = AnswersByPath::new();
    for entry in state.sessions.into_values() {
        let words = entry
            .chat
            .unwrap_or_default()
            .into_iter()
            .filter(|line| line.role == "user")
            .filter_map(|line| Some(line.text.as_str()?.trim().to_string()))
            .filter(|text| !text.is_empty());
        answers
            .entry(path_without_private(&entry.file).to_string())
            .or_default()
            .extend(words);
    }
    Ok(answers)
}

fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn is_real_folder(folder: &Path) -> bool {
    fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir())
}

fn is_repo(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(".git")).is_ok()
}

fn is_heavy(file: &Path) -> bool {
    file.extension()
        .and_then(|ending| ending.to_str())
        .is_some_and(|ending| {
            HEAVY_FILES
                .iter()
                .any(|heavy| ending.eq_ignore_ascii_case(heavy))
        })
}

fn remove_old_heavy_files(folder: PathBuf, changed_until: i64) -> std::io::Result<usize> {
    let mut removed = 0;
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        if is_repo(&folder) {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let found = fs::symlink_metadata(&path)?;
            if found.is_dir() {
                folders.push(path);
            } else if found.is_file()
                && is_heavy(&path)
                && seconds_of(found.modified()?) <= changed_until
            {
                fs::remove_file(&path)?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}

pub(crate) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn text_page_html(words: &KeptWords) -> String {
    let title = escaped(&words.title);
    let parts = [
        ("Result", words.result.as_slice()),
        ("Your Answers", &words.answers),
        ("Text of the Page", std::slice::from_ref(&words.text)),
    ];
    let mut body = String::new();
    for (name, texts) in parts.iter().filter(|(_, texts)| !texts.is_empty()) {
        body.push_str(&format!("<h2>{name}</h2>"));
        for text in *texts {
            body.push_str(&format!("<p>{}</p>", escaped(text)));
        }
    }
    if !words.scripts.is_empty() {
        let scripts = escaped(&words.scripts);
        body.push_str(&format!(
            "<details><summary>Data and Code of the Page</summary><pre>{scripts}</pre></details>"
        ));
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title><style>{TEXT_PAGE_STYLE}</style></head><body><h1>{title}</h1><p>{TEXT_PAGE_NOTE}</p>{body}</body></html>"
    )
}

fn is_done_well(what: &str, outcome: Outcome<bool>) -> bool {
    outcome.unwrap_or_else(|fail| {
        eprintln!("tb: {what} stays as it is: {}", fail.text());
        false
    })
}

impl App {
    fn copy_of(&self, id: &PageId) -> PathBuf {
        match id {
            PageId::Board(id) => self.board_copy(*id),
            PageId::Outside(key) => self.outside_copy(key),
        }
    }

    fn open_folders(&self, connection: &Connection) -> Outcome<BTreeSet<String>> {
        let mut statement = connection.prepare(
            "SELECT repo FROM sessions WHERE phase != 'done' AND agent_name IS NOT NULL
             UNION SELECT worktree FROM sessions WHERE phase != 'done' AND agent_name IS NOT NULL AND worktree IS NOT NULL",
        )?;
        let mut folders: BTreeSet<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        folders.extend(self.kept_panes()?.into_iter().map(|pane| pane.cwd));
        let home = &self.inner.config.home_dir;
        Ok(folders
            .iter()
            .filter(|folder| !home.starts_with(folder))
            .map(|folder| path_without_private(folder.trim_end_matches('/')).to_string())
            .collect())
    }

    pub(crate) fn shelf(
        &self,
        connection: &Connection,
        board: &[BoardPage],
        folders: Vec<KnownFolder>,
        lavish: &[LavishPage],
    ) -> Outcome<Shelf> {
        let mut on_board: HashMap<&str, Vec<&BoardPage>> = HashMap::new();
        for page in board {
            on_board
                .entry(path_without_private(&page.path))
                .or_default()
                .push(page);
        }
        let mut in_lavish: HashMap<&str, Vec<&LavishPage>> = HashMap::new();
        for page in lavish {
            in_lavish
                .entry(path_without_private(&page.file))
                .or_default()
                .push(page);
        }
        let shelf_page = |id: PageId, file: &str, is_ticket_done: bool| {
            let path = path_without_private(file);
            let twins = in_lavish.get(path).map(Vec::as_slice).unwrap_or_default();
            ShelfPage {
                id,
                file: file.to_string(),
                group: None,
                kind: "page",
                touched_at: None,
                answered_at: twins.iter().filter_map(|page| page.answered_at).max(),
                is_in_use: !is_ticket_done || twins.iter().any(|page| page.waits_for_agent),
            }
        };
        let mut pages = Vec::new();
        for page in board {
            let copy = self.board_copy(page.id);
            let is_saved = page.saved_path.as_deref().map(Path::new) == Some(copy.as_path());
            pages.push(ShelfPage {
                group: Some(page.group.clone()),
                kind: page.kind(),
                touched_at: Some(page.touched_at),
                ..shelf_page(
                    PageId::Board(page.id),
                    &page.path,
                    is_saved && page.is_session_done,
                )
            });
        }
        for page in lavish {
            let path = path_without_private(&page.file);
            let is_ticket_done = on_board
                .get(path)
                .is_none_or(|pages| pages.iter().all(|page| page.is_session_done));
            let id = PageId::Outside(page.key.clone());
            pages.push(shelf_page(id, &page.file, is_ticket_done));
        }
        Ok(Shelf {
            pages: pages
                .into_iter()
                .map(|page| (page.id.name(), page))
                .collect(),
            records: page_records(connection)?,
            folders,
            open_ids: open_claude_ids(connection)?,
            open_folders: self.open_folders(connection)?,
            tidy_from: first_cleanup(connection)?,
            stale_secs: self.inner.config.stale_secs,
        })
    }

    fn shelf_now(&self, connection: &Connection, lavish: &[LavishPage]) -> Outcome<Shelf> {
        self.shelf(
            connection,
            &board_pages(connection)?,
            known_folders(connection)?,
            lavish,
        )
    }

    pub(crate) fn outside_records(
        &self,
        shelf: &Shelf,
        listed_paths: &HashSet<&str>,
    ) -> Vec<(String, Value)> {
        shelf
            .records
            .iter()
            .filter(|(_, record)| !record.path.is_empty())
            .filter(|(_, record)| !listed_paths.contains(record.path.as_str()))
            .filter_map(|(name, record)| {
                let id = PageId::parse(name).filter(|id| matches!(id, PageId::Outside(_)))?;
                let copy_time = regular_file_time(&self.copy_of(&id));
                let has_file = matches!(copy_time, Ok(Some(_)));
                let is_listed = has_file && shelf.pages.contains_key(name);
                if is_listed || (!has_file && shelf.words_left(&id, &copy_time).is_none()) {
                    return None;
                }
                let mut listed = json!({
                    "id": name,
                    "title": record.title,
                    "kind": record.kind,
                    "state": if has_file { "saved" } else { "text" },
                    "waiting": false,
                    "at": record.at,
                    "group": record.group,
                    "session_id": null,
                    "session_title": null,
                    "url": id.url(),
                    "answer_url": null,
                });
                shelf.add_age(&id, &copy_time, &mut listed);
                Some((record.path.clone(), listed))
            })
            .collect()
    }

    pub(crate) fn text_page(&self, id: &PageId) -> Outcome<String> {
        let words = self.with_db(|connection| saved_words(connection, id))?;
        words
            .filter(|words| !words.text.is_empty())
            .map(|words| text_page_html(&words))
            .ok_or(Fail::NotFound)
    }

    pub(crate) fn note_page_opened(&self, id: &PageId) {
        let noted = self.with_db(|connection| {
            connection.execute(
                "INSERT INTO page_records (id, opened_at) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET opened_at = excluded.opened_at",
                params![id.name(), self.now()],
            )?;
            Ok(())
        });
        if let Err(fail) = noted {
            eprintln!(
                "tb: page {} was opened, not noted: {}",
                id.name(),
                fail.text()
            );
        }
    }

    fn has_page_file(&self, connection: &Connection, id: &PageId) -> Outcome<bool> {
        let PageId::Board(number) = id else {
            return Ok(matches!(regular_file_time(&self.copy_of(id)), Ok(Some(_))));
        };
        let saved: Option<String> = connection
            .query_row(
                "SELECT CASE WHEN state = 'saved' THEN saved_path END FROM pages WHERE id = ?1",
                params![number],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Fail::NotFound)?;
        Ok(saved.is_none_or(|file| Path::new(&file).is_file()))
    }

    pub fn keep_page(&self, name: &str, keep: bool) -> Outcome<()> {
        let id = PageId::parse(name).ok_or(Fail::NotFound)?;
        self.with_db(|connection| {
            if !self.has_page_file(connection, &id)? {
                let has_words: bool = connection.query_row(
                    "SELECT EXISTS (SELECT 1 FROM page_records WHERE id = ?1 AND text != '')",
                    params![id.name()],
                    |row| row.get(0),
                )?;
                return Err(if has_words {
                    Fail::Conflict(json!({"error": "only the text of this page is left"}))
                } else {
                    Fail::NotFound
                });
            }
            connection.execute(
                "INSERT INTO page_records (id, kept) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET kept = excluded.kept",
                params![id.name(), keep],
            )?;
            Ok(())
        })?;
        self.changed("sessions");
        Ok(())
    }

    pub async fn tidy(&self) {
        let worker = self.clone();
        let is_news = tokio::task::spawn_blocking(move || worker.tidy_all()).await;
        if matches!(is_news, Ok(true)) {
            self.changed("sessions");
        }
    }

    fn tidy_all(&self) -> bool {
        let mut is_news = is_done_well("the page shelf", self.tidy_pages());
        let is_time = self.with_db(|connection| Ok(self.now() >= first_cleanup(connection)?));
        if is_done_well("old work", is_time) {
            is_news |= is_done_well("a last screen", self.clear_last_screens());
            is_news |= is_done_well("a lead folder", self.tidy_lead_folders());
        }
        is_news
    }

    fn tidy_pages(&self) -> Outcome<bool> {
        let lavish = self.lavish_pages();
        let shelf = self.with_db(|connection| self.shelf_now(connection, &lavish))?;
        let mut answers = None;
        let mut is_news = false;
        for (name, page) in &shelf.pages {
            is_news |= is_done_well(
                &format!("page {name}"),
                self.tidy_page(&shelf, page, &mut answers),
            );
        }
        Ok(is_news)
    }

    fn tidy_page(
        &self,
        shelf: &Shelf,
        page: &ShelfPage,
        answers: &mut Option<AnswersByPath>,
    ) -> Outcome<bool> {
        let copy = self.copy_of(&page.id);
        let Some(time) = regular_file_time(&copy).map_err(anyhow::Error::from)? else {
            return self.save_late_answers(shelf, page, answers);
        };
        let is_due = shelf
            .goes_at(page, time)
            .is_some_and(|goes_at| goes_at <= self.now());
        if !is_due && shelf.has_newest_words(page, time) {
            return Ok(false);
        }
        let file = fs::File::open(&copy).map_err(anyhow::Error::from)?;
        let found = match read_page_words(file) {
            Err(error) if error.kind() == ErrorKind::InvalidData => PageWords::default(),
            found => found.map_err(anyhow::Error::from)?,
        };
        let mut words = KeptWords {
            title: found.title.unwrap_or_else(|| file_name_title(page.path())),
            result: verdict_line(&found.text),
            text: found.text,
            scripts: found.scripts,
            answers: self.answers_on(page, answers)?.to_vec(),
        };
        if !self.save_words(shelf, page, time, &mut words)? {
            return Ok(false);
        }
        if is_due && !words.text.is_empty() {
            self.let_page_go(&page.id, time, &words)?;
        }
        Ok(true)
    }

    fn save_late_answers(
        &self,
        shelf: &Shelf,
        page: &ShelfPage,
        answers: &mut Option<AnswersByPath>,
    ) -> Outcome<bool> {
        let record = shelf.records.get(&page.id.name());
        if !record.is_some_and(|record| record.has_text && page.answered_at > record.answered_at) {
            return Ok(false);
        }
        let newest = self.answers_on(page, answers)?;
        self.with_db(|connection| {
            let Some(saved) = saved_words(connection, &page.id)? else {
                return Ok(false);
            };
            let all = json!(all_answers(saved.answers, newest)).to_string();
            connection.execute(
                "UPDATE page_records SET answers = ?1, answered_at = ?2 WHERE id = ?3",
                params![all, page.answered_at, page.id.name()],
            )?;
            Ok(true)
        })
    }

    fn answers_on<'a>(
        &self,
        page: &ShelfPage,
        answers: &'a mut Option<AnswersByPath>,
    ) -> Outcome<&'a [String]> {
        if answers.is_none() {
            *answers = match read_answers(&self.inner.config.lavish_state) {
                Ok(found) => Some(found),
                Err(error) if error.kind() == ErrorKind::NotFound && page.answered_at.is_none() => {
                    return Ok(&[]);
                }
                Err(error) => return Err(Fail::Internal(error.into())),
            };
        }
        Ok(answers
            .as_ref()
            .and_then(|answers| answers.get(page.path()))
            .map(Vec::as_slice)
            .unwrap_or_default())
    }

    fn save_words(
        &self,
        shelf: &Shelf,
        page: &ShelfPage,
        time: SystemTime,
        words: &mut KeptWords,
    ) -> Outcome<bool> {
        let copy = self.copy_of(&page.id);
        self.with_db(|connection| {
            if !matches!(regular_file_time(&copy), Ok(Some(now)) if now == time) {
                return Ok(false);
            }
            if let Some(saved) = saved_words(connection, &page.id)? {
                words.answers = all_answers(saved.answers, &words.answers);
            }
            connection.execute(
                "INSERT INTO page_records (id, path, title, group_name, kind, at, result, text, scripts, answers, answered_at, file_time) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET path = excluded.path, title = excluded.title, group_name = excluded.group_name, kind = excluded.kind, at = excluded.at, result = excluded.result, text = excluded.text, scripts = excluded.scripts, answers = excluded.answers, answered_at = COALESCE(excluded.answered_at, answered_at), file_time = excluded.file_time, deleted_at = NULL",
                params![
                    page.id.name(),
                    page.path(),
                    words.title,
                    shelf.group(page),
                    page.kind,
                    page.touched_at.unwrap_or_else(|| seconds_of(time)),
                    words.result,
                    words.text,
                    words.scripts,
                    json!(words.answers).to_string(),
                    page.answered_at,
                    exact_time(time)
                ],
            )?;
            Ok(true)
        })
    }

    fn let_page_go(&self, id: &PageId, time: SystemTime, words: &KeptWords) -> Outcome<()> {
        let lavish = self.lavish_pages();
        let copy = self.copy_of(id);
        self.with_db(|connection| {
            let shelf = self.shelf_now(connection, &lavish)?;
            let has_this_version = shelf
                .records
                .get(&id.name())
                .is_some_and(|record| record.is_of(time));
            if !has_this_version || saved_words(connection, id)?.as_ref() != Some(words) {
                return Err(Fail::Bad("its words are not safe in the database".into()));
            }
            let is_still_due = shelf
                .pages
                .get(&id.name())
                .and_then(|page| shelf.goes_at(page, time))
                .is_some_and(|goes_at| goes_at <= self.now());
            let is_unchanged = matches!(regular_file_time(&copy), Ok(Some(now)) if now == time);
            let is_in_our_folder =
                is_real_folder(&self.pages_folder()) && copy.parent().is_some_and(is_real_folder);
            if !is_still_due || !is_unchanged || !is_in_our_folder {
                return Ok(());
            }
            if let PageId::Outside(key) = id {
                self.mark_deleted(key, time).map_err(anyhow::Error::from)?;
            }
            fs::remove_file(&copy).map_err(anyhow::Error::from)?;
            connection.execute(
                "UPDATE page_records SET deleted_at = ?1 WHERE id = ?2",
                params![self.now(), id.name()],
            )?;
            Ok(())
        })
    }

    fn clear_last_screens(&self) -> Outcome<bool> {
        self.with_db(|connection| {
            Ok(connection.execute(
                "UPDATE sessions SET last_screen = NULL WHERE phase = 'done' AND last_screen IS NOT NULL AND ended_at <= ?1",
                params![self.now() - self.inner.config.stale_secs],
            )? > 0)
        })
    }

    fn tidy_lead_folders(&self) -> Outcome<bool> {
        let finished_until = self.now() - self.inner.config.stale_secs;
        let ids = self.with_db(|connection| {
            let mut statement = connection.prepare(FINISHED_LEADS_SQL)?;
            let ids = statement
                .query_map(params![finished_until], |row| row.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ids)
        })?;
        let all_folders = self.inner.config.data_dir.join("orchestrators");
        if !is_real_folder(&all_folders) {
            return Ok(false);
        }
        let mut is_news = false;
        for id in ids {
            let folder = all_folders.join(id.to_string());
            if !is_real_folder(&folder) || !self.is_lead_finished(id, finished_until)? {
                continue;
            }
            let removed = remove_old_heavy_files(folder, finished_until)
                .map(|removed| removed > 0)
                .map_err(|error| Fail::Internal(error.into()));
            is_news |= is_done_well(&format!("the folder of ticket {id}"), removed);
        }
        Ok(is_news)
    }

    fn is_lead_finished(&self, id: i64, finished_until: i64) -> Outcome<bool> {
        self.with_db(|connection| {
            Ok(connection.query_row(
                &format!("SELECT EXISTS ({FINISHED_LEADS_SQL} AND id = ?2)"),
                params![finished_until, id],
                |row| row.get(0),
            )?)
        })
    }
}
