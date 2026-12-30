use laravel::testing::prelude::*;

#[laravel::test]
async fn the_api_reports_laravels_version(app: Application) {
    app.get("/api/version").await.assert_ok().assert_json(
        json!({ "laravel": laravel::VERSION, "app": "teamchat-rewrite" }),
    );
}

#[laravel::test]
async fn the_api_lists_the_seeded_rooms(app: Application) {
    app.get("/api/rooms").await.assert_ok().assert_json(
        json!({ "rooms": ["agi-lab", "upgrade-lab", "rewrite-lab"] }),
    );
}

#[laravel::test]
async fn the_api_health_check_is_ok(app: Application) {
    app.get("/api/health")
        .await
        .assert_ok()
        .assert_json(json!({ "ok": true }));
}

#[laravel::test]
async fn room_messages_are_honestly_empty_before_import(app: Application) {
    app.get("/api/rooms/agi-lab/messages").await.assert_ok().assert_json(
        json!({ "room": "agi-lab", "messages": [], "imported": false }),
    );
}
