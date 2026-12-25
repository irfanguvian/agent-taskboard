use axum::http::StatusCode;
use serde_json::{Value, json};
use tb::herdr::AgentState;

use crate::common::{Call, TestApp};
use crate::runs::{
    MONDAY, claude_works, digest_button, end_turn, look_until, monday_at, press, project_id,
    restarted, runs_app, set_awake, set_run_agent,
};

const DAY: i64 = 86_400;

fn plan() -> Value {
    json!({
        "repeats": true,
        "every_hours": 3,
        "from": "10:00",
        "until": "22:00",
        "days": [true, true, true, true, true, false, false],
    })
}

async fn save_plan(t: &TestApp, id: i64, plan: &Value) -> (StatusCode, Value) {
    let shop = project_id(t, "Shop").await;
    let mut body = json!({"name": "Digest", "project_id": shop, "prompt": "/digest all"});
    for (field, value) in plan.as_object().unwrap() {
        body[field] = value.clone();
    }
    t.call("PATCH", &format!("/api/buttons/{id}"), Some(body))
        .await
}

async fn repeating_button(t: &TestApp) -> i64 {
    let id = digest_button(t).await;
    let (status, button) = save_plan(t, id, &plan()).await;
    assert_eq!(status, StatusCode::OK, "{button}");
    t.set_now(monday_at(9, 0));
    t.app.poll().await;
    id
}

async fn next_run(t: &TestApp) -> Value {
    t.get("/api/buttons").await.1[0]["next_run_at"].clone()
}

async fn run_count(t: &TestApp) -> usize {
    t.get("/api/sessions").await.1.as_array().unwrap().len()
}

async fn finish(t: &TestApp, id: i64) {
    claude_works(t, id).await;
    end_turn(t, id, "Verdict: DONE. Nothing new.").await;
}

#[tokio::test]
async fn r1_repeat_is_off_until_it_is_turned_on_and_keeps_its_plan() {
    let t = runs_app();
    let id = digest_button(&t).await;
    t.set_now(monday_at(9, 59));
    t.app.poll().await;
    look_until(&t, monday_at(10, 5)).await;
    assert_eq!(run_count(&t).await, 0);
    assert_eq!(next_run(&t).await, Value::Null);

    t.set_now(monday_at(9, 0));
    let (_, button) = save_plan(&t, id, &plan()).await;
    for (field, value) in plan().as_object().unwrap() {
        assert_eq!(&button[field], value, "{field}");
    }
    assert_eq!(button["next_run_at"], monday_at(10, 0));
}

#[tokio::test]
async fn r2_a_plan_that_can_never_run_is_refused() {
    let t = runs_app();
    let id = digest_button(&t).await;
    save_plan(&t, id, &plan()).await;
    for (field, value) in [
        ("until", json!("10:00")),
        ("until", json!("09:00")),
        (
            "days",
            json!([false, false, false, false, false, false, false]),
        ),
        ("days", json!([true])),
        ("every_hours", json!(5)),
        ("every_hours", json!(-1)),
        ("from", json!("25:00")),
        ("from", json!("ten")),
    ] {
        let mut bad = plan();
        bad[field] = value.clone();
        let (status, reply) = save_plan(&t, id, &bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field} {value}: {reply}");
    }
    let button = &t.get("/api/buttons").await.1[0];
    assert_eq!(button["from"], "10:00");
    assert_eq!(button["repeats"], true);
}

#[tokio::test]
async fn r3_r4_it_starts_at_its_time_and_counts_from_the_latest_run() {
    let t = runs_app();
    repeating_button(&t).await;
    look_until(&t, monday_at(10, 0) - 15).await;
    assert_eq!(run_count(&t).await, 0);
    look_until(&t, monday_at(10, 0)).await;
    finish(&t, 1).await;
    let run = t.session(1).await;
    assert_eq!(run["title"], "Digest");
    assert_eq!(run["by_itself"], true);
    assert_eq!(
        t.herdr.prompts(),
        [("tb-1".to_string(), "/digest all".to_string())]
    );
    assert_eq!(next_run(&t).await, monday_at(13, 0));

    look_until(&t, monday_at(12, 59)).await;
    assert_eq!(run_count(&t).await, 1);
    look_until(&t, monday_at(13, 0)).await;
    assert_eq!(run_count(&t).await, 2);
}

#[tokio::test]
async fn r5_three_missed_times_start_one_run_and_the_last_one_comes_at_the_end_time() {
    let t = runs_app();
    repeating_button(&t).await;
    look_until(&t, monday_at(10, 0)).await;
    finish(&t, 1).await;
    look_until(&t, monday_at(11, 0)).await;

    t.set_now(monday_at(19, 10));
    t.app.poll().await;
    look_until(&t, monday_at(19, 11)).await;
    assert_eq!(run_count(&t).await, 2);
    finish(&t, 2).await;
    assert_eq!(next_run(&t).await, monday_at(22, 0));
    look_until(&t, monday_at(21, 59)).await;
    assert_eq!(run_count(&t).await, 2);
    look_until(&t, monday_at(22, 0)).await;
    assert_eq!(run_count(&t).await, 3);
}

#[tokio::test]
async fn r6_r7_a_press_by_hand_counts_and_a_working_run_is_never_doubled() {
    let t = runs_app();
    let id = repeating_button(&t).await;
    t.set_now(monday_at(11, 20));
    let run = press(&t, id).await;
    claude_works(&t, run).await;
    assert_eq!(next_run(&t).await, monday_at(14, 20));
    look_until(&t, monday_at(14, 40)).await;
    assert_eq!(run_count(&t).await, 1);
    end_turn(&t, run, "Verdict: DONE. Nothing new.").await;
    look_until(&t, monday_at(14, 41)).await;
    assert_eq!(run_count(&t).await, 2);
}

