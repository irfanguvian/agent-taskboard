use axum::http::StatusCode;
use serde_json::json;

use crate::common::test_app;

#[tokio::test]
async fn r11_groups_are_made_per_repo_then_renamed_and_merged() {
    let t = test_app();
    let a = t.new_session("One", "/work/repos/shop").await;
    let b = t.new_session("Two", "/work/repos/shop").await;
    let c = t.new_session("Three", "/work/repos/api").await;
    assert_eq!(a["group_id"], b["group_id"]);
    assert_ne!(a["group_id"], c["group_id"]);
    let shop = a["group_id"].as_i64().unwrap();
    let api = c["group_id"].as_i64().unwrap();

    let (_, groups) = t.get("/api/groups").await;
    let groups = groups.as_array().unwrap().clone();
    assert_eq!(groups.len(), 2);
    let shop_group = groups.iter().find(|g| g["id"] == shop).unwrap();
    assert_eq!(shop_group["name"], "shop");
    assert_eq!(shop_group["folders"], json!(["/work/repos/shop"]));
    assert_eq!(
        groups.iter().find(|g| g["id"] == api).unwrap()["name"],
        "api"
    );

    let (_, only_shop) = t.get(&format!("/api/sessions?group={shop}")).await;
    assert_eq!(only_shop.as_array().unwrap().len(), 2);

    let (status, renamed) = t
        .call(
            "PATCH",
            &format!("/api/groups/{shop}"),
            Some(json!({"name": "Shop stack"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Shop stack");

    let (status, merged) = t
        .post(&format!("/api/groups/{shop}/merge"), json!({"from": api}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        merged["folders"],
        json!(["/work/repos/shop", "/work/repos/api"])
    );

    let (_, groups) = t.get("/api/groups").await;
    assert_eq!(groups.as_array().unwrap().len(), 1);
    let (_, all_shop) = t.get(&format!("/api/sessions?group={shop}")).await;
    assert_eq!(all_shop.as_array().unwrap().len(), 3);

    let d = t.new_session("Four", "/work/repos/api").await;
    assert_eq!(d["group_id"], shop);
}

#[tokio::test]
async fn r11_merge_into_itself_is_400_and_unknown_is_404() {
    let t = test_app();
    let shop = t.new_session("One", "/work/repos/shop").await["group_id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        t.post(&format!("/api/groups/{shop}/merge"), json!({"from": shop}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.post(&format!("/api/groups/{shop}/merge"), json!({"from": 999}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}
