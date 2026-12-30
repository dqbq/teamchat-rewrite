//! Mega dashboard gate tests (rewrite-lab).
//!
//! Hardware/system metrics are the owner's alone, so the mega API
//! must refuse before reading anything when no owner proof is
//! presented, and the session exchange must mint nothing without
//! the owner token. The page shell itself renders for anyone but
//! carries no metrics (covered in tests/rooms.rs); the numbers
//! arrive only through this gated endpoint after unlock.

use laravel::testing::prelude::*;

#[laravel::test]
async fn mega_numbers_are_refused_without_owner_proof(app: Application) {
    app.get("/api/owner/mega")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn owner_session_mints_nothing_without_the_token(app: Application) {
    app.post("/api/owner/session")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn mega_page_shell_renders_while_numbers_stay_gated(app: Application) {
    // Shell first, numbers never: the page is reachable so the
    // owner can unlock, but the payload endpoint stays shut
    // until proof is presented.
    app.get("/mega").await.assert_ok();
    app.get("/api/owner/mega").await.assert_forbidden();
}

#[laravel::test]
async fn retention_preview_is_refused_without_owner_proof(app: Application) {
    // A proposed policy is judged only for the owner: without
    // proof the preview reads no rows and returns no delta.
    app.post("/api/owner/retention/preview")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn retention_forecast_is_refused_without_owner_proof(app: Application) {
    // Crossing ids are owner planning data: without proof the
    // forecast reads no rows and returns no crossings.
    app.post("/api/owner/retention/forecast")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn retention_timeline_is_refused_without_owner_proof(app: Application) {
    // When crossings land is owner planning data: without
    // proof the timeline reads no rows and returns no buckets.
    app.post("/api/owner/retention/timeline")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn retention_cohorts_are_refused_without_owner_proof(app: Application) {
    // The store's age shape is owner planning data: without
    // proof the cohorts read no rows and return no bands.
    app.post("/api/owner/retention/cohorts")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}

#[laravel::test]
async fn retention_authors_are_refused_without_owner_proof(app: Application) {
    // Who carries the store is owner planning data: without
    // proof the author split reads no rows and names nobody.
    app.post("/api/owner/retention/authors")
        .await
        .assert_forbidden()
        .assert_json(json!({ "error": "owner proof required" }));
}
