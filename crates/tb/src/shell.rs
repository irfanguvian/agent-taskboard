use std::path::{Component, Path, PathBuf};

type Wrapper = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const DEEPEST: usize = 6;
const INNER_COMMAND: &str = "$()";
const SAFE_TARGETS: [&str; 4] = ["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty"];
const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "dash", "fish"];
const RESERVED: [&str; 10] = [
    "if", "then", "elif", "else", "while", "until", "do", "!", "{", "}",
];
const WRAPPERS: [Wrapper; 23] = [
    ("sudo", &[], &["-u", "-g", "-h", "-p", "-C"]),
    ("env", &[], &["-u", "-P", "-C"]),
    ("nice", &[], &["-n"]),
    ("timeout", &[], &["-s", "-k"]),
    (
        "xargs",
        &[],
        &["-I", "-J", "-L", "-n", "-P", "-R", "-S", "-s", "-E"],
    ),
    ("npx", &[], &["-p", "--package"]),
    ("bunx", &[], &["-p", "--package"]),
    ("caffeinate", &[], &["-t", "-w"]),
    ("exec", &[], &["-a"]),
    ("time", &[], &[]),
    ("nohup", &[], &[]),
    ("command", &[], &[]),
    ("jobq", &[], &[]),
    (
        "pnpm",
        &["dlx", "exec"],
        &["-C", "--dir", "-F", "--filter", "--package"],
    ),
    (
        "npm",
        &["exec", "x"],
        &["-p", "--package", "-w", "--workspace", "--prefix"],
    ),
    ("yarn", &["dlx", "exec"], &["-p", "--package", "--cwd"]),
    ("bun", &["x"], &["--cwd"]),
    (
        "uv",
        &["run"],
        &["-p", "--python", "--with", "--project", "--directory"],
    ),
    ("poetry", &["run"], &["-C", "--directory"]),
    ("pipenv", &["run"], &[]),
    ("bundle", &["exec"], &[]),
    (
        "doppler",
        &["run"],
        &["-p", "--project", "-c", "--config", "-t", "--token"],
    ),
    ("op", &["run"], &["--env-file", "--account"]),
];

#[derive(Default)]
pub(crate) struct Step {
    pub(crate) words: Vec<String>,
    pub(crate) written: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Script {
    pub(crate) steps: Vec<Step>,
    pub(crate) is_unclear: bool,
    texts: Vec<String>,
}

enum Target {
    Read,
    Write,
    Text,
}

struct TextBlock {
    end: String,
    is_plain: bool,
    has_tabs: bool,
}

#[derive(Default)]
struct OpenStep {
    step: Step,
    word: String,
    has_word: bool,
    target: Option<Target>,
    open_cases: usize,
}

struct Reader<'a> {
    letters: Vec<char>,
    place: usize,
    depth: usize,
    open: OpenStep,
    blocks: Vec<TextBlock>,
    script: &'a mut Script,
}

pub(crate) fn program_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

pub(crate) fn is_shell(word: &str) -> bool {
    SHELLS.contains(&program_name(word))
}

pub(crate) fn setting_in(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    is_name.then_some((name, value))
}

pub(crate) fn is_wrapper(word: &str) -> bool {
    WRAPPERS
        .iter()
        .any(|(name, ..)| *name == program_name(word))
}

pub(crate) fn without_flags<'a>(words: &'a [String], with_value: &[&str]) -> &'a [String] {
    let mut rest = words;
    while let Some((flag, after)) = rest.split_first() {
        if flag == "--" {
            return after;
        }
        if !flag.starts_with('-') || flag == "-" {
            break;
        }
        let has_value = with_value.contains(&flag.as_str());
        rest = &after[after.len().min(usize::from(has_value))..];
    }
    rest
}

fn inside_wrapper(words: &[String]) -> Option<&[String]> {
    let (first, after) = words.split_first()?;
    let (name, steps, with_value) = WRAPPERS
        .iter()
        .find(|(name, ..)| *name == program_name(first))?;
    let inside = without_flags(after, with_value);
    if *name == "timeout" {
        return Some(inside.get(1..).unwrap_or_default());
    }
    if steps.is_empty() {
        return Some(inside);
    }
    let (step, after) = inside.split_first()?;
    steps
        .contains(&step.as_str())
        .then(|| without_flags(after, with_value))
}

