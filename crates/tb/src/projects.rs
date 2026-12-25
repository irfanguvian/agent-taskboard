use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::core::{Fail, Outcome};
use crate::history::{self, FolderUse};
use crate::{App, Config, rules};

const MONTH_SECS: i64 = 31 * 86_400;
const KEEP_RULES_SECS: i64 = 60;
const TEMP_FOLDERS: [&str; 3] = ["/private", "/tmp", "/var"];
const HOME_NAME: &str = "This Mac";

pub(crate) type FileStamp = Option<(u64, Option<std::time::SystemTime>)>;

pub(crate) struct Project {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) line: String,
    pub(crate) match_words: String,
    pub(crate) last_used_at: i64,
    pub(crate) prompts: i64,
}

pub(crate) struct WorkHistory {
    pub(crate) projects: Vec<Project>,
    pub(crate) first_prompts: Vec<(i64, String)>,
}

struct Place {
    path: PathBuf,
    project_id: i64,
    takes_inside: bool,
}

pub(crate) struct Places<'a> {
    home: &'a Path,
    board: &'a Path,
    rows: Vec<Place>,
}

fn is_hidden_in(home: &Path, folder: &Path) -> bool {
    folder
        .strip_prefix(home)
        .ok()
        .and_then(|inside| inside.components().next())
        .is_some_and(|first| first.as_os_str().to_string_lossy().starts_with('.'))
}

fn repo_of_worktree(folder: &Path, worktrees: &Path) -> Option<PathBuf> {
    if !folder.starts_with(worktrees) {
        return None;
    }
    let text = folder
        .ancestors()
        .take_while(|step| *step != worktrees)
        .find_map(|step| std::fs::read_to_string(step.join(".git")).ok())?;
    let (repo, _) = text
        .strip_prefix("gitdir:")?
        .trim()
        .split_once("/.git/worktrees/")?;
    Some(PathBuf::from(repo)).filter(|repo| !repo.starts_with(worktrees))
}

