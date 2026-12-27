use std::io::{IsTerminal, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::herdr::CliHerdr;
use crate::history::one_line;
use crate::store::shell_quote;
use crate::system::{Clock, LavishCli, MacMemory, MacNotifier, SystemClock};
use crate::{App, Config, Deps};

pub const DEFAULT_PORT: u16 = 7777;
const HOOK_EVENTS: [&str; 7] = [
    "SessionStart",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
];
const HOOK_SECS: u64 = 5;
const HOOK_SECS_WITH_A_WAIT: u64 = 330;

pub fn base_url() -> String {
    std::env::var("TB_URL").unwrap_or_else(|_| format!("http://127.0.0.1:{DEFAULT_PORT}"))
}

fn host_port(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let host = rest.split('/').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn request(
    url: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    wait: Duration,
) -> std::io::Result<(u16, String)> {
    let invalid =
        |text: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, text.to_string());
    let host =
        host_port(url).ok_or_else(|| invalid("TB_URL must look like http://127.0.0.1:7777"))?;
    let address = host
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| invalid("cannot resolve TB_URL"))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(300))?;
    stream.set_read_timeout(Some(wait))?;
    stream.set_write_timeout(Some(wait))?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let content_type = if body.is_some() {
        "Content-Type: application/json\r\n"
    } else {
        ""
    };
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    )?;
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply)?;
    let reply = String::from_utf8_lossy(&reply).to_string();
    let status = reply
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let body = reply
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    Ok((status, body))
}

pub fn post_json(
    url: &str,
    path: &str,
    body: &Value,
    wait: Duration,
) -> std::io::Result<(u16, String)> {
    request(url, "POST", path, Some(body), wait)
}

struct Failure {
    code: i32,
    message: String,
}

type Step<T> = Result<T, Failure>;

fn fail(code: i32, message: impl Into<String>) -> Failure {
    Failure {
        code,
        message: message.into(),
    }
}

fn call(method: &str, path: &str, body: Option<Value>) -> Step<(u16, Value)> {
    let url = base_url();
    let (status, text) = request(&url, method, path, body.as_ref(), Duration::from_secs(120))
        .map_err(|_| {
            fail(
                1,
                format!("tb serve is not running at {url} (start it with: tb serve)"),
            )
        })?;
    let value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok((status, value))
}

fn expect_ok(method: &str, path: &str, body: Option<Value>, what: &str) -> Step<Value> {
    let (status, value) = call(method, path, body)?;
    match status {
        200..=299 => Ok(value),
        404 => Err(fail(1, format!("{what} not found"))),
        _ => Err(fail(
            1,
            value["error"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("tb serve answered {status}")),
        )),
    }
}

pub fn pane_key(pane: &str, socket: Option<&str>) -> String {
    let session = socket
        .map(Path::new)
        .and_then(Path::parent)
        .filter(|folder| {
            folder
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "sessions")
        })
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    match session {
        Some(session) => crate::herdr::session_pane(session, pane),
        None => pane.to_string(),
    }
}

pub(crate) fn pane_from_env() -> Option<String> {
    let pane = std::env::var("HERDR_PANE_ID").ok()?;
    let socket = std::env::var("HERDR_SOCKET_PATH").ok();
    Some(pane_key(&pane, socket.as_deref()))
}

fn with_caller_pane(mut body: Value) -> Value {
    if let (Some(pane), Some(object)) = (pane_from_env(), body.as_object_mut()) {
        object.insert("pane".to_string(), json!(pane));
    }
    body
}

fn pane() -> Step<String> {
    pane_from_env().ok_or_else(|| {
        fail(
            2,
            "no HERDR_PANE_ID: run this inside a taskboard session (a herdr pane)",
        )
    })
}

fn absolute_page(page: &str) -> String {
    let path = Path::new(page);
    if path.is_absolute() {
        page.to_string()
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path).display().to_string())
            .unwrap_or_else(|_| page.to_string())
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn positional(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for arg in args {
        if skip {
            skip = false;
            continue;
        }
        if arg.starts_with("--") {
            skip = true;
            continue;
        }
        out.push(arg.clone());
    }
    out
}

fn parse_id(text: Option<&String>, what: &str) -> Step<i64> {
    text.and_then(|value| value.parse::<i64>().ok())
        .ok_or_else(|| fail(2, format!("{what} needs a number")))
}

pub fn session_line(session: &Value) -> String {
    let marker = if session["paused"] == true {
        "paused".to_string()
    } else if session["queued"] == true {
        "queued".to_string()
    } else if session["waiting"] == true {
        "waiting".to_string()
    } else {
        session["state"].as_str().unwrap_or("-").to_string()
    };
    let line = format!(
        "{}\t{}\t{}\t{}",
        session["id"],
        session["phase"].as_str().unwrap_or(""),
        marker,
        session["title"].as_str().unwrap_or("")
    );
    let shell = session["background"][0]["label"].as_str();
    let activity = session["activity"]["text"].as_str();
    match (shell, activity) {
        (Some(label), _) => format!("{line}\tbackground: {label}"),
        (None, Some(text))
            if session["queued"] != true
                && session["stopped"] != true
                && session["phase"] != "done" =>
        {
            format!("{line}\t{text}")
        }
        _ => line,
    }
}

