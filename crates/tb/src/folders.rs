use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use rusqlite::params;
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};

const MOST_FOLDERS: usize = 20;
const LONGEST_QUERY: usize = 100;
const DEEPEST_LEVEL: usize = 4;
const SKIPPED_NAMES: [&str; 3] = ["node_modules", "Library", "Applications"];

fn is_searchable(name: &str) -> bool {
    !name.starts_with('.') && !SKIPPED_NAMES.contains(&name)
}

fn child_folders(parent: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut children: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            is_searchable(&name).then(|| (name, entry.path()))
        })
        .collect();
    children.sort();
    children
}

fn search_home(home: &Path, query: &str, known: &HashSet<String>, room: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut waiting = VecDeque::from([(home.to_path_buf(), 0)]);
    while let Some((folder, level)) = waiting.pop_front() {
        for (name, path) in child_folders(&folder) {
            let text = path.display().to_string();
            if name.to_lowercase().contains(query) && !known.contains(&text) {
                found.push(text);
                if found.len() >= room {
                    return found;
                }
            }
            if level + 1 < DEEPEST_LEVEL {
                waiting.push_back((path, level + 1));
            }
        }
    }
    found
}

impl App {
    fn known_folders(&self, query: &str) -> Outcome<Vec<String>> {
        self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT path FROM folders WHERE instr(lower(path), lower(?1)) > 0 AND substr(path, 1, length(?3)) != ?3 ORDER BY id LIMIT ?2",
            )?;
            let data_dir = self.inner.config.data_dir.display().to_string();
            let paths = statement
                .query_map(params![query, MOST_FOLDERS as i64, data_dir], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            Ok(paths)
        })
    }

    fn known_among(&self, paths: &[String]) -> Outcome<HashSet<String>> {
        self.with_db(|connection| {
            let mut statement = connection.prepare(
                "SELECT path FROM folders WHERE path IN (SELECT value FROM json_each(?1))",
            )?;
            let known = statement
                .query_map(params![json!(paths).to_string()], |row| row.get(0))?
                .collect::<Result<HashSet<String>, _>>()?;
            Ok(known)
        })
    }

    fn folders_starting_with(&self, text: &str) -> Outcome<Value> {
        let expanded = self.expand_home(text);
        let (parent, start) = expanded.rsplit_once('/').unwrap_or(("", ""));
        let parent = if parent.is_empty() { "/" } else { parent };
        let start = start.to_lowercase();
        let paths: Vec<String> = child_folders(Path::new(parent))
            .into_iter()
            .filter(|(name, _)| name.to_lowercase().starts_with(&start))
            .take(MOST_FOLDERS)
            .map(|(_, path)| path.display().to_string())
            .collect();
        let known = self.known_among(&paths)?;
        Ok(json!(
            paths
                .iter()
                .map(|path| json!({"path": path, "known": known.contains(path)}))
                .collect::<Vec<_>>()
        ))
    }

    pub fn search_known_folders(&self, query: &str) -> Outcome<Value> {
        let known = self.known_folders(query.trim())?;
        Ok(json!(
            known
                .iter()
                .map(|path| json!({"path": path, "known": true}))
                .collect::<Vec<_>>()
        ))
    }

    pub fn search_folders(&self, query: &str) -> Outcome<Value> {
        if query.chars().count() > LONGEST_QUERY {
            return Err(Fail::Bad(format!(
                "search is longer than {LONGEST_QUERY} letters"
            )));
        }
        let query = query.trim();
        if query.starts_with("~/") || query.starts_with('/') {
            return self.folders_starting_with(query);
        }
        let known = self.known_folders(query)?;
        let mut out: Vec<Value> = known
            .iter()
            .map(|path| json!({"path": path, "known": true}))
            .collect();
        if !query.is_empty() && known.len() < MOST_FOLDERS {
            let known_set: HashSet<String> = known.into_iter().collect();
            let found = search_home(
                &self.inner.config.home_dir,
                &query.to_lowercase(),
                &known_set,
                MOST_FOLDERS - out.len(),
            );
            out.extend(
                found
                    .into_iter()
                    .map(|path| json!({"path": path, "known": false})),
            );
        }
        Ok(json!(out))
    }
}
