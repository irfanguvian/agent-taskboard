use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use axum::http::{HeaderName, HeaderValue, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::percent_decode_str;
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::pages::{regular_file_time, seconds_of};
use crate::results::message_of;
use crate::stale::{escaped, talks_of};

const PAGE_KINDS: [&str; 2] = ["md", "pdf"];
const APP_KINDS: [&str; 3] = ["csv", "docx", "xlsx"];
const PICTURE_KINDS: [(&str, &str); 6] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
];
const MOST_NAMES: usize = 300;
const MOST_FILES: usize = 100;
const MOST_PICTURE_BYTES: u64 = 40 * 1024 * 1024;
const MOST_TEXT_BYTES: u64 = 10 * 1024 * 1024;
const MOST_PDF_BYTES: u64 = 100 * 1024 * 1024;
const HEADING_BYTES: u64 = 64 * 1024;
const MOST_TITLE_LETTERS: usize = 160;
const WORKTREES: &str = ".herdr/worktrees";
const AROUND_A_NAME: &str = "()[]<>\"'`*|“”‘’";
const PAGE_POLICY: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:";
const PDF_POLICY: &str = "frame-ancestors 'none'";
const PAGE_STYLE: &str = ":root{color-scheme:light dark}body{max-width:80ch;margin:32px auto;padding:0 20px;font:15px/1.6 system-ui,sans-serif;color:#151515;background:#fff;overflow-wrap:anywhere}h1{font-size:24px;line-height:1.3}h2{margin-top:32px;font-size:18px}h3{font-size:15px}img{max-width:100%}pre,code{font:12px/1.5 ui-monospace,Menlo,monospace;background:#f3f3f2}code{padding:1px 4px;border-radius:4px}pre{padding:12px;border-radius:8px;overflow:auto}pre code{padding:0}table{display:block;overflow:auto;border-collapse:collapse}th,td{padding:6px 10px;border:1px solid #d2d2cf;text-align:left;vertical-align:top}blockquote{margin-left:0;padding-left:12px;border-left:3px solid #d2d2cf}@media (prefers-color-scheme:dark){body{color:#ededec;background:#131313}pre,code{background:#1c1c1c}th,td,blockquote{border-color:#3b3b3b}}";

pub(crate) struct ShownFile {
    pub(crate) headers: [(HeaderName, HeaderValue); 3],
    pub(crate) bytes: Vec<u8>,
}

struct FoundFile {
    path: PathBuf,
    changed_at: SystemTime,
}

fn kind_of(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    let mut kinds = PAGE_KINDS.into_iter().chain(APP_KINDS);
    kinds.find(|kind| *kind == ending)
}

fn cuts_after_kind(text: &str) -> Vec<&str> {
    let lower = text.to_ascii_lowercase();
    let ends = PAGE_KINDS.iter().chain(&APP_KINDS).flat_map(|kind| {
        let ending = format!(".{kind}");
        let found = lower
            .match_indices(&ending)
            .map(|(at, _)| at + ending.len());
        found.collect::<Vec<_>>()
    });
    let is_end = |end: &usize| !lower[*end..].starts_with(char::is_alphanumeric);
    ends.filter(is_end).map(|end| &text[..end]).collect()
}

fn cut_after_kind(text: &str) -> Option<&str> {
    cuts_after_kind(text)
        .into_iter()
        .max_by_key(|cut| cut.len())
}

fn full_paths_in(line: &str) -> Vec<&str> {
    let starts = line.char_indices().filter(|(at, _)| {
        let before = line[..*at].chars().next_back();
        let is_start = line[*at..].starts_with('/') || line[*at..].starts_with("~/");
        is_start && before.is_none_or(|sign| sign.is_whitespace() || AROUND_A_NAME.contains(sign))
    });
    let mut edges: Vec<usize> = starts.map(|(at, _)| at).collect();
    edges.push(line.len());
    let parts = edges.windows(2).map(|edge| &line[edge[0]..edge[1]]);
    parts.flat_map(cuts_after_kind).collect()
}

fn decoded(address: &str) -> Option<String> {
    if !address.contains('%') {
        return None;
    }
    let text = percent_decode_str(address).decode_utf8().ok()?;
    Some(text.into_owned())
}

fn text_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

fn first_heading(text: &str) -> Option<String> {
    let parts = Parser::new_ext(text, text_options());
    let words = parts
        .skip_while(|part| !matches!(part, Event::Start(Tag::Heading { .. })))
        .take_while(|part| !matches!(part, Event::End(TagEnd::Heading(_))))
        .filter_map(|part| match part {
            Event::Text(words) | Event::Code(words) => Some(words),
            _ => None,
        });
    let heading: String = words
        .flat_map(|words| words.chars().collect::<Vec<_>>())
        .collect();
    let title: String = heading.trim().chars().take(MOST_TITLE_LETTERS).collect();
    (!title.is_empty()).then_some(title)
}

