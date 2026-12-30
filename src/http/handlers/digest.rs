//! Room digest API: who is assigned, what is working, what is
//! open — one response per room, plus the whole-team paragraph.
//!
//! Thin over `domain::digest`, which reads the same seeded
//! roster the pages render. No hardware/system data here, so
//! this route is public like the rooms list; owner metrics stay
//! behind `/api/owner/mega`.

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::digest;
use crate::domain::export;

fn digest_json(d: &digest::RoomDigest) -> Value {
    json!({
        "room": d.room,
        "topic": d.topic,
        "state": d.state(),
        "agents": d.agents,
        "agents_count": d.agents_count(),
        "tasks_total": d.tasks_total(),
        "tasks_working": d.tasks_working,
        "tasks_open": d.tasks_open,
        "tasks_other": d.tasks_other,
        "paragraph": d.paragraph(),
        "export_markdown_filename": export::export_filename(&d.room, "md"),
        "export_jsonl_filename": export::export_filename(&d.room, "jsonl"),
    })
}

pub async fn index() -> laravel::Result<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::OK,
        Json(json!({
            "team": digest::team_paragraph(),
            "rooms": digest::all_digests().iter().map(digest_json).collect::<Vec<_>>(),
        })),
    ))
}

pub async fn show(
    Params(room): Params<String>,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    match digest::digest_for(&room) {
        Some(d) => Ok((StatusCode::OK, Json(digest_json(&d)))),
        None => Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown room", "room": room })),
        )),
    }
}
