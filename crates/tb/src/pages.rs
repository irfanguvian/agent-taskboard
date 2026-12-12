use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::activity::WAITING_SHOWN_SQL;
use crate::core::{Fail, Outcome};

const MOST_EXPORTS_PER_PASS: usize = 10;
const TITLE_BYTES: u64 = 64 * 1024;
const MOST_TITLE_LETTERS: usize = 160;
const MOST_ENTITY_LETTERS: usize = 10;
const LAVISH_KEY_LETTERS: usize = 16;
const PRIVATE_FOLDERS: [&str; 3] = ["Documents", "Desktop", "Downloads"];
const WORKTREES_PART: &str = "/.herdr/worktrees/";
const OTHER_GROUP: &str = "Other";

#[derive(Deserialize)]
struct LavishState {
    #[serde(default)]
    sessions: BTreeMap<String, LavishEntry>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LavishEntry {
    key: String,
    file: String,
    url: Option<String>,
    status: Option<String>,
}

pub(crate) struct LavishPage {
    key: String,
    file: String,
    answer_url: Option<String>,
}

#[derive(Default)]
pub(crate) struct LavishMemory {
    stamp: Option<(SystemTime, u64)>,
    pages: Arc<Vec<LavishPage>>,
    failed: HashMap<PathBuf, SystemTime>,
}

enum CopyTarget {
    BoardPage { id: i64, path: String },
    OutsidePage { key: String },
}

struct PageCopy {
    source: PathBuf,
    target: CopyTarget,
    private: bool,
}

enum CopyResult {
    NotDue,
    Copied,
    Failed,
}

struct BoardPage {
    id: i64,
    path: String,
    saved_path: Option<String>,
    verdict: bool,
    touched_at: i64,
    session_id: i64,
    session_title: String,
    group: String,
    session_waits_on_page: bool,
}

struct KnownFolder {
    path: String,
    group: String,
}

fn is_lavish_key(text: &str) -> bool {
    text.len() == LAVISH_KEY_LETTERS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_lavish_url(url: &str) -> bool {
    let Some((port, key)) = url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split_once("/session/"))
    else {
        return false;
    };
    (1..=5).contains(&port.len())
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && is_lavish_key(key)
}

fn usable_lavish_page(entry: LavishEntry) -> Option<LavishPage> {
    let path = Path::new(&entry.file);
    let usable = is_lavish_key(&entry.key)
        && path.is_absolute()
        && entry.file.ends_with(".html")
        && !path.components().any(|part| part == Component::ParentDir);
    if !usable {
        return None;
    }
    let is_open = entry.status.as_deref() != Some("ended");
    Some(LavishPage {
        answer_url: entry.url.filter(|url| is_open && is_lavish_url(url)),
        key: entry.key,
        file: entry.file,
    })
}

fn read_lavish_state(state: &Path) -> Option<Vec<LavishPage>> {
    let bytes = fs::read(state).ok()?;
    let state = serde_json::from_slice::<LavishState>(&bytes).ok()?;
    Some(
        state
            .sessions
            .into_values()
            .filter_map(usable_lavish_page)
            .collect(),
    )
}

fn path_without_private(path: &str) -> &str {
    match path.strip_prefix("/private") {
        Some(rest) if rest.starts_with("/tmp/") || rest.starts_with("/var/") => rest,
        _ => path,
    }
}

fn regular_file_time(path: &Path) -> std::io::Result<Option<SystemTime>> {
    match fs::symlink_metadata(path) {
        Ok(found) if found.is_file() => Ok(Some(found.modified()?)),
        Ok(_) => Ok(None),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn set_file_time(path: &Path, time: SystemTime) -> std::io::Result<()> {
    fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(time)
}

fn entity_letter(name: &str) -> Option<char> {
    let letter = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some(if letter.is_control() { ' ' } else { letter })
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let decoded = after
            .split_once(';')
            .filter(|(name, _)| name.len() <= MOST_ENTITY_LETTERS)
            .and_then(|(name, tail)| Some((entity_letter(name)?, tail)));
        match decoded {
            Some((letter, tail)) => {
                out.push(letter);
                rest = tail;
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn first_title_letters(text: &str) -> String {
    text.chars().take(MOST_TITLE_LETTERS).collect()
}

fn title_in(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let tag = lower.find("<title")?;
    let start = tag + lower[tag..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let words: Vec<String> = decode_entities(&html[start..end])
        .split_whitespace()
        .map(str::to_string)
        .collect();
    (!words.is_empty()).then(|| first_title_letters(&words.join(" ")))
}

fn read_title(file: &Path) -> std::io::Result<Option<String>> {
    let mut head = Vec::new();
    fs::File::open(file)?
        .take(TITLE_BYTES)
        .read_to_end(&mut head)?;
    Ok(title_in(&String::from_utf8_lossy(&head)))
}

fn group_of_path(path: &str, folders: &[KnownFolder]) -> String {
    let worktree_name = path
        .split_once(WORKTREES_PART)
        .and_then(|(_, rest)| rest.split_once('/'))
        .map(|(name, _)| name);
    let by_worktree = worktree_name.and_then(|name| {
        folders.iter().find(|folder| {
            Path::new(&folder.path)
                .file_name()
                .is_some_and(|file_name| file_name == name)
        })
    });
    by_worktree
        .or_else(|| {
            folders
                .iter()
                .filter(|folder| Path::new(path).starts_with(&folder.path))
                .max_by_key(|folder| folder.path.len())
        })
        .map_or_else(|| OTHER_GROUP.to_string(), |folder| folder.group.clone())
}

fn board_pages(connection: &Connection) -> Outcome<Vec<BoardPage>> {
    let mut statement = connection.prepare(&format!(
        "SELECT pages.id, pages.path, CASE WHEN pages.state = 'saved' THEN pages.saved_path END, pages.verdict, pages.touched_at, sessions.id, sessions.title, groups.name, (waiting_source = 'page' AND {WAITING_SHOWN_SQL})
         FROM pages JOIN sessions ON sessions.id = pages.session_id JOIN groups ON groups.id = sessions.group_id
         ORDER BY pages.touched_at DESC, pages.id DESC"
    ))?;
    let pages = statement
        .query_map([], |row| {
            Ok(BoardPage {
                id: row.get(0)?,
                path: row.get(1)?,
                saved_path: row.get(2)?,
                verdict: row.get(3)?,
                touched_at: row.get(4)?,
                session_id: row.get(5)?,
                session_title: row.get(6)?,
                group: row.get(7)?,
                session_waits_on_page: row.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(pages)
}

fn known_folders(connection: &Connection) -> Outcome<Vec<KnownFolder>> {
    let mut statement = connection.prepare(
        "SELECT folders.path, groups.name FROM folders JOIN groups ON groups.id = folders.group_id ORDER BY folders.id",
    )?;
    let folders = statement
        .query_map([], |row| {
            Ok(KnownFolder {
                path: row.get(0)?,
                group: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(folders)
}

impl App {
    fn pages_folder(&self) -> PathBuf {
        self.inner.config.data_dir.join("pages")
    }

    fn board_copy(&self, id: i64) -> PathBuf {
        self.pages_folder().join(format!("{id}.html"))
    }

    fn outside_copy(&self, key: &str) -> PathBuf {
        self.pages_folder()
            .join("lavish")
            .join(format!("{key}.html"))
    }

    fn deleted_mark(&self, key: &str) -> PathBuf {
        self.pages_folder()
            .join("lavish")
            .join(format!("{key}.deleted"))
    }

    fn is_in_private_folder(&self, path: &str) -> bool {
        PRIVATE_FOLDERS
            .iter()
            .any(|name| Path::new(path).starts_with(self.inner.config.home_dir.join(name)))
    }

    pub(crate) fn lavish_pages(&self) -> Arc<Vec<LavishPage>> {
        let Ok(mut memory) = self.inner.lavish_memory.lock() else {
            return Arc::default();
        };
        let state = &self.inner.config.lavish_state;
        let stamp = fs::metadata(state)
            .ok()
            .and_then(|found| Some((found.modified().ok()?, found.len())));
        if stamp != memory.stamp {
            if let Some(pages) = read_lavish_state(state) {
                memory.pages = Arc::new(pages);
            }
            memory.stamp = stamp;
        }
        memory.pages.clone()
    }

    pub async fn copy_lavish_pages(&self) {
        let worker = self.clone();
        let Ok(copies) = tokio::task::spawn_blocking(move || worker.pages_to_copy()).await else {
            return;
        };
        let mut exports = 0;
        let mut any_copied = false;
        for copy in copies {
            if exports >= MOST_EXPORTS_PER_PASS {
                break;
            }
            let private = copy.private;
            let worker = self.clone();
            let result = tokio::task::spawn_blocking(move || worker.copy_page(&copy)).await;
            match result {
                Ok(CopyResult::NotDue) => continue,
                Ok(CopyResult::Copied) => any_copied = true,
                Ok(CopyResult::Failed) | Err(_) if private => break,
                Ok(CopyResult::Failed) | Err(_) => {}
            }
            exports += 1;
        }
        if any_copied {
            self.changed("sessions");
        }
    }

    fn pages_to_copy(&self) -> Vec<PageCopy> {
        let lavish = self.lavish_pages();
        let rows = self.with_db(|connection| {
            let mut statement =
                connection.prepare("SELECT id, path, state = 'saved' FROM pages ORDER BY id")?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        });
        let Ok(rows) = rows else { return Vec::new() };
        let mut rows_by_path: HashMap<&str, Vec<&(i64, String, bool)>> = HashMap::new();
        for row in &rows {
            rows_by_path
                .entry(path_without_private(&row.1))
                .or_default()
                .push(row);
        }
        let mut copies = Vec::new();
        for page in lavish.iter() {
            let targets = match rows_by_path.get(path_without_private(&page.file)) {
                None => vec![CopyTarget::OutsidePage {
                    key: page.key.clone(),
                }],
                Some(rows) => rows
                    .iter()
                    .filter(|(_, _, saved)| !saved)
                    .map(|(id, path, _)| CopyTarget::BoardPage {
                        id: *id,
                        path: path.clone(),
                    })
                    .collect(),
            };
            copies.extend(targets.into_iter().map(|target| PageCopy {
                source: PathBuf::from(&page.file),
                target,
                private: self.is_in_private_folder(&page.file),
            }));
        }
        let (private, mut due): (Vec<_>, Vec<_>) =
            copies.into_iter().partition(|copy| copy.private);
        due.retain(|copy| matches!(self.due_time(copy), Ok(Some(_))));
        due.extend(private);
        due
    }

    fn copy_path(&self, target: &CopyTarget) -> PathBuf {
        match target {
            CopyTarget::BoardPage { id, .. } => self.board_copy(*id),
            CopyTarget::OutsidePage { key } => self.outside_copy(key),
        }
    }

    fn is_deleted(&self, key: &str, source_time: SystemTime) -> bool {
        matches!(
            regular_file_time(&self.deleted_mark(key)),
            Ok(Some(deleted_at)) if source_time <= deleted_at
        )
    }

    fn due_time(&self, copy: &PageCopy) -> std::io::Result<Option<SystemTime>> {
        let Some(time) = regular_file_time(&copy.source)? else {
            return Ok(None);
        };
        let up_to_date = matches!(
            regular_file_time(&self.copy_path(&copy.target)),
            Ok(Some(copied)) if copied == time
        );
        let failed_before = self
            .inner
            .lavish_memory
            .lock()
            .is_ok_and(|memory| memory.failed.get(&copy.source) == Some(&time));
        let deleted = match &copy.target {
            CopyTarget::OutsidePage { key } => self.is_deleted(key, time),
            CopyTarget::BoardPage { .. } => false,
        };
        Ok((!up_to_date && !failed_before && !deleted).then_some(time))
    }

    fn copy_page(&self, copy: &PageCopy) -> CopyResult {
        let time = match self.due_time(copy) {
            Ok(Some(time)) => time,
            Ok(None) => return CopyResult::NotDue,
            Err(_) => return CopyResult::Failed,
        };
        let dest = self.copy_path(&copy.target);
        let part = dest.with_extension("part.html");
        let exported = self
            .inner
            .deps
            .lavish
            .export(&copy.source, &part)
            .and_then(|()| Ok(set_file_time(&part, time)?));
        if exported.is_err() {
            let _ = fs::remove_file(&part);
            if let Ok(mut memory) = self.inner.lavish_memory.lock() {
                memory.failed.insert(copy.source.clone(), time);
            }
            return CopyResult::Failed;
        }
        let changed_meanwhile =
            matches!(regular_file_time(&copy.source), Ok(Some(now)) if now != time);
        let published =
            !changed_meanwhile && self.publish_copy(&copy.target, &part, &dest, time).is_ok();
        if !published {
            let _ = fs::remove_file(&part);
        }
        CopyResult::Copied
    }

    fn publish_copy(
        &self,
        target: &CopyTarget,
        part: &Path,
        dest: &Path,
        time: SystemTime,
    ) -> Outcome<()> {
        self.with_db(|connection| {
            let still_wanted = match target {
                CopyTarget::BoardPage { id, path } => connection.query_row(
                    "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?1 AND path = ?2 AND state != 'saved')",
                    params![id, path],
                    |row| row.get(0),
                )?,
                CopyTarget::OutsidePage { key } => !self.is_deleted(key, time),
            };
            if !still_wanted {
                return Err(Fail::NotFound);
            }
            fs::rename(part, dest).map_err(|error| Fail::Internal(error.into()))
        })
    }

    pub(crate) fn forget_page_copies(&self, pages: &[(i64, String)], lavish: &[LavishPage]) {
        for (id, _) in pages {
            let _ = fs::remove_file(self.board_copy(*id));
        }
        let paths: HashSet<&str> = pages
            .iter()
            .map(|(_, path)| path_without_private(path))
            .collect();
        for page in lavish
            .iter()
            .filter(|page| paths.contains(path_without_private(&page.file)))
        {
            let _ = fs::remove_file(self.outside_copy(&page.key));
            if let Err(error) = self.mark_deleted(&page.key) {
                eprintln!("tb: marking page {} as deleted failed: {error}", page.key);
            }
        }
    }

    fn mark_deleted(&self, key: &str) -> std::io::Result<()> {
        let mark = self.deleted_mark(key);
        if let Some(folder) = mark.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::File::create(mark)?.set_modified(SystemTime::now())
    }

    fn page_title(&self, path: &str, copy: &Path) -> String {
        let source = Path::new(path);
        let files = if copy.starts_with(self.pages_folder().join("lavish"))
            || self.is_in_private_folder(path)
        {
            vec![copy]
        } else {
            vec![source, copy]
        };
        let title = files.into_iter().find_map(|file| read_title(file).ok()?);
        title.unwrap_or_else(|| {
            first_title_letters(path.rsplit_once('/').map_or(path, |(_, name)| name))
        })
    }

    pub fn page_list(&self) -> Outcome<Value> {
        let lavish = self.lavish_pages();
        let (board, folders) =
            self.with_db(|connection| Ok((board_pages(connection)?, known_folders(connection)?)))?;
        let answer_urls: HashMap<&str, &String> = lavish
            .iter()
            .filter_map(|page| Some((path_without_private(&page.file), page.answer_url.as_ref()?)))
            .collect();
        let mut listed_paths = HashSet::new();
        let mut waiting_sessions = HashSet::new();
        let mut list = Vec::new();
        for page in &board {
            let waiting = page.session_waits_on_page && waiting_sessions.insert(page.session_id);
            let file = path_without_private(&page.path);
            if !listed_paths.insert(file) {
                continue;
            }
            let copy = page
                .saved_path
                .as_ref()
                .map_or_else(|| self.board_copy(page.id), PathBuf::from);
            list.push(json!({
                "id": format!("p{}", page.id),
                "title": self.page_title(&page.path, &copy),
                "kind": if page.verdict { "verdict" } else { "plan" },
                "state": if page.saved_path.is_some() { "saved" } else { "live" },
                "waiting": waiting,
                "at": page.touched_at,
                "group": page.group,
                "session_id": page.session_id,
                "session_title": page.session_title,
                "url": format!("/api/pages/{}", page.id),
                "answer_url": answer_urls.get(file),
            }));
        }
        for page in lavish.iter() {
            if listed_paths.contains(path_without_private(&page.file)) {
                continue;
            }
            let copy = self.outside_copy(&page.key);
            let Ok(Some(time)) = regular_file_time(&copy) else {
                continue;
            };
            let at = time
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs() as i64);
            list.push(json!({
                "id": format!("l{}", page.key),
                "title": self.page_title(&page.file, &copy),
                "kind": "page",
                "state": "saved",
                "waiting": false,
                "at": at,
                "group": group_of_path(&page.file, &folders),
                "session_id": null,
                "session_title": null,
                "url": format!("/api/lavish/{}", page.key),
                "answer_url": page.answer_url,
            }));
        }
        list.sort_by_key(|page| std::cmp::Reverse(page["at"].as_i64()));
        Ok(json!(list))
    }

    pub fn page_files(&self, id: i64) -> Outcome<Vec<PathBuf>> {
        let (path, saved) = self.with_db(|connection| {
            connection
                .query_row(
                    "SELECT path, CASE WHEN state = 'saved' THEN saved_path END FROM pages WHERE id = ?1",
                    params![id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()?
                .ok_or(Fail::NotFound)
        })?;
        Ok(match saved {
            Some(saved) => vec![PathBuf::from(saved)],
            None if self.is_in_private_folder(&path) => {
                vec![self.board_copy(id), PathBuf::from(path)]
            }
            None => vec![PathBuf::from(path), self.board_copy(id)],
        })
    }

    pub fn outside_page_file(&self, key: &str) -> Outcome<PathBuf> {
        if !is_lavish_key(key) {
            return Err(Fail::NotFound);
        }
        Ok(self.outside_copy(key))
    }

    pub fn page_open_url(&self, id: i64) -> Outcome<String> {
        let path: String = self.with_db(|connection| {
            connection
                .query_row("SELECT path FROM pages WHERE id = ?1", params![id], |row| {
                    row.get(0)
                })
                .optional()?
                .ok_or(Fail::NotFound)
        })?;
        let file = path_without_private(&path);
        Ok(self
            .lavish_pages()
            .iter()
            .filter(|page| path_without_private(&page.file) == file)
            .find_map(|page| page.answer_url.clone())
            .unwrap_or_else(|| format!("/api/pages/{id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::{KnownFolder, group_of_path, is_lavish_url, title_in};

    #[test]
    fn only_a_lavish_link_on_this_computer_is_trusted() {
        let key = "a7c07bc3b984529c";
        assert!(is_lavish_url(&format!(
            "http://127.0.0.1:4387/session/{key}"
        )));
        for url in [
            format!("https://127.0.0.1:4387/session/{key}"),
            format!("http://127.0.0.1:/session/{key}"),
            format!("http://127.0.0.1:438700/session/{key}"),
            format!("http://127.0.0.1:43a7/session/{key}"),
            format!("http://127.0.0.1:4387/session/{key}/../x"),
            format!("http://127.0.0.1:4387/session/{key}?next=x"),
            "http://127.0.0.1:4387/session/A7C07BC3B984529C".to_string(),
        ] {
            assert!(!is_lavish_url(&url), "{url}");
        }
    }

    #[test]
    fn a_title_is_decoded_once_on_one_line_and_cut() {
        assert_eq!(
            title_in("<TITLE lang=en>A &lt;b&gt;\n  &amp;lt; &#39;x&#x27; &bad; &</TITLE>")
                .as_deref(),
            Some("A <b> &lt; 'x' &bad; &")
        );
        assert_eq!(title_in("<title> </title>"), None);
        assert_eq!(title_in("<title>never closed"), None);
        let long = title_in(&format!("<title>{}</title>", "é".repeat(300))).unwrap();
        assert_eq!(long.chars().count(), 160);
    }

    #[test]
    fn an_outside_page_belongs_to_the_folder_that_holds_it() {
        let folders =
            [("/w/shop", "shop"), ("/w/shop/api", "api"), ("/h", "home")].map(|(path, group)| {
                KnownFolder {
                    path: path.to_string(),
                    group: group.to_string(),
                }
            });
        for (path, group) in [
            ("/w/shop/a.html", "shop"),
            ("/w/shop/api/a.html", "api"),
            ("/w/shopping/a.html", "Other"),
            ("/h/.herdr/worktrees/shop/tb-1/a.html", "shop"),
            ("/h/.herdr/worktrees/unknown/tb-1/a.html", "home"),
        ] {
            assert_eq!(group_of_path(path, &folders), group, "{path}");
        }
    }
}
