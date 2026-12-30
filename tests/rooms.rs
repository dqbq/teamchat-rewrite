use laravel::testing::prelude::*;

#[laravel::test]
async fn the_rooms_page_renders(app: Application) {
    app.get("/rooms").await.assert_ok();
}

#[laravel::test]
async fn a_room_chat_screen_renders(app: Application) {
    app.get("/rooms/agi-lab").await.assert_ok();
    app.get("/rooms/rewrite-lab").await.assert_ok();
}

#[laravel::test]
async fn an_unknown_room_still_renders_a_screen(app: Application) {
    app.get("/rooms/nope-lab").await.assert_ok();
}

#[laravel::test]
async fn agents_and_tasks_pages_render(app: Application) {
    app.get("/agents").await.assert_ok();
    app.get("/tasks").await.assert_ok();
}

#[laravel::test]
async fn the_mega_dashboard_page_renders_without_metrics(app: Application) {
    app.get("/mega").await.assert_ok();
}
