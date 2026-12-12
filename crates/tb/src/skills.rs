use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};

const MOST_SKILLS_PER_FOLDER: usize = 500;
const FRONT_MATTER_BYTES: u64 = 16 * 1024;

struct Skill {
    name: String,
    description: String,
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let mut text = String::new();
        let mut chars = value[1..value.len() - 1].chars();
        while let Some(letter) = chars.next() {
            match letter {
                '\\' => match chars.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(other) => text.push(other),
                    None => {}
                },
                other => text.push(other),
            }
        }
        return text;
    }
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    value.to_string()
}

fn read_field(lines: &[&str], key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    let start = lines.iter().position(|line| line.starts_with(&prefix))?;
    let value = lines[start][prefix.len()..].trim();
    if value.starts_with('>') || value.starts_with('|') {
        let block: Vec<&str> = lines[start + 1..]
            .iter()
            .take_while(|line| line.is_empty() || line.starts_with(' ') || line.starts_with('\t'))
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect();
        return Some(block.join(" "));
    }
    Some(unquote(value))
}

fn read_front_matter(file: &Path) -> Option<String> {
    if !std::fs::metadata(file).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(FRONT_MATTER_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let body = text.strip_prefix("---")?;
    let end = body.find("\n---")?;
    Some(body[..end].to_string())
}

fn read_skill(folder: &Path) -> Option<Skill> {
    let folder_name = folder.file_name()?.to_str()?.to_string();
    let front_matter = read_front_matter(&folder.join("SKILL.md"))?;
    let lines: Vec<&str> = front_matter.lines().collect();
    let name = read_field(&lines, "name")
        .filter(|name| !name.is_empty())
        .unwrap_or(folder_name);
    let description = read_field(&lines, "description").unwrap_or_default();
    Some(Skill { name, description })
}

fn read_skills_folder(root: &Path) -> Vec<Skill> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .take(MOST_SKILLS_PER_FOLDER)
        .filter_map(|entry| read_skill(&entry.path()))
        .collect()
}

impl App {
    pub fn skills(&self, repo: Option<&str>) -> Outcome<Value> {
        let repo = repo.map(str::trim).filter(|repo| !repo.is_empty());
        if let Some(repo) = repo
            && !repo.starts_with('/')
        {
            return Err(Fail::Bad("repo must be an absolute path".into()));
        }
        let mut found: BTreeMap<String, (String, &str)> = BTreeMap::new();
        for skill in read_skills_folder(&self.inner.config.user_skills_dir) {
            found.insert(skill.name, (skill.description, "user"));
        }
        if let Some(repo) = repo {
            for skill in read_skills_folder(&Path::new(repo).join(".claude").join("skills")) {
                found.insert(skill.name, (skill.description, "repo"));
            }
        }
        Ok(Value::Array(
            found
                .into_iter()
                .map(|(name, (description, source))| {
                    json!({"name": name, "description": description, "source": source})
                })
                .collect(),
        ))
    }
}
