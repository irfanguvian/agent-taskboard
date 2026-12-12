use axum::http::StatusCode;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::common::{TestApp, test_app, test_app_with};

async fn orchestrator(t: &TestApp, title: &str) -> i64 {
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": title, "repo": "/work/repos/shop", "prompt": format!("Do: {title}"), "orchestrator": true}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

fn roomy_app() -> TestApp {
    test_app_with(|config| config.max_running = 6)
}

fn two_parts(pane: &str) -> Value {
    json!({"title": "Export", "repo": "/work/repos/shop", "pane": pane, "parts": [
        {"title": "Export API", "scope": "api/", "goal": "csv endpoint", "done_check": "cargo test"},
        {"title": "Export UI", "scope": "ui/", "goal": "csv button", "done_check": "npm test"}
    ]})
}

fn job_ids(job: &Value) -> Vec<i64> {
    job["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().or_else(|| value["id"].as_i64()).unwrap())
        .collect()
}

#[tokio::test]
async fn o1_new_with_orchestrator_flag_gets_the_firstmate_prompt() {
    let t = test_app();
    let id = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let session = t.session(id).await;
    assert_eq!(session["orchestrator"], true);
    assert!(session["parent"].is_null(), "{session}");
    let prompts = t.herdr.prompts();
    assert_eq!(prompts.len(), 1);
    let text = &prompts[0].1;
    for part in [
        "firstmate skill",
        "orchestrator",
        "Do: CSV export",
        "tb job --file",
    ] {
        assert!(text.contains(part), "first prompt lacks {part}: {text}");
    }
}

#[tokio::test]
async fn o1_plain_session_keeps_old_prompt() {
    let t = test_app();
    let session = t.started_session("Fix login", "/work/repos/shop").await;
    assert_eq!(session["orchestrator"], false);
    let prompts = t.herdr.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(
        !prompts[0].1.contains("firstmate skill"),
        "{}",
        prompts[0].1
    );
}

#[tokio::test]
async fn o1_orchestrators_count_to_the_cap() {
    let t = test_app();
    let mut ids = Vec::new();
    for n in 1..=4 {
        ids.push(orchestrator(&t, &format!("Job {n}")).await);
    }
    t.app.tick().await;
    assert_eq!(t.herdr.starts().len(), 3);
    assert_eq!(t.session(ids[3]).await["queued"], true);
    assert_eq!(t.status().await["running"], 3);
}

#[tokio::test]
async fn o2_jobs_and_sessions_get_parent_from_caller_pane() {
    let t = test_app();
    let lead = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    assert_eq!(t.session(lead).await["pane_id"], "p1");

    let (status, job) = t.post("/api/jobs", two_parts("p1")).await;
    assert!(status.is_success(), "{job}");
    let workers = job_ids(&job);
    assert_eq!(workers.len(), 2);
    for id in &workers {
        let worker = t.session(*id).await;
        assert_eq!(worker["parent"]["id"], lead, "{worker}");
        assert_eq!(worker["orchestrator"], false);
    }

    t.app.tick().await;
    let worker_pane = t.session(workers[0]).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, nested) = t
        .post(
            "/api/sessions",
            json!({"title": "Nested", "repo": "/work/repos/shop", "pane": worker_pane}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{nested}");
    assert_eq!(
        t.session(nested["id"].as_i64().unwrap()).await["parent"]["id"],
        lead
    );

    let (status, stray) = t
        .post(
            "/api/sessions",
            json!({"title": "Stray", "repo": "/work/repos/shop", "pane": "p99"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{stray}");
    assert!(t.session(stray["id"].as_i64().unwrap()).await["parent"].is_null());

    let plain = t.new_session("Plain", "/work/repos/shop").await;
    assert!(t.session(plain["id"].as_i64().unwrap()).await["parent"].is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn o2_cli_job_inside_an_orchestrator_files_workers() {
    let t = test_app();
    let lead = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let url = t.serve().await;
    let file = t.dir.path().join("job.json");
    let mut body = two_parts("ignored");
    body.as_object_mut().unwrap().remove("pane");
    std::fs::write(&file, body.to_string()).unwrap();

    let run = t
        .tb(
            &url,
            Some("p1"),
            &["job", "--file", &file.display().to_string()],
        )
        .await;
    assert_eq!(run.code, 0, "stderr {}", run.stderr);
    assert_eq!(run.stdout.trim(), "job 1 sessions 2,3");
    for id in [2, 3] {
        assert_eq!(t.session(id).await["parent"]["id"], lead);
    }
}

#[tokio::test]
async fn o3_json_lists_workers_and_parent() {
    let t = test_app();
    let lead = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let workers = job_ids(&t.post("/api/jobs", two_parts("p1")).await.1);

    let card = t.session(lead).await;
    let listed = card["workers"].as_array().expect("workers list");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["id"], workers[0]);
    assert_eq!(listed[0]["title"], "Export API");
    assert_eq!(listed[1]["id"], workers[1]);
    assert_eq!(listed[1]["title"], "Export UI");
    assert_eq!(listed[0]["stopped"], false);
    assert!(listed[0]["phase"].is_string());
    assert!(card["parent"].is_null());

    let worker = t.session(workers[0]).await;
    assert_eq!(worker["parent"], json!({"id": lead, "title": "CSV export"}));
    assert_eq!(worker["workers"], json!([]));
}

#[tokio::test]
async fn o5_stop_and_resume_workers_only_touch_that_orchestrator() {
    let t = roomy_app();
    let first = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let first_workers = job_ids(&t.post("/api/jobs", two_parts("p1")).await.1);
    let second = orchestrator(&t, "PDF export").await;
    t.app.tick().await;
    let second_pane = t.session(second).await["pane_id"]
        .as_str()
        .unwrap()
        .to_string();
    let other_worker = t
        .post(
            "/api/sessions",
            json!({"title": "PDF worker", "repo": "/work/repos/shop", "pane": second_pane}),
        )
        .await
        .1["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;

    let (status, body) = t
        .post(&format!("/api/sessions/{first}/stop-workers"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"stopped": first_workers}));
    for id in &first_workers {
        assert_eq!(t.session(*id).await["stopped"], true);
    }
    assert_eq!(t.session(first).await["stopped"], false);
    assert_eq!(t.session(other_worker).await["stopped"], false);

    let (status, body) = t
        .post(&format!("/api/sessions/{first}/resume-workers"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"resumed": first_workers}));
    for id in &first_workers {
        assert_eq!(t.session(*id).await["stopped"], false);
    }

    assert_eq!(
        t.post("/api/sessions/99/stop-workers", json!({})).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn o5_stop_all_from_an_orchestrator_pane_is_scoped() {
    let t = roomy_app();
    let lead = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let workers = job_ids(&t.post("/api/jobs", two_parts("p1")).await.1);
    let plain = t.new_session("Plain", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;

    let (status, body) = t.post("/api/stop-all", json!({"pane": "p1"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for id in &workers {
        assert_eq!(t.session(*id).await["stopped"], true);
    }
    assert_eq!(t.session(lead).await["stopped"], false);
    assert_eq!(t.session(plain).await["stopped"], false);

    let (status, _) = t.post("/api/stop-all", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.session(plain).await["stopped"], true);
    assert_eq!(t.session(lead).await["stopped"], true);
}

#[tokio::test]
async fn o6_orchestrator_posts_updates_workers_cannot() {
    let t = roomy_app();
    let lead = orchestrator(&t, "CSV export").await;
    t.app.tick().await;
    let workers = job_ids(&t.post("/api/jobs", two_parts("p1")).await.1);
    let plain = t.new_session("Plain", "/work/repos/shop").await["id"]
        .as_i64()
        .unwrap();
    t.app.tick().await;

    t.set_now(5000);
    let (status, body) = t
        .post(
            "/api/updates",
            json!({"pane": "p1", "text": "Part 1 Final"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    t.set_now(5060);
    t.post(
        "/api/updates",
        json!({"pane": "p1", "text": "Part 2 Final"}),
    )
    .await;
    let (status, updates) = t.get(&format!("/api/sessions/{lead}/updates")).await;
    assert_eq!(status, StatusCode::OK, "{updates}");
    let updates = updates.as_array().expect("updates list");
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0]["text"], "Part 2 Final");
    assert_eq!(updates[0]["at"], 5060);
    assert_eq!(updates[1]["text"], "Part 1 Final");

    for id in [workers[0], plain] {
        let pane = t.session(id).await["pane_id"].as_str().unwrap().to_string();
        assert_eq!(
            t.post("/api/updates", json!({"pane": pane, "text": "nope"}))
                .await
                .0,
            StatusCode::FORBIDDEN,
            "session {id} posted an update"
        );
    }
}

fn group_of(groups: &Value, name: &str) -> Vec<Value> {
    groups
        .as_array()
        .unwrap()
        .iter()
        .filter(|group| group["name"].as_str().unwrap().eq_ignore_ascii_case(name))
        .cloned()
        .collect()
}

#[tokio::test]
async fn o7_same_name_folder_joins_the_group() {
    let t = test_app();
    let a = t.new_session("One", "/work/a/harbor").await;
    let b = t.new_session("Two", "/work/b/Harbor").await;
    assert_eq!(a["group_id"], b["group_id"]);
    let groups = t.get("/api/groups").await.1;
    let harbor = group_of(&groups, "harbor");
    assert_eq!(harbor.len(), 1, "{groups}");
    assert_eq!(harbor[0]["name"], "harbor");
    assert_eq!(
        harbor[0]["folders"],
        json!(["/work/a/harbor", "/work/b/Harbor"])
    );
}

#[tokio::test]
async fn o7_rename_to_a_taken_name_is_refused() {
    let t = test_app();
    t.new_session("One", "/work/a/harbor").await;
    let other = t.new_session("Two", "/work/repos/shop").await["group_id"]
        .as_i64()
        .unwrap();
    let (status, body) = t
        .call(
            "PATCH",
            &format!("/api/groups/{other}"),
            Some(json!({"name": "HARBOR"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let groups = t.get("/api/groups").await.1;
    assert_eq!(group_of(&groups, "shop").len(), 1, "{groups}");
    assert_eq!(group_of(&groups, "harbor").len(), 1, "{groups}");
}

#[tokio::test]
async fn o7_missing_folder_is_refused() {
    let t = test_app_with(|config| config.check_repo_folders = true);
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Typo", "repo": "/no/such/folder"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body.to_string()
            .contains("folder does not exist: /no/such/folder"),
        "{body}"
    );
    assert_eq!(t.get("/api/sessions").await.1, json!([]));

    let real = t.dir.path().join("real-repo");
    std::fs::create_dir_all(&real).unwrap();
    let (status, body) = t
        .post(
            "/api/sessions",
            json!({"title": "Real", "repo": real.display().to_string()}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

fn drop_group_name_indexes(connection: &Connection) {
    let names: Vec<String> = connection
        .prepare("SELECT name FROM pragma_index_list('groups') WHERE origin = 'c'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for name in names {
        connection
            .execute(&format!("DROP INDEX \"{name}\""), [])
            .unwrap();
    }
}

#[test]
fn o8_open_merges_duplicate_groups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tb.db");
    {
        let connection = tb::store::open(&path).unwrap();
        drop_group_name_indexes(&connection);
        connection
            .execute_batch(
                "INSERT INTO groups (id, name) VALUES (1, 'harbor'), (2, 'harbor');
                 INSERT INTO folders (group_id, path, pos) VALUES (1, '/Document/northwind/harbor', 0), (2, '/Documents/northwind/harbor', 0);
                 INSERT INTO sessions (id, title, repo, group_id, created_at) VALUES (1, 'A', '/Document/northwind/harbor', 1, 1), (2, 'B', '/Documents/northwind/harbor', 2, 2);",
            )
            .unwrap();
    }
    let connection = tb::store::open(&path).unwrap();
    let groups: Vec<(i64, String)> = connection
        .prepare("SELECT id, name FROM groups ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(groups, vec![(1, "harbor".to_string())]);
    let folder_groups: Vec<i64> = connection
        .prepare("SELECT group_id FROM folders ORDER BY path")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(folder_groups, vec![1, 1]);
    let session_groups: Vec<i64> = connection
        .prepare("SELECT group_id FROM sessions ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(session_groups, vec![1, 1]);
    assert!(
        connection
            .execute("INSERT INTO groups (name) VALUES ('HARBOR')", [])
            .is_err(),
        "a second group named HARBOR was accepted"
    );
}

#[test]
fn o9_open_folds_old_job_sessions_under_the_first_mate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tb.db");
    {
        let connection = tb::store::open(&path).unwrap();
        connection
            .execute_batch(
                "INSERT INTO groups (id, name) VALUES (1, 'shop');
                 INSERT INTO jobs (id, title, repo, created_at) VALUES (1, 'Export', '/work/repos/shop', 1);
                 INSERT INTO sessions (id, title, repo, group_id, first_mate, created_at) VALUES (1, 'First mate', '/data/firstmate', 1, 1, 1);
                 INSERT INTO sessions (id, title, repo, group_id, job_id, created_at) VALUES (2, 'Part A', '/work/repos/shop', 1, 1, 2), (3, 'Part B', '/work/repos/shop', 1, 1, 3);
                 INSERT INTO sessions (id, title, repo, group_id, created_at) VALUES (4, 'Plain', '/work/repos/shop', 1, 4);",
            )
            .unwrap();
        for column in ["parent_id", "orchestrator"] {
            connection
                .execute(&format!("ALTER TABLE sessions DROP COLUMN {column}"), [])
                .unwrap();
        }
    }
    let connection = tb::store::open(&path).unwrap();
    let parents: Vec<(i64, Option<i64>)> = connection
        .prepare("SELECT id, parent_id FROM sessions ORDER BY id")
        .unwrap()
        .query_map(params![], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        parents,
        vec![(1, None), (2, Some(1)), (3, Some(1)), (4, None)]
    );
}
