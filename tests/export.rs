use laravel::testing::prelude::*;

#[laravel::test]
async fn a_room_transcript_export_is_served_for_seeded_rooms(app: Application) {
    app.get("/api/rooms/agi-lab/export").await.assert_ok();
    app.get("/api/rooms/upgrade-lab/export").await.assert_ok();
    app.get("/api/rooms/rewrite-lab/export").await.assert_ok();
}

#[laravel::test]
async fn an_unknown_room_export_is_not_found(app: Application) {
    app.get("/api/rooms/nope-lab/export")
        .await
        .assert_not_found();
}