fn names_in(message: &str) -> Vec<&str> {
    let mut names: Vec<&str> = message
        .lines()
        .flat_map(|line| {
            let marked = line
                .split('`')
                .skip(1)
                .step_by(2)
                .filter_map(cut_after_kind);
            let is_gap = |sign: char| sign.is_whitespace() || AROUND_A_NAME.contains(sign);
            let words = line.split(is_gap).filter_map(cut_after_kind);
            marked.chain(full_paths_in(line)).chain(words)
        })
        .take(MOST_NAMES)
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn title_of(path: &Path, name: &str) -> String {
    let heading = || {
        let mut bytes = Vec::new();
        let file = fs::File::open(path).ok()?;
        file.take(HEADING_BYTES).read_to_end(&mut bytes).ok()?;
        first_heading(&String::from_utf8_lossy(&bytes))
    };
    let shown = if kind_of(path) == Some("md") {
        heading()
    } else {
        None
    };
    shown.unwrap_or_else(|| name.to_string())
}

fn folder_of(path: &Path, home: &Path) -> String {
    let folder = path.parent().unwrap_or(path);
    let folder = folder.strip_prefix(home).unwrap_or(folder);
    let mut parts: Vec<_> = folder
        .components()
        .rev()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .take(2)
        .collect();
    parts.reverse();
    parts.join("/")
}

fn header_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let is_plain = |sign: char| sign == ' ' || (sign.is_ascii_graphic() && !"\"\\".contains(sign));
    name.chars()
        .map(|sign| if is_plain(sign) { sign } else { '_' })
        .collect()
}

pub(crate) fn forget_files_of_closed_talks(connection: &Connection) -> Outcome<()> {
    connection.execute(
        "DELETE FROM files WHERE claude_id NOT IN (SELECT claude_id FROM claude_ids UNION SELECT claude_id FROM own_sessions)",
        [],
    )?;
    Ok(())
}

impl App {
    fn file_on_disk(&self, path: &Path) -> Option<FoundFile> {
        let changed_at = regular_file_time(path).ok()??;
        let path = path.canonicalize().ok()?;
        let home = self.real_home();
        let inside = path.strip_prefix(&home).unwrap_or(&path);
        let board = self.inner.config.data_dir.canonicalize().ok();
        let inside = inside
            .strip_prefix(WORKTREES)
            .ok()
            .or_else(|| {
                path.strip_prefix(board?)
                    .ok()
                    .filter(|_| path.starts_with(&home))
            })
            .unwrap_or(inside);
        let is_hidden = inside
            .components()
            .any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
        (!is_hidden).then_some(FoundFile { path, changed_at })
    }

    fn real_home(&self) -> PathBuf {
        let home = &self.inner.config.home_dir;
        home.canonicalize().unwrap_or_else(|_| home.clone())
    }

    fn named_file(&self, name: &str, cwd: &Path, began_at: SystemTime) -> Option<FoundFile> {
        let home = &self.inner.config.home_dir;
        let fresh_file = |path: &Path| {
            let found = self.file_on_disk(path);
            found.filter(|file| file.changed_at >= began_at)
        };
        if let Some(inside) = name.strip_prefix("~/") {
            return fresh_file(&home.join(inside));
        }
        if name.starts_with('/') {
            return fresh_file(Path::new(name));
        }
        let above = cwd.ancestors().skip(1);
        let above = above.take_while(|folder| folder.starts_with(home) && folder != home);
        std::iter::once(cwd)
            .chain(above)
            .find_map(|folder| fresh_file(&folder.join(name)))
    }

