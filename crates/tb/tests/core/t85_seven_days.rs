use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::StatusCode;
use rusqlite::Connection;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{TestApp, test_app_with};
use crate::runs::{SHOP, pane_hook, words_event};

pub const NOW: i64 = 1_000_000;
pub const DAY: i64 = 86_400;
const WEEK: i64 = 7 * DAY;
const LONG_AGO: i64 = NOW - 10 * DAY;
const LOCAL_HOST: (&str, &str) = ("host", "127.0.0.1:7788");
const KEY: &str = "a7c07bc3b984529c";
const HTML: &str = "<html><head><title>Mail &amp; plan</title><style>.a{color:red}</style></head><body><h1>Mail for parcels</h1><!-- hidden note --><p>Verdict: PASS. Every parcel gets a mail.</p><script>var hidden = '</p>';</script><img alt=\"Chart\" src=\"data:image/png;base64,AAAA\"><ul><li>First&nbsp;step</li><li>Second step</li></ul></body></html>";

fn time_at(secs: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs as u64)
}

pub fn write_at(file: &Path, text: &str, changed_at: i64) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
    set_time(file, changed_at);
}

fn set_time(file: &Path, changed_at: i64) {
    let opened = fs::File::options().write(true).open(file).unwrap();
    opened.set_modified(time_at(changed_at)).unwrap();
}

pub fn board(first_tidy_secs: i64) -> TestApp {
    test_app_with(|config| {
        config.lavish_state = config.data_dir.join("lavish-state.json");
        config.first_tidy_secs = first_tidy_secs;
    })
}

fn copy_of(t: &TestApp, key: &str) -> PathBuf {
    t.dir.path().join(format!("pages/lavish/{key}.html"))
}

pub struct Outside {
    pub key: String,
    file: PathBuf,
    pub status: &'static str,
    chat: Value,
}

fn outside(t: &TestApp, key: &str, html: &str, changed_at: i64) -> Outside {
    outside_at(t, &format!("work/{key}.html"), key, html, changed_at)
}

pub fn outside_at(t: &TestApp, place: &str, key: &str, html: &str, changed_at: i64) -> Outside {
    let file = t.dir.path().join(place);
    write_at(&file, html, changed_at);
    write_at(&copy_of(t, key), html, changed_at);
    Outside {
        key: key.to_string(),
        file,
        status: "open",
        chat: json!([]),
    }
}

pub fn lavish_knows(t: &TestApp, pages: &[&Outside]) {
    let sessions: serde_json::Map<String, Value> = pages
        .iter()
        .map(|page| {
            let url = format!("http://127.0.0.1:4387/session/{}", page.key);
            let entry = json!({"key": page.key, "file": page.file, "url": url, "status": page.status, "chat": page.chat});
            (page.key.clone(), entry)
        })
        .collect();
    let state = json!({"sessions": sessions}).to_string();
    fs::write(t.dir.path().join("lavish-state.json"), state).unwrap();
}

async fn listed(t: &TestApp) -> Vec<Value> {
    let (status, list) = t.get("/api/pages").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list.as_array().unwrap().clone()
}

async fn text_at(t: &TestApp, url: &str) -> String {
    let (status, headers, body) = t.send("GET", url, &[LOCAL_HOST], None).await;
    assert_eq!(status, StatusCode::OK, "{url}");
    assert_eq!(headers["content-security-policy"], "sandbox allow-scripts");
    String::from_utf8(body).unwrap()
}

fn database(t: &TestApp) -> Connection {
    Connection::open(t.dir.path().join("tb.db")).unwrap()
}

fn assert_only_words(body: &str) {
    let (words, code) = body.split_once("Data and Code of the Page").unwrap();
    for part in [
        "Mail for parcels",
        "Every parcel gets a mail.",
        "Chart",
        "Second step",
    ] {
        assert!(words.contains(part), "{part} is missing in {words}");
    }
    for part in ["color:red", "var hidden", "hidden note", "base64"] {
        assert!(!words.contains(part), "{part} is still in {words}");
    }
    assert!(
        code.contains("var hidden = &#39;&lt;/p&gt;&#39;;"),
        "{code}"
    );
}