pub(crate) fn without_prefixes(words: &[String]) -> &[String] {
    let mut rest = words;
    while let Some((first, after)) = rest.split_first() {
        if setting_in(first).is_some() || RESERVED.contains(&first.as_str()) {
            rest = after;
            continue;
        }
        match inside_wrapper(rest) {
            Some(inside) => rest = inside,
            None => break,
        }
    }
    rest
}

pub(crate) fn text_for_shell(words: &[String]) -> Option<String> {
    let first = words.first()?;
    if first == "eval" {
        return Some(words[1..].join(" "));
    }
    if !is_shell(first) {
        return None;
    }
    let flag = words[1..]
        .iter()
        .position(|word| word.starts_with('-') && !word.starts_with("--") && word.ends_with('c'))?;
    words.get(flag + 2).cloned()
}

fn runs_typed_text(step: &Step) -> bool {
    let words = without_prefixes(&step.words);
    words.first().is_some_and(|word| is_shell(word))
        && (words[1..].iter().all(|word| word.starts_with('-'))
            || words[1..].iter().any(|word| word == "-s"))
        && text_for_shell(words).is_none()
}

pub(crate) fn read_script(line: &str) -> Script {
    let mut script = Script::default();
    read_into(line, 0, &mut script);
    if script.steps.iter().any(runs_typed_text) {
        for text in std::mem::take(&mut script.texts) {
            read_into(&text, 1, &mut script);
        }
    }
    script
}

fn read_into(text: &str, depth: usize, script: &mut Script) {
    Reader::new(text, depth, script).read_steps(None);
}

