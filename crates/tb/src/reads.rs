use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::checks::{command_text, git_words};
use crate::shell::{
    Step, is_wrapper, path_in, program_name, read_script, setting_in, without_prefixes,
};

const READERS: [&str; 62] = [
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "cut",
    "tr",
    "echo",
    "printf",
    "pwd",
    "cd",
    "test",
    "[",
    "[[",
    "true",
    "false",
    ":",
    "stat",
    "du",
    "df",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "date",
    "which",
    "type",
    "whoami",
    "uname",
    "jq",
    "diff",
    "cmp",
    "comm",
    "column",
    "nl",
    "shasum",
    "md5",
    "md5sum",
    "sha256sum",
    "cksum",
    "od",
    "for",
    "done",
    "fi",
    "case",
    "esac",
    "set",
    "export",
    "local",
    "read",
    "seq",
    "expr",
    "fold",
    "paste",
    "rev",
    "sleep",
    "exit",
    "break",
    "continue",
];
const READING_TOOLS: [&str; 23] = [
    "Read",
    "Grep",
    "Glob",
    "LS",
    "LSP",
    "NotebookRead",
    "Skill",
    "Agent",
    "Task",
    "TaskOutput",
    "TaskStop",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskUpdate",
    "TodoWrite",
    "BashOutput",
    "KillShell",
    "ToolSearch",
    "WebFetch",
    "WebSearch",
    "ListMcpResourcesTool",
    "ReadMcpResourceTool",
];
const READING_WRAPPERS: [&str; 6] = ["command", "time", "xargs", "env", "timeout", "nice"];
const SYSTEM_FOLDERS: [&str; 4] = [
    "/bin/",
    "/usr/bin/",
    "/usr/local/bin/",
    "/opt/homebrew/bin/",
];
const GUARDED_NAMES: [&str; 11] = [
    "PATH",
    "IFS",
    "HOME",
    "XDG_CONFIG_HOME",
    "SHELL",
    "ENV",
    "BASH_ENV",
    "PS4",
    "PROMPT_COMMAND",
    "LESSOPEN",
    "RIPGREP_CONFIG_PATH",
];
const GUARDED_STARTS: [&str; 3] = ["GIT_", "LD_", "DYLD_"];
const GUARDED_ENDS: [&str; 4] = ["PAGER", "EDITOR", "OPTIONS", "OPTS"];
const HARMLESS_VALUES: [&str; 4] = ["", "cat", "false", "/dev/null"];
const HARMLESS_GIT_NAMES: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_NO_LAZY_FETCH",
    "GIT_OPTIONAL_LOCKS",
    "GIT_TERMINAL_PROMPT",
];
const GIT_READERS: [&str; 16] = [
    "status",
    "log",
    "show",
    "diff",
    "ls-files",
    "ls-tree",
    "rev-parse",
    "rev-list",
    "describe",
    "blame",
    "grep",
    "cat-file",
    "check-ignore",
    "shortlog",
    "merge-base",
    "for-each-ref",
];
const HARMLESS_GIT_SETTINGS: [&str; 5] = [
    "core.quotepath=",
    "core.abbrev=",
    "color.",
    "log.",
    "safe.directory=",
];
const VERSION_FLAGS: [&str; 3] = ["--version", "-v", "-V"];
const PLAIN_SED_COMMANDS: &str = "pdqQ=nNgGhHxDPlzF";
const FILE_CHANGERS: [&str; 7] = ["rm", "mv", "cp", "mkdir", "rmdir", "touch", "tee"];
const MOST_FOLDERS: usize = 16;

struct SedCall<'a> {
    scripts: Vec<&'a str>,
    files: Vec<&'a str>,
    is_in_place: bool,
}

fn is_harmless_setting(name: &str, value: &str) -> bool {
    let is_guarded = GUARDED_NAMES.contains(&name)
        || GUARDED_ENDS.iter().any(|end| name.ends_with(end))
        || GUARDED_STARTS.iter().any(|start| name.starts_with(start))
            && !HARMLESS_GIT_NAMES.contains(&name);
    !is_guarded || HARMLESS_VALUES.contains(&value)
}

fn is_system_program(word: &str) -> bool {
    !word.contains('/')
        || SYSTEM_FOLDERS
            .iter()
            .any(|folder| word.strip_prefix(folder) == Some(program_name(word)))
}