async fn ticket_with_page(t: &TestApp) -> (i64, PathBuf) {
    t.started_session("Mail for parcels", "/work/repos/shop")
        .await;
    let page = t.dir.path().join("work/verdict.html");
    write_at(&page, HTML, NOW);
    let body = json!({"pane": "p1", "phase": "final", "page": page});
    let (status, session) = t.post("/api/phase", body).await;
    assert_eq!(status, StatusCode::OK, "{session}");
    let id = session["pages"][0]["id"].as_i64().unwrap();
    (id, t.dir.path().join(format!("pages/{id}.html")))
}

#[tokio::test]
async fn x1_a_page_of_seven_days_keeps_its_words_and_loses_its_file() {
    let t = board(0);
    let mut page = outside(&t, KEY, HTML, NOW - WEEK);
    page.chat = json!([
        {"role": "agent", "text": "Please read it", "at": "1970-01-02T00:00:00.000Z"},
        {"role": "user", "text": "Yes, <b>build</b> it", "at": "1970-01-02T01:00:00.000Z"},
    ]);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    assert!(page.file.exists(), "the file of the agent is not ours");

    let list = listed(&t).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["id"], format!("l{KEY}"));
    assert_eq!(list[0]["title"], "Mail & plan");
    assert_eq!(list[0]["state"], "text");
    assert_eq!(list[0]["at"], NOW - WEEK);
    assert_eq!(list[0]["goes_at"], Value::Null);

    let body = text_at(&t, &format!("/api/lavish/{KEY}")).await;
    assert_only_words(&body);
    assert!(body.contains("Yes, &lt;b&gt;build&lt;/b&gt; it"), "{body}");
    assert!(!body.contains("Please read it"), "{body}");
}

#[tokio::test]
async fn x1_his_answers_stay_when_the_page_starts_again_without_them() {
    let t = board(DAY);
    let mut page = outside(&t, KEY, HTML, LONG_AGO);
    page.chat =
        json!([{"role": "user", "text": "Yes, build it", "at": "1970-01-02T01:00:00.000Z"}]);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;

    page.chat = json!([]);
    lavish_knows(&t, &[&page]);
    write_at(&copy_of(&t, KEY), HTML, LONG_AGO + 1);
    t.advance(DAY);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    let body = text_at(&t, &format!("/api/lavish/{KEY}")).await;
    assert!(body.contains("Yes, build it"), "{body}");
}

#[tokio::test]
async fn x1_the_words_of_a_drawing_and_the_data_of_a_script_are_saved() {
    let t = board(0);
    let html = "<title>Costs</title><h1>Cost report</h1><svg aria-label=\"Two steps\"><title>Steps</title><text>Step 1: back up the <tspan>database</tspan></text></svg><p>More in <a href=\"https://example.com/costs?a=1&amp;b=2\">the sheet</a></p><table id=\"t\"></table><script>const rows = [['Oracle', '$40'], ['Harbor', '$12']];</script>";
    let page = outside(&t, KEY, html, NOW - WEEK);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    let body = text_at(&t, &format!("/api/lavish/{KEY}")).await;
    for part in [
        "<h1>Costs</h1>",
        "Two steps",
        "Step 1: back up the database",
        "the sheet (https://example.com/costs?a=1&amp;b=2)",
        "[&#39;Oracle&#39;, &#39;$40&#39;]",
    ] {
        assert!(body.contains(part), "{part} is missing in {body}");
    }
    for words in ["harbor%20$12", "back%20up%20database"] {
        let (_, found) = t.get(&format!("/api/find?q={words}")).await;
        assert_eq!(found[0]["id"], format!("l{KEY}"), "{words}: {found}");
    }
}

