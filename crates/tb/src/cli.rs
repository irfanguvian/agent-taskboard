use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::herdr::CliHerdr;
use crate::store::shell_quote;
use crate::system::{LavishCli, MacMemory, MacNotifier, SystemClock};
use crate::{App, Config, Deps};

pub const DEFAULT_PORT: u16 = 7777;
const HOOK_EVENTS: [&str; 5] = [
    "SessionStart",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "UserPromptSubmit",
];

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

fn pane() -> Step<String> {
    std::env::var("HERDR_PANE_ID").map_err(|_| {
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

fn session_line(session: &Value) -> String {
    let marker = if session["queued"] == true {
        "queued".to_string()
    } else if session["waiting"] == true {
        "waiting".to_string()
    } else {
        session["state"].as_str().unwrap_or("-").to_string()
    };
    format!(
        "{}\t{}\t{}\t{}",
        session["id"],
        session["phase"].as_str().unwrap_or(""),
        marker,
        session["title"].as_str().unwrap_or("")
    )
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
        Some(json!({"title": title, "repo": absolute_page(&repo), "prompt": prompt})),
        "session",
    )?;
    Ok(format!("session {} queued", session["id"]))
}

fn command_job(args: &[String]) -> Step<String> {
    let file = flag(args, "--file").ok_or_else(|| fail(2, "usage: tb job --file <job.json>"))?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| fail(1, format!("cannot read {file}: {error}")))?;
    let body: Value = serde_json::from_str(&text)
        .map_err(|error| fail(1, format!("{file} is not valid JSON: {error}")))?;
    let job = expect_ok("POST", "/api/jobs", Some(body), "job")?;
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

fn command_status() -> Step<String> {
    let status = expect_ok("GET", "/api/status", None, "status")?;
    Ok(format!(
        "running {}/{} queued {} waiting {} ram {}%",
        status["running"],
        status["max_running"],
        status["queued"],
        status["waiting"],
        status["ram_free_percent"]
    ))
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
        Some(other) => Err(fail(
            2,
            format!("unknown: tb group {other} (list, rename, merge)"),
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
            let mut entry =
                json!({"hooks": [{"type": "command", "command": command, "timeout": 5}]});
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

fn command_open() -> Step<String> {
    let url = base_url();
    std::process::Command::new("open")
        .arg(&url)
        .status()
        .map_err(|error| fail(1, format!("cannot open {url}: {error}")))?;
    Ok(url)
}

pub fn hook() -> i32 {
    let Ok(pane) = std::env::var("HERDR_PANE_ID") else {
        return 0;
    };
    let mut input = String::new();
    if std::io::stdin()
        .take(1 << 20)
        .read_to_string(&mut input)
        .is_err()
    {
        return 0;
    }
    let Ok(event) = serde_json::from_str::<Value>(&input) else {
        return 0;
    };
    let _ = post_json(
        &base_url(),
        "/api/hook",
        &json!({"pane": pane, "event": event}),
        Duration::from_millis(600),
    );
    0
}

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TB_HOME") {
        return dir.into();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    Path::new(&home).join(".taskboard2")
}

pub fn serve(args: &[String]) -> i32 {
    let port = flag(args, "--port")
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let deps = Deps {
        herdr: Arc::new(CliHerdr::new()),
        memory: Arc::new(MacMemory),
        lavish: Arc::new(LavishCli),
        notifier: Arc::new(MacNotifier),
        clock: Arc::new(SystemClock),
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
        let app = App::new(Config::new(&data_dir()), deps)?;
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
  tb new <title> [--repo D] [--prompt T]
  tb job --file <job.json>            parts: [{title, scope, goal, done_check}]
  tb list [--group ID] | tb status
  tb send <id> <text> | tb done <id> | tb read <id> [--lines N]
  tb mate                             start (or show) the First mate
  tb group list | rename <id> <name> | merge <into> <from>
  tb hooks install | uninstall        Claude Code hooks in ~/.claude/settings.json
  inside a session: tb phase <planning|working|reviewing|final> [--page F]
                    tb waiting [--page F] [-- <wait command>]
  tb hook                             (called by Claude Code hooks)";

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
        Some("hook") => hook(),
        Some("new") => print(command_new(rest)),
        Some("job") => print(command_job(rest)),
        Some("list") => print(command_list(rest)),
        Some("status") => print(command_status()),
        Some("phase") => print(command_phase(rest)),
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
        Some("read") => print(command_read(rest)),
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
