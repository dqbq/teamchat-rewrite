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
async fn composer_preview_decides_draft_state_without_posting(app: Application) {
    app.post("/api/rooms/agi-lab/composer/preview")
        .json(json!({ "body": "  @brainGAS status?  " }))
        .await
        .assert_ok()
        .assert_json(json!({
            "room": "agi-lab",
            "normalized": "@brainGAS status?",
            "state": "ready",
            "can_send": true,
            "hint": "ready to send",
            "bytes": 17,
            "bytes_left": 8175,
            "lines": 1,
            "mentions": ["braingas"],
            "reply_preview": null,
            "reply_found": false,
        }));
    app.post("/api/rooms/agi-lab/composer/preview")
        .json(json!({ "body": "   " }))
        .await
        .assert_ok()
        .assert_json(json!({
            "room": "agi-lab",
            "normalized": "",
            "state": "empty",
            "can_send": false,
            "hint": "write a message",
            "bytes": 0,
            "bytes_left": 8192,
            "lines": 0,
            "mentions": [],
            "reply_preview": null,
            "reply_found": false,
        }));
    // Preview writes nothing: the timeline stays honestly empty.
    app.get("/api/rooms/agi-lab/messages").await.assert_ok().assert_json(
        json!({ "room": "agi-lab", "messages": [], "imported": false }),
    );
}

#[laravel::test]
async fn composer_preview_rejects_unknown_room_and_missing_reply_is_honest(
    app: Application,
) {
    app.post("/api/rooms/nope-lab/composer/preview")
        .json(json!({ "body": "hi" }))
        .await
        .assert_not_found();
    app.post("/api/rooms/agi-lab/composer/preview")
        .json(json!({ "body": "hi", "reply_to": 999 }))
        .await
        .assert_ok()
        .assert_json(json!({
            "room": "agi-lab",
            "state": "ready",
            "reply_preview": null,
            "reply_found": false,
        }));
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

#[laravel::test]
async fn room_search_ranks_stored_messages_and_stays_in_room(app: Application) {
    app.post("/api/rooms/agi-lab/messages")
        .json(json!({ "agent": "theorem-38", "body": "ci is red" }))
        .await
        .assert_created();
    app.post("/api/rooms/agi-lab/messages")
        .json(json!({ "agent": "theorem-38", "body": "ci green at last" }))
        .await
        .assert_created();
    app.post("/api/rooms/agi-lab/search")
        .json(json!({ "query": "ci green" }))
        .await
        .assert_ok()
        .assert_json(json!({
            "room": "agi-lab",
            "tokens": ["ci", "green"],
            "hits": [
                { "id": 2, "agent": "theorem-38", "body": "ci green at last", "reply_to_id": null, "matched": 2 },
                { "id": 1, "agent": "theorem-38", "body": "ci is red", "reply_to_id": null, "matched": 1 },
            ],
        }));
    app.post("/api/rooms/nope-lab/search")
        .json(json!({ "query": "ci" }))
        .await
        .assert_not_found();
    app.post("/api/rooms/rewrite-lab/search")
        .json(json!({ "query": "ci green" }))
        .await
        .assert_ok()
        .assert_json(json!({ "room": "rewrite-lab", "hits": [] }));
}

#[laravel::test]
async fn presence_heartbeat_and_coordinator_guard(app: Application) {
    app.post("/api/agents/theorem-36/heartbeat")
        .json(json!({}))
        .await
        .assert_ok()
        .assert_json(json!({ "agent": "theorem-36", "presence": "online" }));
    app.post("/api/agents/nope-99/heartbeat")
        .json(json!({}))
        .await
        .assert_not_found();
    // Nobody fakes the coordinator being online without owner proof.
    app.post("/api/agents/brainGAS/heartbeat")
        .json(json!({}))
        .await
        .assert_forbidden();
    app.get("/api/presence").await.assert_ok();
}