#[tokio::test]
async fn x1_newer_answers_are_added_to_the_ones_he_gave_before() {
    let t = board(DAY);
    let answers = |texts: &[&str], day: i64| -> Value {
        texts
            .iter()
            .map(|text| json!({"role": "user", "text": text, "at": format!("1970-01-0{day}T01:00:00.000Z")}))
            .collect()
    };
    let mut page = outside(&t, KEY, HTML, LONG_AGO);
    page.chat = answers(&["Yes, build it", "ok", "Use port 8080"], 2);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;

    page.chat = answers(&["ok", "Blue, please"], 3);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    t.advance(DAY);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    page.chat = answers(&["ok", "Blue, please", "Ship it"], 4);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;

    let body = text_at(&t, &format!("/api/lavish/{KEY}")).await;
    let given: Vec<&str> = body
        .split_once("<h2>Your Answers</h2>")
        .and_then(|(_, rest)| rest.split_once("<h2>"))
        .map(|(answers, _)| {
            answers
                .split("</p>")
                .map(|text| text.trim_start_matches("<p>"))
        })
        .unwrap()
        .filter(|text| !text.is_empty())
        .collect();
    let all = [
        "Yes, build it",
        "Use port 8080",
        "ok",
        "Blue, please",
        "Ship it",
    ];
    assert_eq!(given, all);
}

#[tokio::test]
async fn x1_the_verdict_of_a_finished_ticket_opens_as_text_after_seven_days() {
    let t = board(0);
    let (id, copy) = ticket_with_page(&t).await;
    t.advance(WEEK);
    write_at(&copy, HTML, NOW);
    t.app.tidy().await;
    assert!(copy.exists(), "the ticket is still open");

    t.post("/api/sessions/1/done", json!({})).await;
    write_at(&copy, HTML, NOW);
    t.app.tidy().await;
    assert!(!copy.exists());
    let list = listed(&t).await;
    assert_eq!(list[0]["state"], "text");
    assert_eq!(list[0]["title"], "Mail & plan");
    assert_eq!(list[0]["kind"], "verdict");
    assert_eq!(list[0]["session_id"], 1);
    let url = format!("/api/pages/{id}");
    assert_eq!(list[0]["url"], url.as_str());
    assert_only_words(&text_at(&t, &url).await);
}

#[tokio::test]
async fn x2_a_page_in_use_keeps_its_file() {
    let t = board(0);
    let open_agent = "11111111-2222-3333-4444-555555555555";
    let key = |place: usize| format!("{place:016x}");
    let mut pages: Vec<Outside> = (0..8)
        .map(|place| outside(&t, &key(place), HTML, LONG_AGO))
        .collect();
    set_time(&copy_of(&t, &key(0)), NOW - WEEK + 1);
    pages[1].chat = json!([{"role": "user", "text": "Go", "at": "1970-01-10T00:00:00.000Z"}]);
    pages[2].status = "feedback";
    pages[3].file = t.dir.path().join(open_agent).join("page.html");
    write_at(&pages[3].file, HTML, LONG_AGO);
    write_at(
        &copy_of(&t, &key(4)),
        "<title>Only a chart</title><img src=\"a.png\">",
        LONG_AGO,
    );
    pages[6].file = Path::new(SHOP).join(".lavish/plan.html");
    pages[7].file = PathBuf::from("/work/repos/harbor/docs/plan.html");
    lavish_knows(&t, &pages.iter().collect::<Vec<_>>());
    t.started_session("Build the harbor", "/work/repos/harbor")
        .await;
    t.herdr
        .set_panes(&[("w7:p1", SHOP, "Plan", AgentState::Working)]);
    let mut words = words_event("plan it");
    words["session_id"] = json!(open_agent);
    pane_hook(&t, "w7:p1", words).await;
    t.app.poll().await;
    text_at(&t, &format!("/api/lavish/{}", key(5))).await;

    t.app.tidy().await;
    for place in 0..8 {
        assert!(copy_of(&t, &key(place)).exists(), "page {place} is gone");
    }

    t.herdr.set_panes(&[]);
    t.post("/api/sessions/1/done", json!({})).await;
    t.app.poll().await;
    t.advance(WEEK);
    t.app.tidy().await;
    let left: Vec<usize> = (0..8)
        .filter(|place| copy_of(&t, &key(*place)).exists())
        .collect();
    assert_eq!(left, [2, 4]);
}

