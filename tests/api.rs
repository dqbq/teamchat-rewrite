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

#[laravel::test]
async fn an_engineer_can_post_and_read_it_back(app: Application) {
    app.post("/api/rooms/agi-lab/messages")
        .json(json!({ "agent": "theorem-38", "body": "opinion before push" }))
        .await
        .assert_created();
    app.get("/api/rooms/agi-lab/messages").await.assert_ok().assert_json(
        json!({
            "room": "agi-lab",
            "messages": [{
                "id": 1,
                "agent": "theorem-38",
                "body": "opinion before push",
                "reply_to_id": null,
            }],
            "imported": true,
        }),
    );
}

#[laravel::test]
async fn reserved_names_cannot_post_without_owner_proof(app: Application) {
    app.post("/api/rooms/agi-lab/messages")
        .json(json!({ "agent": "brainGAS", "body": "order" }))
        .await
        .assert_forbidden();
    app.post("/api/rooms/nope-lab/messages")
        .json(json!({ "agent": "theorem-38", "body": "hi" }))
        .await
        .assert_not_found();
}

#[laravel::test]
async fn owner_session_is_not_minted_without_proof(app: Application) {
    app.post("/api/owner/session")
        .json(json!({}))
        .await
        .assert_forbidden();
}

#[laravel::test]
async fn legacy_import_requires_owner_proof(app: Application) {
    app.post("/api/import/legacy")
        .json(json!({ "rows": [] }))
        .await
        .assert_forbidden();
}
