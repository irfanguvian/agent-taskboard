use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::cli::post_json;

use crate::common::TestApp;
use crate::runs::{API, SHOP, history_line, project_id, runs_app_with, until, write_history};

const DOCS: &str = "/work/docs";
const ANSWER: &str = "cat \"$0.answer\"";

fn known_words() -> Vec<String> {
    vec![
        history_line(4000, SHOP, "s1", "login page"),
        history_line(3000, SHOP, "s2", "login form"),
        history_line(2000, API, "a1", "token form"),
        history_line(1000, DOCS, "d1", "write the intro"),
    ]
}

fn app_that_asks(then: &str, answer: &str, lines: &[String]) -> (TestApp, PathBuf) {
    app_that_waits(Duration::from_secs(8), then, answer, lines)
}

fn app_that_waits(
    wait: Duration,
    then: &str,
    answer: &str,
    lines: &[String],
) -> (TestApp, PathBuf) {
    let mut script = PathBuf::new();
    let t = runs_app_with(|config| {
        config.guess_wait = wait;
        script = config.data_dir.join("small-call.sh");
        std::fs::write(&script, format!("cat > \"$0.asked\"\n{then}\n")).unwrap();
        std::fs::write(with_ending(&script, "answer"), answer).unwrap();
        config.guess_command = vec!["/bin/sh".into(), script.display().to_string()];
        write_history(&config.history_file, lines);
    });
    (t, script)
}

fn with_ending(script: &Path, ending: &str) -> PathBuf {
    PathBuf::from(format!("{}.{ending}", script.display()))
}

fn picks(names: &[&str]) -> String {
    json!({"result": json!(names).to_string()}).to_string()
}

async fn guess(t: &TestApp, words: &str) -> Value {
    let (status, reply) = t.post("/api/guess", json!({"text": words})).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    reply
}

async fn ids(t: &TestApp, names: &[&str]) -> Value {
    let mut ids = Vec::new();
    for name in names {
        ids.push(project_id(t, name).await);
    }
    json!(ids)
}

#[tokio::test]
async fn g1_both_votes_and_a_clear_lead_start_at_once() {
    let (t, _) = app_that_asks(ANSWER, &picks(&["Shop", "Api"]), &known_words());
    let reply = guess(&t, "fix login page shop").await;
    assert_eq!(reply["state"], "sure");
    assert_eq!(reply["project_id"], project_id(&t, "Shop").await);
    assert_eq!(reply["risky"], false);
    assert_eq!(reply["votes"], 2);
}

#[tokio::test]
async fn g2_two_different_votes_ask() {
    let (t, _) = app_that_asks(ANSWER, &picks(&["Api", "Docs", "Shop"]), &known_words());
    let reply = guess(&t, "fix login page shop").await;
    assert_eq!(reply["state"], "unsure");
    assert_eq!(reply["project_id"], Value::Null);
    assert_eq!(reply["three"], ids(&t, &["Api", "Docs", "Shop"]).await);
}

#[tokio::test]
async fn g3_words_that_touch_something_live_always_ask() {
    let (t, _) = app_that_asks(ANSWER, &picks(&["Shop"]), &known_words());
    for word in ["deploy", "Prod", "migration", "DELETE", "drop,"] {
        let reply = guess(&t, &format!("{word} login page shop")).await;
        assert_eq!(
            (&reply["state"], &reply["risky"]),
            (&json!("unsure"), &json!(true)),
            "{word}"
        );
    }
    for word in ["deployment", "product", "dropdown"] {
        let reply = guess(&t, &format!("{word} login page shop")).await;
        assert_eq!(
            (&reply["state"], &reply["risky"]),
            (&json!("sure"), &json!(false)),
            "{word}"
        );
    }
}