#[tokio::test]
async fn x2_the_file_stays_when_its_words_are_not_safe_in_the_database() {
    for trouble in [
        "CREATE TRIGGER no_save BEFORE INSERT ON page_records BEGIN SELECT RAISE(FAIL, 'disk is full'); END;",
        "CREATE TRIGGER cut_new AFTER INSERT ON page_records BEGIN UPDATE page_records SET text = 'cut' WHERE id = NEW.id; END;",
    ] {
        let t = board(0);
        let page = outside(&t, KEY, HTML, NOW - WEEK);
        lavish_knows(&t, &[&page]);
        database(&t).execute_batch(trouble).unwrap();
        t.app.tidy().await;
        assert!(copy_of(&t, KEY).exists(), "{trouble}");
        assert_eq!(listed(&t).await[0]["state"], "saved");
    }
}

#[tokio::test]
async fn x2_a_page_that_cannot_be_saved_as_a_whole_keeps_its_file() {
    let big_script = format!("<script>const all = '{}';</script>", "a ".repeat(200_000));
    for rest in ["<!-- never closed", "<script>never closed", &big_script] {
        let t = board(0);
        let html = format!("<title>Mail plan</title><p>Words</p>{rest}");
        let page = outside(&t, KEY, &html, NOW - WEEK);
        lavish_knows(&t, &[&page]);
        t.app.tidy().await;
        assert!(copy_of(&t, KEY).exists());
        let list = listed(&t).await;
        assert_eq!(list[0]["title"], "Mail plan");
        assert_eq!(list[0]["state"], "saved");
        assert_eq!(list[0]["goes_at"], Value::Null, "it never goes");
    }
}

#[tokio::test]
async fn x2_a_page_he_keeps_at_the_last_moment_stays() {
    let t = board(0);
    let page = outside(&t, KEY, HTML, NOW - WEEK);
    lavish_knows(&t, &[&page]);
    let keep = "CREATE TRIGGER keep_late AFTER INSERT ON page_records BEGIN UPDATE page_records SET kept = 1 WHERE id = NEW.id; END;";
    database(&t).execute_batch(keep).unwrap();
    t.app.tidy().await;
    assert!(copy_of(&t, KEY).exists());
}

#[tokio::test]
async fn x2_a_page_behind_a_linked_folder_is_not_ours() {
    let t = board(0);
    let page = outside(&t, KEY, HTML, NOW - WEEK);
    lavish_knows(&t, &[&page]);
    let ours = t.dir.path().join("pages/lavish");
    let elsewhere = t.dir.path().join("elsewhere");
    fs::rename(&ours, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &ours).unwrap();
    t.app.tidy().await;
    assert!(elsewhere.join(format!("{KEY}.html")).exists());
}

#[tokio::test]
async fn x3_a_deleted_page_comes_back_only_as_a_new_version() {
    let t = board(0);
    let page = outside(&t, KEY, HTML, NOW - WEEK);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    t.app.copy_lavish_pages().await;
    assert!(!copy_of(&t, KEY).exists());

    let soon = SystemTime::now() + Duration::from_secs(60);
    let file = fs::File::options().write(true).open(&page.file).unwrap();
    file.set_modified(soon).unwrap();
    t.app.copy_lavish_pages().await;
    assert!(copy_of(&t, KEY).exists());
    let list = listed(&t).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["state"], "saved");
}