fn is_inside_claude() -> bool {
    std::env::var_os("CLAUDECODE").is_some_and(|value| !value.is_empty())
}

fn command_new(args: &[String]) -> Step<String> {
    let title = positional(args).join(" ");
    if title.trim().is_empty() {
        return Err(fail(
            2,
            "usage: tb new <title> [--repo <folder>] [--prompt <text>]",
        ));
    }
    let repo = flag(args, "--repo").unwrap_or_else(|| {
        std::env::current_dir()
            .map(|directory| directory.display().to_string())
            .unwrap_or_default()
    });
    let prompt = flag(args, "--prompt").unwrap_or_default();
    let session = expect_ok(
        "POST",
        "/api/sessions",
        Some(with_caller_pane(
            json!({"title": title, "repo": absolute_page(&repo), "prompt": prompt, "by_hand": !is_inside_claude()}),
        )),
        "session",
    )?;
    Ok(format!("session {} queued", session["id"]))
}

const GO_USAGE: &str = "usage: tb go [--in <project>] [--force] <prompt>";

struct GoArgs<'a> {
    project: Option<&'a str>,
    force: bool,
    words: String,
}

fn go_args(args: &[String]) -> Step<GoArgs<'_>> {
    let mut project = None;
    let mut force = false;
    let mut rest = args;
    loop {
        rest = match rest {
            [option, name, after @ ..] if option == "--in" => {
                project = Some(name.as_str());
                after
            }
            [option, after @ ..] if option == "--force" => {
                force = true;
                after
            }
            _ => break,
        };
    }
    let words = rest.join(" ");
    if words.trim().is_empty() {
        return Err(fail(2, GO_USAGE));
    }
    Ok(GoArgs {
        project,
        force,
        words,
    })
}

