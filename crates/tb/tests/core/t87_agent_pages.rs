use axum::http::StatusCode;
use serde_json::json;
use tb::herdr::AgentState;

use crate::common::TestApp;
use crate::runs::{SHOP, pane_hook, start_event};
use crate::t85_seven_days::{DAY, NOW, Outside, board, lavish_knows, outside_at, write_at};

const PANE: &str = "w9:p1";
const NOTHING: [[&str; 3]; 0] = [];

async fn pages_of(t: &TestApp, who: &str) -> Vec<[String; 3]> {
    let (status, list) = t.get(&format!("/api/pages/of{who}")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let pages = list.as_array().unwrap().iter();
    pages
        .map(|page| {
            ["kind", "title", "answer_url"]
                .map(|name| page[name].as_str().unwrap_or_default().to_string())
        })
        .collect()
}

fn titled(title: &str) -> String {
    format!("<html><head><title>{title}</title></head><body>{title}</body></html>")
}

fn page_in(t: &TestApp, talk: &str, key: &str, title: &str, changed_at: i64) -> Outside {
    let place = format!("work/{talk}/scratchpad/{title}.html");
    outside_at(t, &place, key, &titled(title), changed_at)
}

fn link(key: &str) -> String {
    format!("http://127.0.0.1:4387/session/{key}")
}

async fn show(t: &TestApp, pane: &str, phase: &str, place: &str, title: &str) {
    let file = t.dir.path().join(format!("work/{place}{title}.html"));
    write_at(&file, &titled(title), NOW);
    let body = json!({"pane": pane, "phase": phase, "page": file});
    let (status, reply) = t.post("/api/phase", body).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
}

#[tokio::test]
async fn o3_a_page_that_two_tickets_know_belongs_to_both() {
    let t = board(DAY);
    let first = t.started_session("Mail for parcels", SHOP).await;
    let second = t.started_session("Mail for letters", SHOP).await;
    pane_hook(&t, "p1", start_event("talk-1", "startup")).await;
    let first = format!("?session={}", first["id"]);
    let second = format!("?session={}", second["id"]);

    show(&t, "p1", "planning", "", "shared").await;
    show(&t, "p2", "final", "", "shared").await;
    assert_eq!(pages_of(&t, &first).await, [["plan", "shared", ""]]);
    assert_eq!(pages_of(&t, &second).await, [["verdict", "shared", ""]]);

    show(&t, "p2", "final", "talk-1/", "own").await;
    let known = [["verdict", "own", ""], ["plan", "shared", ""]];
    assert_eq!(pages_of(&t, &first).await, known, "made by the first");
}

#[tokio::test]
async fn o3_a_ticket_has_its_newest_verdict_its_newest_plan_and_its_latest_lavish_page() {
    let t = board(DAY);
    let ticket = t.started_session("Mail for parcels", SHOP).await;
    pane_hook(&t, "p1", start_event("talk-1", "startup")).await;
    show(&t, "p1", "planning", "", "first plan").await;
    show(&t, "p1", "planning", "", "second plan").await;
    show(&t, "p1", "final", "", "result").await;
    let who = format!("?session={}", ticket["id"]);
    let known = [["verdict", "result", ""], ["plan", "second plan", ""]];

    let early = page_in(&t, "talk-1", "a000000000000001", "early page", NOW - 9);
    lavish_knows(&t, &[&early]);
    assert_eq!(pages_of(&t, &who).await, known, "the verdict is newer");

    let newest = page_in(&t, "talk-1", "a000000000000002", "newest page", NOW + 9);
    let other = page_in(&t, "talk-2", "a000000000000003", "other agent", NOW + 99);
    lavish_knows(&t, &[&early, &newest, &other]);
    let found = pages_of(&t, &who).await;
    assert_eq!(found[..2], known);
    assert_eq!(found[2..], [["page", "newest page", &link(&newest.key)]]);
}

#[tokio::test]
async fn o3_an_own_session_has_only_the_latest_page_of_its_own_talk() {
    let t = board(DAY);
    t.herdr.set_panes(&[
        (PANE, SHOP, "Fix the login", AgentState::Working),
        ("w8:p1", SHOP, "A talk without an id", AgentState::Done),
    ]);
    t.app.poll().await;
    pane_hook(&t, PANE, start_event("talk-1", "startup")).await;
    let (status, _) = t.post("/api/herdr/done", json!({"pane": "w8:p1"})).await;
    assert_eq!(status, StatusCode::OK);
    let old = page_in(&t, "talk-1", "a000000000000001", "old page", NOW);
    let mut newest = page_in(&t, "talk-1", "a000000000000002", "newest page", NOW + 9);
    let other = page_in(&t, "talk-2", "a000000000000003", "other agent", NOW + 99);
    lavish_knows(&t, &[&old, &newest, &other]);

    let who = format!("?pane={PANE}");
    let open = link(&newest.key);
    assert_eq!(pages_of(&t, &who).await, [["page", "newest page", &open]]);
    for nobody in ["?pane=w8:p1", "?pane=w1:p9", "?pane=", "?session=99", ""] {
        assert_eq!(pages_of(&t, nobody).await, NOTHING, "{nobody}");
    }

    newest.status = "ended";
    lavish_knows(&t, &[&old, &newest, &other]);
    assert_eq!(pages_of(&t, &who).await, [["page", "newest page", ""]]);

    pane_hook(&t, PANE, start_event("talk-3", "clear")).await;
    assert_eq!(pages_of(&t, &who).await, NOTHING, "a new talk");
}

#[tokio::test]
async fn o3_the_word_plan_or_verdict_in_the_file_name_tells_the_kind() {
    let t = board(DAY);
    t.herdr
        .set_panes(&[(PANE, SHOP, "Fix the login", AgentState::Working)]);
    pane_hook(&t, PANE, start_event("talk-1", "startup")).await;
    let names = ["old plan", "Plan-2", "login-verdict", "explanation"];
    let pages: Vec<Outside> = (1..)
        .zip(names)
        .map(|(index, name)| {
            let key = format!("a00000000000000{index}");
            page_in(&t, "talk-1", &key, name, NOW + index)
        })
        .collect();
    lavish_knows(&t, &pages.iter().collect::<Vec<_>>());

    let found = pages_of(&t, &format!("?pane={PANE}")).await;
    let kinds: Vec<[&str; 2]> = found
        .iter()
        .map(|[kind, name, _]| [kind.as_str(), name.as_str()])
        .collect();
    let expected = [
        ["verdict", "login-verdict"],
        ["plan", "Plan-2"],
        ["page", "explanation"],
    ];
    assert_eq!(kinds, expected);
}
