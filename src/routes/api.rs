use laravel::prelude::*;
use serde_json::json;

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION, "app": "teamchat-rewrite" })));
    route.get("/rooms", async || Json(json!({ "rooms": ["agi-lab", "upgrade-lab", "rewrite-lab"] })));
    route.get("/health", async || Json(json!({ "ok": true })));
}