fn project_name(projects: &[Value], id: &Value) -> String {
    projects
        .iter()
        .find(|project| project["id"] == *id)
        .and_then(|project| project["name"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn project_named(projects: &[Value], name: &str) -> Step<Value> {
    let names: Vec<&str> = projects
        .iter()
        .filter_map(|project| project["name"].as_str())
        .collect();
    names
        .iter()
        .position(|known| known.eq_ignore_ascii_case(name.trim()))
        .map(|position| projects[position]["id"].clone())
        .ok_or_else(|| {
            fail(
                2,
                format!("no project named {name}. Yours: {}", names.join(", ")),
            )
        })
}

fn ask_for_project(projects: &[Value], three: &[Value]) -> Step<Value> {
    if !std::io::stdin().is_terminal() {
        let choices: Vec<String> = three
            .iter()
            .map(|id| format!("  tb go --in \"{}\" ...", project_name(projects, id)))
            .collect();
        return Err(fail(
            2,
            format!(
                "Where should this run? Say it with --in:\n{}",
                choices.join("\n")
            ),
        ));
    }
    eprintln!("Where should this run?");
    for (position, id) in three.iter().enumerate() {
        eprintln!("  {} {}", position + 1, project_name(projects, id));
    }
    eprint!("1 to {}, or Enter to stop: ", three.len());
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|error| fail(1, error.to_string()))?;
    answer
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|number| three.get(number.checked_sub(1)?))
        .cloned()
        .ok_or_else(|| fail(2, "stopped, nothing was sent"))
}

fn guessed_project(projects: &[Value], words: &str) -> Step<Value> {
    let guess = expect_ok(
        "POST",
        "/api/guess",
        Some(json!({"text": words})),
        "projects",
    )?;
    if guess["state"] == "sure" {
        return Ok(guess["project_id"].clone());
    }
    let three = guess["three"].as_array().cloned().unwrap_or_default();
    ask_for_project(projects, &three)
}

fn low_ram_text(answer: &Value) -> String {
    let apps: Vec<String> = answer["low_ram"]["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|app| Some(format!("{} ({} MB)", app["name"].as_str()?, app["mb"])))
        .collect();
    let error = answer["error"].as_str().unwrap_or_default();
    if apps.is_empty() {
        return format!("{error} Start it anyway with --force");
    }
    format!(
        "{error} Close {} or start it anyway with --force",
        apps.join(", ")
    )
}

fn command_go(args: &[String]) -> Step<String> {
    let go = go_args(args)?;
    let projects = expect_ok("GET", "/api/projects", None, "projects")?;
    let projects = projects.as_array().cloned().unwrap_or_default();
    let project_id = match go.project {
        Some(name) => project_named(&projects, name)?,
        None => guessed_project(&projects, &go.words)?,
    };
    let (status, answer) = call(
        "POST",
        "/api/go",
        Some(json!({"text": go.words, "project_id": project_id, "force": go.force})),
    )?;
    match status {
        201 => Ok(format!(
            "run {} starts in {}",
            answer["session"]["id"],
            project_name(&projects, &project_id)
        )),
        409 => Err(fail(1, low_ram_text(&answer))),
        _ => Err(fail(
            1,
            answer["error"]
                .as_str()
                .unwrap_or("tb serve did not start it"),
        )),
    }
}

fn command_job(args: &[String]) -> Step<String> {
    let file = flag(args, "--file").ok_or_else(|| fail(2, "usage: tb job --file <job.json>"))?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| fail(1, format!("cannot read {file}: {error}")))?;
    let body: Value = serde_json::from_str(&text)
        .map_err(|error| fail(1, format!("{file} is not valid JSON: {error}")))?;
    let job = expect_ok("POST", "/api/jobs", Some(with_caller_pane(body)), "job")?;
    let ids: Vec<String> = job["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| value.to_string())
        .collect();
    Ok(format!("job {} sessions {}", job["id"], ids.join(",")))
}

fn command_list(args: &[String]) -> Step<String> {
    let path = match flag(args, "--group") {
        Some(group) => format!("/api/sessions?group={}", parse_id(Some(&group), "--group")?),
        None => "/api/sessions".to_string(),
    };
    let sessions = expect_ok("GET", &path, None, "group")?;
    Ok(sessions
        .as_array()
        .into_iter()
        .flatten()
        .map(session_line)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn total_ram_mb() -> u64 {
    std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()
        .and_then(|output| {
            String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .map(|bytes| bytes / (1024 * 1024))
        .unwrap_or(0)
}

fn command_status() -> Step<String> {
    let status = expect_ok("GET", "/api/status", None, "status")?;
    let cap = match status["max_running"].as_u64() {
        Some(cap) => format!("/{cap}"),
        None => String::new(),
    };
    Ok(format!(
        "running {}{} queued {} waiting {} ram {}%",
        status["running"], cap, status["queued"], status["waiting"], status["ram_free_percent"]
    ))
}

fn command_title(args: &[String]) -> Step<String> {
    let pane = pane()?;
    let title = args.join(" ");
    if title.trim().is_empty() {
        return Err(fail(2, "usage: tb title \"short task title\""));
    }
    expect_ok(
        "POST",
        "/api/title",
        Some(json!({"pane": pane, "title": title})),
        "pane: not on the board",
    )?;
    Ok(format!("title {}", title.trim()))
}

fn command_phase(args: &[String]) -> Step<String> {
    let pane = pane()?;
    let phase = positional(args).first().cloned().ok_or_else(|| {
        fail(
            2,
            "usage: tb phase <planning|working|reviewing|final> [--page <html>]",
        )
    })?;
    let page = flag(args, "--page").map(|path| absolute_page(&path));
    expect_ok(
        "POST",
        "/api/phase",
        Some(json!({"pane": pane, "phase": phase, "page": page})),
        "pane: not a taskboard session",
    )
    .map_err(|failure| {
        if failure.message.ends_with("not found") {
            fail(1, format!("pane {pane} is not a taskboard session"))
        } else {
            failure
        }
    })?;
    Ok(format!("phase {phase}"))
}

fn set_waiting(pane: &str, on: bool, page: &Option<String>) -> Step<()> {
    expect_ok(
        "POST",
        "/api/waiting",
        Some(json!({"pane": pane, "on": on, "page": page})),
        "pane",
    )
    .map_err(|failure| {
        if failure.message.ends_with("not found") {
            fail(1, format!("pane {pane} is not a taskboard session"))
        } else {
            failure
        }
    })?;
    Ok(())
}

fn command_waiting(args: &[String]) -> Result<i32, Failure> {
    let pane = pane()?;
    let split = args.iter().position(|argument| argument == "--");
    let (own, wrapped) = match split {
        Some(index) => (&args[..index], &args[index + 1..]),
        None => (args, &args[args.len()..]),
    };
    let page = flag(own, "--page").map(|path| absolute_page(&path));
    let marked = set_waiting(&pane, true, &page);
    let Some((program, rest)) = wrapped.split_first() else {
        return marked.map(|_| 0);
    };
    if let Err(failure) = &marked {
        eprintln!(
            "tb: warning: {}; running the command anyway",
            failure.message
        );
    }
    let status = std::process::Command::new(program).args(rest).status();
    if marked.is_ok() {
        let _ = set_waiting(&pane, false, &None);
    }
    match status {
        Ok(status) => Ok(status.code().unwrap_or(1)),
        Err(error) => Err(fail(127, format!("cannot run {program}: {error}"))),
    }
}

fn command_send(args: &[String]) -> Step<String> {
    let id = parse_id(args.first(), "tb send <id> <text>")?;
    let text = args[1..].join(" ");
    if text.trim().is_empty() {
        return Err(fail(2, "usage: tb send <id> <text>"));
    }
    expect_ok(
        "POST",
        &format!("/api/sessions/{id}/send"),
        Some(json!({"text": text})),
        &format!("session {id}"),
    )?;
    Ok("sent".to_string())
}

fn command_done(args: &[String]) -> Step<String> {
    let id = parse_id(args.first(), "tb done <id>")?;
    expect_ok(
        "POST",
        &format!("/api/sessions/{id}/done"),
        Some(json!({})),
        &format!("session {id}"),
    )?;
    Ok(format!("done {id}"))
}

fn command_group(args: &[String]) -> Step<String> {
    match args.first().map(String::as_str) {
        Some("list") | None => {
            let groups = expect_ok("GET", "/api/groups", None, "groups")?;
            Ok(groups
                .as_array()
                .into_iter()
                .flatten()
                .map(|group| {
                    let folders: Vec<&str> = group["folders"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    format!(
                        "{}\t{}\t{}",
                        group["id"],
                        group["name"].as_str().unwrap_or(""),
                        folders.join(",")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        Some("rename") => {
            let id = parse_id(args.get(1), "tb group rename <id> <name>")?;
            let name = args[2..].join(" ");
            let group = expect_ok(
                "PATCH",
                &format!("/api/groups/{id}"),
                Some(json!({"name": name})),
                &format!("group {id}"),
            )?;
            Ok(format!(
                "group {id} {}",
                group["name"].as_str().unwrap_or("")
            ))
        }
        Some("merge") => {
            let into = parse_id(args.get(1), "tb group merge <into> <from>")?;
            let from = parse_id(args.get(2), "tb group merge <into> <from>")?;
            expect_ok(
                "POST",
                &format!("/api/groups/{into}/merge"),
                Some(json!({"from": from})),
                "group",
            )?;
            Ok(format!("group {from} merged into {into}"))
        }
        Some("delete") => {
            let id = parse_id(args.get(1), "tb group delete <id>")?;
            let reply = expect_ok(
                "DELETE",
                &format!("/api/groups/{id}"),
                None,
                &format!("group {id}"),
            )?;
            Ok(match reply["moved"].as_i64().unwrap_or(0) {
                0 => format!("group {id} deleted"),
                1 => format!("group {id} deleted, 1 finished ticket kept in No group"),
                count => format!("group {id} deleted, {count} finished tickets kept in No group"),
            })
        }
        Some(other) => Err(fail(
            2,
            format!("unknown: tb group {other} (list, rename, merge, delete)"),
        )),
    }
}

fn settings_path() -> PathBuf {
    if let Ok(path) = std::env::var("TB_CLAUDE_SETTINGS") {
        return path.into();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".claude").join("settings.json")
}

fn is_tb_hook(hook: &Value) -> bool {
    let Some(program) = hook["command"]
        .as_str()
        .and_then(|command| command.strip_suffix(" hook"))
    else {
        return false;
    };
    let program = program.trim();
    let program = program
        .strip_prefix('\'')
        .and_then(|inner| inner.strip_suffix('\''))
        .unwrap_or(program);
    Path::new(program)
        .file_name()
        .map(|name| name == "tb")
        .unwrap_or(false)
}

fn remove_tb_hooks(settings: &mut Value) {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    for event in HOOK_EVENTS {
        let Some(entries) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
            continue;
        };
        for entry in entries.iter_mut() {
            if let Some(list) = entry.get_mut("hooks").and_then(Value::as_array_mut) {
                list.retain(|hook| !is_tb_hook(hook));
            }
        }
        entries.retain(|entry| {
            entry["hooks"]
                .as_array()
                .map(|list| !list.is_empty())
                .unwrap_or(true)
        });
        if entries.is_empty() {
            hooks.remove(event);
        }
    }
}

fn command_hooks(args: &[String]) -> Step<String> {
    let install = match args.first().map(String::as_str) {
        Some("install") => true,
        Some("uninstall") => false,
        _ => return Err(fail(2, "usage: tb hooks install|uninstall")),
    };
    let path = settings_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".to_string(),
        Err(error) => return Err(fail(1, format!("cannot read {}: {error}", path.display()))),
    };
    let mut settings: Value = serde_json::from_str(&text).map_err(|error| {
        fail(
            1,
            format!(
                "{} is not valid JSON, left untouched: {error}",
                path.display()
            ),
        )
    })?;
    if !settings.is_object() {
        return Err(fail(
            1,
            format!("{} is not a JSON object, left untouched", path.display()),
        ));
    }
    remove_tb_hooks(&mut settings);
    if install {
        let exe = std::env::current_exe()
            .map_err(|error| fail(1, format!("cannot find the tb binary: {error}")))?;
        let command = format!("{} hook", shell_quote(&exe.display().to_string()));
        let hooks = settings
            .as_object_mut()
            .map(|object| object.entry("hooks").or_insert_with(|| json!({})))
            .ok_or_else(|| fail(1, "settings is not an object"))?;
        if !hooks.is_object() {
            *hooks = json!({});
        }
        for event in HOOK_EVENTS {
            let seconds = if event == "PreToolUse" {
                HOOK_SECS_WITH_A_WAIT
            } else {
                HOOK_SECS
            };
            let mut entry =
                json!({"hooks": [{"type": "command", "command": command, "timeout": seconds}]});
            if event.ends_with("ToolUse") {
                entry["matcher"] = json!("*");
            }
            let list = hooks
                .as_object_mut()
                .map(|object| object.entry(event).or_insert_with(|| json!([])))
                .ok_or_else(|| fail(1, "hooks is not an object"))?;
            if let Some(list) = list.as_array_mut() {
                list.push(entry);
            } else {
                *list = json!([entry]);
            }
        }
    }
    let pretty =
        serde_json::to_string_pretty(&settings).map_err(|error| fail(1, error.to_string()))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| fail(1, error.to_string()))?;
    }
    let real_path = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let old_permissions = std::fs::metadata(&real_path)
        .ok()
        .map(|metadata| metadata.permissions());
    if old_permissions.is_some() {
        let mut backup_name = path.file_name().unwrap_or_default().to_os_string();
        backup_name.push(".tb-backup");
        let backup = path.with_file_name(backup_name);
        if !backup.exists() {
            std::fs::write(&backup, &text)
                .map_err(|error| fail(1, format!("cannot write {}: {error}", backup.display())))?;
        }
    }
    let temp = real_path.with_extension("json.tb-tmp");
    std::fs::write(&temp, pretty + "\n")
        .map_err(|error| fail(1, format!("cannot write {}: {error}", temp.display())))?;
    if let Some(permissions) = old_permissions {
        std::fs::set_permissions(&temp, permissions)
            .map_err(|error| fail(1, format!("cannot set mode on {}: {error}", temp.display())))?;
    }
    std::fs::rename(&temp, &real_path).map_err(|error| {
        fail(
            1,
            format!("cannot replace {}: {error}", real_path.display()),
        )
    })?;
    Ok(format!(
        "hooks {} in {}",
        if install { "installed" } else { "removed" },
        path.display()
    ))
}

fn command_mate() -> Step<String> {
    let mate = expect_ok("POST", "/api/firstmate", Some(json!({})), "first mate")?;
    Ok(format!("first mate session {}", mate["id"]))
}

fn command_read(args: &[String]) -> Step<String> {
    let id = parse_id(args.first(), "tb read <id> [--lines N]")?;
    let lines = match flag(args, "--lines") {
        Some(text) => text
            .parse::<u32>()
            .map_err(|_| fail(2, "--lines needs a number"))?,
        None => 60,
    };
    let screen = expect_ok(
        "GET",
        &format!("/api/sessions/{id}/screen?lines={lines}"),
        None,
        &format!("session {id} (or it has not started)"),
    )?;
    Ok(screen["text"].as_str().unwrap_or("").trim_end().to_string())
}

fn direction_word(args: &[String]) -> Step<String> {
    positional(args).last().cloned().ok_or_else(|| {
        fail(
            2,
            "usage: tb priority <id> top|up|down | tb priority --group <id> top|up|down",
        )
    })
}

fn command_priority(args: &[String]) -> Step<String> {
    let to = direction_word(args)?;
    if let Some(group) = flag(args, "--group") {
        let id = parse_id(Some(&group), "--group")?;
        expect_ok(
            "POST",
            &format!("/api/groups/{id}/priority"),
            Some(json!({"to": to})),
            &format!("group {id}"),
        )?;
        return Ok(format!("group {id} {to}"));
    }
    let id = parse_id(args.first(), "tb priority <id> top|up|down")?;
    let session = expect_ok(
        "POST",
        &format!("/api/sessions/{id}/priority"),
        Some(json!({"to": to})),
        &format!("session {id}"),
    )?;
    Ok(format!("session {id} priority {}", session["priority"]))
}

fn id_list(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn command_stop_or_resume(args: &[String], verb: &str, past: &str) -> Step<String> {
    if args.first().map(String::as_str) == Some("--all") {
        let reply = expect_ok(
            "POST",
            &format!("/api/{verb}-all"),
            Some(with_caller_pane(json!({}))),
            "sessions",
        )?;
        return Ok(format!("{past} {}", id_list(&reply[past]))
            .trim_end()
            .to_string());
    }
    let id = parse_id(args.first(), &format!("tb {verb} <id> | tb {verb} --all"))?;
    if verb == "resume" {
        return resume_one(id, &args[1..]);
    }
    expect_ok(
        "POST",
        &format!("/api/sessions/{id}/{verb}"),
        Some(json!({})),
        &format!("session {id}"),
    )?;
    Ok(format!("session {id} {past}"))
}

fn resume_one(id: i64, words: &[String]) -> Step<String> {
    if words.iter().any(|text| text.starts_with("--")) {
        return Err(fail(2, "usage: tb resume <id> [\"message\"]"));
    }
    let current = expect_ok(
        "GET",
        &format!("/api/sessions/{id}"),
        None,
        &format!("session {id}"),
    )?;
    if current["phase"] == "done" {
        if !words.is_empty() {
            return Err(fail(2, "tb resume <id> on a Done session takes no message"));
        }
        expect_ok(
            "POST",
            &format!("/api/sessions/{id}/reopen"),
            Some(json!({})),
            &format!("session {id}"),
        )?;
        return Ok(format!("session {id} reopened"));
    }
    let message = words.join(" ");
    let session = expect_ok(
        "POST",
        &format!("/api/sessions/{id}/resume"),
        Some(json!({"message": message, "focus": true})),
        &format!("session {id}"),
    )?;
    if session["was_paused"] == true {
        return Ok(format!("session {id} resumed, opening tb-{id}"));
    }
    Ok(format!("session {id} resumed"))
}

fn command_pause(args: &[String]) -> Step<String> {
    if args.iter().any(|text| text.starts_with("--")) {
        return Err(fail(2, "usage: tb pause [<id>] [\"why\"]"));
    }
    let session = match args.first().and_then(|text| text.parse::<i64>().ok()) {
        Some(id) => expect_ok(
            "POST",
            &format!("/api/sessions/{id}/pause"),
            Some(json!({"note": args[1..].join(" ")})),
            &format!("session {id}"),
        )?,
        None => {
            let pane = pane()?;
            expect_ok(
                "POST",
                "/api/pause",
                Some(json!({"pane": pane, "note": args.join(" ")})),
                &format!("pane {pane}"),
            )?
        }
    };
    let id = &session["id"];
    let was = session["paused_phase"]
        .as_str()
        .map(|phase| format!(" (was {phase})"))
        .unwrap_or_default();
    Ok(format!(
        "session {id} paused{was}. Continue: tb resume {id}"
    ))
}

fn now_secs() -> i64 {
    SystemClock.now()
}

fn command_eta(args: &[String]) -> Step<String> {
    let clock = args.first().ok_or_else(|| fail(2, "usage: tb eta HH:MM"))?;
    let at = eta_from_clock(now_secs(), local_offset_secs(), clock)
        .map_err(|error| fail(2, error.to_string()))?;
    let pane = pane()?;
    expect_ok(
        "POST",
        "/api/eta",
        Some(json!({"pane": pane, "at": at})),
        &format!("pane {pane}"),
    )?;
    Ok(format!("eta {clock}"))
}

fn command_remind(args: &[String]) -> Step<String> {
    if args.first().map(String::as_str) == Some("clear") {
        let id = parse_id(args.get(1), "tb remind clear <id>")?;
        expect_ok(
            "POST",
            &format!("/api/reminders/{id}/clear"),
            Some(json!({})),
            &format!("reminder {id}"),
        )?;
        return Ok(format!("reminder {id} cleared"));
    }
    let text = positional(args).join(" ");
    if text.trim().is_empty() {
        return Err(fail(
            2,
            "usage: tb remind \"text\" [--due YYYY-MM-DD|tomorrow] | tb remind clear <id>",
        ));
    }
    let due = flag(args, "--due").map(|due| {
        if due == "tomorrow" {
            date_text_after_days(now_secs(), local_offset_secs(), 1)
        } else {
            due
        }
    });
    let pane = pane_from_env();
    let (status, reminder) = call(
        "POST",
        "/api/reminders",
        Some(json!({"text": text, "due": due, "pane": pane})),
    )?;
    let reminder = if status == 404 && pane.is_some() {
        expect_ok(
            "POST",
            "/api/reminders",
            Some(json!({"text": text, "due": due})),
            "reminder",
        )?
    } else if (200..=299).contains(&status) {
        reminder
    } else {
        return Err(fail(
            1,
            reminder["error"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("tb serve answered {status}")),
        ));
    };
    Ok(format!("reminder {}", reminder["id"]))
}

fn command_update(args: &[String]) -> Step<String> {
    let text = args.join(" ");
    if text.trim().is_empty() {
        return Err(fail(2, "usage: tb update \"text\""));
    }
    let pane = pane()?;
    expect_ok(
        "POST",
        "/api/updates",
        Some(json!({"pane": pane, "text": text})),
        &format!("pane {pane}"),
    )?;
    Ok("update posted".to_string())
}

fn command_next(args: &[String]) -> Step<String> {
    let clear = args.len() == 1 && args[0] == "--clear";
    let usable = !args.is_empty() && !args.iter().any(|arg| arg.starts_with("--"));
    if !clear && !usable {
        return Err(fail(
            2,
            "usage: tb next \"Ticket | why it waits\" ... | tb next --clear",
        ));
    }
    let items: Vec<Value> = args
        .iter()
        .filter(|_| !clear)
        .map(|arg| {
            let (title, why) = arg.split_once('|').unwrap_or((arg, ""));
            json!({"title": title.trim(), "why": why.trim()})
        })
        .collect();
    let pane = pane()?;
    expect_ok(
        "POST",
        "/api/next",
        Some(json!({"pane": pane, "items": items})),
        &format!("pane {pane}"),
    )?;
    Ok(if clear {
        "up next cleared".to_string()
    } else {
        "up next saved".to_string()
    })
}

fn web_text(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn found_line(hit: &Value, offset_secs: i64) -> String {
    let field = |name: &str| hit[name].as_str().map(one_line).unwrap_or_default();
    let mut parts = vec![
        date_text_after_days(hit["at"].as_i64().unwrap_or(0), offset_secs, 0),
        field("group"),
        format!("{} {}", field("kind"), field("id")),
        field("title"),
        field("text"),
    ];
    parts.extend(
        hit["url"]
            .as_str()
            .map(|url| format!("{}{url}", base_url())),
    );
    parts.join("\t")
}

fn command_find(args: &[String]) -> Step<String> {
    let words = args.join(" ");
    if words.trim().is_empty() {
        return Err(fail(2, "usage: tb find <words>"));
    }
    let path = format!("/api/find?q={}", web_text(&words));
    let found = expect_ok("GET", &path, None, "find")?;
    let offset_secs = local_offset_secs();
    let lines: Vec<String> = found
        .as_array()
        .into_iter()
        .flatten()
        .map(|hit| found_line(hit, offset_secs))
        .collect();
    Ok(if lines.is_empty() {
        "Nothing found".to_string()
    } else {
        lines.join("\n")
    })
}

fn command_open() -> Step<String> {
    let url = base_url();
    std::process::Command::new("open")
        .arg(&url)
        .status()
        .map_err(|error| fail(1, format!("cannot open {url}: {error}")))?;
    Ok(url)
}

const MODEL_USAGE: &str = "usage: tb model [<model>] [<low|medium|high|xhigh|max>]";

fn command_model(args: &[String]) -> Step<String> {
    let mut chosen = expect_ok("GET", "/api/settings", None, "settings")?;
    let is_effort = |word: &str| crate::settings::EFFORTS.contains(&word);
    match args {
        [] => {}
        [effort] if is_effort(effort) => chosen["effort"] = json!(effort),
        [model] => chosen["model"] = json!(model),
        [model, effort] => {
            chosen["model"] = json!(model);
            chosen["effort"] = json!(effort);
        }
        _ => return Err(fail(2, MODEL_USAGE)),
    }
    if !args.is_empty() {
        let body = json!({"model": chosen["model"], "effort": chosen["effort"]});
        chosen = expect_ok("POST", "/api/settings", Some(body), "settings")?;
    }
    Ok(format!(
        "{} {}",
        chosen["model"].as_str().unwrap_or(""),
        chosen["effort"].as_str().unwrap_or("")
    ))
}

const FIRST_MATE_HERDR_SESSION: &str = "taskboard";

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TB_HOME") {
        return dir.into();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".taskboard2")
}

const SECONDS_PER_DAY: i64 = 86_400;

pub fn eta_from_clock(now: i64, offset_secs: i64, clock: &str) -> anyhow::Result<i64> {
    let bytes = clock.as_bytes();
    let shaped = bytes.len() == 5
        && bytes[2] == b':'
        && [0, 1, 3, 4]
            .iter()
            .all(|index| bytes[*index].is_ascii_digit());
    if !shaped {
        anyhow::bail!("time must look like HH:MM, for example 16:00");
    }
    let hours: i64 = clock[0..2].parse()?;
    let minutes: i64 = clock[3..5].parse()?;
    if hours > 23 || minutes > 59 {
        anyhow::bail!("time must be between 00:00 and 23:59");
    }
    let local_now = now + offset_secs;
    let mut local_target =
        local_now.div_euclid(SECONDS_PER_DAY) * SECONDS_PER_DAY + hours * 3600 + minutes * 60;
    if local_target <= local_now {
        local_target += SECONDS_PER_DAY;
    }
    Ok(local_target - offset_secs)
}

fn local_offset_secs() -> i64 {
    let zone = std::process::Command::new("date")
        .arg("+%z")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default();
    let digits = zone.get(1..5).and_then(|text| text.parse::<i64>().ok());
    match (zone.get(..1), digits) {
        (Some("+"), Some(value)) => (value / 100 * 3600) + (value % 100 * 60),
        (Some("-"), Some(value)) => -((value / 100 * 3600) + (value % 100 * 60)),
        _ => 0,
    }
}

fn date_text_after_days(now: i64, offset_secs: i64, days: i64) -> String {
    let day_number = (now + offset_secs).div_euclid(SECONDS_PER_DAY) + days;
    let shifted = day_number + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn serve(args: &[String]) -> i32 {
    let port = flag(args, "--port")
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let mut config = Config::new(&data_dir());
    config.check_repo_folders = true;
    config.max_running = usize::MAX;
    config.min_free_percent = 12;
    config.total_ram_mb = total_ram_mb();
    config.history_file = config.home_dir.join(".claude").join("history.jsonl");
    config.guess_command = crate::guess::small_call();
    config.wake = Arc::new(crate::system::MacWake);
    if let Some(model) = std::env::var("TB_MODEL")
        .ok()
        .filter(|model| !model.is_empty())
    {
        config.model = model;
    }
    let deps = Deps {
        herdr: Arc::new(CliHerdr::new()),
        memory: Arc::new(MacMemory),
        lavish: Arc::new(LavishCli),
        notifier: Arc::new(MacNotifier),
        clock: Arc::new(SystemClock),
        processes: Arc::new(crate::system::PsTable),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("tb: {error}");
            return 1;
        }
    };
    let result = runtime.block_on(async move {
        let app = App::with_mate_herdr(
            config,
            deps,
            Arc::new(CliHerdr::with_session(FIRST_MATE_HERDR_SESSION)),
        )?;
        app.retire_legacy_first_mates().await;
        eprintln!("tb serve on http://127.0.0.1:{port}");
        crate::server::serve(app, port).await
    });
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("tb: {error:#}");
            1
        }
    }
}

const USAGE: &str = "usage:
  tb serve [--port N]                 run the board (127.0.0.1)
  tb open                             open the board in the browser
  tb go [--in <project>] [--force] <prompt>
                                      send work from anywhere, the board finds the project
  tb new <title> [--repo D] [--prompt T]
  tb job --file <job.json>            parts: [{title, scope, goal, done_check}]
  tb list [--group ID] | tb status
  tb send <id> <text> | tb done <id> | tb read <id> [--lines N]
  tb find <words>                     pages and agents with all these words, newest first
  tb mate                             start (or show) the First mate
  tb priority <id> top|up|down | tb priority --group <id> top|up|down
  tb stop <id> | tb stop --all | tb resume <id> | tb resume --all
  tb pause [<id>] [\"why\"]             stop a ticket and keep it for later (no id: this pane)
  tb resume <id> [\"message\"]          continue it, and send Claude the message
  tb resume <id>                      on a Done ticket: bring it back from History
  tb remind \"text\" [--due YYYY-MM-DD|tomorrow] | tb remind clear <id>
  tb group list | rename <id> <name> | merge <into> <from> | delete <id>
  tb model [<model>] [<effort>]       the model of new sessions, for example: tb model claude-opus-5-6 high
  tb hooks install | uninstall        Claude Code hooks in ~/.claude/settings.json
  inside a session: tb phase <planning|working|reviewing|final> [--page F]
                    tb title \"text\"     name this pane's card after the current task
                    tb waiting [--page F] [-- <wait command>]
                    tb eta HH:MM        when you expect to finish (local time)
                    tb update \"text\"    First mate only: a note for the board bar
                    tb next \"Ticket | why it waits\" ... | tb next --clear
                                        orchestrator only: the tickets that wait
  tb hook                             (called by Claude Code hooks)
  tb rest <claude session> <model> <effort>
                                      (the waiting line of a sleeping run)";

fn print(result: Step<String>) -> i32 {
    match result {
        Ok(text) => {
            if !text.is_empty() {
                println!("{text}");
            }
            0
        }
        Err(failure) => {
            eprintln!("tb: {}", failure.message);
            failure.code
        }
    }
}

pub fn main(args: Vec<String>) -> i32 {
    let rest = args.get(2..).unwrap_or(&[]);
    match args.get(1).map(String::as_str) {
        Some("serve") => serve(rest),
        Some("hook") => crate::hook::hook(),
        Some("rest") => crate::sleep::rest(rest),
        Some("model") => print(command_model(rest)),
        Some("go") => print(command_go(rest)),
        Some("new") => print(command_new(rest)),
        Some("job") => print(command_job(rest)),
        Some("list") => print(command_list(rest)),
        Some("status") => print(command_status()),
        Some("phase") => print(command_phase(rest)),
        Some("title") => print(command_title(rest)),
        Some("waiting") => match command_waiting(rest) {
            Ok(code) => code,
            Err(failure) => {
                eprintln!("tb: {}", failure.message);
                failure.code
            }
        },
        Some("send") => print(command_send(rest)),
        Some("done") => print(command_done(rest)),
        Some("group") => print(command_group(rest)),
        Some("hooks") => print(command_hooks(rest)),
        Some("open") => print(command_open()),
        Some("mate") => print(command_mate()),
        Some("priority") => print(command_priority(rest)),
        Some("stop") => print(command_stop_or_resume(rest, "stop", "stopped")),
        Some("pause") => print(command_pause(rest)),
        Some("resume") => print(command_stop_or_resume(rest, "resume", "resumed")),
        Some("eta") => print(command_eta(rest)),
        Some("remind") => print(command_remind(rest)),
        Some("update") => print(command_update(rest)),
        Some("next") => print(command_next(rest)),
        Some("read") => print(command_read(rest)),
        Some("find") => print(command_find(rest)),
        Some("help") | Some("--help") | Some("-h") => {
            println!("{USAGE}");
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::date_text_after_days;

    #[test]
    fn tomorrow_is_the_next_local_calendar_day() {
        let now = 1_796_698_800;
        assert_eq!(date_text_after_days(now, 25_200, 1), "2026-12-09");
        assert_eq!(date_text_after_days(now, 25_200, 0), "2026-12-08");
        assert_eq!(
            date_text_after_days(1_798_675_200 - 86_400, 0, 1),
            "2026-12-31"
        );
        assert_eq!(date_text_after_days(1_798_675_200, 0, 1), "2027-01-01");
        assert_eq!(date_text_after_days(1_709_078_400, 0, 1), "2024-02-29");
        assert_eq!(date_text_after_days(1_709_164_800, 0, 1), "2024-03-01");
    }
}