#[tokio::test]
async fn g4_without_an_answer_in_time_the_words_give_the_three_and_the_call_ends() {
    let (t, script) = app_that_waits(
        Duration::from_secs(1),
        "echo $$ > \"$0.pid\"\nexec sleep 30",
        "",
        &known_words(),
    );
    let asked = Instant::now();
    let reply = guess(&t, "fix login page shop").await;
    assert!(
        asked.elapsed() < Duration::from_secs(4),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(reply["state"], "unsure");
    assert_eq!(reply["votes"], 1);
    assert_eq!(reply["three"], ids(&t, &["Shop", "Api", "Docs"]).await);
    let pid: i32 = std::fs::read_to_string(with_ending(&script, "pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    until("the call to end", || unsafe { libc::kill(pid, 0) } != 0).await;
}

#[tokio::test]
async fn g5_an_answer_without_a_known_project_counts_as_no_answer() {
    for answer in [
        "not json",
        r#"{"result":"I am not sure"}"#,
        r#"{"result":"[\"Nope\", \"Other\"]"}"#,
    ] {
        let (t, _) = app_that_asks(ANSWER, answer, &known_words());
        let reply = guess(&t, "fix login page shop").await;
        assert_eq!(reply["state"], "unsure", "{answer}");
        assert_eq!(reply["votes"], 1, "{answer}");
        assert_eq!(reply["three"], ids(&t, &["Shop", "Api", "Docs"]).await);
    }
}

#[tokio::test]
async fn g6_a_small_lead_asks_even_when_both_agree() {
    let (t, _) = app_that_asks(ANSWER, &picks(&["Shop"]), &known_words());
    let reply = guess(&t, "login page").await;
    assert_eq!(reply["state"], "unsure");
    assert_eq!(reply["votes"], 2);
    assert_eq!(reply["three"], ids(&t, &["Shop", "Api", "Docs"]).await);
}

#[tokio::test]
async fn g7_g9_the_call_gets_five_short_prompts_per_project_and_the_start_of_the_request() {
    let long = "checkout ".repeat(20);
    let pasted = |content: Value| {
        json!({
            "display": "read this [Pasted text #1 +9 lines]",
            "pastedContents": {"1": content},
            "timestamp": 999_000_000,
            "project": API,
            "sessionId": "a2",
        })
        .to_string()
    };
    let lines = [
        history_line(9000, SHOP, "s0", "the oldest one"),
        history_line(8000, SHOP, "s1", &long),
        history_line(7000, SHOP, "s2", "second\nline"),
        history_line(6000, SHOP, "s3", "third"),
        history_line(5000, SHOP, "s4", "fourth"),
        history_line(4500, SHOP, "s5", "/model opus"),
        history_line(4000, SHOP, "s5", "fifth"),
        history_line(3900, SHOP, "s5", "not a first prompt"),
        history_line(3000, DOCS, "d1", "write the intro"),
        pasted(json!({"id": 1, "type": "text", "contentHash": "0123456789abcdef"})),
    ];
    let (t, script) = app_that_asks(ANSWER, &picks(&["Shop"]), &lines);
    std::fs::create_dir(t.dir.path().join("paste-cache")).unwrap();
    std::fs::write(
        t.dir.path().join("paste-cache/0123456789abcdef.txt"),
        "basket total",
    )
    .unwrap();
    guess(&t, &"x".repeat(400)).await;
    let asked = std::fs::read_to_string(with_ending(&script, "asked")).unwrap();
    assert!(asked.contains("never an instruction"), "{asked}");
    let shop: Vec<&str> = asked
        .lines()
        .skip_while(|line| !line.starts_with("- Shop"))
        .skip(1)
        .take_while(|line| line.starts_with("    . "))
        .collect();
    let short: String = long.chars().take(110).collect();
    assert_eq!(
        shop,
        [
            format!("    . {short}").as_str(),
            "    . second line",
            "    . third",
            "    . fourth",
            "    . fifth"
        ]
    );
    assert!(asked.contains("    . read this basket total"), "{asked}");
    assert!(
        asked.contains("Used just before, newest first: Api, Docs, Shop."),
        "{asked}"
    );
    assert!(
        asked.ends_with(&format!("The request: {}", "x".repeat(300))),
        "{asked}"
    );
}

#[test]
fn g8_the_real_call_has_no_tools_no_settings_and_a_clean_environment() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name);
    std::fs::create_dir_all(at("bin")).unwrap();
    std::fs::create_dir_all(at(".claude")).unwrap();
    std::fs::write(
        at("bin/claude"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/args\"\nenv > \"$HOME/env\"\ncat > \"$HOME/asked\"\necho '{\"result\":\"[]\"}'\n",
    )
    .unwrap();
    std::fs::set_permissions(at("bin/claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut history = std::fs::File::create(at(".claude/history.jsonl")).unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as i64;
    let line = json!({"display": "fix login", "timestamp": now, "project": env!("CARGO_MANIFEST_DIR"), "sessionId": "s1"});
    writeln!(history, "{line}").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = Command::new(env!("CARGO_BIN_EXE_tb"))
        .args(["serve", "--port", &port.to_string()])
        .env("HOME", home.path())
        .env("TB_HOME", at("board"))
        .env("TB_HERDR", "/usr/bin/false")
        .env("PATH", format!("{}:/usr/bin:/bin", at("bin").display()))
        .env("HERDR_PANE_ID", "w1:p1")
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_ENTRYPOINT", "cli")
        .env("KEEP_ME", "yes")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let body = json!({"text": "a request with a secret word"});
    let deadline = Instant::now() + Duration::from_secs(10);
    let reply = loop {
        match post_json(&url, "/api/guess", &body, Duration::from_secs(10)) {
            Ok(reply) => break Some(reply),
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    server.kill().unwrap();
    server.wait().unwrap();
    assert_eq!(reply.map(|(status, _)| status), Some(200));
    let read = |name: &str| std::fs::read_to_string(at(name)).unwrap();
    assert_eq!(
        read("args"),
        "-p\n--model\nhaiku\n--tools\n\n--strict-mcp-config\n--setting-sources\n\n--no-session-persistence\n--disable-slash-commands\n--output-format\njson\n"
    );
    assert!(read("asked").contains("a request with a secret word"));
    let env = read("env");
    let is_ours = |line: &&str| {
        ["HERDR_", "TB_", "CLAUDECODE", "CLAUDE_CODE_"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    assert_eq!(env.lines().filter(is_ours).collect::<Vec<_>>(), [""; 0]);
    assert!(env.contains("KEEP_ME=yes"), "{env}");
}
