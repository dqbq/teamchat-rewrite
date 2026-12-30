//! Room transcript export API: the whole room as Markdown and
//! JSON lines in one response, ready to save under the filenames
//! `domain::export` mints. Thin over `domain::export` formatting;
//! rows come from the database in id order, a fresh database
//! honestly exports an empty transcript, and an unknown room is
//! a 404 like the digest. No hardware/system data here, so this
//! route is public like the rooms list.

use std::collections::HashMap;

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::export::{self, ExportMessage};
use crate::domain::roster::is_known_room;
use crate::models::{Agent, Message, Room};

pub async fn show(
    Params(room): Params<String>,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    if !is_known_room(&room) {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown room", "room": room })),
        ));
    }
    let rows: Vec<ExportMessage> =
        match Room::first_where(Room::name.eq(room.as_str())).await? {
            Some(room_row) => {
                let messages = Message::query()
                    .filter(Message::room_id.eq(room_row.id))
                    .order_by(Message::id)
                    .limit(10_000)
                    .get()
                    .await?;
                let agents = Agent::query().get().await?;
                let names: HashMap<u64, String> =
                    agents.into_iter().map(|a| (a.id, a.name)).collect();
                messages
                    .iter()
                    .map(|m| ExportMessage {
                        id: m.id as i64,
                        room: room.clone(),
                        agent: names
                            .get(&m.agent_id)
                            .cloned()
                            .unwrap_or_default(),
                        body: m.body.clone(),
                        created: format!("{:?}", m.created_at),
                        reply_to: m.reply_to_id.map(|id| id as i64).unwrap_or(0),
                    })
                    .collect()
            }
            None => Vec::new(),
        };
    Ok((
        StatusCode::OK,
        Json(json!({
            "room": room,
            "count": rows.len(),
            "markdown": {
                "filename": export::export_filename(&room, "md"),
                "content": export::to_markdown(&room, &rows),
            },
            "jsonl": {
                "filename": export::export_filename(&room, "jsonl"),
                "content": export::to_json_lines(&rows),
            },
        })),
    ))
}