#[tokio::test]
async fn x4_x5_a_kept_page_stays_and_the_others_say_when_they_go() {
    let t = board(0);
    let id = format!("l{KEY}");
    let page = outside(&t, KEY, HTML, NOW - 2 * DAY);
    lavish_knows(&t, &[&page]);
    assert_eq!(listed(&t).await[0]["goes_at"], NOW + 5 * DAY);

    for opened_after in [0, 1800] {
        t.advance(opened_after);
        text_at(&t, &format!("/api/lavish/{KEY}")).await;
        let goes_at = NOW + opened_after + WEEK;
        assert_eq!(listed(&t).await[0]["goes_at"], goes_at, "opened again");
    }

    let keep = |keep: bool| json!({"id": id, "keep": keep});
    let (status, reply) = t.post("/api/pages/keep", keep(true)).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let list = listed(&t).await;
    assert_eq!(list[0]["kept"], true);
    assert_eq!(list[0]["goes_at"], Value::Null);
    t.advance(30 * DAY);
    t.app.tidy().await;
    assert!(copy_of(&t, KEY).exists());

    let unknown = json!({"id": "l0000000000000000", "keep": true});
    assert_eq!(
        t.post("/api/pages/keep", unknown).await.0,
        StatusCode::NOT_FOUND
    );
    let strange = json!({"id": "../tb.db", "keep": true});
    assert_eq!(
        t.post("/api/pages/keep", strange).await.0,
        StatusCode::NOT_FOUND
    );

    t.post("/api/pages/keep", keep(false)).await;
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    assert_eq!(
        t.post("/api/pages/keep", keep(true)).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn x5_x6_nothing_goes_on_the_first_day_and_the_words_are_safe_before() {
    let t = board(DAY);
    let page = outside(&t, KEY, HTML, LONG_AGO);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    assert!(copy_of(&t, KEY).exists());
    assert_eq!(listed(&t).await[0]["goes_at"], NOW + DAY);
    let (_, found) = t.get("/api/find?q=parcel").await;
    assert_eq!(found[0]["id"], format!("l{KEY}"), "{found}");

    t.advance(DAY - 1);
    t.app.tidy().await;
    assert!(copy_of(&t, KEY).exists());
    t.advance(1);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
}

#[tokio::test]
async fn x7_history_keeps_everything_but_the_last_screen() {
    let t = board(0);
    for title in ["Fix login", "Fix cart"] {
        t.started_session(title, "/work/repos/shop").await;
    }
    t.post("/api/sessions/1/done", json!({})).await;
    database(&t)
        .execute_batch("UPDATE sessions SET last_screen = 'forty lines'")
        .unwrap();
    let (_, mut before) = t.get("/api/history").await;
    assert_eq!(before[0]["last_screen"], "forty lines");

    t.advance(WEEK - 1);
    t.app.tidy().await;
    assert_eq!(t.session(1).await["last_screen"], "forty lines");
    t.advance(1);
    t.app.tidy().await;
    let (_, after) = t.get("/api/history").await;
    before[0]["last_screen"] = Value::Null;
    assert_eq!(after, before);
    assert_eq!(t.session(2).await["last_screen"], "forty lines");
}

async fn lead_ticket(t: &TestApp, title: &str) -> (i64, PathBuf) {
    let body = json!({"title": title, "prompt": "Split it", "orchestrator": true});
    let (status, session) = t.post("/api/sessions", body).await;
    assert_eq!(status, StatusCode::CREATED, "{session}");
    let id = session["id"].as_i64().unwrap();
    (id, t.dir.path().join(format!("orchestrators/{id}")))
}

#[tokio::test]
async fn x8_a_finished_lead_folder_loses_pictures_and_logs_and_keeps_its_notes() {
    let t = board(0);
    let (first, folder) = lead_ticket(&t, "Export").await;
    let (_, open_folder) = lead_ticket(&t, "Import").await;
    let (linked, linked_folder) = lead_ticket(&t, "Linked").await;
    let (unsaved, unsaved_folder) = lead_ticket(&t, "Unsaved").await;
    write_at(&unsaved_folder.join("shot.png"), "x", NOW);
    t.lavish.1.store(true, Ordering::SeqCst);
    database(&t)
        .execute(
            "INSERT INTO pages (session_id, path, state, touched_at) VALUES (?1, ?2, 'live', ?3)",
            (unsaved, unsaved_folder.join("plan.html").to_str(), NOW),
        )
        .unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let foreign = elsewhere.path().join("photo.png");
    write_at(&foreign, "mine", LONG_AGO);
    fs::remove_dir_all(&linked_folder).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), &linked_folder).unwrap();

    let heavy = ["shot.png", "deep/er/photo.JPG", "film.mp4", "run.log"];
    let notes = ["plan.md", "deep/data.json", "script.py", "page.html"];
    for name in heavy.iter().chain(&notes) {
        write_at(&folder.join(name), "x", NOW);
    }
    let clone = ["clone/.git/HEAD", "clone/logo.png", "clone/docs/shot.png"];
    let worktree = ["tree/.git", "tree/logo.png"];
    for name in clone.iter().chain(&worktree) {
        write_at(&folder.join(name), "x", NOW);
    }
    write_at(&open_folder.join("shot.png"), "x", LONG_AGO);
    std::os::unix::fs::symlink(elsewhere.path(), folder.join("out")).unwrap();
    std::os::unix::fs::symlink(&foreign, folder.join("link.png")).unwrap();
    for id in [first, linked, unsaved] {
        let (status, reply) = t.post(&format!("/api/sessions/{id}/done"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
    }

    t.advance(WEEK - 1);
    t.app.tidy().await;
    assert!(folder.join("shot.png").exists(), "one second too early");
    write_at(&folder.join("new.png"), "x", NOW + DAY);
    t.advance(1);
    t.app.tidy().await;
    for name in heavy {
        assert!(!folder.join(name).exists(), "{name} is still there");
    }
    let of_a_repo = clone.iter().chain(&worktree);
    for name in notes
        .iter()
        .chain(&["new.png", "link.png"])
        .chain(of_a_repo)
    {
        assert!(folder.join(name).exists(), "{name} is gone");
    }
    assert!(foreign.exists(), "a link was followed");
    assert!(open_folder.join("shot.png").exists());
    assert!(
        unsaved_folder.join("shot.png").exists(),
        "its page has no copy yet"
    );
}

#[tokio::test]
async fn x9_script_words_in_a_saved_page_stay_words() {
    let t = board(0);
    let html = "<title>&lt;/title&gt;&lt;script&gt;a()&lt;/script&gt;</title><p>&lt;script&gt;b()&lt;/script&gt; and &quot;c&quot;</p>";
    let page = outside(&t, KEY, html, NOW - WEEK);
    lavish_knows(&t, &[&page]);
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists());
    let body = text_at(&t, &format!("/api/lavish/{KEY}")).await;
    assert!(!body.contains("<script"), "{body}");
    assert!(body.contains("&lt;script&gt;b()&lt;/script&gt;"), "{body}");
}

#[tokio::test]
async fn x10_deleting_a_session_in_history_deletes_the_words_of_its_page() {
    let t = board(0);
    let (id, copy) = ticket_with_page(&t).await;
    t.post("/api/sessions/1/done", json!({})).await;
    t.advance(WEEK);
    write_at(&copy, HTML, NOW);
    t.app.tidy().await;
    let find = "/api/find?q=second%20step";
    assert_eq!(t.get(find).await.1[0]["id"], format!("p{id}"));

    let (status, _) = t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.get(find).await.1, json!([]));
    assert_eq!(listed(&t).await, Vec::<Value>::new());
}

