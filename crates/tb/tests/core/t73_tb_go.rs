use serde_json::json;

use crate::common::TestApp;
use crate::runs::{API, SHOP, history_line, runs_app_with, until_state, write_history};

fn app_that_answers(pick: &str) -> TestApp {
    runs_app_with(|config| {
        let script = config.data_dir.join("small-call.sh");
        let answer = json!({"result": json!([pick]).to_string()});
        std::fs::write(&script, format!("cat > \"$0.asked\"\necho '{answer}'\n")).unwrap();
        config.guess_command = vec!["/bin/sh".into(), script.display().to_string()];
        write_history(
            &config.history_file,
            &[
                history_line(4000, SHOP, "s1", "login page"),
                history_line(3000, SHOP, "s2", "login form"),
                history_line(2000, API, "a1", "token form"),
                history_line(1000, "/work/docs", "d1", "write the intro"),
            ],
        );
    })
}

#[tokio::test]
async fn c1_a_clear_prompt_starts_and_prints_the_project() {
    let t = app_that_answers("Shop");
    let url = t.serve().await;
    let run = t.tb(&url, None, &["go", "fix login", "page shop"]).await;
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "run 1 starts in Shop\n");
    until_state(&t, 1, "working").await;
    assert_eq!(t.herdr.prompts()[0].1, "fix login page shop");
}

#[tokio::test]
async fn c2_an_unclear_prompt_without_a_keyboard_prints_three_projects_and_starts_nothing() {
    let t = app_that_answers("Api");
    let url = t.serve().await;
    let run = t.tb(&url, None, &["go", "fix login page shop"]).await;
    assert_eq!((run.code, run.stdout.as_str()), (2, ""));
    assert_eq!(
        run.stderr,
        "tb: Where should this run? Say it with --in:\n  tb go --in \"Api\" ...\n  tb go --in \"Shop\" ...\n  tb go --in \"Docs\" ...\n"
    );
    assert_eq!(t.get("/api/sessions").await.1, json!([]));
}

#[tokio::test]
async fn c3_a_named_project_starts_there_and_nobody_is_asked() {
    let t = app_that_answers("Api");
    let url = t.serve().await;
    let run = t
        .tb(&url, None, &["go", "--in", "shop", "run the app"])
        .await;
    assert_eq!((run.code, run.stderr.as_str()), (0, ""));
    assert_eq!(run.stdout, "run 1 starts in Shop\n");
    assert!(!t.dir.path().join("small-call.sh.asked").exists());

    let run = t
        .tb(&url, None, &["go", "--in", "nope", "run the app"])
        .await;
    assert_eq!((run.code, run.stdout.as_str()), (2, ""));
    assert_eq!(
        run.stderr,
        "tb: no project named nope. Yours: Docs, Api, Shop\n"
    );
}