fn has_short_flag(word: &str, letter: char) -> bool {
    word.starts_with('-') && !word.starts_with("--") && word.contains(letter)
}

fn has_harmless_git_flags(flags: &[String]) -> bool {
    let is_harmless = |setting: &String| {
        let setting = setting.to_lowercase();
        let value = setting.split_once('=').map(|(_, value)| value);
        value.is_some_and(|value| HARMLESS_VALUES.contains(&value))
            || HARMLESS_GIT_SETTINGS
                .iter()
                .any(|name| setting.starts_with(name))
    };
    flags
        .windows(2)
        .all(|pair| pair[0] != "-c" || is_harmless(&pair[1]))
        && !flags
            .iter()
            .any(|word| word.starts_with("--config-env") || word.starts_with("--exec-path="))
}

fn git_reads(words: &[String]) -> bool {
    let git = git_words(words);
    if !has_harmless_git_flags(&words[1..words.len() - git.len()]) {
        return false;
    }
    let Some((step, rest)) = git.split_first() else {
        return true;
    };
    let only = |wanted: &[&str]| rest.iter().all(|word| wanted.contains(&word.as_str()));
    let first = rest.first().map_or("", String::as_str);
    match step.as_str() {
        "branch" => only(&["--show-current", "-a", "-r", "-v", "-vv", "--list"]),
        "remote" => only(&["-v"]) || first == "get-url",
        "config" => matches!(first, "--get" | "--get-all" | "--list" | "-l"),
        "stash" | "worktree" => first == "list",
        "tag" => rest.is_empty() || matches!(first, "-l" | "--list"),
        known => {
            GIT_READERS.contains(&known)
                && !rest.iter().any(|word| {
                    has_short_flag(word, 'O')
                        || ["--output", "--open-files", "--ext-diff"]
                            .iter()
                            .any(|flag| word.starts_with(flag))
                })
        }
    }
}

fn find_reads(words: &[String]) -> bool {
    words
        .iter()
        .enumerate()
        .all(|(place, word)| match word.as_str() {
            "-delete" | "-fprint" | "-fprint0" | "-fprintf" | "-fls" => false,
            "-exec" | "-execdir" | "-ok" | "-okdir" => words_read(&words[place + 1..]),
            _ => true,
        })
}

fn sed_call(words: &[String]) -> Option<SedCall<'_>> {
    let mut call = SedCall {
        scripts: Vec::new(),
        files: Vec::new(),
        is_in_place: false,
    };
    let mut rest = words.iter().map(String::as_str).peekable();
    while let Some(word) = rest.next() {
        if matches!(word, "-e" | "--expression") {
            call.scripts.push(rest.next()?);
        } else if matches!(word, "-i" | "-I") {
            call.is_in_place = true;
            rest.next_if(|suffix| suffix.is_empty() || suffix.starts_with('.'));
        } else if word.starts_with("-i") || word.starts_with("--in-place") {
            call.is_in_place = true;
        } else if word.starts_with('-') && word.len() > 1 {
            if !word[1..].chars().all(|letter| "nErusl".contains(letter)) {
                return None;
            }
        } else if call.scripts.is_empty() {
            call.scripts.push(word);
        } else {
            call.files.push(word);
        }
    }
    call.scripts
        .iter()
        .all(|script| is_plain_sed(script))
        .then_some(call)
}

fn after_parts(letters: &[char], mut place: usize, parts: usize) -> Option<usize> {
    let end = *letters
        .get(place)
        .filter(|end| **end != '\\' && **end != '\n')?;
    place += 1;
    for _ in 0..parts {
        while *letters.get(place)? != end {
            place += 1 + usize::from(letters[place] == '\\');
        }
        place += 1;
    }
    Some(place)
}

fn length_of_variable(letters: &[char]) -> usize {
    let length = letters.iter().take_while(|letter| **letter != '}').count() + 1;
    let is_name = letters.get(1) == Some(&'{')
        && letters[2..length.max(3) - 1]
            .iter()
            .all(|letter| letter.is_ascii_alphanumeric() || "_:-".contains(*letter));
    if is_name { length } else { 1 }
}