#[tokio::test]
async fn x10_deleting_a_run_in_history_deletes_the_pages_of_its_agent() {
    let t = board(0);
    t.started_session("Mail for parcels", "/work/repos/shop")
        .await;
    let agent = "11111111-2222-3333-4444-555555555555";
    let started = json!({"hook_event_name": "SessionStart", "session_id": agent, "source": "startup", "cwd": "/work/repos/shop"});
    pane_hook(&t, "p1", started).await;
    let other_key = "b7c07bc3b984529c";
    let mut gone = outside(&t, KEY, HTML, NOW - WEEK);
    let mut kept = outside(&t, other_key, HTML, NOW - DAY);
    for page in [&mut gone, &mut kept] {
        page.file = t.dir.path().join(agent).join(format!("{}.html", page.key));
        write_at(&page.file, HTML, NOW - DAY);
    }
    lavish_knows(&t, &[&gone, &kept]);
    t.post("/api/sessions/1/done", json!({})).await;
    t.app.tidy().await;
    assert!(!copy_of(&t, KEY).exists() && copy_of(&t, other_key).exists());
    let find = "/api/find?q=second%20step";
    assert_eq!(t.get(find).await.1.as_array().unwrap().len(), 2);

    let (status, _) = t.post("/api/history/delete", json!({"ids": [1]})).await;
    assert_eq!(status, StatusCode::OK);
    t.app.copy_lavish_pages().await;
    t.app.tidy().await;
    assert_eq!(t.get(find).await.1, json!([]));
    assert_eq!(listed(&t).await, Vec::<Value>::new());
    assert!(!copy_of(&t, other_key).exists());
    assert!(kept.file.exists(), "the file of the agent is not ours");
}
