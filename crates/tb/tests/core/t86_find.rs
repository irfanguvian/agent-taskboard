use axum::http::StatusCode;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::runs::{end_turn, runs_app, working_run};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn q1_q2_find_shows_the_agent_with_all_the_words() {
    let t = runs_app();
    let first = working_run(&t, "mail the parcel list").await;
    end_turn(&t, first, "Verdict: PASS. Every customer gets one line.").await;
    let second = working_run(&t, "count the parcels").await;
    end_turn(&t, second, "Verdict: FAIL. The table is empty.").await;

    let ids = |found: &Value| -> Vec<String> {
        found
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["id"].as_str().unwrap().to_string())
            .collect()
    };
    let (status, both) = t.get("/api/find?q=PARCEL").await;
    assert_eq!(status, StatusCode::OK, "{both}");
    assert_eq!(ids(&both), [second.to_string(), first.to_string()]);
    let (_, one) = t.get("/api/find?q=customer%20mail").await;
    assert_eq!(ids(&one), [first.to_string()]);
    assert_eq!(one[0]["kind"], "agent");
    assert_eq!(one[0]["title"], "Mail the parcel list");

    let url = t.serve().await;
    let shown = t.tb(&url, None, &["find", "Customer", "mail"]).await;
    assert_eq!(shown.code, 0, "{}", shown.stderr);
    assert_eq!(shown.stdout.trim().lines().count(), 1, "{}", shown.stdout);
    for part in ["Mail the parcel list", "Every customer gets one line."] {
        assert!(shown.stdout.contains(part), "{part}: {}", shown.stdout);
    }
    let nothing = t.tb(&url, None, &["find", "zebra"]).await;
    assert_eq!((nothing.code, nothing.stdout.trim()), (0, "Nothing found"));
    let empty = t.tb(&url, None, &["find"]).await;
    assert_eq!(empty.code, 2);
    assert!(empty.stderr.contains("usage: tb find"), "{}", empty.stderr);
}

#[tokio::test]
async fn q3_percent_and_underscore_are_plain_letters() {
    let t = runs_app();
    let id = working_run(&t, "raise the limit to 50% in max_run").await;
    working_run(&t, "raise the limit to 500 in maxirun").await;
    for words in ["50%25", "max_run"] {
        let (_, found) = t.get(&format!("/api/find?q={words}")).await;
        assert_eq!(found.as_array().unwrap().len(), 1, "{words}: {found}");
        assert_eq!(found[0]["id"], json!(id.to_string()));
    }
    let (status, _) = t.get("/api/find?q=%20").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn q1_find_shows_a_page_by_his_answer_and_at_most_20_newest_first() {
    let t = runs_app();
    let pages = "WITH RECURSIVE place(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM place WHERE n < 25)
        INSERT INTO page_records (id, path, title, at, text, answers)
        SELECT printf('l%016x', n), '/work/' || n || '.html', 'Page ' || n, n, 'Every parcel gets a mail.', iif(n = 7, '[\"Use orange boxes\"]', '[]') FROM place;
        INSERT INTO page_records (id, path, title, at, text, scripts)
        VALUES ('laaaaaaaaaaaaaaaa', '/work/code.html', 'Newest', 99, 'Costs', 'const kind = `parcel`')";
    Connection::open(t.dir.path().join("tb.db"))
        .unwrap()
        .execute_batch(pages)
        .unwrap();
    let (_, by_answer) = t.get("/api/find?q=orange%20parcel").await;
    assert_eq!(by_answer.as_array().unwrap().len(), 1, "{by_answer}");
    assert_eq!(by_answer[0]["title"], "Page 7");
    let (_, by_code) = t.get("/api/find?q=kind%20parcel").await;
    assert_eq!(by_code[0]["title"], "Newest", "{by_code}");
    let (_, many) = t.get("/api/find?q=parcel").await;
    let titles: Vec<&str> = many
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["title"].as_str().unwrap())
        .collect();
    let newest: Vec<String> = (6..=25).rev().map(|n| format!("Page {n}")).collect();
    assert_eq!(titles, newest);
}
