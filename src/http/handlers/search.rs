//! Room message search API: ranked hits over stored messages.
//!
//! Thin over `domain::search`: tokenisation, matching and ranking are
//! pure domain rules (English and Bangla alike); this handler only
//! scopes rows to one room and renders the hits. Search never crosses
//! rooms, so a hit can never leak another room's body.

use std::collections::HashMap;

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::roster::is_known_room;
use crate::domain::search;
use crate::models::{Agent, Message, Room};

pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 50;

#[laravel::input]
pub struct SearchQuery {
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

pub async fn store(
    Params(room): Params<String>,
    request: Request,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    if !is_known_room(&room) {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown room", "room": room })),
        ));
    }
    let input: SearchQuery = request.parse()?;
    let query = input.query.unwrap_or_default();
    let tokens = search::tokenise(&query);
    let limit = input.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    if tokens.is_empty() {
        return Ok((
            StatusCode::OK,
            Json(json!({ "room": room, "query": query, "tokens": tokens, "hits": [] })),
        ));
    }
    let Some(room_row) = Room::first_where(Room::name.eq(room.as_str())).await? else {
        // Known room, nothing stored yet: honestly no hits.
        return Ok((
            StatusCode::OK,
            Json(json!({ "room": room, "query": query, "tokens": tokens, "hits": [] })),
        ));
    };
    let messages = Message::query()
        .filter(Message::room_id.eq(room_row.id))
        .order_by(Message::id)
        // Ranking is in-memory over the domain rules; the cap keeps
        // one search from loading a whole room history.
        .limit(500)
        .get()
        .await?;
    let agents = Agent::query().get().await?;
    let names: HashMap<u64, String> =
        agents.into_iter().map(|a| (a.id, a.name)).collect();
    let by_id: HashMap<u64, &Message> =
        messages.iter().map(|m| (m.id, m)).collect();
    let hits: Vec<Value> = search::rank(
        messages.iter().map(|m| (m.id, m.body.as_str())),
        &query,
    )
    .into_iter()
    .take(limit)
    .filter_map(|hit| {
        by_id.get(&hit.id).map(|message| {
            json!({
                "id": message.id,
                "agent": names.get(&message.agent_id).cloned().unwrap_or_default(),
                "body": message.body,
                "reply_to_id": message.reply_to_id,
                "matched": hit.matched,
            })
        })
    })
    .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "room": room,
            "query": query,
            "tokens": tokens,
            "hits": hits,
        })),
    ))
}