    fn files_told_by(&self, event: &Value) -> Vec<FoundFile> {
        match event["hook_event_name"].as_str() {
            Some("Stop") => {
                let transcript = event["transcript_path"].as_str().unwrap_or_default();
                let Ok(began_at) = fs::metadata(transcript).and_then(|found| found.created())
                else {
                    return Vec::new();
                };
                let cwd = Path::new(event["cwd"].as_str().unwrap_or("/"));
                names_in(message_of(event))
                    .into_iter()
                    .filter_map(|name| {
                        let found = self.named_file(name, cwd, began_at);
                        found.or_else(|| self.named_file(&decoded(name)?, cwd, began_at))
                    })
                    .collect()
            }
            Some("PostToolUse") if event["tool_name"] == "Write" => {
                let path = event["tool_input"]["file_path"].as_str();
                let file = path.and_then(|path| self.file_on_disk(Path::new(path)));
                file.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn note_files(&self, event: &Value) {
        let talk = event["session_id"].as_str().unwrap_or_default();
        if talk.is_empty() {
            return;
        }
        let mut files = self.files_told_by(event);
        files.retain(|file| kind_of(&file.path).is_some());
        if files.is_empty() {
            return;
        }
        let saved = self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let mut added = 0;
            for file in &files {
                added += transaction.execute(
                    "INSERT OR IGNORE INTO files (claude_id, path) VALUES (?1, ?2)",
                    params![talk, file.path.to_string_lossy()],
                )?;
            }
            transaction.commit()?;
            Ok(added)
        });
        match saved {
            Ok(0) => {}
            Ok(_) => self.changed("files"),
            Err(error) => eprintln!("tb: saving the files of an agent failed: {}", error.text()),
        }
    }

    pub(crate) fn files_of(&self, session: Option<i64>, pane: Option<&str>) -> Outcome<Value> {
        let rows = self.with_db(|connection| {
            let talks = json!(talks_of(connection, session, pane)?).to_string();
            let mut statement = connection.prepare(
                "SELECT MAX(id), path FROM files WHERE claude_id IN (SELECT value FROM json_each(?1)) GROUP BY path",
            )?;
            let rows = statement
                .query_map(params![talks], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        let mut found: Vec<(i64, FoundFile)> = rows
            .into_iter()
            .filter_map(|(id, path)| Some((id, self.same_file(&path)?)))
            .collect();
        found.sort_by_key(|(id, file)| std::cmp::Reverse((file.changed_at, *id)));
        found.truncate(MOST_FILES);
        let home = self.real_home();
        let files = found.iter().map(|(id, file)| {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            json!({
                "id": id,
                "kind": kind_of(&file.path),
                "title": title_of(&file.path, &name),
                "folder": folder_of(&file.path, &home),
                "path": file.path,
                "at": seconds_of(file.changed_at),
            })
        });
        Ok(files.collect())
    }

    fn same_file(&self, path: &str) -> Option<FoundFile> {
        let found = self.file_on_disk(Path::new(path));
        found.filter(|file| file.path == Path::new(path))
    }

    fn listed_file(&self, id: i64, kinds: &[&str]) -> Outcome<PathBuf> {
        let path: Option<String> = self.with_db(|connection| {
            let row = connection.query_row(
                "SELECT path FROM files WHERE id = ?1 AND claude_id IN (SELECT claude_id FROM claude_ids UNION SELECT claude_id FROM own_sessions)",
                params![id],
                |row| row.get(0),
            );
            Ok(row.optional()?)
        })?;
        path.and_then(|path| self.same_file(&path))
            .map(|file| file.path)
            .filter(|path| kind_of(path).is_some_and(|kind| kinds.contains(&kind)))
            .ok_or(Fail::NotFound)
    }

    pub(crate) fn shown_file(&self, id: i64) -> Outcome<ShownFile> {
        let path = self.listed_file(id, &PAGE_KINDS)?;
        let is_pdf = kind_of(&path) == Some("pdf");
        let most_bytes = if is_pdf {
            MOST_PDF_BYTES
        } else {
            MOST_TEXT_BYTES
        };
        let size = fs::metadata(&path).map_err(|error| Fail::Internal(error.into()))?;
        if size.len() > most_bytes {
            let shown_path = path.display();
            return Err(Fail::Bad(format!("Too big to show here: {shown_path}")));
        }
        let bytes = fs::read(&path).map_err(|error| Fail::Internal(error.into()))?;
        let (content_type, policy, bytes) = if is_pdf {
            ("application/pdf", PDF_POLICY, bytes)
        } else {
            let page = self.page_of_text(&path, &String::from_utf8_lossy(&bytes));
            ("text/html; charset=utf-8", PAGE_POLICY, page.into_bytes())
        };
        let name = format!("inline; filename=\"{}\"", header_name(&path));
        let name = HeaderValue::from_str(&name).map_err(|error| Fail::Internal(error.into()))?;
        Ok(ShownFile {
            headers: [
                (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(policy),
                ),
                (header::CONTENT_DISPOSITION, name),
            ],
            bytes,
        })
    }

    fn picture_data(&self, folder: &Path, address: &str, bytes_left: &mut u64) -> Option<String> {
        let named = self.file_on_disk(&folder.join(address));
        let file = named.or_else(|| self.file_on_disk(&folder.join(decoded(address)?)))?;
        let ending = file.path.extension()?.to_str()?.to_ascii_lowercase();
        let (_, content_type) = PICTURE_KINDS.iter().find(|(kind, _)| *kind == ending)?;
        *bytes_left = bytes_left.checked_sub(fs::metadata(&file.path).ok()?.len())?;
        let data = STANDARD.encode(fs::read(&file.path).ok()?);
        Some(format!("data:{content_type};base64,{data}"))
    }

    fn page_of_text(&self, path: &Path, text: &str) -> String {
        let folder = path.parent().unwrap_or(path);
        let mut bytes_left = MOST_PICTURE_BYTES;
        let parts = Parser::new_ext(text, text_options()).map(|part| match part {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Image {
                link_type,
                dest_url: self
                    .picture_data(folder, &dest_url, &mut bytes_left)
                    .map_or(dest_url, CowStr::from),
                title,
                id,
            }),
            part => part,
        });
        let mut body = String::new();
        html::push_html(&mut body, parts);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let title = escaped(&title_of(path, &name));
        format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title><style>{PAGE_STYLE}</style></head><body>{body}</body></html>"
        )
    }

    pub(crate) fn open_file(&self, id: i64) -> Outcome<Value> {
        let path = self.listed_file(id, &APP_KINDS)?;
        let status = Command::new(&self.inner.config.opener)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|status| status.success()) {
            return Ok(json!({"ok": true}));
        }
        Err(Fail::Bad("No app opened this file".into()))
    }
}
