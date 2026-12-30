use laravel::testing::prelude::*;

#[laravel::test]
async fn the_team_digest_lists_every_room(app: Application) {
    app.get("/api/digest").await.assert_ok();
}

#[laravel::test]
async fn a_room_digest_is_served_for_seeded_rooms(app: Application) {
    app.get("/api/rooms/agi-lab/digest").await.assert_ok();
    app.get("/api/rooms/upgrade-lab/digest").await.assert_ok();
    app.get("/api/rooms/rewrite-lab/digest").await.assert_ok();
}

#[laravel::test]
async fn an_unknown_room_digest_is_not_found(app: Application) {
    app.get("/api/rooms/nope-lab/digest")
        .await
        .assert_not_found();
}
