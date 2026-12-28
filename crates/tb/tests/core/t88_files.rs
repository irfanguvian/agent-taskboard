use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app_with};
use crate::runs::{pane_hook, start_event};

const PANE: &str = "w9:p1";
const TALK: &str = "talk-1";

struct Home {
    t: TestApp,
    who: String,
}

impl Home {
    fn path(&self, inside: &str) -> PathBuf {
        self.t.dir.path().join("home").join(inside)
    }

    fn write(&self, inside: &str, text: &str) {
        let file = self.path(inside);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn write_hours_ago(&self, inside: &str, hours: u64) {
        self.write(inside, "old");
        let time = SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = fs::File::options().write(true).open(self.path(inside));
        file.unwrap().set_modified(time).unwrap();
    }

    fn event(&self, name: &str, more: Value) -> Value {
        let mut event = json!({
            "hook_event_name": name,
            "session_id": TALK,
            "cwd": self.path("shop/api"),
            "transcript_path": self.path("talk.jsonl"),
        });
        let fields = event.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        event
    }

    async fn answer(&self, words: &str) {
        let event = self.event("Stop", json!({"last_assistant_message": words}));
        pane_hook(&self.t, "p1", event).await;
    }

    async fn list(&self) -> Vec<Value> {
        let (status, list) = self.t.get(&format!("/api/files/of{}", self.who)).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list.as_array().unwrap().clone()
    }

    async fn titles_when(&self, count: usize) -> Vec<String> {
        for _ in 0..60 {
            if self.list().await.len() >= count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let list = self.list().await;
        let titles = list.iter().map(|file| file["title"].as_str().unwrap());
        titles.map(str::to_string).collect()
    }

    async fn id_of(&self, title: &str) -> i64 {
        let list = self.list().await;
        let file = list.iter().find(|file| file["title"] == title).unwrap();
        file["id"].as_i64().unwrap()
    }
}

fn look(url: &str) -> (String, String) {
    let reply = std::process::Command::new("curl")
        .args(["-si", "-m", "10", url])
        .output();
    let text = String::from_utf8(reply.unwrap().stdout).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.to_string(), body.to_string())
}

async fn home() -> Home {
    let mut opener = PathBuf::new();
    let t = test_app_with(|config| {
        let folder = config.data_dir.clone();
        config.home_dir = folder.join("home");
        opener = folder.join("opener");
        config.opener = opener.clone();
    });
    fs::write(&opener, "#!/bin/sh\nprintf '%s' \"$1\" > \"$0.asked\"\n").unwrap();
    fs::set_permissions(&opener, fs::Permissions::from_mode(0o755)).unwrap();
    let ticket = t.started_session("Mail for parcels", "/work/shop").await;
    let who = format!("?session={}", ticket["id"]);
    pane_hook(&t, "p1", start_event(TALK, "startup")).await;
    let home = Home { t, who };
    home.write("talk.jsonl", "");
    home.write("shop/api/main.rs", "");
    home
}

#[tokio::test]
async fn f1_every_way_to_name_a_file_in_an_answer_puts_it_on_the_list() {
    let home = home().await;
    for file in [
        "shop/api/here.pdf",
        "shop/docs/above.pdf",
        "tilde.pdf",
        "shop/full.pdf",
        "Two Words/a report.pdf",
        "Two Words/bare line.pdf",
        "Two Words/first of two.pdf",
        "Two Words/second of two.pdf",
        "shop/api/my report.pdf",
        "shop/api/line.pdf",
        "shop/api/link.pdf",
        ".herdr/worktrees/shop/tb-1/tree.pdf",
    ] {
        home.write(file, "%PDF");
    }
    let full = |inside: &str| home.path(inside).display().to_string();
    home.answer(&format!(
        "Verdict: DONE. See here.pdf, **docs/above.pdf** and ~/tilde.pdf.\n- {}\n- `{}`\n- {}\n(line.pdf:12) [the link](link.pdf) {}\nSaved {} and {}, also [mine](my%20report.pdf).",
        full("shop/full.pdf"),
        full("Two Words/a report.pdf"),
        full("Two Words/bare line.pdf"),
        full(".herdr/worktrees/shop/tb-1/tree.pdf"),
        full("Two Words/first of two.pdf"),
        full("Two Words/second of two.pdf"),
    ))
    .await;
    let mut titles = home.titles_when(12).await;
    titles.sort();
    let known = [
        "a report.pdf",
        "above.pdf",
        "bare line.pdf",
        "first of two.pdf",
        "full.pdf",
        "here.pdf",
        "line.pdf",
        "link.pdf",
        "my report.pdf",
        "second of two.pdf",
        "tilde.pdf",
        "tree.pdf",
    ];
    assert_eq!(titles, known);
}

#[tokio::test]
async fn f1_a_file_that_is_written_is_on_the_list_without_a_word_about_it() {
    let home = home().await;
    home.write("shop/api/notes.md", "no heading");
    let written = json!({
        "tool_name": "Write",
        "agent_id": "helper-1",
        "tool_input": {"file_path": home.path("shop/api/notes.md")},
    });
    let mut events = home.t.app.subscribe();
    for heard in [1, 0] {
        let event = home.event("PostToolUse", written.clone());
        pane_hook(&home.t, "p1", event).await;
        assert_eq!(home.titles_when(1).await, ["notes.md"]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let topics = std::iter::from_fn(|| events.try_recv().ok());
        assert_eq!(topics.filter(|topic| topic == "files").count(), heard);
    }
}

#[tokio::test]
async fn f2_a_file_that_is_not_a_result_of_this_agent_stays_off_the_list() {
    let home = home().await;
    home.write_hours_ago("shop/api/old.md", 2);
    home.write("shop/api/words.txt", "text");
    home.write("shop/api/.env", "KEY=1");
    home.write("shop/api/.env.md", "KEY=1");
    home.write(".ssh/keys.md", "key");
    home.write("shop/secret.md", "secret");
    symlink(home.path("shop/secret.md"), home.path("shop/api/linked.md")).unwrap();
    symlink(home.path(".ssh"), home.path("shop/api/folder")).unwrap();
    home.write("shop/api/good.md", "good");
    let names = "old.md gone.md words.txt .env .env.md ~/.ssh/keys.md linked.md folder/keys.md";
    home.answer(&format!("{names} good.md")).await;
    assert_eq!(home.titles_when(1).await, ["good.md"]);

    let written =
        json!({"tool_name": "Write", "tool_input": {"file_path": home.path(".ssh/keys.md")}});
    pane_hook(&home.t, "p1", home.event("PostToolUse", written)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(home.titles_when(1).await, ["good.md"]);
}

#[tokio::test]
async fn f2_an_own_session_has_its_own_files_and_not_those_of_another_agent() {
    let home = home().await;
    home.t
        .herdr
        .set_panes(&[(PANE, "/work/shop", "Own", AgentState::Working)]);
    home.write("shop/api/ticket.md", "");
    home.write("shop/api/own.md", "");
    home.answer("ticket.md").await;
    let mut event = home.event("Stop", json!({"last_assistant_message": "own.md"}));
    event["session_id"] = json!("talk-2");
    pane_hook(&home.t, PANE, event).await;
    assert_eq!(home.titles_when(1).await, ["ticket.md"]);
    let who = format!("?pane={PANE}");
    let own = Home { who, ..home };
    assert_eq!(own.titles_when(1).await, ["own.md"]);
}

#[tokio::test]
async fn f3_the_newest_file_is_first_with_its_heading_and_a_deleted_one_leaves() {
    let home = home().await;
    home.write(
        "shop/docs/verdicts/first.md",
        "---\nid: x\n---\n\n# Verdict: `v2.3` rerun\n",
    );
    std::thread::sleep(Duration::from_millis(1100));
    home.write("shop/api/table.csv", "a,b");
    home.answer("docs/verdicts/first.md table.csv").await;
    assert_eq!(
        home.titles_when(2).await,
        ["table.csv", "Verdict: v2.3 rerun"]
    );
    let list = home.list().await;
    let shown = ["kind", "folder"].map(|name| list[1][name].as_str().unwrap());
    assert_eq!(shown, ["md", "docs/verdicts"]);
    assert_eq!(list[0]["kind"], "csv");

    let id = home.id_of("Verdict: v2.3 rerun").await;
    fs::remove_file(home.path("shop/docs/verdicts/first.md")).unwrap();
    assert_eq!(home.titles_when(1).await, ["table.csv"]);
    let (status, _) = home.t.raw("GET", &format!("/api/files/{id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f4_an_md_file_is_a_readable_page_where_no_script_can_run() {
    let home = home().await;
    let url = home.t.serve().await;
    home.write("shop/api/shots/a.png", "png");
    home.write("shop/api/shots/step 1.png", "png");
    home.write("shop/api/shots/big.png", "");
    let big = fs::File::options()
        .write(true)
        .open(home.path("shop/api/shots/big.png"));
    big.unwrap().set_len(40 * 1024 * 1024).unwrap();
    home.write("shop/api/.keys/b.png", "png");
    home.write(
        "shop/api/page.md",
        "# Result\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n![shot](shots/a.png) ![big](shots/big.png) ![one](shots/step%201.png) ![key](.keys/b.png)\n\n<script>alert(1)</script>\n",
    );
    home.answer("page.md").await;
    home.titles_when(1).await;
    let id = home.id_of("Result").await;
    let (head, body) = look(&format!("{url}/api/files/{id}"));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        head.contains("content-type: text/html; charset=utf-8"),
        "{head}"
    );
    let policy = "content-security-policy: sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:\r\n";
    assert!(head.contains(policy), "{head}");
    assert!(body.contains("<title>Result</title>"), "{body}");
    assert!(body.contains("<h1>Result</h1>"), "{body}");
    assert!(body.contains("<td>1</td><td>2</td>"), "{body}");
    assert_eq!(
        body.matches("data:image/png;base64,cG5n").count(),
        2,
        "{body}"
    );
    assert!(body.contains("src=\"shots/big.png\""), "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f4_a_pdf_is_sent_as_it_is_and_a_table_opens_in_its_app_only_when_asked() {
    let home = home().await;
    home.write("shop/api/a.pdf", "%PDF-1.7 bytes");
    home.write("shop/api/b.xlsx", "sheet");
    home.write("shop/api/c.docx", "words");
    home.answer("a.pdf b.xlsx c.docx").await;
    home.titles_when(3).await;
    let url = home.t.serve().await;
    let pdf = format!("/api/files/{}", home.id_of("a.pdf").await);
    let (head, body) = look(&format!("{url}{pdf}"));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("content-type: application/pdf\r\n"), "{head}");
    assert_eq!(body, "%PDF-1.7 bytes");

    let asked = home.t.dir.path().join("opener.asked");
    for name in ["b.xlsx", "c.docx"] {
        let table = format!("/api/files/{}", home.id_of(name).await);
        let seen = home.t.raw("GET", &table, None).await;
        assert_eq!(seen.0, StatusCode::NOT_FOUND);
        assert!(!asked.exists(), "a look opened the app");
        let (status, reply) = home.t.post(&format!("{table}/open"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let file = home.path("shop/api").join(name).canonicalize().unwrap();
        let opened = fs::read_to_string(&asked).unwrap();
        assert_eq!(opened, file.display().to_string());
        fs::remove_file(&asked).unwrap();
    }
}

#[tokio::test]
async fn f4_a_number_on_no_list_and_a_file_that_became_a_link_open_nothing() {
    let home = home().await;
    home.write("shop/api/a.md", "");
    home.write("shop/api/b.csv", "");
    home.answer("a.md b.csv").await;
    home.titles_when(2).await;
    let (page, table) = (home.id_of("a.md").await, home.id_of("b.csv").await);
    for (file, target) in [
        ("shop/api/a.md", "shop/other.md"),
        ("shop/api/b.csv", "shop/other.csv"),
    ] {
        home.write(target, "other");
        fs::remove_file(home.path(file)).unwrap();
        symlink(home.path(target), home.path(file)).unwrap();
    }
    home.write("shop/api/c.md", "");
    home.answer("c.md").await;
    home.titles_when(1).await;
    let deleted = home.id_of("c.md").await;
    let session: i64 = home.who["?session=".len()..].parse().unwrap();
    let done = format!("/api/sessions/{session}/done");
    assert_eq!(home.t.post(&done, json!({})).await.0, StatusCode::OK);
    let ids = json!({"ids": [session]});
    let forget = home.t.post("/api/history/delete", ids).await;
    assert_eq!(forget.0, StatusCode::OK, "{}", forget.1);
    let herdr = &home.t.herdr;
    herdr.set_panes(&[(PANE, "/work/shop", "Own", AgentState::Working)]);
    home.write("shop/api/own.md", "");
    let mut event = home.event("Stop", json!({"last_assistant_message": "own.md"}));
    event["session_id"] = json!("talk-2");
    pane_hook(&home.t, PANE, event).await;
    let who = format!("?pane={PANE}");
    let home = Home { who, ..home };
    home.titles_when(1).await;
    let closed = home.id_of("own.md").await;
    home.t.herdr.set_panes(&[]);
    home.t.app.poll().await;
    for id in [page, table, deleted, closed, 999] {
        let look = home.t.raw("GET", &format!("/api/files/{id}"), None).await;
        assert_eq!(look.0, StatusCode::NOT_FOUND, "{id}");
        let open = home
            .t
            .post(&format!("/api/files/{id}/open"), json!({}))
            .await;
        assert_eq!(open.0, StatusCode::NOT_FOUND, "{id}");
    }
    assert!(!home.t.dir.path().join("opener.asked").exists());
}