fn is_plain_sed(script: &str) -> bool {
    let letters: Vec<char> = script.chars().collect();
    let mut place = 0;
    while let Some(letter) = letters.get(place) {
        let next = match letter {
            '$' => Some(place + length_of_variable(&letters[place..])),
            '/' => after_parts(&letters, place, 1),
            '\\' => after_parts(&letters, place + 1, 1),
            's' => after_parts(&letters, place + 1, 2).map(|end| {
                let flags = letters[end..]
                    .iter()
                    .take_while(|flag| flag.is_ascii_digit() || "gpIiMm".contains(**flag));
                end + flags.count()
            }),
            'y' => after_parts(&letters, place + 1, 2),
            ':' | 'b' | 't' | '#' => {
                let label = letters[place..]
                    .iter()
                    .take_while(|letter| !matches!(letter, ';' | '\n' | '}'));
                Some(place + label.count())
            }
            _ if letter.is_whitespace()
                || letter.is_ascii_digit()
                || ";{},!+~I".contains(*letter)
                || PLAIN_SED_COMMANDS.contains(*letter) =>
            {
                Some(place + 1)
            }
            _ => None,
        };
        let Some(next) = next else { return false };
        place = next;
    }
    true
}

fn is_plain_awk(program: &str) -> bool {
    let letters: Vec<char> = program.chars().collect();
    let (mut names, mut signs) = (String::new(), String::new());
    let mut place = 0;
    while let Some(letter) = letters.get(place) {
        let before = signs.chars().rev().find(|letter| !letter.is_whitespace());
        let starts_a_pattern =
            *letter == '/' && before.is_none_or(|before| "(,=:[!&|?{};~".contains(before));
        if *letter != '"' && !starts_a_pattern {
            names.push(*letter);
            signs.push(*letter);
            place += 1;
            continue;
        }
        let Some(end) = after_parts(&letters, place, 1) else {
            return false;
        };
        if starts_a_pattern {
            names.extend(&letters[place..end]);
        }
        signs.push('0');
        place = end;
    }
    let prints_to_a_file = signs.split("print").skip(1).any(|step| {
        step.split([';', '}', '\n'])
            .next()
            .is_some_and(|step| step.contains('>'))
    });
    let has_pipe = signs.replace("||", "").contains('|');
    !names.contains("system") && !names.contains('@') && !has_pipe && !prints_to_a_file
}

fn awk_reads(words: &[String]) -> bool {
    let mut rest = words.iter().map(String::as_str);
    while let Some(word) = rest.next() {
        match word {
            "--" => return rest.next().is_some_and(is_plain_awk),
            "-F" | "-v" => {
                rest.next();
            }
            _ if word.starts_with("-F") || word.starts_with("-v") => {}
            _ => return !word.starts_with('-') && is_plain_awk(word),
        }
    }
    false
}

fn sets_a_guarded_name(words: &[String]) -> bool {
    words.iter().any(|word| match setting_in(word) {
        Some((name, value)) => !is_harmless_setting(name, value),
        None => !is_harmless_setting(word, "set"),
    })
}

fn program_reads(words: &[String]) -> bool {
    let Some((first, rest)) = words.split_first() else {
        return true;
    };
    if !is_system_program(first) {
        return false;
    }
    let has = |is_wanted: &dyn Fn(&str) -> bool| rest.iter().any(|word| is_wanted(word));
    match program_name(first) {
        "git" => git_reads(words),
        "find" => find_reads(rest),
        "sed" => sed_call(rest).is_some_and(|call| !call.is_in_place),
        "awk" => awk_reads(rest),
        "rg" => !has(&|word| {
            word == "--pre" || word.starts_with("--pre=") || word.starts_with("--hostname-bin")
        }),
        "sort" => !has(&|word| {
            has_short_flag(word, 'o') || word.starts_with("--o") || word.starts_with("--com")
        }),
        "file" => !has(&|word| has_short_flag(word, 'C') || word.starts_with("--com")),
        "uniq" => rest.iter().filter(|word| !word.starts_with('-')).count() < 2,
        "export" | "local" | "read" | "for" | "printf" if sets_a_guarded_name(rest) => false,
        name if READERS.contains(&name) => true,
        _ => rest.len() == 1 && VERSION_FLAGS.contains(&rest[0].as_str()),
    }
}

