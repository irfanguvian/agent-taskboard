use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, Outcome};
use crate::history::one_line;
use crate::stale::PageId;

const MOST_FOUND: usize = 20;
const MOST_LETTERS: usize = 160;
const LETTERS_BEFORE: usize = 40;
const PAGES_SQL: &str = "SELECT id, title, group_name, at, text || char(10) || COALESCE((SELECT group_concat(value, char(10)) FROM json_each(page_records.answers)), '') AS words, scripts AS code FROM page_records WHERE text != '' AND NOT (id LIKE 'l%' AND EXISTS (SELECT 1 FROM page_records AS board WHERE board.path = page_records.path AND board.id LIKE 'p%'))";
const AGENTS_SQL: &str = "SELECT sessions.id AS id, title, groups.name AS group_name, MAX(created_at, COALESCE(started_at, 0), COALESCE(active_at, 0), COALESCE(ended_at, 0)) AS at, prompt || char(10) || COALESCE(json_extract(result, '$.word') || '. ', '') || COALESCE(json_extract(result, '$.text'), '') || char(10) || COALESCE(json_extract(result, '$.needs'), '') AS words, '' AS code FROM sessions JOIN groups ON groups.id = group_id WHERE first_mate = 0";

struct Hit {
    id: String,
    title: String,
    group: String,
    at: i64,
    words: String,
    is_in_words: bool,
}

fn hits(connection: &Connection, known: &str, searched: &[String]) -> Outcome<Vec<Hit>> {
    let mut statement = connection.prepare(&format!(
        "WITH known AS ({known}) SELECT CAST(id AS TEXT), title, group_name, at, words || char(10) || code,
           NOT EXISTS (SELECT 1 FROM json_each(?1) AS searched WHERE instr(lower(title || char(10) || words), searched.value) = 0) AS is_in_words
         FROM known
         WHERE NOT EXISTS (SELECT 1 FROM json_each(?1) AS searched WHERE instr(lower(title || char(10) || words || char(10) || code), searched.value) = 0)
         ORDER BY is_in_words DESC, at DESC, known.id DESC LIMIT ?2"
    ))?;
    let hits = statement
        .query_map(
            params![json!(searched).to_string(), MOST_FOUND as i64],
            |row| {
                Ok(Hit {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    group: row.get(2)?,
                    at: row.get(3)?,
                    words: row.get(4)?,
                    is_in_words: row.get(5)?,
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    Ok(hits)
}

fn words_around(words: &str, searched: &[String]) -> String {
    let line = one_line(words);
    let small = line.to_ascii_lowercase();
    let place = searched
        .iter()
        .filter_map(|word| small.find(word))
        .min()
        .unwrap_or(0);
    let before = &line[..place];
    let last_start = line.chars().count().saturating_sub(MOST_LETTERS);
    let skipped = (before.chars().count())
        .saturating_sub(LETTERS_BEFORE)
        .min(last_start);
    let cut = (before.char_indices().nth(skipped)).map_or(place, |(at, _)| at);
    let start = match before[cut..].find(' ') {
        Some(space) if skipped > 0 => cut + space + 1,
        _ => cut,
    };
    line[start..].chars().take(MOST_LETTERS).collect()
}

fn hit_json(hit: &Hit, searched: &[String]) -> Value {
    let page = PageId::parse(&hit.id);
    json!({
        "kind": if page.is_some() { "page" } else { "agent" },
        "id": hit.id,
        "title": hit.title,
        "group": hit.group,
        "at": hit.at,
        "text": words_around(&hit.words, searched),
        "url": page.map(|page| page.url()),
    })
}

impl App {
    pub fn find(&self, text: &str) -> Outcome<Value> {
        let searched: Vec<String> = text
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        if searched.is_empty() {
            return Err(Fail::Bad("say at least one word".into()));
        }
        let mut found = self.with_db(|connection| {
            let mut found = hits(connection, PAGES_SQL, &searched)?;
            found.extend(hits(connection, AGENTS_SQL, &searched)?);
            Ok(found)
        })?;
        found.sort_by_key(|hit| std::cmp::Reverse((hit.is_in_words, hit.at)));
        found.truncate(MOST_FOUND);
        found.sort_by_key(|hit| std::cmp::Reverse(hit.at));
        Ok(json!(
            found
                .iter()
                .map(|hit| hit_json(hit, &searched))
                .collect::<Vec<_>>()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::words_around;

    #[test]
    fn q1_the_words_around_a_hit_start_with_a_whole_word() {
        let rest = "is printed on every box before noon. ".repeat(6);
        let text = format!(
            "Verdict: PASS. All parcels of this week are packed and on their way, and the yellow label {rest}"
        );
        let shown = words_around(&text, &["yellow".to_string()]);
        assert!(
            shown.starts_with("are packed and on their way, and the yellow label is printed"),
            "{shown}"
        );
        let one_long_word = format!("{}yellow {rest}", "box-".repeat(20));
        assert!(words_around(&one_long_word, &["yellow".to_string()]).contains("yellow"));
        assert!(words_around(&text, &["verdict:".to_string()]).starts_with("Verdict: PASS."));
    }
}
