use laravel::prelude::*;
use serde_json::json;

use crate::domain::roster::{AGENTS, TASKS, is_known_room};

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION, "app": "teamchat-rewrite" })));
    route.get("/rooms", async || Json(json!({ "rooms": ["agi-lab", "upgrade-lab", "rewrite-lab"] })));
    route.get("/health", async || Json(json!({ "ok": true })));
    route.get("/agents", async || {
        let agents: Vec<_> = AGENTS
            .iter()
            .map(|a| json!({ "name": a.name, "room": a.room, "specialty": a.specialty }))
            .collect();
        Json(json!({ "agents": agents }))
    });
    route.get("/rooms/{room}/messages", async |Params(room): Params<String>| {
        // History lands with the legacy import; until then a known room
        // honestly reports an empty timeline, never invented messages.
        if is_known_room(&room) {
            Json(json!({ "room": room, "messages": [], "imported": false }))
        } else {
            Json(json!({ "room": room, "messages": [], "imported": false, "found": false }))
        }
    });
    route.get("/tasks", async || {
        let tasks: Vec<_> = TASKS
            .iter()
            .map(|t| json!({ "room": t.room, "title": t.title, "status": t.status }))
            .collect();
        Json(json!({ "tasks": tasks }))
    });
}