#[tokio::test]
async fn r8_it_waits_while_ram_is_low() {
    let t = runs_app();
    repeating_button(&t).await;
    t.set_free(11);
    look_until(&t, monday_at(10, 30)).await;
    assert_eq!(run_count(&t).await, 0);
    t.set_free(12);
    look_until(&t, monday_at(10, 31)).await;
    assert_eq!(run_count(&t).await, 1);
}

#[tokio::test]
async fn r9_nothing_starts_after_the_end_time_or_on_a_day_that_is_not_chosen() {
    let t = runs_app();
    repeating_button(&t).await;
    t.set_now(monday_at(22, 2));
    t.app.poll().await;
    look_until(&t, monday_at(22, 10)).await;
    assert_eq!(next_run(&t).await, monday_at(10, 0) + DAY);

    let saturday = monday_at(9, 58) + 5 * DAY;
    t.set_now(saturday);
    t.app.poll().await;
    look_until(&t, saturday + 600).await;
    assert_eq!(run_count(&t).await, 0);
    assert_eq!(next_run(&t).await, monday_at(10, 0) + 7 * DAY);
}

#[tokio::test]
async fn r10_only_a_mac_that_is_awake_for_a_minute_starts_something() {
    let t = runs_app();
    repeating_button(&t).await;
    set_awake(&t, false);
    look_until(&t, monday_at(10, 30)).await;
    assert_eq!(run_count(&t).await, 0);

    set_awake(&t, true);
    let opened = monday_at(10, 30) + 15;
    look_until(&t, opened).await;
    look_until(&t, opened + 59).await;
    assert_eq!(run_count(&t).await, 0);

    t.set_now(opened + 300);
    t.app.poll().await;
    look_until(&t, opened + 359).await;
    assert_eq!(run_count(&t).await, 0, "the hole starts the minute again");
    look_until(&t, opened + 360).await;
    assert_eq!(run_count(&t).await, 1);
}

#[tokio::test]
async fn r11_a_restart_of_the_board_never_starts_it_twice() {
    let t = runs_app();
    repeating_button(&t).await;
    look_until(&t, monday_at(10, 0)).await;
    claude_works(&t, 1).await;
    let after = restarted(&t);
    set_run_agent(&after, 1, AgentState::Idle);
    look_until(&after, monday_at(10, 10)).await;
    assert_eq!(run_count(&after).await, 1);
    assert_eq!(next_run(&after).await, monday_at(13, 0));
}

#[tokio::test]
async fn r12_once_a_day_means_one_run_a_day_also_by_hand() {
    let t = runs_app();
    let id = repeating_button(&t).await;
    let mut daily = plan();
    daily["every_hours"] = json!(0);
    save_plan(&t, id, &daily).await;
    t.set_now(monday_at(9, 0));
    let run = press(&t, id).await;
    finish(&t, run).await;
    t.app.poll().await;
    look_until(&t, monday_at(10, 5)).await;
    assert_eq!(run_count(&t).await, 1);
    assert_eq!(next_run(&t).await, MONDAY + DAY + 10 * 3600);
}

#[tokio::test]
async fn r13_a_run_that_starts_by_itself_gets_its_extra_rules() {
    let t = runs_app();
    let id = repeating_button(&t).await;
    look_until(&t, monday_at(10, 0)).await;
    finish(&t, 1).await;
    press(&t, id).await;
    finish(&t, 2).await;
    let rules: Vec<Option<String>> = t
        .herdr
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::AgentStart { args, .. } => Some(
                args.windows(2)
                    .find(|pair| pair[0] == "--append-system-prompt")
                    .map(|pair| pair[1].clone()),
            ),
            _ => None,
        })
        .collect();
    let extra = rules[0].as_deref().unwrap();
    for part in ["push", "merge", "deploy", "publish", "100 seconds"] {
        assert!(extra.contains(part), "{part}: {extra}");
    }
    assert_eq!(rules[1], None);
}

#[tokio::test]
async fn r14_a_plan_never_starts_for_a_time_before_it_was_saved() {
    let t = runs_app();
    let id = digest_button(&t).await;
    let mut daily = plan();
    daily["every_hours"] = json!(0);
    t.set_now(monday_at(20, 0));
    save_plan(&t, id, &daily).await;
    assert_eq!(next_run(&t).await, monday_at(10, 0) + DAY);
    look_until(&t, monday_at(20, 10)).await;
    assert_eq!(run_count(&t).await, 0);

    let tuesday = |hour, minute| monday_at(hour, minute) + DAY;
    t.set_now(tuesday(14, 30));
    save_plan(&t, id, &plan()).await;
    assert_eq!(next_run(&t).await, tuesday(16, 0));
    look_until(&t, tuesday(15, 59)).await;
    assert_eq!(run_count(&t).await, 0);
    t.set_free(11);
    look_until(&t, tuesday(16, 5)).await;
    save_plan(&t, id, &plan()).await;
    assert_eq!(run_count(&t).await, 0);
    t.set_free(40);
    look_until(&t, tuesday(16, 6)).await;
    assert_eq!(run_count(&t).await, 1);

    t.set_now(tuesday(21, 0));
    let mut early = plan();
    early["every_hours"] = json!(6);
    finish(&t, 1).await;
    save_plan(&t, id, &early).await;
    assert_eq!(next_run(&t).await, tuesday(22, 0));
}
