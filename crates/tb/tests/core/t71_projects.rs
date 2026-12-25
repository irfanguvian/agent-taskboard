use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::common::TestApp;
use crate::runs::{API, SHOP, app_with_real_folders, history_line, runs_app_with, write_history};

const DOCS: &str = "/work/docs";
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

fn app_with_history(lines: &[String]) -> TestApp {
    runs_app_with(|config| {
        config.home_dir = "/work/home".into();
        write_history(&config.history_file, lines);
    })
}

async fn names_and_counts(t: &TestApp) -> Vec<(Value, Value)> {
    let (_, projects) = t.get("/api/projects").await;
    projects
        .as_array()
        .unwrap()
        .iter()
        .map(|project| {
            (
                project["name"].clone(),
                project["prompts_this_month"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn p1_every_folder_used_in_the_last_31_days_is_a_project_newest_first() {
    let t = app_with_history(&[
        history_line(40 * DAY, DOCS, "d1", "write the intro"),
        history_line(2 * DAY, API, "a1", "token form"),
        history_line(35 * DAY, SHOP, "s0", "an old one"),
        history_line(2 * HOUR, SHOP, "s1", "login page"),
        history_line(HOUR, SHOP, "s1", "go on"),
    ]);
    let (_, projects) = t.get("/api/projects").await;
    assert_eq!(
        names_and_counts(&t).await,
        [(json!("Shop"), json!(2)), (json!("Api"), json!(1))]
    );
    assert_eq!(projects[0]["folder"], SHOP);
    assert_eq!(projects[0]["last_used_at"], 1_000_000 - HOUR);
}

#[tokio::test]
async fn p2_sub_folders_and_herdr_worktrees_count_for_their_project() {
    let t = app_with_history(&[
        history_line(500, SHOP, "s1", "login page"),
        history_line(400, "/work/repos/shop/packages/cart", "s2", "cart"),
        history_line(
            300,
            "/work/home/.herdr/worktrees/shop/tb-4-fix",
            "s3",
            "fix",
        ),
        history_line(
            200,
            "/work/home/.herdr/worktrees/unknown/tb-5-fix",
            "s4",
            "fix",
        ),
        history_line(100, "/work/repos/shopping", "s5", "list"),
    ]);
    assert_eq!(
        names_and_counts(&t).await,
        [(json!("Shopping"), json!(1)), (json!("Shop"), json!(3))]
    );
}

#[tokio::test]
async fn p2_the_home_folder_is_this_mac_and_never_takes_the_folders_in_it() {
    let t = app_with_history(&[
        history_line(400, "/work/home", "h1", "find large files"),
        history_line(300, "/work/home/.claude/skills", "h2", "a skill"),
        history_line(200, "/work/home/Documents", "h3", "sort these"),
        history_line(100, "/work/home/Documents/garden-plan", "h4", "roses"),
    ]);
    assert_eq!(
        names_and_counts(&t).await,
        [
            (json!("Garden Plan"), json!(1)),
            (json!("Documents"), json!(1)),
            (json!("This Mac"), json!(2))
        ]
    );
}

#[tokio::test]
async fn p3_broken_lines_are_skipped_and_the_rest_counts() {
    let t = app_with_history(&[
        r#"{"display":"half a li"#.into(),
        "42".into(),
        r#"{"display":"no folder","timestamp":999999000,"sessionId":"x"}"#.into(),
        r#"{"display":7,"timestamp":"soon","project":["/work/odd"],"sessionId":null}"#.into(),
        String::new(),
        history_line(60, SHOP, "s1", "login page"),
    ]);
    assert_eq!(names_and_counts(&t).await, [(json!("Shop"), json!(1))]);
}

#[tokio::test]
async fn p4_the_list_follows_the_file() {
    let t = app_with_history(&[history_line(60, SHOP, "s1", "login page")]);
    assert_eq!(names_and_counts(&t).await, [(json!("Shop"), json!(1))]);
    let mut history = std::fs::OpenOptions::new()
        .append(true)
        .open(t.dir.path().join("history.jsonl"))
        .unwrap();
    writeln!(
        history,
        "{}",
        history_line(30, DOCS, "d1", "write the intro")
    )
    .unwrap();
    assert_eq!(
        names_and_counts(&t).await,
        [(json!("Docs"), json!(1)), (json!("Shop"), json!(1))]
    );
}

#[tokio::test]
async fn p5_temp_folders_the_board_itself_and_deleted_folders_are_no_projects() {
    let own = env!("CARGO_MANIFEST_DIR");
    let t = runs_app_with(|config| {
        config.check_repo_folders = true;
        let board = config.data_dir.join("firstmate").display().to_string();
        std::fs::create_dir_all(&board).unwrap();
        write_history(
            &config.history_file,
            &[
                history_line(60, own, "c1", "this one is real"),
                history_line(50, "/tmp", "t1", "a temp folder"),
                history_line(40, "/private/tmp", "t2", "a temp folder"),
                history_line(30, &board, "b1", "the board"),
                history_line(20, "/work/deleted", "x1", "gone"),
            ],
        );
    });
    let (_, projects) = t.get("/api/projects").await;
    assert_eq!(projects.as_array().unwrap().len(), 1, "{projects}");
    let folder = projects[0]["folder"].as_str().unwrap();
    assert!(Path::new(own).starts_with(folder), "{folder}");
}

#[tokio::test]
async fn p5_prompts_in_the_data_folder_of_the_board_do_not_count_for_this_mac() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let t = runs_app_with(|config| {
        config.home_dir = home.path().to_path_buf();
        config.data_dir = config.home_dir.join(".board");
        std::fs::create_dir_all(&config.data_dir).unwrap();
        let home = config.home_dir.display();
        write_history(
            &config.history_file,
            &[
                history_line(60, &format!("{home}/.claude/skills"), "h1", "a skill"),
                history_line(
                    30,
                    &format!("{home}/.board/jobs/3/workers"),
                    "b1",
                    "the board",
                ),
            ],
        );
    });
    assert_eq!(names_and_counts(&t).await, [(json!("This Mac"), json!(1))]);
}

async fn rules_of(t: &TestApp, name: &str) -> Value {
    let (_, projects) = t.get("/api/projects").await;
    let project = projects
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {projects}"));
    project
        .get("rules")
        .cloned()
        .unwrap_or_else(|| panic!("no rules field in {project}"))
}

#[tokio::test]
async fn p6_a_line_says_how_many_rules_a_project_has() {
    let (t, _folders) = app_with_real_folders(
        &["shop", "docs", "api", "garden"],
        &[
            ("shop/CLAUDE.md", 10_240),
            ("shop/.claude/skills/digest/SKILL.md", 900),
            ("api/a/.git/HEAD", 1),
            ("api/a/CLAUDE.md", 2048),
            ("api/b/.git/HEAD", 1),
            ("api/b/AGENTS.md", 2048),
            ("api/c/.git/HEAD", 1),
            ("api/c/CLAUDE.local.md", 2048),
            ("api/d/.git/HEAD", 1),
            ("api/d/.claude/CLAUDE.md", 2048),
            ("garden/CLAUDE.md", 1024),
            ("garden/beds/CLAUDE.md", 1024),
            ("garden/trees/CLAUDE.md", 1024),
            ("garden/.claude/rules/water.md", 1024),
            ("garden/.claude/commands/plant.md", 1024),
        ],
    );
    assert_eq!(rules_of(&t, "shop").await, "10 KB and 1 skill");
    assert_eq!(rules_of(&t, "docs").await, Value::Null);
    assert_eq!(rules_of(&t, "api").await, "8 KB in 4 repos");
    assert_eq!(rules_of(&t, "garden").await, "5 KB in 5 files");
}

#[tokio::test]
async fn p6_the_home_folder_shows_the_global_rules_and_nothing_else() {
    let (t, _folders) = app_with_real_folders(
        &["home"],
        &[
            ("home/.claude/CLAUDE.md", 4096),
            ("home/.claude/skills/digest/SKILL.md", 10),
            ("home/.claude/skills/chart/SKILL.md", 10),
            ("home/.claude/agents/reviewer.md", 10),
            ("home/shop/CLAUDE.md", 50_000),
        ],
    );
    assert_eq!(
        rules_of(&t, "home").await,
        "Global rules, 2 skills, 1 helper"
    );
}

#[tokio::test]
async fn p6_files_of_others_do_not_count() {
    let (t, _folders) = app_with_real_folders(
        &["shop", "shop/cart"],
        &[
            ("shop/CLAUDE.md", 3072),
            ("shop/node_modules/thing/CLAUDE.md", 50_000),
            ("shop/.cache/CLAUDE.md", 50_000),
            ("shop/cart/CLAUDE.md", 7168),
        ],
    );
    assert_eq!(rules_of(&t, "shop").await, "3 KB");
    assert_eq!(rules_of(&t, "cart").await, "7 KB");
}

#[tokio::test]
async fn p6_the_line_follows_a_changed_file_after_a_minute() {
    let (t, folders) = app_with_real_folders(&["shop"], &[("shop/CLAUDE.md", 3072)]);
    assert_eq!(rules_of(&t, "shop").await, "3 KB");
    folders.write("shop/CLAUDE.md", 5120);
    t.advance(60);
    assert_eq!(rules_of(&t, "shop").await, "5 KB");
}