impl<'a> Places<'a> {
    pub(crate) fn load(connection: &Connection, config: &'a Config) -> Outcome<Places<'a>> {
        let mut statement =
            connection.prepare("SELECT path, project_id, takes_inside FROM project_folders")?;
        let rows = statement
            .query_map([], |row| {
                Ok(Place {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    project_id: row.get(1)?,
                    takes_inside: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Places {
            home: &config.home_dir,
            board: &config.data_dir,
            rows,
        })
    }

    fn herdr_worktrees(&self) -> PathBuf {
        self.home.join(".herdr").join("worktrees")
    }

    pub(crate) fn project_of(&self, folder: &Path) -> Option<i64> {
        if folder.starts_with(self.board) {
            return None;
        }
        if let Some(repo) = repo_of_worktree(folder, &self.herdr_worktrees()) {
            return self.project_of(&repo);
        }
        if let Ok(inside) = folder.strip_prefix(self.herdr_worktrees()) {
            let repo = inside.components().next()?;
            return self
                .rows
                .iter()
                .find(|place| place.path.file_name() == Some(repo.as_os_str()))
                .map(|place| place.project_id);
        }
        let folder = if is_hidden_in(self.home, folder) {
            self.home
        } else {
            folder
        };
        self.rows
            .iter()
            .filter(|place| {
                place.path == folder || (place.takes_inside && folder.starts_with(&place.path))
            })
            .max_by_key(|place| place.path.components().count())
            .map(|place| place.project_id)
    }
}

fn name_parts(folder: &Path) -> Vec<String> {
    folder
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .split(['-', '_', ' '])
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn with_big_first_letter(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn free_name(connection: &Connection, name: String, folder: &Path) -> Outcome<String> {
    let is_taken: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE name = ?1 COLLATE NOCASE)",
        params![name],
        |row| row.get(0),
    )?;
    if !is_taken {
        return Ok(name);
    }
    let parent = folder.parent().unwrap_or(folder).display();
    Ok(format!("{name} ({parent})"))
}

impl App {
    fn project_root(&self, folder: &Path) -> Option<PathBuf> {
        let config = &self.inner.config;
        let home = config.home_dir.as_path();
        let is_left_out = !folder.is_absolute()
            || folder.starts_with(&config.data_dir)
            || folder.starts_with(home.join("Downloads"))
            || folder.starts_with(home.join(".herdr"))
            || TEMP_FOLDERS.iter().any(|temp| folder.starts_with(temp));
        if is_left_out {
            return None;
        }
        let root = if is_hidden_in(home, folder) {
            home
        } else {
            folder
                .ancestors()
                .take_while(|step| *step != home)
                .find(|step| step.join(".git").exists())
                .unwrap_or(folder)
        };
        (!config.check_repo_folders || root.is_dir()).then(|| root.to_path_buf())
    }

    fn add_project(&self, connection: &Connection, root: &Path) -> Outcome<Place> {
        let home = self.inner.config.home_dir.as_path();
        let parts = name_parts(root);
        let (name, match_words) = if root == home {
            (HOME_NAME.to_string(), "home".to_string())
        } else {
            let words: Vec<String> = parts
                .iter()
                .map(|part| with_big_first_letter(part))
                .collect();
            (words.join(" "), parts.join(" ").to_lowercase())
        };
        let takes_inside =
            root != home && (root.parent() != Some(home) || root.join(".git").exists());
        let folder = root.display().to_string();
        connection.execute(
            "INSERT INTO projects (name, folder, match_words) VALUES (?1, ?2, ?3)",
            params![free_name(connection, name, root)?, folder, match_words],
        )?;
        let project_id = connection.last_insert_rowid();
        connection.execute(
            "INSERT INTO project_folders (path, project_id, takes_inside) VALUES (?1, ?2, ?3)",
            params![folder, project_id, takes_inside],
        )?;
        Ok(Place {
            path: root.to_path_buf(),
            project_id,
            takes_inside,
        })
    }

    pub(crate) fn work_history(&self) -> Outcome<WorkHistory> {
        let since = self.now() - MONTH_SECS;
        let found = history::read_history(&self.inner.config.history_file, since);
        let mut used: Vec<(&Path, &FolderUse)> = found
            .folders
            .iter()
            .map(|(folder, uses)| (Path::new(folder.as_str()), uses))
            .collect();
        used.sort_by_key(|(folder, _)| folder.components().count());
        self.with_db(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let mut places = Places::load(&transaction, &self.inner.config)?;
            let mut uses: HashMap<i64, (i64, i64)> = HashMap::new();
            for (folder, folder_use) in used {
                let mut project = places.project_of(folder);
                if project.is_none()
                    && folder_use.prompts > 0
                    && let Some(root) = self.project_root(folder)
                {
                    let place = self.add_project(&transaction, &root)?;
                    project = Some(place.project_id);
                    places.rows.push(place);
                }
                if let Some(id) = project {
                    let (last_used_at, prompts) = uses.entry(id).or_default();
                    *last_used_at = folder_use.last_used_at.max(*last_used_at);
                    *prompts += folder_use.prompts;
                }
            }
            let first_prompts = found
                .first_prompts
                .iter()
                .filter_map(|prompt| {
                    let project = places.project_of(Path::new(&prompt.folder))?;
                    Some((project, prompt.text.clone()))
                })
                .collect();
            let mut projects = {
                let mut statement = transaction.prepare(
                    "SELECT id, name, folder, line, match_words, EXISTS (SELECT 1 FROM buttons WHERE project_id = projects.id) FROM projects",
                )?;
                let rows = statement.query_map([], |row| {
                    let id = row.get(0)?;
                    let (last_used_at, prompts) = uses.get(&id).copied().unwrap_or_default();
                    let project = Project {
                        id,
                        name: row.get(1)?,
                        folder: row.get(2)?,
                        line: row.get(3)?,
                        match_words: row.get(4)?,
                        last_used_at,
                        prompts,
                    };
                    Ok((project, row.get::<_, bool>(5)?))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .filter(|(project, has_button)| project.prompts > 0 || *has_button)
                    .map(|(project, _)| project)
                    .collect::<Vec<_>>()
            };
            projects.sort_by_key(|project| (-project.last_used_at, project.id));
            transaction.commit()?;
            Ok(WorkHistory {
                projects,
                first_prompts,
            })
        })
    }

    pub fn projects(&self) -> Outcome<Value> {
        let mut shown = Vec::new();
        for project in self.work_history()?.projects {
            shown.push(json!({
                "id": project.id,
                "name": project.name,
                "folder": project.folder,
                "last_used_at": (project.last_used_at > 0).then_some(project.last_used_at),
                "prompts_this_month": project.prompts,
                "rules": self.rules_line(project.id, Path::new(&project.folder))?,
            }));
        }
        Ok(json!(shown))
    }

    pub(crate) fn rules_line(&self, project_id: i64, folder: &Path) -> Outcome<Option<String>> {
        let now = self.now();
        let known = self.inner.rules_seen.lock().ok().and_then(|seen| {
            seen.get(&project_id)
                .filter(|(at, _)| (0..KEEP_RULES_SECS).contains(&(now - at)))
                .map(|(_, line)| line.clone())
        });
        if let Some(line) = known {
            return Ok(line);
        }
        let config = &self.inner.config;
        let line = if folder == config.home_dir {
            rules::line_of_home(folder)
        } else {
            let places = self.with_db(|connection| Places::load(connection, config))?;
            let is_other = |inside: &Path| {
                places
                    .project_of(inside)
                    .is_some_and(|owner| owner != project_id)
            };
            rules::line_of_project(folder, &is_other)
        };
        if let Ok(mut seen) = self.inner.rules_seen.lock() {
            seen.insert(project_id, (now, line.clone()));
        }
        Ok(line)
    }

    pub(crate) fn home_project(&self, connection: &Connection) -> Outcome<i64> {
        let home = self.inner.config.home_dir.as_path();
        let known = connection
            .query_row(
                "SELECT id FROM projects WHERE folder = ?1 ORDER BY id LIMIT 1",
                params![home.display().to_string()],
                |row| row.get(0),
            )
            .optional()?;
        match known {
            Some(id) => Ok(id),
            None => Ok(self.add_project(connection, home)?.project_id),
        }
    }

    pub(crate) fn project_folder(&self, connection: &Connection, id: i64) -> Outcome<String> {
        connection
            .query_row(
                "SELECT folder FROM projects WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| Fail::Bad("unknown project".into()))
    }

    pub(crate) fn projects_of_folders(&self, folders: &[&str]) -> Outcome<Vec<Option<i64>>> {
        self.with_db(|connection| {
            let places = Places::load(connection, &self.inner.config)?;
            Ok(folders
                .iter()
                .map(|folder| places.project_of(Path::new(folder)))
                .collect())
        })
    }

    pub(crate) fn tell_new_prompts(&self) {
        let stamp: FileStamp = std::fs::metadata(&self.inner.config.history_file)
            .ok()
            .map(|file| (file.len(), file.modified().ok()));
        let Ok(mut known) = self.inner.history_stamp.lock() else {
            return;
        };
        if known.is_some_and(|known| known != stamp) {
            self.changed("projects");
        }
        *known = Some(stamp);
    }
}