fn is_harmless_prefix(word: &str) -> bool {
    match setting_in(word) {
        Some((name, value)) => is_harmless_setting(name, value),
        None if is_wrapper(word) => {
            is_system_program(word) && READING_WRAPPERS.contains(&program_name(word))
        }
        None => !word.starts_with("-S") && !word.starts_with("--split"),
    }
}

fn prefixes_and_program(words: &[String]) -> (&[String], &[String]) {
    words.split_at(words.len() - without_prefixes(words).len())
}

fn words_read(words: &[String]) -> bool {
    let (prefixes, program) = prefixes_and_program(words);
    let is_lookup = matches!(prefixes, [.., name, flag] if name == "command" && matches!(flag.as_str(), "-v" | "-V"));
    prefixes.iter().all(|word| is_harmless_prefix(word)) && (is_lookup || program_reads(program))
}

fn is_reading_line(line: &str) -> bool {
    let script = read_script(line);
    !script.is_unclear
        && script
            .steps
            .iter()
            .all(|step| step.written.is_empty() && words_read(&step.words))
}

pub(crate) fn only_reads(tool: &str, input: &Value) -> bool {
    match command_text(tool, input) {
        Some(line) => is_reading_line(line),
        None => READING_TOOLS.contains(&tool),
    }
}

fn changed_words(step: &Step) -> Option<Vec<&str>> {
    let mut changed: Vec<&str> = step.written.iter().map(String::as_str).collect();
    if words_read(&step.words) {
        return Some(changed);
    }
    let (prefixes, program) = prefixes_and_program(&step.words);
    let (first, rest) = program.split_first()?;
    let runs_as_it_is = is_system_program(first)
        && prefixes
            .iter()
            .all(|word| is_harmless_prefix(word) && !is_wrapper(word));
    if !runs_as_it_is {
        return None;
    }
    match program_name(first) {
        "sed" => changed.extend(sed_call(rest)?.files),
        name if FILE_CHANGERS.contains(&name) => {
            let files = rest.iter().filter(|word| !word.starts_with('-'));
            changed.extend(files.map(String::as_str));
        }
        _ => return None,
    }
    Some(changed)
}