impl<'a> Reader<'a> {
    fn new(text: &str, depth: usize, script: &'a mut Script) -> Reader<'a> {
        Reader {
            letters: text.chars().collect(),
            place: 0,
            depth,
            open: OpenStep::default(),
            blocks: Vec::new(),
            script,
        }
    }

    fn letter(&self, ahead: usize) -> Option<char> {
        self.letters.get(self.place + ahead).copied()
    }

    fn rest(&self) -> &[char] {
        self.letters.get(self.place..).unwrap_or_default()
    }

    fn push(&mut self, text: &str) {
        self.open.word.push_str(text);
        self.open.has_word = true;
    }

    fn keep_letter(&mut self) {
        if let Some(letter) = self.letter(0) {
            self.open.word.push(letter);
            self.open.has_word = true;
        }
        self.place += 1;
    }

    fn end_word(&mut self) {
        if !std::mem::take(&mut self.open.has_word) {
            return;
        }
        let word = std::mem::take(&mut self.open.word);
        match self.open.target.take() {
            None => self.open.step.words.push(word),
            Some(Target::Write) if !SAFE_TARGETS.contains(&word.as_str()) => {
                self.open.step.written.push(word);
            }
            Some(Target::Text) => self.script.texts.push(word),
            Some(_) => {}
        }
    }

    fn end_step(&mut self) {
        self.end_word();
        self.open.target = None;
        let step = std::mem::take(&mut self.open.step);
        match without_prefixes(&step.words).first().map(String::as_str) {
            Some("case") => self.open.open_cases += 1,
            Some("esac") => self.open.open_cases = self.open.open_cases.saturating_sub(1),
            _ => {}
        }
        if !step.words.is_empty() || !step.written.is_empty() {
            self.script.steps.push(step);
        }
    }

    fn read_steps(&mut self, end: Option<char>) {
        if self.depth > DEEPEST {
            self.script.is_unclear = true;
            self.place = self.letters.len();
            return;
        }
        let outer = std::mem::take(&mut self.open);
        let mut open_groups = 0_usize;
        let mut is_ended = end.is_none();
        while let Some(letter) = self.letter(0) {
            match letter {
                '\\' => self.read_escape(),
                '\'' => self.read_plain_text(),
                '"' => self.read_text(Some('"')),
                '`' => self.read_old_inner_command(),
                '$' => self.read_dollar(false),
                '#' if !self.open.has_word => {
                    self.place += self.rest().iter().take_while(|next| **next != '\n').count();
                }
                '<' | '>' => self.read_redirect(),
                '&' if self.letter(1) == Some('>') => {
                    self.end_word();
                    self.place += 1;
                    self.read_redirect();
                }
                '(' => {
                    self.end_step();
                    self.place += 1;
                    open_groups += 1;
                }
                ')' => {
                    self.end_step();
                    self.place += 1;
                    if self.open.open_cases > 0 {
                        continue;
                    }
                    if open_groups == 0 && end == Some(')') {
                        is_ended = true;
                        break;
                    }
                    open_groups = open_groups.saturating_sub(1);
                }
                ';' | '|' | '&' => {
                    self.end_step();
                    self.place += 1;
                }
                '\n' => {
                    self.end_step();
                    self.place += 1;
                    self.read_blocks();
                }
                _ if letter.is_whitespace() => {
                    self.end_word();
                    self.place += 1;
                }
                _ => self.keep_letter(),
            }
        }
        self.end_step();
        self.script.is_unclear |= !is_ended;
        self.open = outer;
    }

    fn read_inner_command(&mut self) {
        self.depth += 1;
        self.read_steps(Some(')'));
        self.depth -= 1;
    }

    fn read_escape(&mut self) {
        if let Some(next) = self.letter(1).filter(|next| *next != '\n') {
            self.open.word.push(next);
            self.open.has_word = true;
        }
        self.place += 2;
    }

    fn read_plain_text(&mut self) {
        self.open.has_word = true;
        self.place += 1;
        while let Some(letter) = self.letter(0) {
            if letter == '\'' {
                self.place += 1;
                return;
            }
            self.keep_letter();
        }
        self.script.is_unclear = true;
    }

    fn read_text(&mut self, end: Option<char>) {
        self.open.has_word = true;
        self.place += usize::from(end.is_some());
        while let Some(letter) = self.letter(0) {
            match (letter, self.letter(1)) {
                _ if Some(letter) == end => {
                    self.place += 1;
                    return;
                }
                ('\\', Some('"' | '\\' | '$' | '`' | '\n')) => self.read_escape(),
                ('`', _) => self.read_old_inner_command(),
                ('$', _) => self.read_dollar(true),
                _ => self.keep_letter(),
            }
        }
        self.script.is_unclear |= end.is_some();
    }

    fn read_text_with_escapes(&mut self) {
        self.open.has_word = true;
        self.place += 2;
        while let Some(letter) = self.letter(0) {
            match (letter, self.letter(1)) {
                ('\'', _) => {
                    self.place += 1;
                    return;
                }
                ('\\', Some(next)) => {
                    let meant = match next {
                        'n' => '\n',
                        't' => '\t',
                        '\\' | '\'' | '"' => next,
                        _ => {
                            self.script.is_unclear = true;
                            next
                        }
                    };
                    self.open.word.push(meant);
                    self.place += 2;
                }
                _ => self.keep_letter(),
            }
        }
        self.script.is_unclear = true;
    }

    fn read_old_inner_command(&mut self) {
        self.place += 1;
        let mut text = String::new();
        loop {
            match (self.letter(0), self.letter(1)) {
                (None, _) => {
                    self.script.is_unclear = true;
                    break;
                }
                (Some('`'), _) => {
                    self.place += 1;
                    break;
                }
                (Some('\\'), Some(next @ ('`' | '\\' | '$'))) => {
                    text.push(next);
                    self.place += 2;
                }
                (Some(letter), _) => {
                    text.push(letter);
                    self.place += 1;
                }
            }
        }
        read_into(&text, self.depth + 1, self.script);
        self.push(INNER_COMMAND);
    }

    fn read_dollar(&mut self, is_quoted: bool) {
        match self.letter(1) {
            Some('(') => match self.length_of_sum() {
                Some(length) => {
                    self.place += length;
                    self.push("1");
                }
                None => {
                    self.place += 2;
                    self.read_inner_command();
                    self.push(INNER_COMMAND);
                }
            },
            Some('{') => self.read_braces(is_quoted),
            Some('\'') if !is_quoted => self.read_text_with_escapes(),
            Some('"') if !is_quoted => self.place += 1,
            Some(first) if first.is_ascii_alphanumeric() || first == '_' => {
                let name: String = self.rest()[1..]
                    .iter()
                    .take_while(|letter| letter.is_ascii_alphanumeric() || **letter == '_')
                    .collect();
                self.place += 1 + name.len();
                self.push(&format!("${{{name}}}"));
            }
            _ => self.keep_letter(),
        }
    }

    fn length_of_sum(&self) -> Option<usize> {
        let rest = self.rest();
        if rest.get(2) != Some(&'(') {
            return None;
        }
        let end = rest.windows(2).position(|pair| pair == [')', ')'])?;
        rest[3..end]
            .iter()
            .all(|letter| letter.is_ascii_alphanumeric() || " _$+-*/%<>=!&|^~?:".contains(*letter))
            .then_some(end + 2)
    }

    fn read_braces(&mut self, is_quoted: bool) {
        self.push("${");
        self.place += 2;
        while let Some(letter) = self.letter(0) {
            match letter {
                '}' => return self.keep_letter(),
                '\\' => self.read_escape(),
                '\'' if !is_quoted => self.read_plain_text(),
                '"' => self.read_text(Some('"')),
                '`' => self.read_old_inner_command(),
                '$' => self.read_dollar(is_quoted),
                _ => self.keep_letter(),
            }
        }
        self.script.is_unclear = true;
    }

    fn read_redirect(&mut self) {
        let word = &self.open.word;
        if !word.is_empty() && word.chars().all(|letter| letter.is_ascii_digit()) {
            self.open.word.clear();
            self.open.has_word = false;
        }
        self.end_word();
        let signs: String = self.rest().iter().take(3).collect();
        if signs == "<<<" {
            self.place += 3;
            self.open.target = Some(Target::Text);
            return;
        }
        if signs.starts_with("<<") {
            self.place += 2;
            return self.note_block();
        }
        if signs.starts_with("<(") || signs.starts_with(">(") {
            self.place += 2;
            self.read_inner_command();
            return self.push("/dev/fd");
        }
        let is_write = signs.starts_with('>') || signs.starts_with("<>");
        self.place += 1;
        while matches!(self.letter(0), Some('>' | '|')) {
            self.place += 1;
        }
        if self.letter(0) == Some('&') {
            self.place += 1;
            let is_channel = |letter: &&char| letter.is_ascii_digit() || **letter == '-';
            let channel = self.rest().iter().take_while(is_channel).count();
            self.place += channel;
            if channel > 0 {
                return;
            }
        }
        self.open.target = Some(if is_write {
            Target::Write
        } else {
            Target::Read
        });
    }

    fn note_block(&mut self) {
        let has_tabs = self.letter(0) == Some('-');
        self.place += usize::from(has_tabs);
        while matches!(self.letter(0), Some(' ' | '\t')) {
            self.place += 1;
        }
        let is_name = |letter: &&char| !letter.is_whitespace() && !";|&<>()".contains(**letter);
        let name: String = self.rest().iter().take_while(is_name).collect();
        self.place += name.chars().count();
        let is_quote = |letter: char| matches!(letter, '\'' | '"' | '\\');
        self.blocks.push(TextBlock {
            is_plain: name.contains(is_quote),
            end: name.replace(is_quote, ""),
            has_tabs,
        });
    }

    fn read_blocks(&mut self) {
        for block in std::mem::take(&mut self.blocks) {
            let mut text = String::new();
            while self.place < self.letters.len() {
                let line: String = self
                    .rest()
                    .iter()
                    .take_while(|letter| **letter != '\n')
                    .collect();
                self.place += line.chars().count() + 1;
                let shown = if block.has_tabs {
                    line.trim_start_matches('\t')
                } else {
                    &line
                };
                if shown == block.end {
                    break;
                }
                text += &line;
                text.push('\n');
            }
            if !block.is_plain {
                Reader::new(&text, self.depth + 1, self.script).read_text(None);
            }
            self.script.texts.push(text);
        }
    }
}

pub(crate) fn without_dots(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    plain
}

pub(crate) fn path_in(folder: &Path, word: &str, home: &Path) -> Option<PathBuf> {
    let in_home = ["~", "${HOME}"]
        .iter()
        .find_map(|name| word.strip_prefix(name))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    let path = match in_home {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None if word.starts_with('~') => return None,
        None => folder.join(word),
    };
    let is_known = !path.to_string_lossy().contains(['$', '{']);
    is_known.then(|| without_dots(&path))
}
