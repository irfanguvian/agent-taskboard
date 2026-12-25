use std::collections::HashSet;
use std::path::{Path, PathBuf};

const RULE_FILES: [&str; 3] = ["CLAUDE.md", "CLAUDE.local.md", "AGENTS.md"];
const RULE_FOLDERS: [&str; 3] = ["rules", "commands", "output-styles"];
const LEFT_OUT: [&str; 11] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "venv",
    "out",
    "coverage",
    "tmp",
    "Pods",
    "__pycache__",
];
const DEEPEST_FOLDER: usize = 4;
const DEEPEST_RULE: usize = 3;
const MOST_FOLDERS: usize = 3000;
const FEW_FILES: usize = 4;

#[derive(Default)]
struct Found {
    folders: usize,
    bytes: u64,
    files: usize,
    repos: HashSet<PathBuf>,
    skills: usize,
    helpers: usize,
}

impl Found {
    fn add_file(&mut self, file: &Path, repo: &Path) {
        let size = std::fs::symlink_metadata(file)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|file| file.len());
        if let Some(size) = size {
            self.bytes += size;
            self.files += 1;
            self.repos.insert(repo.to_path_buf());
        }
    }

    fn add_rule_folder(&mut self, folder: &Path, repo: &Path, depth: usize) {
        for (path, is_folder) in inside(folder) {
            if is_folder && depth < DEEPEST_RULE {
                self.add_rule_folder(&path, repo, depth + 1);
            } else if is_markdown(&path) {
                self.add_file(&path, repo);
            }
        }
    }

    fn add_claude_folder(&mut self, folder: &Path, repo: &Path) {
        for name in RULE_FILES {
            self.add_file(&folder.join(name), repo);
        }
        for name in RULE_FOLDERS {
            self.add_rule_folder(&folder.join(name), repo, 0);
        }
        self.skills += count_skills(folder);
        self.helpers += count_helpers(folder);
    }

    fn walk(&mut self, folder: &Path, repo: &Path, depth: usize, is_other: &dyn Fn(&Path) -> bool) {
        self.folders += 1;
        if self.folders > MOST_FOLDERS {
            return;
        }
        let repo = if folder.join(".git").exists() {
            folder
        } else {
            repo
        };
        for name in RULE_FILES {
            self.add_file(&folder.join(name), repo);
        }
        self.add_claude_folder(&folder.join(".claude"), repo);
        if depth == DEEPEST_FOLDER {
            return;
        }
        for (path, is_folder) in inside(folder) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let is_left_out = name.starts_with('.') || LEFT_OUT.contains(&name.as_ref());
            if is_folder && !is_left_out && !is_other(&path) {
                self.walk(&path, repo, depth + 1, is_other);
            }
        }
    }
}

fn inside(folder: &Path) -> Vec<(PathBuf, bool)> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.file_type().ok()?.is_dir())))
        .collect()
}

fn is_markdown(file: &Path) -> bool {
    file.extension().is_some_and(|ending| ending == "md")
}

fn count_skills(folder: &Path) -> usize {
    inside(&folder.join("skills"))
        .iter()
        .filter(|(path, _)| path.join("SKILL.md").is_file())
        .count()
}

fn count_helpers(folder: &Path) -> usize {
    inside(&folder.join("agents"))
        .iter()
        .filter(|(path, _)| is_markdown(path))
        .count()
}

fn counted(count: usize, name: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {name}")),
        _ => Some(format!("{count} {name}s")),
    }
}

pub(crate) fn line_of_project(folder: &Path, is_other: &dyn Fn(&Path) -> bool) -> Option<String> {
    let mut found = Found::default();
    found.walk(folder, folder, 0, is_other);
    let size = (found.files > 0).then(|| {
        let kilobytes = ((found.bytes + 512) / 1024).max(1);
        match (found.repos.len(), found.files) {
            (repos, _) if repos > 1 => format!("{kilobytes} KB in {repos} repos"),
            (_, files) if files >= FEW_FILES => format!("{kilobytes} KB in {files} files"),
            _ => format!("{kilobytes} KB"),
        }
    });
    let mut parts: Vec<String> = [
        size,
        counted(found.skills, "skill"),
        counted(found.helpers, "helper"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let last = parts.pop()?;
    if parts.is_empty() {
        return Some(last);
    }
    Some(format!("{} and {last}", parts.join(", ")))
}

pub(crate) fn line_of_home(home: &Path) -> Option<String> {
    let folder = home.join(".claude");
    let parts: Vec<String> = [
        folder
            .join("CLAUDE.md")
            .is_file()
            .then(|| "Global rules".to_string()),
        counted(count_skills(&folder), "skill"),
        counted(count_helpers(&folder), "helper"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}