pub(crate) fn changed_paths(line: &str, cwd: &Path, home: &Path) -> Option<Vec<PathBuf>> {
    let script = read_script(line);
    if script.is_unclear {
        return None;
    }
    let mut folders = vec![cwd.to_path_buf()];
    let mut paths = Vec::new();
    for step in &script.steps {
        for word in changed_words(step)? {
            for folder in &folders {
                paths.push(path_in(folder, word, home)?);
            }
        }
        let program = without_prefixes(&step.words);
        if program.first().is_some_and(|word| word == "cd") {
            let word = program.get(1).map_or("~", String::as_str);
            let after: Option<Vec<PathBuf>> = folders
                .iter()
                .map(|folder| path_in(folder, word, home))
                .collect();
            folders.extend(after?);
        }
        if folders.len() > MOST_FOLDERS {
            return None;
        }
    }
    Some(paths)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a6_the_shell_line_decides_and_not_the_words_in_quotes() {
        for line in [
            "grep -n '>' a.md",
            "grep -n \"a > b\" a.md",
            "cat a.md 2> /dev/null >&2",
            "cat a.md 2>&1 | tail -5",
            "x=$(git log -1) && echo \"$x\"",
            "command -v node || which node",
            "if [ -f a ]; then cat a; elif test -d b; then ls b; else echo no; fi",
            "xargs -n 1 wc -c < list",
            "echo \"a $(echo \"b (c)\") d\"",
            "for f in *.md; do echo \"$(wc -c < \"$f\") $(basename \"$f\")\"; done",
            "echo \"$(grep -c '(' a.md) and $(echo \"x $(ls) y\")\"",
            "git -c core.pager= -c color.ui=never log -3",
            "GIT_PAGER=cat PAGER= git log -3",
            "ROOT=/work/shop; ls \"$ROOT\"",
            "rg --pretty a",
            "awk -F'|' '/a|b/ {print $1 \"|\" $2}' a.md",
            "awk 'length($0) > 200 { print FILENAME }' a.md",
            "sort -k1,1 -rn a.md",
            "sed -n 's/new word/x/p' a.md",
            "sed -n '/^## Rules/,/^## /p;$p' a.md",
            "sed -n \"$((l - 2)),${end}p\" a.md",
            "sed -E 's|^(.*)$|  \\1|g; 1d' a.md",
            "# don't change it\nls",
            "cat <<END\nit's > a.md\nEND",
            "cat <<'END'\n$(rm a)\nEND",
            "/usr/bin/grep -c a b",
            "sed ':a;N;$!ba;s/\\n/ /g' a",
            "sed -n \"$start,${end}p\" a",
            "awk 'NR>=1 && NR<=5' a",
            "awk '{n += $2 / 2} END {print n}' a",
            "git -c core.fsmonitor= -c core.hooksPath=/dev/null --version",
            "GIT_DIR=\"$PWD/.git\" GIT_WORK_TREE=\"$PWD\" GIT_INDEX_FILE=/dev/null GIT_NO_LAZY_FETCH=1 git --no-pager --attr-source=HEAD -c core.hooksPath=/dev/null -c core.multiPackIndex=false -c core.attributesFile=/dev/null -c log.follow=false blame --no-textconv --no-ignore-revs-file HEAD -- a.md 2>/dev/null",
            "cat a | od -c | head -3",
        ] {
            assert!(super::is_reading_line(line), "{line}");
        }
        for line in [
            "cat a.md 2>errors.txt",
            "cat a.md >| b.md",
            "cat a.md &> b.md",
            "echo \"`rm a`\"",
            "echo \"a $(rm a) b\"",
            "echo \"a $(cat b > c)\"",
            "x=$(rm a)",
            "echo \"$(echo \"x $(rm a) y\")\"",
            "echo \"$(cat \"a b\" > \"c d\")\"",
            "while rm a; do echo; done",
            "command rm a",
            "sudo rm a",
            "git config user.name me",
            "git branch new",
            "git stash",
            "git diff --output=a.md",
            "sed 's/a/b/w c.md' a.md",
            "sed 's/a/b/w d' a.md",
            "uniq a.md b.md",
            "source a.sh",
            "./a.sh",
            "git -c diff.external=rm diff",
            "git -c core.fsmonitor=./a.sh status",
            "git grep -Orm a",
            "git grep --open-files-in-pager=rm a",
            "rg --pre ./a.sh a",
            "rg --pre=./a.sh a",
            "tree -o a.md",
            "less -o a.md",
            "awk 'BEGIN { \"rm a\" | getline }'",
            "awk '{ print $1 | c }' c=sh a.md",
            "sort -uo a.md b.md",
            "sort --compress-program=./a.sh a.md",
            "sed 's/a/b/gw c.md' a.md",
            "sed -n 'w c.md' a.md",
            "sed -n '1w c.md' a.md",
            "sed -n '1wc.md' a.md",
            "sed '1e rm a' a.md",
            "sed -f script a.md",
            "awk 'BEGIN{system (\"rm a\")}'",
            "awk '{print > $1}' a.md",
            "awk -f script a.md",
            "git -c core.fsmonitor='rm a' status",
            "git -c core.hooksPath=./hooks status",
            "git -c core.attributesFile=./a status",
            "GIT_INDEX_FILE=./a git status",
            "GIT_TRACE=/tmp/a git status",
            "git -c core.pager='rm a' log",
            "GIT_EXTERNAL_DIFF=./a.sh git diff",
            "PATH=./bin; ls",
            "export PATH=./bin; ls",
            "file -C -m a",
            "# don't lose this\ncat new.md > a.md",
            "cat <<END\nit's\nEND\necho x > b.md",
            "cat <<END\n$(rm a)\nEND",
            "cat <<END\n`rm a`\nEND",
            "cat <<< abc\nrm a",
            "echo $'it\\'s' > b.md",
            "echo $'\\'' > b.md # '",
            "echo ${x:-$(rm a)}",
            "echo $((1 + $(rm a)))",
            "echo $(case x in a) rm b;; esac)",
            "diff <(rm a) b",
            "cat a > >(tee b)",
            "cat a <> b",
            "echo \"never closed",
            "./test a",
            "scripts/test",
            "env -S 'rm a'",
            "sudo cat a",
            "printf -v PATH ./bin",
            "sed -n '${w b\n}' a",
            "awk '/a/ {print | \"sh\"}' a",
        ] {
            assert!(!super::is_reading_line(line), "{line}");
        }
    }
}
