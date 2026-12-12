use serde_json::{Value, json};
use tb::activity::merge_background;
use tb::system::parse_elapsed;

#[test]
fn b7_ps_elapsed_time_reads_minutes_hours_and_days() {
    assert_eq!(parse_elapsed("37:04"), Some(2224));
    assert_eq!(parse_elapsed("01:02:03"), Some(3723));
    assert_eq!(parse_elapsed("2-01:00:00"), Some(176_400));
    assert_eq!(parse_elapsed("soon"), None);
}

#[test]
fn b7_a_new_shell_starts_when_ps_says_it_started_and_a_known_one_keeps_its_start() {
    let found = vec![(102, "fetch.sh 7".to_string(), Some(600))];
    let first = merge_background(None, &found, 10_000).unwrap();
    let shells: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(
        shells,
        json!([{"pid": 102, "label": "fetch.sh 7", "since": 9_400}])
    );

    let later = vec![(102, "fetch.sh 7".to_string(), Some(5))];
    let kept: Value =
        serde_json::from_str(&merge_background(Some(&first), &later, 20_000).unwrap()).unwrap();
    assert_eq!(kept[0]["since"], 9_400);
    assert_eq!(merge_background(Some(&first), &[], 20_000), None);
}
